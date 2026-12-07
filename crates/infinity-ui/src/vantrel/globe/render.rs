//! Draws one frame: the Earth (ray-cast per pixel), the base map lines and
//! the units. Everything is placed relative to the eye in f64 first.

use web_sys::{WebGlBuffer, WebGlRenderingContext as Gl, WebGlTexture, WebGlUniformLocation};

use super::camera::{FOV_Y, Pose};
use super::gl::{Program, buffer, context, luminance, split, update};
use super::math::{A, B, M4, V3, body_axes, hidden_by_earth, lla_to_ecef, v3};
use super::{GlobeLayers, GlobeUnit, UnitShape, basemap};

const EARTH_VS: &str = r"
attribute vec2 a_pos;
uniform vec3 u_fwd;
uniform vec3 u_right;
uniform vec3 u_up;
varying vec3 v_dir;
void main() {
    v_dir = u_fwd + a_pos.x * u_right + a_pos.y * u_up;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
";

const EARTH_FS: &str = r"
precision highp float;
uniform vec3 u_eye;
// |eye|^2 - a^2 with z scaled by a/b, worked out in f64.
uniform float u_cc;
uniform float u_k;
uniform float u_a;
uniform float u_land_on;
uniform sampler2D u_land;
uniform vec3 u_ac3;
uniform vec3 u_ac4;
uniform vec3 u_ac9;
varying vec3 v_dir;
const float PI = 3.14159265358979;

void main() {
    vec3 d = normalize(v_dir);
    vec3 es = vec3(u_eye.xy, u_eye.z * u_k);
    vec3 ds = vec3(d.xy, d.z * u_k);
    float qa = dot(ds, ds);
    float qb = dot(es, ds);
    float disc = qb * qb - qa * u_cc;

    if (disc < 0.0 || qb > 0.0) {
        // Missed: the atmosphere, fading with height above the limb.
        float h = qb > 0.0 ? sqrt(u_cc + u_a * u_a) - u_a
                           : sqrt(max(u_cc + u_a * u_a - qb * qb / qa, 0.0)) - u_a;
        float g = 0.55 * exp(-h / (u_a * 0.012)) + 0.25 * exp(-h / (u_a * 0.06));
        if (g < 0.004) discard;
        vec3 c = mix(u_ac4, u_ac3, 0.4) * 0.6;
        gl_FragColor = vec4(c * g, g);
        return;
    }

    // Stable root: the near intersection without cancelling large terms.
    float t = u_cc / (-qb + sqrt(disc));
    vec3 p = u_eye + d * t;
    vec3 n = normalize(vec3(p.xy, p.z * u_k * u_k));
    float lat = asin(clamp(n.z, -1.0, 1.0));
    float lon = atan(p.y, p.x);
    vec2 uv = vec2(lon / (2.0 * PI) + 0.5, 0.5 - lat / PI);

    float facing = clamp(dot(n, -d), 0.0, 1.0);
    vec3 grey = vec3(0.03, 0.035, 0.035);
    vec3 sea = mix(mix(grey, u_ac9, 0.10) * 0.55, mix(grey, u_ac9, 0.20), facing);
    vec3 land = mix(vec3(0.05), u_ac9, 0.32) * (0.7 + 0.3 * facing);
    float l = texture2D(u_land, uv).r * u_land_on;
    vec3 base = mix(sea, land, l);

    // Terrain seam: a future terrain layer samples its own texture at `uv`
    // (or by tile from lat/lon) here and shades `base` with it, under the
    // rim light below.

    float rim = pow(1.0 - facing, 4.0);
    base += mix(u_ac4, u_ac3, 0.5) * rim * 0.45;
    gl_FragColor = vec4(base, 1.0);
}
";

const LINE_VS: &str = r"
attribute vec3 a_pos;
uniform mat4 u_vp;
uniform vec3 u_eye_hi;
uniform vec3 u_eye_lo;
uniform float u_cull;
uniform float u_point;
varying float v_vis;
void main() {
    vec3 rel = (a_pos - u_eye_hi) - u_eye_lo;
    // On the far side of the horizon when the surface faces away.
    v_vis = u_cull > 0.5 ? dot(normalize(a_pos), -rel) : 1.0;
    gl_Position = u_vp * vec4(rel, 1.0);
    gl_PointSize = u_point;
}
";

const LINE_FS: &str = r"
precision mediump float;
uniform vec4 u_color;
varying float v_vis;
void main() {
    if (v_vis < 0.0) discard;
    gl_FragColor = vec4(u_color.rgb * u_color.a, u_color.a);
}
";

const UNIT_VS: &str = r"
attribute vec3 a_pos;
attribute vec3 a_nrm;
uniform mat4 u_mvp;
uniform mat3 u_rot;
varying vec3 v_n;
void main() {
    v_n = u_rot * a_nrm;
    gl_Position = u_mvp * vec4(a_pos, 1.0);
}
";

const UNIT_FS: &str = r"
precision mediump float;
uniform vec3 u_color;
uniform vec3 u_light;
varying vec3 v_n;
void main() {
    float s = 0.45 + 0.55 * abs(dot(normalize(v_n), u_light));
    gl_FragColor = vec4(u_color * s, 1.0);
}
";

/// The accent ramp steps the globe is tinted with, 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Accent {
    pub ac300: [f32; 3],
    pub ac400: [f32; 3],
    pub ac900: [f32; 3],
}

impl Default for Accent {
    fn default() -> Self {
        let c = |r: u8, g: u8, b: u8| [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0];
        Self {
            ac300: c(110, 231, 183),
            ac400: c(52, 211, 153),
            ac900: c(6, 78, 59),
        }
    }
}

/// Parse a `--ac-*` value: three space-separated channels.
pub fn parse_channels(s: &str) -> Option<[f32; 3]> {
    let mut it = s.split_whitespace().map(|p| p.parse::<f32>().ok());
    let r = it.next()??;
    let g = it.next()??;
    let b = it.next()??;
    Some([r / 255.0, g / 255.0, b / 255.0])
}

struct Mesh {
    buffer: WebGlBuffer,
    count: i32,
}

/// Faces as triangles of body-frame points (x forward, y right, z down),
/// to interleaved position + flat normal.
fn mesh(gl: &Gl, tris: &[[[f32; 3]; 3]]) -> Option<Mesh> {
    let mut data = Vec::with_capacity(tris.len() * 18);
    for t in tris {
        let a = v3(t[0][0].into(), t[0][1].into(), t[0][2].into());
        let b = v3(t[1][0].into(), t[1][1].into(), t[1][2].into());
        let c = v3(t[2][0].into(), t[2][1].into(), t[2][2].into());
        let n = (b - a).cross(c - a).norm().f32();
        for p in t {
            data.extend_from_slice(p);
            data.extend_from_slice(&n);
        }
    }
    Some(Mesh {
        buffer: buffer(gl, &data, Gl::STATIC_DRAW)?,
        count: (tris.len() * 3) as i32,
    })
}

fn aircraft_tris() -> Vec<[[f32; 3]; 3]> {
    let nose = [1.0, 0.0, 0.0];
    let wl = [-0.55, -0.95, 0.03];
    let wr = [-0.55, 0.95, 0.03];
    let tail = [-0.7, 0.0, 0.0];
    let top = [-0.3, 0.0, -0.16];
    let bottom = [-0.3, 0.0, 0.08];
    let fin = [[-0.3, 0.0, -0.05], [-0.72, 0.0, -0.02], [-0.82, 0.0, -0.5]];
    vec![
        [nose, wl, top],
        [nose, top, wr],
        [wl, tail, top],
        [top, tail, wr],
        [nose, bottom, wl],
        [nose, wr, bottom],
        [wl, bottom, tail],
        [bottom, wr, tail],
        fin,
    ]
}

fn ground_tris() -> Vec<[[f32; 3]; 3]> {
    // A low wedge sloping up from the front.
    let (x0, x1, xt, y, z) = (-0.7, 0.7, 0.25, 0.45, -0.35);
    let b = [[x0, -y, 0.0], [x1, -y, 0.0], [x1, y, 0.0], [x0, y, 0.0]];
    let t = [[x0, -y, z], [xt, -y, z], [xt, y, z], [x0, y, z]];
    let quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| [[a, b, c], [a, c, d]];
    let mut out = Vec::new();
    out.extend(quad(t[0], t[1], t[2], t[3]));
    out.extend(quad(t[1], b[1], b[2], t[2]));
    out.extend(quad(b[0], t[0], t[3], b[3]));
    out.extend(quad(b[0], b[1], t[1], t[0]));
    out.extend(quad(t[3], t[2], b[2], b[3]));
    out.extend(quad(b[3], b[2], b[1], b[0]));
    out
}

struct Uniforms {
    earth_fwd: Option<WebGlUniformLocation>,
    earth_right: Option<WebGlUniformLocation>,
    earth_up: Option<WebGlUniformLocation>,
    earth_eye: Option<WebGlUniformLocation>,
    earth_cc: Option<WebGlUniformLocation>,
    earth_k: Option<WebGlUniformLocation>,
    earth_a: Option<WebGlUniformLocation>,
    earth_land_on: Option<WebGlUniformLocation>,
    earth_land: Option<WebGlUniformLocation>,
    earth_ac3: Option<WebGlUniformLocation>,
    earth_ac4: Option<WebGlUniformLocation>,
    earth_ac9: Option<WebGlUniformLocation>,
    line_vp: Option<WebGlUniformLocation>,
    line_eye_hi: Option<WebGlUniformLocation>,
    line_eye_lo: Option<WebGlUniformLocation>,
    line_cull: Option<WebGlUniformLocation>,
    line_point: Option<WebGlUniformLocation>,
    line_color: Option<WebGlUniformLocation>,
    unit_mvp: Option<WebGlUniformLocation>,
    unit_rot: Option<WebGlUniformLocation>,
    unit_color: Option<WebGlUniformLocation>,
    unit_light: Option<WebGlUniformLocation>,
}

pub struct Renderer {
    gl: Gl,
    earth: Program,
    lines: Program,
    units: Program,
    u: Uniforms,
    quad: WebGlBuffer,
    coast: WebGlBuffer,
    coast_count: i32,
    grid: WebGlBuffer,
    grid_count: i32,
    land: WebGlTexture,
    dynamic: WebGlBuffer,
    aircraft: Mesh,
    ground: Mesh,
    pub accent: Accent,
}

/// Where a unit landed on screen this frame, for clicking.
#[derive(Debug, Clone)]
pub struct Placed {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

impl Renderer {
    pub fn new(canvas: &web_sys::HtmlCanvasElement) -> Result<Self, String> {
        let gl = context(canvas).ok_or("WebGL is not available")?;
        let earth = Program::new(&gl, EARTH_VS, EARTH_FS)?;
        let lines = Program::new(&gl, LINE_VS, LINE_FS)?;
        let units = Program::new(&gl, UNIT_VS, UNIT_FS)?;
        let u = Uniforms {
            earth_fwd: earth.uniform(&gl, "u_fwd"),
            earth_right: earth.uniform(&gl, "u_right"),
            earth_up: earth.uniform(&gl, "u_up"),
            earth_eye: earth.uniform(&gl, "u_eye"),
            earth_cc: earth.uniform(&gl, "u_cc"),
            earth_k: earth.uniform(&gl, "u_k"),
            earth_a: earth.uniform(&gl, "u_a"),
            earth_land_on: earth.uniform(&gl, "u_land_on"),
            earth_land: earth.uniform(&gl, "u_land"),
            earth_ac3: earth.uniform(&gl, "u_ac3"),
            earth_ac4: earth.uniform(&gl, "u_ac4"),
            earth_ac9: earth.uniform(&gl, "u_ac9"),
            line_vp: lines.uniform(&gl, "u_vp"),
            line_eye_hi: lines.uniform(&gl, "u_eye_hi"),
            line_eye_lo: lines.uniform(&gl, "u_eye_lo"),
            line_cull: lines.uniform(&gl, "u_cull"),
            line_point: lines.uniform(&gl, "u_point"),
            line_color: lines.uniform(&gl, "u_color"),
            unit_mvp: units.uniform(&gl, "u_mvp"),
            unit_rot: units.uniform(&gl, "u_rot"),
            unit_color: units.uniform(&gl, "u_color"),
            unit_light: units.uniform(&gl, "u_light"),
        };
        let quad = buffer(&gl, &[-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0], Gl::STATIC_DRAW)
            .ok_or("no buffer")?;
        let coast_data = basemap::coastlines();
        let coast = buffer(&gl, &coast_data, Gl::STATIC_DRAW).ok_or("no buffer")?;
        let grid_data = basemap::graticule();
        let grid = buffer(&gl, &grid_data, Gl::STATIC_DRAW).ok_or("no buffer")?;
        let (w, h, mask) = basemap::land_mask();
        let land = luminance(&gl, w, h, &mask).ok_or("no texture")?;
        let dynamic = buffer(&gl, &[], Gl::DYNAMIC_DRAW).ok_or("no buffer")?;
        let aircraft = mesh(&gl, &aircraft_tris()).ok_or("no buffer")?;
        let ground = mesh(&gl, &ground_tris()).ok_or("no buffer")?;
        Ok(Self {
            earth,
            lines,
            units,
            u,
            quad,
            coast,
            coast_count: (coast_data.len() / 3) as i32,
            grid,
            grid_count: (grid_data.len() / 3) as i32,
            land,
            dynamic,
            aircraft,
            ground,
            accent: Accent::default(),
            gl,
        })
    }

    /// Draw a frame; returns where each visible unit is on screen.
    pub fn frame(
        &mut self,
        pose: &Pose,
        pixel_w: i32,
        pixel_h: i32,
        dpr: f64,
        units: &[GlobeUnit],
        layers: GlobeLayers,
    ) -> Vec<Placed> {
        let gl = &self.gl;
        gl.viewport(0, 0, pixel_w, pixel_h);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear_depth(1.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);
        gl.enable(Gl::BLEND);
        gl.blend_func(Gl::ONE, Gl::ONE_MINUS_SRC_ALPHA);
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::CULL_FACE);

        let ac = self.accent;
        self.draw_earth(pose, layers, ac);

        let vp = pose.view_proj.f32();
        let (eye_hi, eye_lo) = split([pose.eye.x, pose.eye.y, pose.eye.z]);
        gl.use_program(Some(&self.lines.program));
        gl.uniform_matrix4fv_with_f32_array(self.u.line_vp.as_ref(), false, &vp);
        gl.uniform3fv_with_f32_array(self.u.line_eye_hi.as_ref(), &eye_hi);
        gl.uniform3fv_with_f32_array(self.u.line_eye_lo.as_ref(), &eye_lo);
        gl.uniform1f(self.u.line_cull.as_ref(), 1.0);
        gl.uniform1f(self.u.line_point.as_ref(), 1.0);
        let pos = self.lines.attrib(gl, "a_pos");
        gl.enable_vertex_attrib_array(pos);
        if layers.graticule {
            let [r, g, b] = ac.ac400;
            gl.uniform4f(self.u.line_color.as_ref(), r, g, b, 0.09);
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.grid));
            gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
            gl.draw_arrays(Gl::LINES, 0, self.grid_count);
        }
        if layers.coastlines {
            let [r, g, b] = ac.ac400;
            gl.uniform4f(self.u.line_color.as_ref(), r * 0.8, g * 0.8, b * 0.8, 0.75);
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.coast));
            gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
            gl.draw_arrays(Gl::LINES, 0, self.coast_count);
        }

        // Units: where they are, how big, whether the Earth hides them.
        struct Shown<'a> {
            unit: &'a GlobeUnit,
            p: V3,
            axes: (V3, V3, V3),
            scale: f64,
        }
        let mut shown = Vec::new();
        let mut placed = Vec::new();
        for unit in units {
            let (lat, lon) = (unit.lat_deg.to_radians(), unit.lon_deg.to_radians());
            let alt = if unit.shape == UnitShape::Ground {
                unit.alt_m.max(0.0)
            } else {
                unit.alt_m
            };
            let p = lla_to_ecef(lat, lon, alt);
            if hidden_by_earth(pose.eye, p) {
                continue;
            }
            let Some((x, y)) = pose.project(p) else {
                continue;
            };
            placed.push(Placed {
                id: unit.id.clone(),
                x,
                y,
            });
            let distance = (p - pose.eye).len();
            let px = if unit.shape == UnitShape::Ground { 10.0 } else { 13.0 };
            let scale = (pose.metres_per_px(distance) * px).max(10.0);
            let axes = body_axes(
                lat,
                lon,
                unit.heading_deg.to_radians(),
                unit.pitch_deg.to_radians(),
                unit.roll_deg.to_radians(),
            );
            shown.push(Shown {
                unit,
                p,
                axes,
                scale,
            });
        }

        // Drop lines and ground dots, eye-relative.
        if layers.drop_lines {
            let mut segs: Vec<f32> = Vec::new();
            let mut dots: Vec<f32> = Vec::new();
            let mut colors = Vec::new();
            for s in &shown {
                if s.unit.shape != UnitShape::Aircraft || s.unit.alt_m < 50.0 {
                    continue;
                }
                let ground = lla_to_ecef(s.unit.lat_deg.to_radians(), s.unit.lon_deg.to_radians(), 0.0);
                segs.extend_from_slice(&(s.p - pose.eye).f32());
                segs.extend_from_slice(&(ground - pose.eye).f32());
                if !hidden_by_earth(pose.eye, ground) {
                    dots.extend_from_slice(&(ground - pose.eye).f32());
                }
                colors.push(s.unit.side.rgb());
            }
            if !segs.is_empty() {
                gl.uniform3f(self.u.line_eye_hi.as_ref(), 0.0, 0.0, 0.0);
                gl.uniform3f(self.u.line_eye_lo.as_ref(), 0.0, 0.0, 0.0);
                gl.uniform1f(self.u.line_cull.as_ref(), 0.0);
                update(gl, &self.dynamic, &segs);
                gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
                for (i, [r, g, b]) in colors.iter().enumerate() {
                    gl.uniform4f(self.u.line_color.as_ref(), *r, *g, *b, 0.45);
                    gl.draw_arrays(Gl::LINES, (i * 2) as i32, 2);
                }
                if !dots.is_empty() {
                    let [r, g, b] = ac.ac300;
                    gl.uniform4f(self.u.line_color.as_ref(), r, g, b, 0.6);
                    gl.uniform1f(self.u.line_point.as_ref(), (3.0 * dpr) as f32);
                    update(gl, &self.dynamic, &dots);
                    gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
                    gl.draw_arrays(Gl::POINTS, 0, (dots.len() / 3) as i32);
                }
            }
        }
        gl.disable_vertex_attrib_array(pos);

        // The units themselves.
        gl.enable(Gl::DEPTH_TEST);
        gl.depth_func(Gl::LEQUAL);
        gl.disable(Gl::BLEND);
        gl.use_program(Some(&self.units.program));
        let light = (-pose.fwd * 0.7 + pose.up * 0.5 + pose.right * 0.3).norm().f32();
        gl.uniform3fv_with_f32_array(self.u.unit_light.as_ref(), &light);
        let a_pos = self.units.attrib(gl, "a_pos");
        let a_nrm = self.units.attrib(gl, "a_nrm");
        gl.enable_vertex_attrib_array(a_pos);
        gl.enable_vertex_attrib_array(a_nrm);
        for s in &shown {
            let mesh = match s.unit.shape {
                UnitShape::Aircraft => &self.aircraft,
                UnitShape::Ground => &self.ground,
            };
            let (f, r, d) = s.axes;
            let model = M4::from_basis(f * s.scale, r * s.scale, d * s.scale, s.p - pose.eye);
            let mvp = pose.view_proj.mul(&model).f32();
            let rot = [
                f.x as f32, f.y as f32, f.z as f32, r.x as f32, r.y as f32, r.z as f32, d.x as f32,
                d.y as f32, d.z as f32,
            ];
            let mut color = s.unit.side.rgb();
            if s.unit.own {
                color = color.map(|c| c + (1.0 - c) * 0.35);
            }
            gl.uniform_matrix4fv_with_f32_array(self.u.unit_mvp.as_ref(), false, &mvp);
            gl.uniform_matrix3fv_with_f32_array(self.u.unit_rot.as_ref(), false, &rot);
            gl.uniform3fv_with_f32_array(self.u.unit_color.as_ref(), &color);
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&mesh.buffer));
            gl.vertex_attrib_pointer_with_i32(a_pos, 3, Gl::FLOAT, false, 24, 0);
            gl.vertex_attrib_pointer_with_i32(a_nrm, 3, Gl::FLOAT, false, 24, 12);
            gl.draw_arrays(Gl::TRIANGLES, 0, mesh.count);
        }
        gl.disable_vertex_attrib_array(a_pos);
        gl.disable_vertex_attrib_array(a_nrm);
        gl.disable(Gl::DEPTH_TEST);
        placed
    }

    fn draw_earth(&self, pose: &Pose, layers: GlobeLayers, ac: Accent) {
        let gl = &self.gl;
        gl.use_program(Some(&self.earth.program));
        let t = (FOV_Y / 2.0).tan();
        let aspect = pose.width / pose.height;
        gl.uniform3fv_with_f32_array(self.u.earth_fwd.as_ref(), &pose.fwd.f32());
        gl.uniform3fv_with_f32_array(self.u.earth_right.as_ref(), &(pose.right * (t * aspect)).f32());
        gl.uniform3fv_with_f32_array(self.u.earth_up.as_ref(), &(pose.up * t).f32());
        gl.uniform3fv_with_f32_array(self.u.earth_eye.as_ref(), &pose.eye.f32());
        let k = A / B;
        let es = v3(pose.eye.x, pose.eye.y, pose.eye.z * k);
        gl.uniform1f(self.u.earth_cc.as_ref(), (es.dot(es) - A * A) as f32);
        gl.uniform1f(self.u.earth_k.as_ref(), k as f32);
        gl.uniform1f(self.u.earth_a.as_ref(), A as f32);
        gl.uniform1f(self.u.earth_land_on.as_ref(), if layers.land { 1.0 } else { 0.0 });
        gl.uniform3fv_with_f32_array(self.u.earth_ac3.as_ref(), &ac.ac300);
        gl.uniform3fv_with_f32_array(self.u.earth_ac4.as_ref(), &ac.ac400);
        gl.uniform3fv_with_f32_array(self.u.earth_ac9.as_ref(), &ac.ac900);
        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&self.land));
        gl.uniform1i(self.u.earth_land.as_ref(), 0);
        let pos = self.earth.attrib(gl, "a_pos");
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.quad));
        gl.enable_vertex_attrib_array(pos);
        gl.vertex_attrib_pointer_with_i32(pos, 2, Gl::FLOAT, false, 0, 0);
        gl.draw_arrays(Gl::TRIANGLE_STRIP, 0, 4);
        gl.disable_vertex_attrib_array(pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_accent_channels() {
        assert_eq!(parse_channels(" 255 0 51"), Some([1.0, 0.0, 0.2]));
        assert_eq!(parse_channels("12 3"), None);
        assert_eq!(parse_channels(""), None);
    }
}

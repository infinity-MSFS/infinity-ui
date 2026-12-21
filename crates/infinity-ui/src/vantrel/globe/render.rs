//! Draws one frame: the Earth (ray-cast per pixel on the globe, a plane on
//! the flat map) shaded from the map layers, the lines on it and the units.
//! Everything is placed relative to the eye in f64 first.

use web_sys::{WebGlBuffer, WebGlProgram, WebGlRenderingContext as Gl, WebGlTexture, WebGlUniformLocation};

use super::camera::{FOV_Y, Pose};
use super::gl::{Program, buffer, context, luminance, split, update};
use super::grid::GridLine;
use super::maps::{Maps, Shown};
use super::math::{A, B, M4, V3, WORLD_M, lla_to_ecef, mercator_y, v3, wrap_rad};
use super::{GlobeLayers, GlobeUnit, UnitShape, basemap};

const EARTH_VS: &str = r"
attribute vec2 a_pos;
uniform vec3 u_fwd;
uniform vec3 u_right;
uniform vec3 u_up;
varying vec3 v_dir;
varying vec2 v_ndc;
void main() {
    v_dir = u_fwd + a_pos.x * u_right + a_pos.y * u_up;
    v_ndc = a_pos;
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
";

/// How a point of the Earth is coloured, on the globe and the flat map.
const SURFACE: &str = r"
precision highp float;
uniform float u_land_on;
uniform sampler2D u_land;
uniform sampler2D u_wland;
uniform sampler2D u_wmap;
uniform sampler2D u_wshade;
// The window: its west and north edges and its size, in tile coordinates.
uniform vec3 u_win;
// Detailed land, the street map's opacity, the street map darkened, relief.
uniform vec4 u_on;
uniform vec3 u_ac3;
uniform vec3 u_ac4;
uniform vec3 u_ac9;
const float PI = 3.14159265358979;
const float WORLD = 40075016.68557849;

// Light to dark with the colours kept, for a street map at night.
vec3 darken(vec3 c) {
    float y = dot(c, vec3(0.299, 0.587, 0.114));
    float y2 = 0.05 + 0.75 * pow(1.0 - y, 1.4);
    return clamp(vec3(y2) + (c - vec3(y)) * 0.85, 0.0, 1.0);
}

vec3 surface(float lat, float lon, vec2 w, float facing) {
    vec2 uv = vec2(lon / (2.0 * PI) + 0.5, 0.5 - lat / PI);
    vec3 grey = vec3(0.03, 0.035, 0.035);
    vec3 sea = mix(mix(grey, u_ac9, 0.10) * 0.55, mix(grey, u_ac9, 0.20), facing);
    vec3 land = mix(vec3(0.05), u_ac9, 0.32) * (0.7 + 0.3 * facing);
    float inside = step(0.0, w.x) * step(w.x, 1.0) * step(0.0, w.y) * step(w.y, 1.0);
    vec2 t = vec2(w.x, 1.0 - w.y);
    float l = texture2D(u_land, uv).r;
    if (u_on.x > 0.5) {
        vec4 d = texture2D(u_wland, t);
        l = mix(l, d.r, d.a * inside);
    }
    l *= u_land_on;
    vec3 base = mix(sea, land, l);
    if (u_on.w > 0.5) {
        vec4 s = texture2D(u_wshade, t);
        float light = s.r * 2.0;
        vec3 shaded = base * (0.3 + 0.85 * light) + mix(u_ac9, u_ac3, 0.35) * 0.22 * s.g * (1.0 - s.b);
        base = mix(base, shaded, s.a * inside * mix(0.45, 1.0, l));
    }
    if (u_on.y > 0.0) {
        vec4 m = texture2D(u_wmap, t);
        vec3 c = u_on.z > 0.5 ? darken(m.rgb) : m.rgb;
        base = mix(base, c, m.a * inside * u_on.y);
    }
    return base;
}
";

const GLOBE_FS: &str = r"
uniform vec3 u_eye;
// |eye|^2 - a^2 with z scaled by a/b, worked out in f64.
uniform float u_cc;
uniform float u_k;
uniform float u_a;
varying vec3 v_dir;

vec2 window_of(float lat, float lon) {
    float la = clamp(lat, -1.5, 1.5);
    float u = lon / (2.0 * PI) + 0.5;
    float v = 0.5 - log(tan(PI / 4.0 + la / 2.0)) / (2.0 * PI);
    float du = u - u_win.x;
    du -= floor(du);
    return vec2(du, v - u_win.y) / u_win.z;
}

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
    float facing = clamp(dot(n, -d), 0.0, 1.0);
    vec3 base = surface(lat, lon, window_of(lat, lon), facing);
    float rim = pow(1.0 - facing, 4.0);
    base += mix(u_ac4, u_ac3, 0.5) * rim * 0.45;
    gl_FragColor = vec4(base, 1.0);
}
";

const FLAT_FS: &str = r"
// Half the view in Mercator metres, and which way its right and up point.
uniform vec2 u_half;
uniform vec2 u_right2;
uniform vec2 u_up2;
// The eye in the window: east of its west edge (0..1 of the world) and
// south of its north edge, in tile coordinates.
uniform vec2 u_eye_w;
// The eye's longitude, and its Mercator y over the Earth's radius.
uniform vec2 u_eye_r;
varying vec2 v_ndc;

void main() {
    vec2 rel = u_right2 * (v_ndc.x * u_half.x) + u_up2 * (v_ndc.y * u_half.y);
    float y = u_eye_r.y + rel.y / 6378137.0;
    if (abs(y) > PI) discard;
    float lat = 2.0 * atan(exp(y)) - PI / 2.0;
    float lon = u_eye_r.x + rel.x / 6378137.0;
    float du = u_eye_w.x + rel.x / WORLD;
    du -= floor(du);
    vec2 w = vec2(du, u_eye_w.y - rel.y / WORLD) / u_win.z;
    gl_FragColor = vec4(surface(lat, lon, w, 1.0), 1.0);
}
";

const LINE_VS: &str = r"
attribute vec3 a_pos;
uniform mat4 u_vp;
uniform vec3 u_eye_hi;
uniform vec3 u_eye_lo;
// What positions are relative to, for which way the ground faces.
uniform vec3 u_anchor;
uniform float u_cull;
uniform float u_point;
varying float v_vis;
void main() {
    vec3 rel = (a_pos - u_eye_hi) - u_eye_lo;
    // On the far side of the horizon when the surface faces away.
    v_vis = u_cull > 0.5 ? dot(normalize(u_anchor + a_pos), -rel) : 1.0;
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

/// The Earth's uniforms, the same names in both its programs.
struct EarthU {
    fwd: Option<WebGlUniformLocation>,
    right: Option<WebGlUniformLocation>,
    up: Option<WebGlUniformLocation>,
    eye: Option<WebGlUniformLocation>,
    cc: Option<WebGlUniformLocation>,
    k: Option<WebGlUniformLocation>,
    a: Option<WebGlUniformLocation>,
    half: Option<WebGlUniformLocation>,
    right2: Option<WebGlUniformLocation>,
    up2: Option<WebGlUniformLocation>,
    eye_w: Option<WebGlUniformLocation>,
    eye_r: Option<WebGlUniformLocation>,
    land_on: Option<WebGlUniformLocation>,
    land: Option<WebGlUniformLocation>,
    wland: Option<WebGlUniformLocation>,
    wmap: Option<WebGlUniformLocation>,
    wshade: Option<WebGlUniformLocation>,
    win: Option<WebGlUniformLocation>,
    on: Option<WebGlUniformLocation>,
    ac3: Option<WebGlUniformLocation>,
    ac4: Option<WebGlUniformLocation>,
    ac9: Option<WebGlUniformLocation>,
}

impl EarthU {
    fn new(gl: &Gl, p: &Program) -> Self {
        let u = |n: &str| p.uniform(gl, n);
        Self {
            fwd: u("u_fwd"),
            right: u("u_right"),
            up: u("u_up"),
            eye: u("u_eye"),
            cc: u("u_cc"),
            k: u("u_k"),
            a: u("u_a"),
            half: u("u_half"),
            right2: u("u_right2"),
            up2: u("u_up2"),
            eye_w: u("u_eye_w"),
            eye_r: u("u_eye_r"),
            land_on: u("u_land_on"),
            land: u("u_land"),
            wland: u("u_wland"),
            wmap: u("u_wmap"),
            wshade: u("u_wshade"),
            win: u("u_win"),
            on: u("u_on"),
            ac3: u("u_ac3"),
            ac4: u("u_ac4"),
            ac9: u("u_ac9"),
        }
    }
}

struct LineU {
    vp: Option<WebGlUniformLocation>,
    eye_hi: Option<WebGlUniformLocation>,
    eye_lo: Option<WebGlUniformLocation>,
    anchor: Option<WebGlUniformLocation>,
    cull: Option<WebGlUniformLocation>,
    point: Option<WebGlUniformLocation>,
    color: Option<WebGlUniformLocation>,
}

struct UnitU {
    mvp: Option<WebGlUniformLocation>,
    rot: Option<WebGlUniformLocation>,
    color: Option<WebGlUniformLocation>,
    light: Option<WebGlUniformLocation>,
}

pub struct Renderer {
    gl: Gl,
    globe: Program,
    flat: Program,
    u_globe: EarthU,
    u_flat: EarthU,
    lines: Program,
    lu: LineU,
    units: Program,
    uu: UnitU,
    quad: WebGlBuffer,
    /// The built-in coastline: on the globe, and on the flat map.
    coast: [WebGlBuffer; 2],
    coast_count: i32,
    land: WebGlTexture,
    dynamic: WebGlBuffer,
    aircraft: Mesh,
    ground: Mesh,
    pub accent: Accent,
    pub maps: Maps,
}

/// Where a unit landed on screen this frame, for clicking.
#[derive(Debug, Clone)]
pub struct Placed {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// Which rivers to draw at a range: the more important, the further out.
fn river_rank(range_m: f64) -> u8 {
    match range_m {
        r if r < 150_000.0 => u8::MAX,
        r if r < 600_000.0 => 9,
        r if r < 1_500_000.0 => 7,
        _ => 5,
    }
}

impl Renderer {
    pub fn new(canvas: &web_sys::HtmlCanvasElement) -> Result<Self, String> {
        let gl = context(canvas).ok_or("WebGL is not available")?;
        let globe = Program::new(&gl, EARTH_VS, &format!("{SURFACE}{GLOBE_FS}"))?;
        let flat = Program::new(&gl, EARTH_VS, &format!("{SURFACE}{FLAT_FS}"))?;
        let lines = Program::new(&gl, LINE_VS, LINE_FS)?;
        let units = Program::new(&gl, UNIT_VS, UNIT_FS)?;
        let lu = LineU {
            vp: lines.uniform(&gl, "u_vp"),
            eye_hi: lines.uniform(&gl, "u_eye_hi"),
            eye_lo: lines.uniform(&gl, "u_eye_lo"),
            anchor: lines.uniform(&gl, "u_anchor"),
            cull: lines.uniform(&gl, "u_cull"),
            point: lines.uniform(&gl, "u_point"),
            color: lines.uniform(&gl, "u_color"),
        };
        let uu = UnitU {
            mvp: units.uniform(&gl, "u_mvp"),
            rot: units.uniform(&gl, "u_rot"),
            color: units.uniform(&gl, "u_color"),
            light: units.uniform(&gl, "u_light"),
        };
        let quad = buffer(&gl, &[-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0], Gl::STATIC_DRAW).ok_or("no buffer")?;
        let segments = basemap::coast_segments();
        let mut round: Vec<f32> = Vec::with_capacity(segments.len() * 3);
        let mut flat_coast: Vec<f32> = Vec::with_capacity(segments.len() * 3);
        for &(lat, lon) in &segments {
            let (lat, lon) = (lat.to_radians(), lon.to_radians());
            round.extend_from_slice(&lla_to_ecef(lat, lon, 0.0).f32());
            flat_coast.extend_from_slice(&v3(A * lon, mercator_y(lat), 0.0).f32());
        }
        let coast = [
            buffer(&gl, &round, Gl::STATIC_DRAW).ok_or("no buffer")?,
            buffer(&gl, &flat_coast, Gl::STATIC_DRAW).ok_or("no buffer")?,
        ];
        let (w, h, mask) = basemap::land_mask();
        let land = luminance(&gl, w, h, &mask).ok_or("no texture")?;
        let dynamic = buffer(&gl, &[], Gl::DYNAMIC_DRAW).ok_or("no buffer")?;
        let aircraft = mesh(&gl, &aircraft_tris()).ok_or("no buffer")?;
        let ground = mesh(&gl, &ground_tris()).ok_or("no buffer")?;
        let maps = Maps::new(&gl)?;
        Ok(Self {
            u_globe: EarthU::new(&gl, &globe),
            u_flat: EarthU::new(&gl, &flat),
            globe,
            flat,
            lines,
            lu,
            units,
            uu,
            quad,
            coast,
            coast_count: segments.len() as i32,
            land,
            dynamic,
            aircraft,
            ground,
            accent: Accent::default(),
            maps,
            gl,
        })
    }

    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    /// Lines relative to `anchor` (this view's space), from `first` for
    /// `count` vertices.
    fn draw_lines(&self, pose: &Pose, anchor: V3, color: [f32; 4], first: i32, count: i32) {
        if count <= 0 {
            return;
        }
        let gl = &self.gl;
        let rel = pose.eye - anchor;
        let (hi, lo) = split([rel.x, rel.y, rel.z]);
        gl.uniform3fv_with_f32_array(self.lu.eye_hi.as_ref(), &hi);
        gl.uniform3fv_with_f32_array(self.lu.eye_lo.as_ref(), &lo);
        gl.uniform3fv_with_f32_array(self.lu.anchor.as_ref(), &anchor.f32());
        gl.uniform4f(self.lu.color.as_ref(), color[0], color[1], color[2], color[3]);
        gl.draw_arrays(Gl::LINES, first, count);
    }

    /// Draw a frame; returns where each visible unit is on screen.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        pose: &Pose,
        pixel_w: i32,
        pixel_h: i32,
        dpr: f64,
        units: &[GlobeUnit],
        layers: GlobeLayers,
        shown: Shown,
        grid: &[GridLine],
    ) -> Vec<Placed> {
        let gl = self.gl.clone();
        let gl = &gl;
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
        gl.viewport(0, 0, pixel_w, pixel_h);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear_depth(1.0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::DEPTH_BUFFER_BIT);
        gl.enable(Gl::BLEND);
        gl.blend_func(Gl::ONE, Gl::ONE_MINUS_SRC_ALPHA);
        gl.disable(Gl::DEPTH_TEST);
        gl.disable(Gl::CULL_FACE);

        let ac = self.accent;
        self.draw_earth(pose, layers, shown, ac);

        let flat = pose.is_flat();
        let vp = pose.view_proj.f32();
        gl.use_program(Some(&self.lines.program));
        gl.uniform_matrix4fv_with_f32_array(self.lu.vp.as_ref(), false, &vp);
        gl.uniform1f(self.lu.cull.as_ref(), if flat { 0.0 } else { 1.0 });
        gl.uniform1f(self.lu.point.as_ref(), 1.0);
        let pos = self.lines.attrib(gl, "a_pos");
        gl.enable_vertex_attrib_array(pos);

        if layers.graticule && !grid.is_empty() {
            let mut data: Vec<f32> = Vec::new();
            for line in grid {
                let mut prev: Option<V3> = None;
                let mut near = line.points.first().map_or(0.0, |p| pose.drawn_lon(p.1.to_radians()));
                for &(lat, lon) in &line.points {
                    // Each on the copy of the world next to the one before.
                    near += wrap_rad(lon.to_radians() - near);
                    let p = pose.world_near(lat.to_radians(), near, 0.0, near);
                    if let Some(q) = prev {
                        data.extend_from_slice(&(q - pose.eye).f32());
                        data.extend_from_slice(&(p - pose.eye).f32());
                    }
                    prev = Some(p);
                }
            }
            update(gl, &self.dynamic, &data);
            gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
            let [r, g, b] = ac.ac400;
            self.draw_lines(pose, pose.eye, [r, g, b, 0.13], 0, (data.len() / 3) as i32);
        }

        let coast_color = {
            let [r, g, b] = ac.ac400;
            [r * 0.8, g * 0.8, b * 0.8, 0.75]
        };
        if shown.detail {
            let rivers_to = river_rank(pose.range_m);
            self.maps.prepare_lines(gl, flat);
            for lb in self.maps.line_bufs(flat) {
                let mut anchor = lb.anchor;
                if flat {
                    anchor.x += ((pose.eye.x - anchor.x) / WORLD_M).round() * WORLD_M;
                }
                let (coast, borders) = (lb.coast, lb.borders);
                let rivers_end = lb.rivers.iter().take_while(|(rank, _)| *rank <= rivers_to).last().map_or(borders, |r| r.1);
                gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&lb.buffer));
                gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
                if layers.rivers {
                    self.draw_lines(pose, anchor, [0.36, 0.62, 0.86, 0.5], borders, rivers_end - borders);
                }
                if layers.borders {
                    self.draw_lines(pose, anchor, [0.86, 0.86, 0.82, 0.5], coast, borders - coast);
                }
                if layers.coastlines {
                    self.draw_lines(pose, anchor, coast_color, 0, coast);
                }
            }
        } else if layers.coastlines {
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.coast[usize::from(flat)]));
            gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
            let copies: &[f64] = if flat { &[-1.0, 0.0, 1.0] } else { &[0.0] };
            for k in copies {
                let shift = ((pose.eye.x / WORLD_M).round() + k) * WORLD_M;
                self.draw_lines(pose, v3(shift, 0.0, 0.0), coast_color, 0, self.coast_count);
            }
        }

        // Units: where they are, how big, whether the Earth hides them.
        struct Shown<'a> {
            unit: &'a GlobeUnit,
            p: V3,
            axes: (V3, V3, V3),
            scale: f64,
        }
        let mut shown_units = Vec::new();
        let mut placed = Vec::new();
        for unit in units {
            let (lat, lon) = (unit.lat_deg.to_radians(), unit.lon_deg.to_radians());
            let alt = if unit.shape == UnitShape::Ground {
                unit.alt_m.max(0.0)
            } else {
                unit.alt_m
            };
            let p = pose.world(lat, lon, alt);
            if pose.hidden(p) {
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
            let axes = pose.axes(
                lat,
                lon,
                unit.heading_deg.to_radians(),
                unit.pitch_deg.to_radians(),
                unit.roll_deg.to_radians(),
            );
            shown_units.push(Shown {
                unit,
                p,
                axes,
                scale,
            });
        }

        // Drop lines and ground dots, eye-relative. Looking straight down
        // at the flat map they would be dots under dots.
        if layers.drop_lines && !flat {
            let mut segs: Vec<f32> = Vec::new();
            let mut dots: Vec<f32> = Vec::new();
            let mut colors = Vec::new();
            for s in &shown_units {
                if s.unit.shape != UnitShape::Aircraft || s.unit.alt_m < 50.0 {
                    continue;
                }
                let ground = pose.world(s.unit.lat_deg.to_radians(), s.unit.lon_deg.to_radians(), 0.0);
                segs.extend_from_slice(&(s.p - pose.eye).f32());
                segs.extend_from_slice(&(ground - pose.eye).f32());
                if !pose.hidden(ground) {
                    dots.extend_from_slice(&(ground - pose.eye).f32());
                }
                colors.push(s.unit.side.rgb());
            }
            if !segs.is_empty() {
                gl.uniform3f(self.lu.eye_hi.as_ref(), 0.0, 0.0, 0.0);
                gl.uniform3f(self.lu.eye_lo.as_ref(), 0.0, 0.0, 0.0);
                gl.uniform1f(self.lu.cull.as_ref(), 0.0);
                update(gl, &self.dynamic, &segs);
                gl.vertex_attrib_pointer_with_i32(pos, 3, Gl::FLOAT, false, 0, 0);
                for (i, [r, g, b]) in colors.iter().enumerate() {
                    gl.uniform4f(self.lu.color.as_ref(), *r, *g, *b, 0.45);
                    gl.draw_arrays(Gl::LINES, (i * 2) as i32, 2);
                }
                if !dots.is_empty() {
                    let [r, g, b] = ac.ac300;
                    gl.uniform4f(self.lu.color.as_ref(), r, g, b, 0.6);
                    gl.uniform1f(self.lu.point.as_ref(), (3.0 * dpr) as f32);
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
        gl.uniform3fv_with_f32_array(self.uu.light.as_ref(), &light);
        let a_pos = self.units.attrib(gl, "a_pos");
        let a_nrm = self.units.attrib(gl, "a_nrm");
        gl.enable_vertex_attrib_array(a_pos);
        gl.enable_vertex_attrib_array(a_nrm);
        for s in &shown_units {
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
            gl.uniform_matrix4fv_with_f32_array(self.uu.mvp.as_ref(), false, &mvp);
            gl.uniform_matrix3fv_with_f32_array(self.uu.rot.as_ref(), false, &rot);
            gl.uniform3fv_with_f32_array(self.uu.color.as_ref(), &color);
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

    fn draw_earth(&self, pose: &Pose, layers: GlobeLayers, shown: Shown, ac: Accent) {
        let gl = &self.gl;
        let (program, u): (&WebGlProgram, &EarthU) = if pose.is_flat() {
            (&self.flat.program, &self.u_flat)
        } else {
            (&self.globe.program, &self.u_globe)
        };
        gl.use_program(Some(program));
        let t = (FOV_Y / 2.0).tan();
        let aspect = pose.width / pose.height;
        let window = shown.window.unwrap_or(super::window::Window { z: 3, x0: 0, y0: 0 });
        if let Some(f) = pose.flat {
            gl.uniform2f(u.half.as_ref(), (f.per_px * pose.width / 2.0) as f32, (f.per_px * pose.height / 2.0) as f32);
            gl.uniform2f(u.right2.as_ref(), pose.right.x as f32, pose.right.y as f32);
            gl.uniform2f(u.up2.as_ref(), pose.up.x as f32, pose.up.y as f32);
            let eye_u = 0.5 + pose.eye.x / WORLD_M;
            let eye_v = 0.5 - pose.eye.y / WORLD_M;
            let du = (eye_u - window.u0()).rem_euclid(1.0);
            gl.uniform2f(u.eye_w.as_ref(), du as f32, (eye_v - window.v0()) as f32);
            gl.uniform2f(u.eye_r.as_ref(), (pose.eye.x / A) as f32, (pose.eye.y / A) as f32);
        } else {
            gl.uniform3fv_with_f32_array(u.fwd.as_ref(), &pose.fwd.f32());
            gl.uniform3fv_with_f32_array(u.right.as_ref(), &(pose.right * (t * aspect)).f32());
            gl.uniform3fv_with_f32_array(u.up.as_ref(), &(pose.up * t).f32());
            gl.uniform3fv_with_f32_array(u.eye.as_ref(), &pose.eye.f32());
            let k = A / B;
            let es = v3(pose.eye.x, pose.eye.y, pose.eye.z * k);
            gl.uniform1f(u.cc.as_ref(), (es.dot(es) - A * A) as f32);
            gl.uniform1f(u.k.as_ref(), k as f32);
            gl.uniform1f(u.a.as_ref(), A as f32);
        }
        gl.uniform3f(u.win.as_ref(), window.u0() as f32, window.v0() as f32, window.size() as f32);
        gl.uniform1f(u.land_on.as_ref(), if layers.land { 1.0 } else { 0.0 });
        let opacity = if shown.street { f32::from(layers.street_opacity.min(100)) / 100.0 } else { 0.0 };
        gl.uniform4f(
            u.on.as_ref(),
            if shown.land { 1.0 } else { 0.0 },
            opacity,
            if layers.street_dark { 1.0 } else { 0.0 },
            if shown.relief { 1.0 } else { 0.0 },
        );
        gl.uniform3fv_with_f32_array(u.ac3.as_ref(), &ac.ac300);
        gl.uniform3fv_with_f32_array(u.ac4.as_ref(), &ac.ac400);
        gl.uniform3fv_with_f32_array(u.ac9.as_ref(), &ac.ac900);
        let bind = |unit: u32, texture: Option<&WebGlTexture>, at: &Option<WebGlUniformLocation>| {
            gl.active_texture(Gl::TEXTURE0 + unit);
            gl.bind_texture(Gl::TEXTURE_2D, texture);
            gl.uniform1i(at.as_ref(), unit as i32);
        };
        bind(0, Some(&self.land), &u.land);
        bind(1, self.maps.land_texture().filter(|_| shown.land), &u.wland);
        bind(2, self.maps.street_texture().filter(|_| shown.street), &u.wmap);
        bind(3, self.maps.shade_texture().filter(|_| shown.relief), &u.wshade);
        gl.active_texture(Gl::TEXTURE0);
        let a = if pose.is_flat() { self.flat.attrib(gl, "a_pos") } else { self.globe.attrib(gl, "a_pos") };
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.quad));
        gl.enable_vertex_attrib_array(a);
        gl.vertex_attrib_pointer_with_i32(a, 2, Gl::FLOAT, false, 0, 0);
        gl.draw_arrays(Gl::TRIANGLE_STRIP, 0, 4);
        gl.disable_vertex_attrib_array(a);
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

    #[test]
    fn more_rivers_closer_in() {
        assert!(river_rank(50_000.0) > river_rank(1_000_000.0));
        assert_eq!(river_rank(5.0e6), 5);
    }
}

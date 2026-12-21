//! The map on the Earth's surface beyond the built-in outline: detailed
//! land, lakes, coastlines, borders and rivers from base-map tiles, and the
//! street map and relief from raster tiles. Tiles are fetched as the view
//! needs them and kept for a while. Land, street map and relief are drawn
//! into textures covering the window (see `window`) only when what they
//! show changes; the Earth samples them every frame.

use std::collections::BTreeMap;

use web_sys::{WebGlBuffer, WebGlRenderingContext as Gl, WebGlTexture, WebGlUniformLocation};

use super::basetile::{self, BaseTile, Line};
use super::camera::Pose;
use super::gl::{Program, Target, buffer, image_texture};
use super::math::{A, MERCATOR_MAX_LAT_DEG, V3, WORLD_M, lla_to_ecef, mercator_y, tile_uv, v3};
use super::tiles::{Arrival, Inbox, Raster, RasterKey, tile_url};
use super::window::{Extent, Window};
use super::{GlobeLayers, GlobeSources};

/// Closer in than this, the base map comes from the detailed tiles.
pub const DETAIL_WITHIN_M: f64 = 3.0e6;
/// Base-map tiles kept, and raster tiles.
const KEEP_BASE: usize = 96;
const KEEP_RASTER: usize = 320;
/// Fetches waiting at once, per raster; the rest wait their turn.
const IN_FLIGHT: usize = 6;
/// A tile that could not be had is asked for again after this long.
const RETRY_MS: f64 = 30_000.0;
/// Pixels across the land and relief textures. The street map's is up to
/// twice that, to stay sharp.
const SIZE: i32 = 2048;

const PASS_VS: &str = r"
attribute vec2 a_pos;
uniform vec2 u_off;
uniform vec2 u_scale;
uniform vec3 u_uv;
varying vec2 v_uv;
void main() {
    vec2 w = u_off + a_pos * u_scale;
    gl_Position = vec4(w.x * 2.0 - 1.0, 1.0 - w.y * 2.0, 0.0, 1.0);
    v_uv = u_uv.xy + a_pos * u_uv.z;
}
";

const FILL_FS: &str = r"
precision mediump float;
uniform vec4 u_color;
void main() { gl_FragColor = u_color; }
";

const COPY_FS: &str = r"
precision mediump float;
uniform sampler2D u_tex;
varying vec2 v_uv;
void main() { gl_FragColor = vec4(texture2D(u_tex, v_uv).rgb, 1.0); }
";

/// Light and height from Terrarium heights, a texel at a time.
const SHADE_FS: &str = r"
precision highp float;
uniform sampler2D u_dem;
uniform float u_texel;
// The window's top edge and size in tile coordinates, and the world's width.
uniform vec3 u_win;
const float PI = 3.14159265358979;
float height(vec4 c) {
    return c.r * 65280.0 + c.g * 255.0 + c.b * (255.0 / 256.0) - 32768.0;
}
float at(vec2 t, float h0) {
    vec4 c = texture2D(u_dem, t);
    return c.a > 0.5 ? height(c) : h0;
}
void main() {
    vec2 t = gl_FragCoord.xy * u_texel;
    vec4 c0 = texture2D(u_dem, t);
    if (c0.a < 0.5) { gl_FragColor = vec4(0.0); return; }
    float h = height(c0);
    float hw = at(t - vec2(u_texel, 0.0), h);
    float he = at(t + vec2(u_texel, 0.0), h);
    float hn = at(t + vec2(0.0, u_texel), h);
    float hs = at(t - vec2(0.0, u_texel), h);
    float v = u_win.x + (1.0 - t.y) * u_win.y;
    float k = (0.5 - v) * 2.0 * PI;
    float coslat = 2.0 / (exp(k) + exp(-k));
    float m = u_win.y * u_win.z * coslat * u_texel;
    // Far out a texel averages away the slopes: steepen them to show.
    float ex = clamp(sqrt(m / 30.0), 1.0, 25.0);
    vec3 n = normalize(vec3((hw - he) * ex / (2.0 * m), (hs - hn) * ex / (2.0 * m), 1.0));
    vec3 sun = normalize(vec3(-1.0, 1.0, 1.4142));
    float light = max(dot(n, sun), 0.0) / sun.z;
    gl_FragColor = vec4(clamp(light * 0.5, 0.0, 1.0), clamp(h / 5000.0, 0.0, 1.0), h < 0.0 ? 1.0 : 0.0, 1.0);
}
";

/// A base-map tile's lines, ready to draw in one kind of view: every
/// segment as two vertices, relative to `anchor`.
pub struct LineBuf {
    pub buffer: WebGlBuffer,
    pub anchor: V3,
    /// Vertices: coastline first, then borders, then rivers by rank.
    pub coast: i32,
    pub borders: i32,
    /// Each rank of river and where its vertices end.
    pub rivers: Vec<(u8, i32)>,
}

/// Land or lakes as triangles fanned from each ring's first point, in tile
/// coordinates relative to the tile's north-west corner.
struct Fans {
    buffer: WebGlBuffer,
    count: i32,
}

struct BaseEntry {
    tile: BaseTile,
    /// For the globe, and for the flat map.
    lines: [Option<LineBuf>; 2],
    land: Option<Fans>,
    lakes: Option<Fans>,
    used: u64,
}

enum BaseSlot {
    Waiting,
    Ready(Box<BaseEntry>),
    Failed(f64),
}

enum RasterSlot {
    Waiting,
    Ready { texture: WebGlTexture, used: u64 },
    Failed(f64),
}

/// The tiles of one raster source.
struct Rasters {
    raster: Raster,
    template: Option<String>,
    max_zoom: u8,
    tiles: BTreeMap<(u8, u32, u32), RasterSlot>,
    version: u64,
}

impl Rasters {
    fn new(raster: Raster) -> Self {
        Self {
            raster,
            template: None,
            max_zoom: 0,
            tiles: BTreeMap::new(),
            version: 0,
        }
    }

    /// Follow the source; a new one starts empty.
    fn source(&mut self, gl: &Gl, template: Option<&str>, max_zoom: u8) {
        if self.template.as_deref() != template {
            for slot in std::mem::take(&mut self.tiles).into_values() {
                if let RasterSlot::Ready { texture, .. } = slot {
                    gl.delete_texture(Some(&texture));
                }
            }
            self.template = template.map(str::to_owned);
            self.version += 1;
        }
        self.max_zoom = max_zoom;
    }

    fn arrived(&mut self, gl: &Gl, key: RasterKey, url: &str, image: Option<&web_sys::HtmlImageElement>, now_ms: f64, clock: u64) {
        // From a source since left.
        let Some(template) = &self.template else { return };
        if tile_url(template, key.z, key.x, key.y) != url {
            return;
        }
        let filter = if self.raster == Raster::Terrain { Gl::NEAREST } else { Gl::LINEAR };
        let slot = match image.and_then(|i| image_texture(gl, i, filter)) {
            Some(texture) => RasterSlot::Ready { texture, used: clock },
            None => RasterSlot::Failed(now_ms),
        };
        self.tiles.insert((key.z, key.x, key.y), slot);
        self.version += 1;
    }

    /// Ask for those of `wanted` not had yet, a few at a time.
    fn fetch(&mut self, wanted: &[(u8, u32, u32)], inbox: &Inbox, now_ms: f64, clock: u64) {
        let Some(template) = self.template.clone() else { return };
        let mut waiting = self.tiles.values().filter(|s| matches!(s, RasterSlot::Waiting)).count();
        for &(z, x, y) in wanted {
            match self.tiles.get_mut(&(z, x, y)) {
                Some(RasterSlot::Ready { used, .. }) => *used = clock,
                Some(RasterSlot::Waiting) => {}
                Some(RasterSlot::Failed(at)) if now_ms - *at < RETRY_MS => {}
                _ if waiting < IN_FLIGHT => {
                    waiting += 1;
                    self.tiles.insert((z, x, y), RasterSlot::Waiting);
                    let key = RasterKey {
                        raster: self.raster,
                        z,
                        x,
                        y,
                    };
                    inbox.image(tile_url(&template, z, x, y), key);
                }
                _ => {}
            }
        }
    }

    /// The texture to draw a tile from, and the part of it: the tile's own,
    /// or else the nearest coarser one there is.
    fn best(&self, z: u8, x: u32, y: u32) -> Option<(&WebGlTexture, [f64; 3])> {
        (0..=z.min(8)).find_map(|up| {
            let (pz, px, py) = (z - up, x >> up, y >> up);
            match self.tiles.get(&(pz, px, py)) {
                Some(RasterSlot::Ready { texture, .. }) => {
                    let k = f64::from(1u32 << up);
                    let (ox, oy) = (f64::from(x - (px << up)), f64::from(y - (py << up)));
                    Some((texture, [ox / k, oy / k, 1.0 / k]))
                }
                _ => None,
            }
        })
    }

    fn trim(&mut self, gl: &Gl) {
        let ready = self.tiles.values().filter(|s| matches!(s, RasterSlot::Ready { .. })).count();
        if ready <= KEEP_RASTER {
            return;
        }
        let mut ages: Vec<(u64, (u8, u32, u32))> = self
            .tiles
            .iter()
            .filter_map(|(k, s)| match s {
                RasterSlot::Ready { used, .. } => Some((*used, *k)),
                _ => None,
            })
            .collect();
        ages.sort_unstable();
        for (_, key) in ages.into_iter().take(ready - KEEP_RASTER) {
            if let Some(RasterSlot::Ready { texture, .. }) = self.tiles.remove(&key) {
                gl.delete_texture(Some(&texture));
            }
        }
    }
}

/// What the textures were last drawn from: drawn again when it changes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stamp {
    window: Window,
    version: u64,
    zoom: u8,
    extra: u64,
}

/// What the Earth is to be shaded from this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shown {
    pub window: Option<Window>,
    pub land: bool,
    pub street: bool,
    pub relief: bool,
    /// Detailed lines are drawn instead of the built-in coastline.
    pub detail: bool,
}

pub struct Maps {
    window: Option<Window>,
    land: Option<Target>,
    street: Option<Target>,
    dem: Option<Target>,
    shade: Option<Target>,
    land_drawn: Option<Stamp>,
    street_drawn: Option<Stamp>,
    relief_drawn: Option<Stamp>,
    fill: Program,
    copy: Program,
    shading: Program,
    u_fill: [Option<WebGlUniformLocation>; 4],
    u_copy: [Option<WebGlUniformLocation>; 4],
    /// The pass's three, then the heights, a texel and the window.
    u_shade: [Option<WebGlUniformLocation>; 6],
    quad: WebGlBuffer,
    base_url: Option<String>,
    bases: BTreeMap<(u16, u16), BaseSlot>,
    base_version: u64,
    /// The base-map tiles in view, nearest first.
    pub in_view: Vec<(u16, u16)>,
    street_tiles: Rasters,
    terrain_tiles: Rasters,
    clock: u64,
    max_texture: i32,
}

impl Maps {
    pub fn new(gl: &Gl) -> Result<Self, String> {
        let fill = Program::new(gl, PASS_VS, FILL_FS)?;
        let copy = Program::new(gl, PASS_VS, COPY_FS)?;
        let shading = Program::new(gl, PASS_VS, SHADE_FS)?;
        let pass = |p: &Program| {
            [
                p.uniform(gl, "u_off"),
                p.uniform(gl, "u_scale"),
                p.uniform(gl, "u_uv"),
            ]
        };
        let [a, b, c] = pass(&fill);
        let u_fill = [a, b, c, fill.uniform(gl, "u_color")];
        let [a, b, c] = pass(&copy);
        let u_copy = [a, b, c, copy.uniform(gl, "u_tex")];
        let [a, b, c] = pass(&shading);
        let u_shade = [a, b, c, shading.uniform(gl, "u_dem"), shading.uniform(gl, "u_texel"), shading.uniform(gl, "u_win")];
        let quad = buffer(gl, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0], Gl::STATIC_DRAW).ok_or("no buffer")?;
        let max_texture = gl
            .get_parameter(Gl::MAX_TEXTURE_SIZE)
            .ok()
            .and_then(|v| v.as_f64())
            .map_or(SIZE, |v| v as i32);
        Ok(Self {
            window: None,
            land: None,
            street: None,
            dem: None,
            shade: None,
            land_drawn: None,
            street_drawn: None,
            relief_drawn: None,
            fill,
            copy,
            shading,
            u_fill,
            u_copy,
            u_shade,
            quad,
            base_url: None,
            bases: BTreeMap::new(),
            base_version: 0,
            in_view: Vec::new(),
            street_tiles: Rasters::new(Raster::Street),
            terrain_tiles: Rasters::new(Raster::Terrain),
            clock: 0,
            max_texture,
        })
    }

    pub fn land_texture(&self) -> Option<&WebGlTexture> {
        self.land.as_ref().map(|t| &t.texture)
    }

    pub fn street_texture(&self) -> Option<&WebGlTexture> {
        self.street.as_ref().map(|t| &t.texture)
    }

    pub fn shade_texture(&self) -> Option<&WebGlTexture> {
        self.shade.as_ref().map(|t| &t.texture)
    }

    /// Take in what has arrived, fetch what the view needs and draw the
    /// textures again where that changed.
    pub fn update(
        &mut self,
        gl: &Gl,
        pose: &Pose,
        layers: GlobeLayers,
        sources: Option<&GlobeSources>,
        inbox: &Inbox,
        now_ms: f64,
    ) -> Shown {
        self.clock += 1;
        let clock = self.clock;
        let base_url = sources.and_then(|s| s.base.clone());
        if base_url != self.base_url {
            self.bases.clear();
            self.base_url = base_url;
            self.base_version += 1;
        }
        let street = sources.and_then(|s| s.street.as_ref()).filter(|_| layers.street);
        let terrain = sources.and_then(|s| s.terrain.as_ref()).filter(|_| layers.relief);
        self.street_tiles.source(gl, street.map(|s| s.template.as_str()), street.map_or(0, |s| s.max_zoom));
        self.terrain_tiles.source(gl, terrain.map(|s| s.template.as_str()), terrain.map_or(0, |s| s.max_zoom));
        for arrival in inbox.take() {
            match arrival {
                Arrival::Base { tx, ty, tile } => {
                    let slot = match tile {
                        Some(tile) => BaseSlot::Ready(Box::new(BaseEntry {
                            land: fans(gl, &tile.land, tx, ty),
                            lakes: fans(gl, &tile.lakes, tx, ty),
                            tile,
                            lines: [None, None],
                            used: clock,
                        })),
                        None => BaseSlot::Failed(now_ms),
                    };
                    self.bases.insert((tx, ty), slot);
                    self.base_version += 1;
                }
                Arrival::Image { key, url, image } => {
                    let rasters = match key.raster {
                        Raster::Street => &mut self.street_tiles,
                        Raster::Terrain => &mut self.terrain_tiles,
                    };
                    rasters.arrived(gl, key, &url, image.as_ref(), now_ms, clock);
                }
            }
        }

        let extent = Extent::of(pose);
        let window = Window::follow(self.window, &extent);
        self.window = Some(window);
        let mut shown = Shown {
            window: Some(window),
            ..Shown::default()
        };

        let detail = self.base_url.is_some() && pose.range_m < DETAIL_WITHIN_M;
        self.in_view = if detail { base_tiles(&extent) } else { Vec::new() };
        if detail {
            self.fetch_bases(inbox, now_ms, clock);
            shown.detail = self.in_view.iter().all(|k| !matches!(self.bases.get(k), Some(BaseSlot::Waiting) | None));
            if layers.land {
                shown.land = self.draw_land(gl, window);
            }
        }
        if street.is_some() {
            shown.street = self.draw_street(gl, pose, window, &extent, inbox, now_ms);
        }
        if terrain.is_some() {
            shown.relief = self.draw_relief(gl, window, &extent, inbox, now_ms);
        }
        self.trim(gl);
        gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
        shown
    }

    fn fetch_bases(&mut self, inbox: &Inbox, now_ms: f64, clock: u64) {
        let Some(base) = self.base_url.clone() else { return };
        for &(tx, ty) in &self.in_view {
            match self.bases.get_mut(&(tx, ty)) {
                Some(BaseSlot::Ready(e)) => e.used = clock,
                Some(BaseSlot::Waiting) => {}
                Some(BaseSlot::Failed(at)) if now_ms - *at < RETRY_MS => {}
                _ => {
                    self.bases.insert((tx, ty), BaseSlot::Waiting);
                    inbox.base(format!("{base}{tx}/{ty}"), tx, ty);
                }
            }
        }
    }

    /// The base-map tiles in view that have arrived.
    pub fn bases_in_view(&self) -> impl Iterator<Item = ((u16, u16), &BaseTile)> {
        self.in_view.iter().filter_map(|k| match self.bases.get(k) {
            Some(BaseSlot::Ready(e)) => Some((*k, &e.tile)),
            _ => None,
        })
    }

    /// Make the lines of the tiles in view for this kind of view, those not
    /// made yet.
    pub fn prepare_lines(&mut self, gl: &Gl, flat: bool) {
        let i = usize::from(flat);
        for key in &self.in_view {
            if let Some(BaseSlot::Ready(e)) = self.bases.get_mut(key)
                && e.lines[i].is_none()
            {
                e.lines[i] = line_buf(gl, &e.tile, *key, flat);
            }
        }
    }

    /// The lines of the tiles in view, as made by `prepare_lines`.
    pub fn line_bufs(&self, flat: bool) -> impl Iterator<Item = &LineBuf> {
        self.in_view.iter().filter_map(move |k| match self.bases.get(k) {
            Some(BaseSlot::Ready(e)) => e.lines[usize::from(flat)].as_ref(),
            _ => None,
        })
    }

    fn target(gl: &Gl, slot: &mut Option<Target>, size: i32, filter: u32, stencil: bool) -> bool {
        if slot.as_ref().is_some_and(|t| t.size == size) {
            return true;
        }
        if let Some(old) = slot.take() {
            gl.delete_framebuffer(Some(&old.fb));
            gl.delete_texture(Some(&old.texture));
        }
        *slot = Target::new(gl, size, filter, stencil);
        slot.is_some()
    }

    fn pass(&self, gl: &Gl, program: &Program, u: &[Option<WebGlUniformLocation>], off: (f64, f64), scale: (f64, f64), uv: [f64; 3]) {
        gl.use_program(Some(&program.program));
        gl.uniform2f(u[0].as_ref(), off.0 as f32, off.1 as f32);
        gl.uniform2f(u[1].as_ref(), scale.0 as f32, scale.1 as f32);
        gl.uniform3f(u[2].as_ref(), uv[0] as f32, uv[1] as f32, uv[2] as f32);
    }

    fn quad(&self, gl: &Gl, program: &Program) {
        let pos = program.attrib(gl, "a_pos");
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.quad));
        gl.enable_vertex_attrib_array(pos);
        gl.vertex_attrib_pointer_with_i32(pos, 2, Gl::FLOAT, false, 0, 0);
        gl.draw_arrays(Gl::TRIANGLE_STRIP, 0, 4);
        gl.disable_vertex_attrib_array(pos);
    }

    fn fill_color(&self, gl: &Gl, c: [f32; 4]) {
        gl.uniform4f(self.u_fill[3].as_ref(), c[0], c[1], c[2], c[3]);
    }

    /// Land, then lakes, of the tiles in view that have arrived: red where
    /// there is land, alpha where the tiles say anything at all.
    fn draw_land(&mut self, gl: &Gl, window: Window) -> bool {
        let stamp = Stamp {
            window,
            version: self.base_version,
            zoom: 0,
            extra: digest(self.in_view.iter().map(|(x, y)| (u32::from(*x), u32::from(*y)))),
        };
        if self.land_drawn == Some(stamp) {
            return true;
        }
        if !Self::target(gl, &mut self.land, SIZE, Gl::LINEAR, true) {
            return false;
        }
        let Some(target) = &self.land else { return false };
        target.bind(gl);
        gl.disable(Gl::BLEND);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear_stencil(0);
        gl.clear(Gl::COLOR_BUFFER_BIT | Gl::STENCIL_BUFFER_BIT);
        let ready: Vec<((u16, u16), &BaseEntry)> = self
            .in_view
            .iter()
            .filter_map(|k| match self.bases.get(k) {
                Some(BaseSlot::Ready(e)) => Some((*k, &**e)),
                _ => None,
            })
            .collect();
        let size = window.size();
        let place = |(tx, ty): (u16, u16)| {
            let (south, west) = basetile::corner(tx, ty);
            let (u, v) = tile_uv((south + basetile::TILE_DEG).min(MERCATOR_MAX_LAT_DEG).to_radians(), west.to_radians());
            let (_, v_south) = tile_uv(south.max(-MERCATOR_MAX_LAT_DEG).to_radians(), west.to_radians());
            let w = basetile::TILE_DEG / 360.0;
            (window.place(u, v, w), (w / size, (v_south - v) / size))
        };
        // Sea where each tile is, so the window says it knows.
        for (key, _) in &ready {
            let (off, scale) = place(*key);
            self.pass(gl, &self.fill, &self.u_fill, off, scale, [0.0; 3]);
            self.fill_color(gl, [0.0, 0.0, 0.0, 1.0]);
            self.quad(gl, &self.fill);
        }
        fn fans_of(e: &BaseEntry, lakes: bool) -> Option<&Fans> {
            if lakes { e.lakes.as_ref() } else { e.land.as_ref() }
        }
        // Lakes are not cut out of the land: they go over it.
        for (fill, kind) in [([1.0, 0.0, 0.0, 1.0], false), ([0.0, 0.0, 0.0, 1.0], true)] {
            // Count each pixel's crossings in the stencil, even-odd...
            gl.enable(Gl::STENCIL_TEST);
            gl.color_mask(false, false, false, false);
            gl.stencil_func(Gl::ALWAYS, 0, 0xff);
            gl.stencil_op(Gl::KEEP, Gl::KEEP, Gl::INVERT);
            let pos = self.fill.attrib(gl, "a_pos");
            gl.enable_vertex_attrib_array(pos);
            for (key, e) in &ready {
                let Some(f) = fans_of(e, kind) else { continue };
                let (off, _) = place(*key);
                self.pass(gl, &self.fill, &self.u_fill, off, (1.0 / size, 1.0 / size), [0.0; 3]);
                gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&f.buffer));
                gl.vertex_attrib_pointer_with_i32(pos, 2, Gl::FLOAT, false, 0, 0);
                gl.draw_arrays(Gl::TRIANGLES, 0, f.count);
            }
            gl.disable_vertex_attrib_array(pos);
            // ...then fill those inside, clearing the count as it goes.
            gl.color_mask(true, true, true, true);
            gl.stencil_func(Gl::NOTEQUAL, 0, 0xff);
            gl.stencil_op(Gl::ZERO, Gl::ZERO, Gl::ZERO);
            self.pass(gl, &self.fill, &self.u_fill, (0.0, 0.0), (1.0, 1.0), [0.0; 3]);
            self.fill_color(gl, fill);
            self.quad(gl, &self.fill);
            gl.disable(Gl::STENCIL_TEST);
        }
        self.land_drawn = Some(stamp);
        true
    }

    /// The street map's tiles in view, or coarser ones standing in.
    fn draw_street(&mut self, gl: &Gl, pose: &Pose, window: Window, extent: &Extent, inbox: &Inbox, now_ms: f64) -> bool {
        let lat = pose.target.lat_deg.to_radians();
        let per_px = pose.ground_per_px() / (WORLD_M * lat.cos().max(0.02));
        // A tile's pixels about the size of the screen's.
        let ideal = (1.0 / (per_px * 256.0)).log2().round().max(0.0) as u8;
        let zoom = ideal.clamp(window.z, window.z + 1).min(self.street_tiles.max_zoom);
        let size = if zoom > window.z { (2 * SIZE).min(self.max_texture) } else { SIZE };
        let wanted = window.tiles(zoom, extent, 96);
        let keys: Vec<(u8, u32, u32)> = wanted.iter().map(|(x, y, _)| (zoom, *x, *y)).collect();
        self.street_tiles.fetch(&keys, inbox, now_ms, self.clock);
        let stamp = Stamp {
            window,
            version: self.street_tiles.version,
            zoom,
            extra: digest(wanted.iter().map(|(x, y, _)| (*x, *y))),
        };
        if self.street_drawn == Some(stamp) {
            return true;
        }
        if !Self::target(gl, &mut self.street, size, Gl::LINEAR, false) {
            return false;
        }
        self.compose(gl, false, &wanted, zoom);
        self.street_drawn = Some(stamp);
        true
    }

    /// Heights from the terrain tiles in view, then light and height from
    /// those.
    fn draw_relief(&mut self, gl: &Gl, window: Window, extent: &Extent, inbox: &Inbox, now_ms: f64) -> bool {
        let zoom = window.z.min(self.terrain_tiles.max_zoom);
        let wanted = window.tiles(zoom, extent, 64);
        let keys: Vec<(u8, u32, u32)> = wanted.iter().map(|(x, y, _)| (zoom, *x, *y)).collect();
        self.terrain_tiles.fetch(&keys, inbox, now_ms, self.clock);
        let stamp = Stamp {
            window,
            version: self.terrain_tiles.version,
            zoom,
            extra: digest(wanted.iter().map(|(x, y, _)| (*x, *y))),
        };
        if self.relief_drawn == Some(stamp) {
            return true;
        }
        if !Self::target(gl, &mut self.dem, SIZE, Gl::NEAREST, false) || !Self::target(gl, &mut self.shade, SIZE, Gl::LINEAR, false) {
            return false;
        }
        self.compose(gl, true, &wanted, zoom);
        let (Some(dem), Some(shade)) = (&self.dem, &self.shade) else { return false };
        shade.bind(gl);
        gl.disable(Gl::BLEND);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(Gl::COLOR_BUFFER_BIT);
        self.pass(gl, &self.shading, &self.u_shade, (0.0, 0.0), (1.0, 1.0), [0.0; 3]);
        gl.active_texture(Gl::TEXTURE0);
        gl.bind_texture(Gl::TEXTURE_2D, Some(&dem.texture));
        gl.uniform1i(self.u_shade[3].as_ref(), 0);
        gl.uniform1f(self.u_shade[4].as_ref(), 1.0 / SIZE as f32);
        gl.uniform3f(self.u_shade[5].as_ref(), window.v0() as f32, window.size() as f32, WORLD_M as f32);
        self.quad(gl, &self.shading);
        self.relief_drawn = Some(stamp);
        true
    }


    /// Draw raster tiles into the street map's texture, or the heights'.
    fn compose(&self, gl: &Gl, heights: bool, wanted: &[(u32, u32, [f64; 3])], zoom: u8) {
        let (target, rasters) = if heights {
            (self.dem.as_ref(), &self.terrain_tiles)
        } else {
            (self.street.as_ref(), &self.street_tiles)
        };
        let Some(target) = target else { return };
        target.bind(gl);
        gl.disable(Gl::BLEND);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(Gl::COLOR_BUFFER_BIT);
        gl.active_texture(Gl::TEXTURE0);
        for (x, y, [left, top, size]) in wanted {
            let Some((texture, uv)) = rasters.best(zoom, *x, *y) else { continue };
            self.pass(gl, &self.copy, &self.u_copy, (*left, *top), (*size, *size), uv);
            gl.bind_texture(Gl::TEXTURE_2D, Some(texture));
            gl.uniform1i(self.u_copy[3].as_ref(), 0);
            self.quad(gl, &self.copy);
        }
    }

    fn trim(&mut self, gl: &Gl) {
        self.street_tiles.trim(gl);
        self.terrain_tiles.trim(gl);
        let ready = self.bases.values().filter(|s| matches!(s, BaseSlot::Ready(_))).count();
        if ready > KEEP_BASE {
            let mut ages: Vec<(u64, (u16, u16))> = self
                .bases
                .iter()
                .filter_map(|(k, s)| match s {
                    BaseSlot::Ready(e) => Some((e.used, *k)),
                    _ => None,
                })
                .collect();
            ages.sort_unstable();
            for (_, key) in ages.into_iter().take(ready - KEEP_BASE) {
                if let Some(BaseSlot::Ready(e)) = self.bases.remove(&key) {
                    for b in e.lines.iter().flatten() {
                        gl.delete_buffer(Some(&b.buffer));
                    }
                    for f in [&e.land, &e.lakes].into_iter().flatten() {
                        gl.delete_buffer(Some(&f.buffer));
                    }
                }
            }
        }
    }
}

/// Which tiles, in a word: drawn again when it changes.
fn digest(keys: impl Iterator<Item = (u32, u32)>) -> u64 {
    keys.fold(0xcbf2_9ce4_8422_2325, |h, (x, y)| {
        (h ^ (u64::from(x) << 32 | u64::from(y))).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The 10° tiles an extent touches, nearest its middle first.
pub fn base_tiles(e: &Extent) -> Vec<(u16, u16)> {
    let lon = |u: f64| u * 360.0 - 180.0;
    let lat = |v: f64| super::math::tile_lat(v).to_degrees();
    let (w, east) = (lon(e.u_min), lon(e.u_max));
    let (north, south) = (lat(e.v_min.max(0.0)), lat(e.v_max.min(1.0)));
    let x0 = ((w + 180.0) / basetile::TILE_DEG).floor() as i64;
    let x1 = ((east + 180.0) / basetile::TILE_DEG).floor() as i64;
    let y0 = ((south + 90.0) / basetile::TILE_DEG).floor().max(0.0) as i64;
    let y1 = ((north + 90.0) / basetile::TILE_DEG).floor().min(f64::from(basetile::UP - 1)) as i64;
    let across = i64::from(basetile::ACROSS);
    let (cx, cy) = ((w + east) / 2.0, (north + south) / 2.0);
    let mut out = Vec::new();
    for ty in y0..=y1 {
        for xi in x0..=x1.min(x0 + across - 1) {
            out.push((xi.rem_euclid(across) as u16, ty as u16));
        }
    }
    let away = |&(tx, ty): &(u16, u16)| {
        let (s, w) = basetile::corner(tx, ty);
        let dx = super::math::wrap_deg(w + 5.0 - cx);
        let dy = s + 5.0 - cy;
        dx * dx + dy * dy
    };
    out.sort_by(|a, b| away(a).total_cmp(&away(b)));
    out.truncate(48);
    out
}

/// Rings as fanned triangles, in tile coordinates from the tile's
/// north-west corner.
fn fans(gl: &Gl, rings: &[Line], tx: u16, ty: u16) -> Option<Fans> {
    if rings.is_empty() {
        return None;
    }
    let (south, west) = basetile::corner(tx, ty);
    let (u0, v0) = tile_uv((south + basetile::TILE_DEG).min(MERCATOR_MAX_LAT_DEG).to_radians(), west.to_radians());
    let mut data: Vec<f32> = Vec::new();
    for ring in rings {
        let pts: Vec<(f32, f32)> = ring
            .points
            .iter()
            .map(|&(lat, lon)| {
                let (u, v) = tile_uv(lat.clamp(-MERCATOR_MAX_LAT_DEG, MERCATOR_MAX_LAT_DEG).to_radians(), lon.to_radians());
                ((u - u0) as f32, (v - v0) as f32)
            })
            .collect();
        let Some(&first) = pts.first() else { continue };
        for pair in pts[1..].windows(2) {
            data.extend_from_slice(&[first.0, first.1, pair[0].0, pair[0].1, pair[1].0, pair[1].1]);
        }
    }
    let count = (data.len() / 2) as i32;
    (count > 0).then(|| buffer(gl, &data, Gl::STATIC_DRAW).map(|buffer| Fans { buffer, count })).flatten()
}

/// A tile's coastline, borders and rivers as segments relative to the
/// tile's middle, in one kind of view's space.
fn line_buf(gl: &Gl, tile: &BaseTile, (tx, ty): (u16, u16), flat: bool) -> Option<LineBuf> {
    let (south, west) = basetile::corner(tx, ty);
    let (lat_c, lon_c) = ((south + 5.0).to_radians(), (west + 5.0).to_radians());
    let place = |lat: f64, lon: f64| {
        if flat {
            v3(A * lon, mercator_y(lat), 0.0)
        } else {
            lla_to_ecef(lat, lon, 0.0)
        }
    };
    let anchor = place(lat_c, lon_c);
    let mut data: Vec<f32> = Vec::new();
    let mut push = |lines: &[Line]| {
        for l in lines {
            for pair in l.points.windows(2) {
                for &(lat, lon) in pair {
                    data.extend_from_slice(&(place(lat.to_radians(), lon.to_radians()) - anchor).f32());
                }
            }
        }
        (data.len() / 3) as i32
    };
    let coast = push(&tile.coast);
    let borders = push(&tile.borders);
    let mut rivers = Vec::new();
    let mut i = 0;
    while i < tile.rivers.len() {
        let rank = tile.rivers[i].rank;
        let j = tile.rivers[i..].iter().position(|l| l.rank != rank).map_or(tile.rivers.len(), |k| i + k);
        rivers.push((rank, push(&tile.rivers[i..j])));
        i = j;
    }
    let buffer = buffer(gl, &data, Gl::STATIC_DRAW)?;
    Some(LineBuf {
        buffer,
        anchor,
        coast,
        borders,
        rivers,
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_tiles_in_view_nearest_first() {
        let (u, v) = tile_uv(36f64.to_radians(), -115f64.to_radians());
        let e = Extent {
            u_min: u - 0.01,
            u_max: u + 0.01,
            v_min: v - 0.01,
            v_max: v + 0.01,
        };
        let tiles = base_tiles(&e);
        assert_eq!(tiles[0], basetile::tile_of(36.0, -115.0));
        assert!(tiles.len() <= 4, "{tiles:?}");
        // Across the date line.
        let (u, v) = tile_uv(0.0, 179.0f64.to_radians());
        let e = Extent {
            u_min: u - 0.01,
            u_max: u + 0.01,
            v_min: v - 0.001,
            v_max: v + 0.001,
        };
        let tiles = base_tiles(&e);
        assert!(tiles.contains(&(0, 9)) && tiles.contains(&(35, 9)), "{tiles:?}");
        assert_eq!(base_tiles(&Extent::WORLD).len(), 48);
    }
}

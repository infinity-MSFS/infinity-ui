//! A 3D globe: a line-art base map drawn in the accent colour, with units
//! placed and oriented in 3D from latitude, longitude, altitude, heading,
//! pitch and roll.
//!
//! WebGL 1. The Earth is ray-cast per pixel against the WGS-84 ellipsoid
//! and shaded from a land mask; coastlines and the graticule are lines on
//! it; units are small meshes. Everything is placed relative to the eye in
//! f64 so close views stay steady. Labels are DOM above the canvas, placed
//! clear of each other or left out. Changes to the camera's signals fly
//! there; dragging and the wheel follow at once.
//!
//! The base map is Natural Earth 1:50m (public domain), see `data/`.

mod basemap;
mod camera;
mod flight;
mod gl;
mod labels;
mod math;
mod overlay;
mod render;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use camera::Pose;
use flight::{Motion, View};
use render::{Placed, Renderer, parse_channels};

/// A point on the WGS-84 ellipsoid, degrees.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GeoPoint {
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Which side a unit is on, as this viewer sees it. Sets its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Side {
    #[default]
    Friendly,
    Hostile,
    /// An adversary that is not to be engaged at will.
    Unfriendly,
    Neutral,
}

impl Side {
    /// CSS colour of the side.
    pub const fn css(self) -> &'static str {
        match self {
            Side::Friendly => "#5cc8ff",
            Side::Hostile => "#ff8a4c",
            Side::Unfriendly => "#ffc29a",
            Side::Neutral => "#e8d97a",
        }
    }

    /// Linear-ish RGB for the renderer.
    pub const fn rgb(self) -> [f32; 3] {
        match self {
            Side::Friendly => [0.361, 0.784, 1.0],
            Side::Hostile => [1.0, 0.541, 0.298],
            Side::Unfriendly => [1.0, 0.761, 0.604],
            Side::Neutral => [0.910, 0.851, 0.478],
        }
    }
}

/// What a unit is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum UnitShape {
    #[default]
    Aircraft,
    Ground,
}

/// One thing on the globe. `id` must be stable from frame to frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobeUnit {
    pub id: String,
    /// First label line, e.g. a callsign.
    pub label: String,
    /// Second label line, e.g. a flight level.
    pub sub: Option<String>,
    pub lat_deg: f64,
    pub lon_deg: f64,
    /// Above the WGS-84 ellipsoid.
    pub alt_m: f64,
    /// True heading, clockwise from north.
    pub heading_deg: f64,
    /// Nose up positive.
    pub pitch_deg: f64,
    /// Right wing down positive.
    pub roll_deg: f64,
    pub side: Side,
    pub shape: UnitShape,
    /// This viewer's own aircraft: drawn a little brighter.
    pub own: bool,
}

/// A unit that does not exist yet, e.g. one being placed for spawning.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobeMarker {
    pub at: GeoPoint,
    pub alt_m: f64,
    pub heading_deg: f64,
    pub side: Side,
    pub label: String,
    pub sub: Option<String>,
}

/// Where the globe was clicked: the point on the Earth, and the pixel within
/// the globe's element (for placing a menu).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlobeClick {
    pub at: GeoPoint,
    pub x: f64,
    pub y: f64,
}

/// What the globe draws besides units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobeLayers {
    pub coastlines: bool,
    pub land: bool,
    pub graticule: bool,
    pub labels: bool,
    /// A line from each airborne unit down to the ground.
    pub drop_lines: bool,
}

impl Default for GlobeLayers {
    fn default() -> Self {
        Self {
            coastlines: true,
            land: true,
            graticule: true,
            labels: true,
            drop_lines: true,
        }
    }
}

/// The view, shared between the globe and whatever drives it (buttons,
/// "centre on me"). Every field is a signal, so the struct is `Copy`.
///
/// The signals say where the view should be. Set them and the globe flies
/// there; it does not jump.
#[derive(Debug, Clone, Copy)]
pub struct GlobeCamera {
    /// The point the camera looks at, on the surface.
    pub target: RwSignal<GeoPoint>,
    /// Distance from the target to the eye.
    pub range_m: RwSignal<f64>,
    /// Which way is up on the screen, clockwise from north.
    pub heading_deg: RwSignal<f64>,
    /// 0 looks straight down; up to about 80 looks toward the horizon.
    pub tilt_deg: RwSignal<f64>,
}

impl GlobeCamera {
    pub const MIN_RANGE_M: f64 = 2_000.0;
    pub const MAX_RANGE_M: f64 = 40_000_000.0;
    /// What `toggle_tilt` tilts to.
    pub const TILTED_DEG: f64 = 55.0;
    /// The farthest `toggle_tilt` leaves the view; tilt fades out beyond.
    pub const TILT_RANGE_M: f64 = 1_500_000.0;

    pub fn new(target: GeoPoint, range_m: f64) -> Self {
        Self {
            target: RwSignal::new(target),
            range_m: RwSignal::new(range_m),
            heading_deg: RwSignal::new(0.0),
            tilt_deg: RwSignal::new(0.0),
        }
    }

    pub fn zoom(&self, factor: f64) {
        self.range_m
            .update(|r| *r = (*r * factor).clamp(Self::MIN_RANGE_M, Self::MAX_RANGE_M));
    }

    pub fn zoom_in(&self) {
        self.zoom(0.6);
    }

    pub fn zoom_out(&self) {
        self.zoom(1.0 / 0.6);
    }

    /// North up, looking straight down.
    pub fn north_up(&self) {
        self.heading_deg.set(0.0);
        self.tilt_deg.set(0.0);
    }

    /// Between looking straight down and looking toward the horizon. Tilt
    /// only shows closer in, so a far view also comes in.
    pub fn toggle_tilt(&self) {
        if self.tilt_deg.get_untracked() > 1.0 {
            self.tilt_deg.set(0.0);
        } else {
            self.tilt_deg.set(Self::TILTED_DEG);
            if self.range_m.get_untracked() > Self::TILT_RANGE_M {
                self.range_m.set(Self::TILT_RANGE_M);
            }
        }
    }

    pub fn look_at(&self, at: GeoPoint) {
        self.target.set(at);
    }

    fn view(&self) -> Option<View> {
        Some(View {
            target: self.target.try_get_untracked()?,
            range_m: self.range_m.try_get_untracked()?,
            heading_deg: self.heading_deg.try_get_untracked()?,
            tilt_deg: self.tilt_deg.try_get_untracked()?,
        })
    }

    fn set_view(&self, v: View) {
        self.target.set(v.target);
        self.range_m.set(v.range_m);
        self.heading_deg.set(v.heading_deg);
        self.tilt_deg.set(v.tilt_deg);
    }
}

impl Default for GlobeCamera {
    fn default() -> Self {
        Self::new(GeoPoint::default(), 12_000_000.0)
    }
}

/// The globe. Fills its container; put it in a sized, positioned element.
///
/// - Left-drag turns the globe, the wheel zooms, right- or ctrl-drag
///   turns the heading and tilts.
/// - A click on a unit calls `on_select` with its id; a click elsewhere on
///   the Earth calls `on_pick`. A right-click on the Earth that did not
///   drag calls `on_context`.
#[component]
pub fn Globe(
    #[prop(into)] units: Signal<Vec<GlobeUnit>>,
    #[prop(into, optional)] selected: Signal<Option<String>>,
    #[prop(optional)] on_select: Option<Callback<String>>,
    #[prop(optional)] on_pick: Option<Callback<GlobeClick>>,
    #[prop(optional)] on_context: Option<Callback<GlobeClick>>,
    #[prop(optional)] camera: Option<GlobeCamera>,
    #[prop(into, optional)] layers: Signal<GlobeLayers>,
    #[prop(into, optional)] marker: Signal<Option<GlobeMarker>>,
    /// Show a crosshair cursor, e.g. while placing.
    #[prop(into, optional)]
    crosshair: Signal<bool>,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    globe_view(Props {
        units,
        selected,
        on_select,
        on_pick,
        on_context,
        camera: camera.unwrap_or_default(),
        layers,
        marker,
        crosshair,
        class,
    })
}

struct Props {
    units: Signal<Vec<GlobeUnit>>,
    selected: Signal<Option<String>>,
    on_select: Option<Callback<String>>,
    on_pick: Option<Callback<GlobeClick>>,
    on_context: Option<Callback<GlobeClick>>,
    camera: GlobeCamera,
    layers: Signal<GlobeLayers>,
    marker: Signal<Option<GlobeMarker>>,
    crosshair: Signal<bool>,
    class: String,
}

/// A pointer held down on the globe.
#[derive(Debug, Clone, Copy)]
struct Drag {
    pointer: i32,
    /// Turning heading and tilt rather than panning.
    orbit: bool,
    button: i16,
    start: (f64, f64),
    last: (f64, f64),
    moved: bool,
}

/// Below this many pixels of travel a press is a click.
const CLICK_SLOP_PX: f64 = 4.0;
/// How close to a unit's symbol a click selects it.
const HIT_PX: f64 = 16.0;

/// The user takes the view: stop any flight where it is.
fn take_over(motion: &RefCell<Motion>, camera: GlobeCamera) {
    let held = motion.borrow_mut().hold();
    if let Some(v) = held {
        camera.set_view(v);
    }
}

fn pose_of(camera: GlobeCamera, width: f64, height: f64) -> Option<Pose> {
    Some(Pose::new(
        camera.target.try_get_untracked()?,
        camera.range_m.try_get_untracked()?,
        camera.heading_deg.try_get_untracked()?,
        camera.tilt_deg.try_get_untracked()?,
        width,
        height,
    ))
}

fn clamp_point(mut g: GeoPoint) -> GeoPoint {
    g.lat_deg = g.lat_deg.clamp(-89.0, 89.0);
    g.lon_deg = math::wrap_deg(g.lon_deg);
    g
}

fn globe_view(p: Props) -> impl IntoView {
    let Props {
        units,
        selected,
        on_select,
        on_pick,
        on_context,
        camera,
        layers,
        marker,
        crosshair,
        class,
    } = p;
    let root: NodeRef<leptos::html::Div> = NodeRef::new();
    let canvas: NodeRef<leptos::html::Canvas> = NodeRef::new();
    let layer: NodeRef<leptos::html::Div> = NodeRef::new();
    let stop = Arc::new(AtomicBool::new(false));
    let placed: Rc<RefCell<Vec<Placed>>> = Rc::default();
    let failed = RwSignal::new(None::<String>);
    let dragging = RwSignal::new(false);
    let motion: Rc<RefCell<Motion>> = Rc::default();

    {
        let stop = stop.clone();
        on_cleanup(move || stop.store(true, Ordering::Relaxed));
    }

    {
        let placed = placed.clone();
        let motion = motion.clone();
        Effect::new(move |started: Option<bool>| {
            if started == Some(true) {
                return true;
            }
            let (Some(c), Some(l)) = (canvas.get(), layer.get()) else {
                return false;
            };
            let l: web_sys::HtmlElement = l.into();
            run(
                c,
                l,
                Frame {
                    units,
                    selected,
                    camera,
                    layers,
                    marker,
                },
                stop.clone(),
                placed.clone(),
                motion.clone(),
                failed,
            );
            true
        });
    }

    let drag: Rc<RefCell<Option<Drag>>> = Rc::default();
    let local = move |ev: &web_sys::MouseEvent| -> Option<(f64, f64, f64, f64)> {
        let el = root.get_untracked()?;
        let r = el.get_bounding_client_rect();
        Some((
            f64::from(ev.client_x()) - r.left(),
            f64::from(ev.client_y()) - r.top(),
            r.width(),
            r.height(),
        ))
    };

    let down = {
        let drag = drag.clone();
        let motion = motion.clone();
        move |ev: web_sys::PointerEvent| {
            let Some((x, y, _, _)) = local(&ev) else { return };
            let button = ev.button();
            if button != 0 && button != 2 {
                return;
            }
            take_over(&motion, camera);
            if let Some(el) = root.get_untracked() {
                let _ = el.set_pointer_capture(ev.pointer_id());
            }
            *drag.borrow_mut() = Some(Drag {
                pointer: ev.pointer_id(),
                orbit: button == 2 || ev.ctrl_key(),
                button,
                start: (x, y),
                last: (x, y),
                moved: false,
            });
        }
    };

    let moved = {
        let drag = drag.clone();
        let motion = motion.clone();
        move |ev: web_sys::PointerEvent| {
            let Some((x, y, w, h)) = local(&ev) else { return };
            let mut slot = drag.borrow_mut();
            let Some(d) = slot.as_mut() else { return };
            if d.pointer != ev.pointer_id() {
                return;
            }
            if !d.moved && (x - d.start.0).hypot(y - d.start.1) < CLICK_SLOP_PX {
                return;
            }
            if !d.moved {
                d.moved = true;
                dragging.set(true);
            }
            take_over(&motion, camera);
            let (dx, dy) = (x - d.last.0, y - d.last.1);
            let last = d.last;
            d.last = (x, y);
            if d.orbit {
                camera.heading_deg.update(|v| *v = (*v - dx * 0.25).rem_euclid(360.0));
                camera.tilt_deg.update(|v| *v = (*v - dy * 0.25).clamp(0.0, 80.0));
                return;
            }
            let Some(pose) = pose_of(camera, w, h) else { return };
            // Keep the grabbed point under the cursor.
            if let (Some(g0), Some(g1)) = (pose.pick(last.0, last.1), pose.pick(x, y)) {
                let dlon = math::wrap_deg(g0.lon_deg - g1.lon_deg);
                camera.target.update(|t| {
                    *t = clamp_point(GeoPoint {
                        lat_deg: t.lat_deg + (g0.lat_deg - g1.lat_deg),
                        lon_deg: t.lon_deg + dlon,
                    });
                });
            } else {
                // Off the Earth: turn by angle instead.
                let k = pose.metres_per_px(camera.range_m.get_untracked()) / 111_320.0;
                let (sa, ca) = camera.heading_deg.get_untracked().to_radians().sin_cos();
                let north = (dx * sa + dy * ca) * k;
                let east = -(dx * ca - dy * sa) * k;
                camera.target.update(|t| {
                    let c = t.lat_deg.to_radians().cos().max(0.05);
                    *t = clamp_point(GeoPoint {
                        lat_deg: t.lat_deg + north,
                        lon_deg: t.lon_deg + east / c,
                    });
                });
            }
        }
    };

    let up = {
        let drag = drag.clone();
        let placed = placed.clone();
        move |ev: web_sys::PointerEvent| {
            let Some(d) = drag.borrow_mut().take() else { return };
            if let Some(el) = root.get_untracked() {
                let _ = el.release_pointer_capture(d.pointer);
            }
            dragging.set(false);
            if d.moved {
                return;
            }
            let Some((x, y, w, h)) = local(&ev) else { return };
            let Some(pose) = pose_of(camera, w, h) else { return };
            let click = |at: GeoPoint| GlobeClick { at, x, y };
            if d.button == 2 {
                if let (Some(cb), Some(at)) = (on_context, pose.pick(x, y)) {
                    cb.run(click(at));
                }
                return;
            }
            let hit = placed
                .borrow()
                .iter()
                .map(|p| (p.id.clone(), (p.x - x).hypot(p.y - y)))
                .filter(|(_, dist)| *dist <= HIT_PX)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((id, _)) = hit {
                if let Some(cb) = on_select {
                    cb.run(id);
                }
            } else if let (Some(cb), Some(at)) = (on_pick, pose.pick(x, y)) {
                cb.run(click(at));
            }
        }
    };

    let cancel = {
        let drag = drag.clone();
        move |_: web_sys::PointerEvent| {
            drag.borrow_mut().take();
            dragging.set(false);
        }
    };

    let wheel = move |ev: web_sys::WheelEvent| {
        ev.prevent_default();
        let Some((x, y, w, h)) = local(&ev) else { return };
        take_over(&motion, camera);
        let scale = match ev.delta_mode() {
            1 => 40.0,
            2 => 800.0,
            _ => 1.0,
        };
        let factor = (ev.delta_y() * scale * 0.0015).clamp(-1.5, 1.5).exp();
        let Some(range) = camera.range_m.try_get_untracked() else { return };
        let next = (range * factor).clamp(GlobeCamera::MIN_RANGE_M, GlobeCamera::MAX_RANGE_M);
        let applied = next / range;
        // Zoom toward the point under the cursor.
        if let Some(g) = pose_of(camera, w, h).and_then(|p| p.pick(x, y)) {
            camera.target.update(|t| {
                let dlon = math::wrap_deg(t.lon_deg - g.lon_deg);
                *t = clamp_point(GeoPoint {
                    lat_deg: g.lat_deg + (t.lat_deg - g.lat_deg) * applied,
                    lon_deg: g.lon_deg + dlon * applied,
                });
            });
        }
        camera.range_m.set(next);
    };

    let cursor = move || {
        if crosshair.get() {
            "crosshair"
        } else if dragging.get() {
            "grabbing"
        } else {
            "grab"
        }
    };

    view! {
        <div
            node_ref=root
            class=crate::cn!("relative h-full w-full select-none overflow-hidden", class)
            style:cursor=cursor
            style:touch-action="none"
            on:pointerdown=down
            on:pointermove=moved
            on:pointerup=up
            on:pointercancel=cancel
            on:wheel=wheel
            on:contextmenu=|ev: web_sys::MouseEvent| ev.prevent_default()
        >
            <canvas node_ref=canvas class="absolute inset-0 block h-full w-full"></canvas>
            <div node_ref=layer class="pointer-events-none absolute inset-0 overflow-hidden"></div>
            {move || {
                failed
                    .get()
                    .map(|e| {
                        view! {
                            <div class="absolute inset-0 grid place-items-center text-sm text-white/50">
                                {format!("The globe cannot be drawn: {e}")}
                            </div>
                        }
                    })
            }}
        </div>
    }
}

/// What each frame reads.
#[derive(Clone, Copy)]
struct Frame {
    units: Signal<Vec<GlobeUnit>>,
    selected: Signal<Option<String>>,
    camera: GlobeCamera,
    layers: Signal<GlobeLayers>,
    marker: Signal<Option<GlobeMarker>>,
}

fn read_accent(r: &mut Renderer) {
    let Some(window) = web_sys::window() else { return };
    let Some(root) = window.document().and_then(|d| d.document_element()) else {
        return;
    };
    let Ok(Some(style)) = window.get_computed_style(&root) else {
        return;
    };
    let get = |name: &str| {
        style
            .get_property_value(name)
            .ok()
            .and_then(|v| parse_channels(&v))
    };
    if let Some(c) = get("--ac-300") {
        r.accent.ac300 = c;
    }
    if let Some(c) = get("--ac-400") {
        r.accent.ac400 = c;
    }
    if let Some(c) = get("--ac-900") {
        r.accent.ac900 = c;
    }
}

type Tick = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

fn request(tick: &Tick) {
    if let (Some(w), Some(f)) = (web_sys::window(), tick.borrow().as_ref()) {
        let _ = w.request_animation_frame(f.as_ref().unchecked_ref());
    }
}

/// Start drawing; stops itself once `stop` is set.
fn run(
    canvas: web_sys::HtmlCanvasElement,
    layer: web_sys::HtmlElement,
    frame: Frame,
    stop: Arc<AtomicBool>,
    placed: Rc<RefCell<Vec<Placed>>>,
    motion: Rc<RefCell<Motion>>,
    failed: RwSignal<Option<String>>,
) {
    let mut renderer = match Renderer::new(&canvas) {
        Ok(r) => r,
        Err(e) => {
            failed.set(Some(e));
            return;
        }
    };
    let Some(mut overlay) = overlay::Overlay::new(layer) else {
        return;
    };
    let tick: Tick = Rc::default();
    let again = tick.clone();
    let mut n: u32 = 0;
    *tick.borrow_mut() = Some(Closure::new(move |now_ms: f64| {
        if stop.load(Ordering::Relaxed) {
            again.borrow_mut().take();
            return;
        }
        // Twice a second, follow the accent colour.
        if n.is_multiple_of(30) {
            read_accent(&mut renderer);
        }
        n = n.wrapping_add(1);

        let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()).max(1.0);
        let (cw, ch) = (f64::from(canvas.client_width()), f64::from(canvas.client_height()));
        if cw >= 1.0 && ch >= 1.0 {
            let (pw, ph) = ((cw * dpr).round() as u32, (ch * dpr).round() as u32);
            if canvas.width() != pw || canvas.height() != ph {
                canvas.set_width(pw);
                canvas.set_height(ph);
            }
            let shown = frame
                .camera
                .view()
                .map(|goal| motion.borrow_mut().advance(goal, now_ms, GlobeCamera::MAX_RANGE_M));
            let pose = shown.map(|v| Pose::new(v.target, v.range_m, v.heading_deg, v.tilt_deg, cw, ch));
            let (Some(pose), Some(layers), Some(sel), Some(mk)) = (
                pose,
                frame.layers.try_get_untracked(),
                frame.selected.try_get_untracked(),
                frame.marker.try_get_untracked(),
            ) else {
                again.borrow_mut().take();
                return;
            };
            let done = frame.units.try_with_untracked(|units| {
                let spots = renderer.frame(&pose, pw as i32, ph as i32, dpr, units, layers);
                overlay.sync(&pose, units, &spots, sel.as_deref(), layers.labels, mk.as_ref());
                *placed.borrow_mut() = spots;
            });
            if done.is_none() {
                again.borrow_mut().take();
                return;
            }
        }
        request(&again);
    }));
    request(&tick);
}

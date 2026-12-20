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
//! It is drawn again only when something it shows has changed. It is often
//! open beside a simulator that wants all of the graphics card, and
//! everything translucent over it has to be redone with it.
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
mod routes;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use camera::Pose;
use flight::{Motion, View};
use render::{Accent, Placed, Renderer, parse_channels};
pub use routes::{GlobeRoute, RoutePoint};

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
    /// First label line, e.g. a callsign. Without one there is no label.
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

/// A click on the globe, and what was under the pointer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobeClick {
    /// The unit clicked on, by its id.
    pub unit: Option<String>,
    /// The mark on a route clicked on, by the id of its point, if no unit
    /// was.
    pub mark: Option<String>,
    /// The point on the Earth; `None` beside it.
    pub at: Option<GeoPoint>,
    /// The pixel within the globe's element, for placing a menu.
    pub x: f64,
    pub y: f64,
    pub shift: bool,
    pub alt: bool,
}

/// Several units picked at once.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlobePick {
    pub units: Vec<String>,
    /// Shift was held: add them to those picked already.
    pub add: bool,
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
/// - Middle-drag, or left-drag with Space held, turns the globe. So does a
///   plain left-drag unless `boxing`, when it draws a box and calls `on_box`
///   with the units inside.
/// - The wheel zooms; right- or ctrl-drag turns the heading and tilts.
/// - A click calls `on_click` and a right-click `on_context`, on a unit, the
///   Earth or neither, unless the pointer dragged.
/// - A double click on a unit calls `on_double` with it and then every other
///   unit in view.
/// - `on_hover` follows the unit under the pointer, and `on_hover_mark` the
///   mark on a route.
#[component]
pub fn Globe(
    #[prop(into)] units: Signal<Vec<GlobeUnit>>,
    #[prop(into, optional)] selected: Signal<Vec<String>>,
    /// Drawn highlighted. Not only what `on_hover` reports: a list beside the
    /// globe can point a unit out as well.
    #[prop(into, optional)]
    hovered: Signal<Option<String>>,
    #[prop(optional)] on_click: Option<Callback<GlobeClick>>,
    #[prop(optional)] on_context: Option<Callback<GlobeClick>>,
    #[prop(optional)] on_double: Option<Callback<Vec<String>>>,
    #[prop(optional)] on_hover: Option<Callback<Option<String>>>,
    #[prop(optional)] on_hover_mark: Option<Callback<Option<String>>>,
    #[prop(optional)] on_box: Option<Callback<GlobePick>>,
    /// A left-drag draws a box.
    #[prop(into, optional)]
    boxing: Signal<bool>,
    #[prop(optional)] camera: Option<GlobeCamera>,
    #[prop(into, optional)] layers: Signal<GlobeLayers>,
    #[prop(into, optional)] marker: Signal<Option<GlobeMarker>>,
    /// Where units are to go.
    #[prop(into, optional)]
    routes: Signal<Vec<GlobeRoute>>,
    /// The mark on them that is picked, by the id of its point.
    #[prop(into, optional)]
    picked_mark: Signal<Option<String>>,
    /// Show a crosshair cursor, e.g. while placing.
    #[prop(into, optional)]
    crosshair: Signal<bool>,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    globe_view(Props {
        units,
        selected,
        hovered,
        on_click,
        on_context,
        on_double,
        on_hover,
        on_hover_mark,
        on_box,
        boxing,
        camera: camera.unwrap_or_default(),
        layers,
        marker,
        routes,
        picked_mark,
        crosshair,
        class,
    })
}

struct Props {
    units: Signal<Vec<GlobeUnit>>,
    selected: Signal<Vec<String>>,
    hovered: Signal<Option<String>>,
    on_click: Option<Callback<GlobeClick>>,
    on_context: Option<Callback<GlobeClick>>,
    on_double: Option<Callback<Vec<String>>>,
    on_hover: Option<Callback<Option<String>>>,
    on_hover_mark: Option<Callback<Option<String>>>,
    on_box: Option<Callback<GlobePick>>,
    boxing: Signal<bool>,
    camera: GlobeCamera,
    layers: Signal<GlobeLayers>,
    marker: Signal<Option<GlobeMarker>>,
    routes: Signal<Vec<GlobeRoute>>,
    picked_mark: Signal<Option<String>>,
    crosshair: Signal<bool>,
    class: String,
}

/// A pointer held down on the globe.
#[derive(Debug, Clone, Copy)]
struct Drag {
    pointer: i32,
    does: Does,
    button: i16,
    start: (f64, f64),
    last: (f64, f64),
    moved: bool,
}

/// What moving a held pointer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Pan,
    /// Turn heading and tilt.
    Orbit,
    Box,
}

/// Where everything that can be pointed at was last drawn.
#[derive(Debug, Default)]
struct Drawn {
    units: Vec<Placed>,
    /// The marks on routes that have an id.
    marks: Vec<Placed>,
}

impl Drawn {
    /// The unit at a pixel, or the mark if there is none.
    fn at(&self, x: f64, y: f64) -> Under {
        let unit = hit(&self.units, x, y, HIT_PX);
        let mark = if unit.is_none() { hit(&self.marks, x, y, MARK_HIT_PX) } else { None };
        Under { unit, mark }
    }
}

/// What is at a pixel: no more than one of the two.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Under {
    unit: Option<String>,
    mark: Option<String>,
}

/// The pointer over the globe, and what was last reported under it.
#[derive(Debug, Default)]
struct Hover {
    at: Option<(f64, f64)>,
    under: Under,
}

/// Whom to tell what is under the pointer.
#[derive(Clone, Copy)]
struct OnHover {
    unit: Option<Callback<Option<String>>>,
    mark: Option<Callback<Option<String>>>,
}

/// Follow what is under the pointer, reporting only changes.
fn follow_pointer(hover: &RefCell<Hover>, drawn: &Drawn, on_hover: OnHover) {
    let (before, now) = {
        let mut hover = hover.borrow_mut();
        let now = hover.at.map(|(x, y)| drawn.at(x, y)).unwrap_or_default();
        (std::mem::replace(&mut hover.under, now.clone()), now)
    };
    if let Some(cb) = on_hover.unit.filter(|_| now.unit != before.unit) {
        cb.try_run(now.unit);
    }
    if let Some(cb) = on_hover.mark.filter(|_| now.mark != before.mark) {
        cb.try_run(now.mark);
    }
}

/// What was drawn nearest to a pixel, within `reach_px` of it. Of several in
/// one place it is the last, which is on top.
fn hit(placed: &[Placed], x: f64, y: f64, reach_px: f64) -> Option<String> {
    placed
        .iter()
        .rev()
        .map(|p| (p, (p.x - x).hypot(p.y - y)))
        .filter(|(_, dist)| *dist <= reach_px)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p.id.clone())
}

/// The units whose symbols are between two corners.
fn within(placed: &[Placed], a: (f64, f64), b: (f64, f64)) -> Vec<String> {
    let inside = |v: f64, p: f64, q: f64| v >= p.min(q) && v <= p.max(q);
    placed
        .iter()
        .filter(|p| inside(p.x, a.0, b.0) && inside(p.y, a.1, b.1))
        .map(|p| p.id.clone())
        .collect()
}

/// Whether a key press belongs to a field being typed in.
fn is_typing(ev: &web_sys::KeyboardEvent) -> bool {
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|e| matches!(e.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"))
}

/// Below this many pixels of travel a press is a click.
const CLICK_SLOP_PX: f64 = 4.0;
/// How close to a unit's symbol a click selects it.
const HIT_PX: f64 = 16.0;
/// And to a mark on a route.
const MARK_HIT_PX: f64 = 12.0;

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
        hovered,
        on_click,
        on_context,
        on_double,
        on_hover,
        on_hover_mark,
        on_box,
        boxing,
        camera,
        layers,
        marker,
        routes,
        picked_mark,
        crosshair,
        class,
    } = p;
    let over_mark = RwSignal::new(false);
    let on_hover = OnHover {
        unit: on_hover,
        mark: Some(Callback::new(move |mark: Option<String>| {
            over_mark.set(mark.is_some());
            if let Some(cb) = on_hover_mark {
                cb.run(mark);
            }
        })),
    };
    let root: NodeRef<leptos::html::Div> = NodeRef::new();
    let canvas: NodeRef<leptos::html::Canvas> = NodeRef::new();
    let layer: NodeRef<leptos::html::Div> = NodeRef::new();
    let stop = Arc::new(AtomicBool::new(false));
    let drawn: Rc<RefCell<Drawn>> = Rc::default();
    let failed = RwSignal::new(None::<String>);
    let dragging = RwSignal::new(None::<Does>);
    let motion: Rc<RefCell<Motion>> = Rc::default();
    let hover: Rc<RefCell<Hover>> = Rc::default();
    // The box being drawn, as two corners.
    let corners = RwSignal::new(None::<((f64, f64), (f64, f64))>);
    let space = RwSignal::new(false);

    {
        let stop = stop.clone();
        on_cleanup(move || stop.store(true, Ordering::Relaxed));
    }

    let changed = Rc::new(Cell::new(true));
    {
        let changed = changed.clone();
        Effect::new(move |before: Option<Contents>| {
            let now = Contents {
                units: units.get(),
                selected: selected.get(),
                hovered: hovered.get(),
                layers: layers.get(),
                marker: marker.get(),
                routes: routes.get(),
                picked_mark: picked_mark.get(),
            };
            // The same again is sent many times a second.
            if before.as_ref() != Some(&now) {
                changed.set(true);
            }
            now
        });
    }

    {
        let drawn = drawn.clone();
        let motion = motion.clone();
        let hover = hover.clone();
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
                    hovered,
                    on_hover,
                    camera,
                    layers,
                    marker,
                    routes,
                    picked_mark,
                    failed,
                },
                changed.clone(),
                stop.clone(),
                drawn.clone(),
                hover.clone(),
                motion.clone(),
            );
            true
        });
    }

    // Space turns a left-drag into a pan. Over the globe it must not also
    // press whichever button was clicked last.
    let over = RwSignal::new(false);
    let held = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == " " && over.get_untracked() && !is_typing(&ev) {
            ev.prevent_default();
            space.set(true);
        }
    });
    let released = window_event_listener(leptos::ev::keyup, move |ev| {
        if ev.key() == " " {
            space.set(false);
        }
    });
    let left = window_event_listener(leptos::ev::blur, move |_| space.set(false));
    on_cleanup(move || {
        held.remove();
        released.remove();
        left.remove();
    });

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
            let does = match button {
                1 => Does::Pan,
                2 => Does::Orbit,
                0 if space.get_untracked() => Does::Pan,
                0 if ev.ctrl_key() => Does::Orbit,
                0 if boxing.get_untracked() => Does::Box,
                0 => Does::Pan,
                _ => return,
            };
            // One at a time: a second button does not interrupt a drag.
            if drag.borrow().is_some() {
                return;
            }
            if does != Does::Box {
                take_over(&motion, camera);
            }
            if let Some(el) = root.get_untracked() {
                let _ = el.set_pointer_capture(ev.pointer_id());
            }
            *drag.borrow_mut() = Some(Drag {
                pointer: ev.pointer_id(),
                does,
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
        let hover = hover.clone();
        move |ev: web_sys::PointerEvent| {
            let Some((x, y, w, h)) = local(&ev) else { return };
            hover.borrow_mut().at = drag.borrow().is_none_or(|d| !d.moved).then_some((x, y));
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
                dragging.set(Some(d.does));
            }
            if d.does == Does::Box {
                corners.set(Some((d.start, (x, y))));
                return;
            }
            take_over(&motion, camera);
            let (dx, dy) = (x - d.last.0, y - d.last.1);
            let last = d.last;
            d.last = (x, y);
            if d.does == Does::Orbit {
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
        let drawn = drawn.clone();
        move |ev: web_sys::PointerEvent| {
            if drag.borrow().is_none_or(|d| d.button != ev.button()) {
                return;
            }
            let Some(d) = drag.borrow_mut().take() else { return };
            if let Some(el) = root.get_untracked() {
                let _ = el.release_pointer_capture(d.pointer);
            }
            dragging.set(None);
            corners.set(None);
            let Some((x, y, w, h)) = local(&ev) else { return };
            if d.moved {
                if let (Does::Box, Some(cb)) = (d.does, on_box) {
                    let units = within(&drawn.borrow().units, d.start, (x, y));
                    cb.run(GlobePick {
                        units,
                        add: ev.shift_key(),
                    });
                }
                return;
            }
            let Some(cb) = (match d.button {
                0 => on_click,
                2 => on_context,
                _ => None,
            }) else {
                return;
            };
            let Under { unit, mark } = drawn.borrow().at(x, y);
            cb.run(GlobeClick {
                unit,
                mark,
                at: pose_of(camera, w, h).and_then(|pose| pose.pick(x, y)),
                x,
                y,
                shift: ev.shift_key(),
                alt: ev.alt_key(),
            });
        }
    };

    let double = {
        let drawn = drawn.clone();
        move |ev: web_sys::MouseEvent| {
            let (Some(cb), Some((x, y, w, h))) = (on_double, local(&ev)) else { return };
            let units = {
                let placed = &drawn.borrow().units;
                let Some(unit) = hit(placed, x, y, HIT_PX) else { return };
                let mut units = within(placed, (0.0, 0.0), (w, h));
                units.retain(|id| *id != unit);
                units.insert(0, unit);
                units
            };
            cb.run(units);
        }
    };

    let leave = {
        let hover = hover.clone();
        move |_: web_sys::PointerEvent| {
            over.set(false);
            hover.borrow_mut().at = None;
            // At once, so that what the pointer went on to has the last word.
            follow_pointer(&hover, &Drawn::default(), on_hover);
        }
    };

    let cancel = {
        let drag = drag.clone();
        move |_: web_sys::PointerEvent| {
            drag.borrow_mut().take();
            dragging.set(None);
            corners.set(None);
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
        match dragging.get() {
            Some(Does::Pan | Does::Orbit) => "grabbing",
            Some(Does::Box) => "crosshair",
            None if space.get() => "grab",
            None if crosshair.get() => "crosshair",
            None if over_mark.get() || hovered.with(Option::is_some) => "pointer",
            None if boxing.get() => "default",
            None => "grab",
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
            on:pointerenter=move |_| over.set(true)
            on:pointerleave=leave
            on:dblclick=double
            // The middle button pans, rather than start the browser's own
            // scrolling.
            on:mousedown=|ev: web_sys::MouseEvent| {
                if ev.button() == 1 {
                    ev.prevent_default();
                }
            }
            on:wheel=wheel
            on:contextmenu=|ev: web_sys::MouseEvent| ev.prevent_default()
        >
            <canvas node_ref=canvas class="absolute inset-0 block h-full w-full"></canvas>
            <div node_ref=layer class="pointer-events-none absolute inset-0 overflow-hidden"></div>
            {move || {
                corners
                    .get()
                    .map(|((ax, ay), (bx, by))| {
                        let style = format!(
                            "left:{}px;top:{}px;width:{}px;height:{}px;",
                            ax.min(bx),
                            ay.min(by),
                            (ax - bx).abs(),
                            (ay - by).abs(),
                        );
                        view! {
                            <div
                                class="pointer-events-none absolute border border-accent-400 bg-accent-400/10"
                                style=style
                            ></div>
                        }
                    })
            }}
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

/// What is on the globe, apart from how it is looked at.
#[derive(PartialEq)]
struct Contents {
    units: Vec<GlobeUnit>,
    selected: Vec<String>,
    hovered: Option<String>,
    layers: GlobeLayers,
    marker: Option<GlobeMarker>,
    routes: Vec<GlobeRoute>,
    picked_mark: Option<String>,
}

/// How the globe was last drawn: with the same again and nothing on it
/// changed, the picture would be the same too.
#[derive(PartialEq)]
struct Look {
    view: View,
    pixels: (u32, u32),
    dpr: f64,
    accent: Accent,
    /// The mark under the pointer, which is drawn larger.
    over: Option<String>,
}

/// What each frame reads.
#[derive(Clone, Copy)]
struct Frame {
    units: Signal<Vec<GlobeUnit>>,
    selected: Signal<Vec<String>>,
    hovered: Signal<Option<String>>,
    on_hover: OnHover,
    camera: GlobeCamera,
    layers: Signal<GlobeLayers>,
    marker: Signal<Option<GlobeMarker>>,
    routes: Signal<Vec<GlobeRoute>>,
    picked_mark: Signal<Option<String>>,
    /// Set if the globe cannot be drawn.
    failed: RwSignal<Option<String>>,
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

/// Start drawing; stops itself once `stop` is set. `changed` is set by
/// whoever changes what is on the globe.
fn run(
    canvas: web_sys::HtmlCanvasElement,
    layer: web_sys::HtmlElement,
    frame: Frame,
    changed: Rc<Cell<bool>>,
    stop: Arc<AtomicBool>,
    drawn: Rc<RefCell<Drawn>>,
    hover: Rc<RefCell<Hover>>,
    motion: Rc<RefCell<Motion>>,
) {
    let mut renderer = match Renderer::new(&canvas) {
        Ok(r) => r,
        Err(e) => {
            frame.failed.set(Some(e));
            return;
        }
    };
    let Some(mut overlay) = overlay::Overlay::new(layer) else {
        return;
    };
    let tick: Tick = Rc::default();
    let again = tick.clone();
    let mut n: u32 = 0;
    let mut last: Option<Look> = None;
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
            let over = hover.borrow().under.mark.clone();
            let look = shown.map(|view| Look {
                view,
                pixels: (pw, ph),
                dpr,
                accent: renderer.accent,
                over: over.clone(),
            });
            if look.is_some() && look == last && !changed.get() {
                // The pointer moves even when nothing else does.
                follow_pointer(&hover, &drawn.borrow(), frame.on_hover);
                request(&again);
                return;
            }
            changed.set(false);
            last = look;
            let pose = shown.map(|v| Pose::new(v.target, v.range_m, v.heading_deg, v.tilt_deg, cw, ch));
            let (Some(pose), Some(layers), Some(sel), Some(hovered), Some(mk), Some(picked)) = (
                pose,
                frame.layers.try_get_untracked(),
                frame.selected.try_get_untracked(),
                frame.hovered.try_get_untracked(),
                frame.marker.try_get_untracked(),
                frame.picked_mark.try_get_untracked(),
            ) else {
                again.borrow_mut().take();
                return;
            };
            let done = frame.units.try_with_untracked(|units| {
                let spots = renderer.frame(&pose, pw as i32, ph as i32, dpr, units, layers);
                let marks = frame.routes.try_with_untracked(|routes| {
                    let shown = overlay::Shown {
                        units,
                        routes,
                        marker: mk.as_ref(),
                        selected: &sel,
                        hovered: hovered.as_deref(),
                        marks: [over.as_deref(), picked.as_deref()],
                        labels: layers.labels,
                    };
                    overlay.sync(&pose, &spots, &shown)
                })?;
                *drawn.borrow_mut() = Drawn { units: spots, marks };
                Some(())
            });
            if done.flatten().is_none() {
                again.borrow_mut().take();
                return;
            }
            // Units move and so does the view, whether or not the pointer
            // does.
            follow_pointer(&hover, &drawn.borrow(), frame.on_hover);
        }
        request(&again);
    }));
    request(&tick);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_is_pointed_at_before_a_mark() {
        let spot = |id: &str, x: f64| Placed {
            id: id.to_owned(),
            x,
            y: 50.0,
        };
        let drawn = Drawn {
            units: vec![spot("1", 100.0)],
            marks: vec![spot("a", 110.0), spot("below", 140.0), spot("b", 140.0)],
        };
        let at = |x: f64| {
            let Under { unit, mark } = drawn.at(x, 50.0);
            (unit.unwrap_or_default(), mark.unwrap_or_default())
        };
        let pair = |unit: &str, mark: &str| (unit.to_owned(), mark.to_owned());
        assert_eq!(at(112.0), pair("1", ""), "nearer to the mark, but the unit is what moves away");
        assert_eq!(at(118.0), pair("", "a"));
        assert_eq!(at(135.0), pair("", "b"), "the one on top");
        assert_eq!(at(170.0), pair("", ""));
    }
}

//! Labels, the selection rings and the placement marker: plain DOM above the
//! canvas, moved every frame by writing transforms directly. Under them the
//! chart and the routes, in SVG.

use std::collections::{BTreeMap, BTreeSet};

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement};

use super::basetile::Place;
use super::camera::Pose;
use super::charts::{self, Charts};
use super::grid::{self, Edge, GridLine};
use super::labels::{
    MAIN_LINE_PX, Put, Rect, SUB_LINE_PX, SYMBOL_HALF_PX, Spot, Want, layout, text_width,
};
use super::render::Placed;
use super::routes::{self, MARK_HALF_PX, Mark, Routes};
use super::{GeoPoint, GlobeMarker, GlobeRoute, GlobeShape, GlobeSymbol, GlobeUnit};

const LABEL_STYLE: &str = "position:absolute;left:0;top:0;pointer-events:none;will-change:transform;\
font-family:'JetBrains Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:11px;\
line-height:1.25;color:#f1f6f4;text-shadow:0 1px 3px #000,0 0 2px #000;white-space:nowrap";
const SUB_STYLE: &str = "display:block;color:#a9bdb5;font-size:10px";
const RING_STYLE: &str = "position:absolute;left:0;top:0;width:38px;height:38px;margin:-19px 0 0 -19px;\
border-radius:50%;border:1.5px solid rgb(var(--ac-400));box-shadow:0 0 0 4px rgb(var(--ac-400) / .15);\
pointer-events:none;will-change:transform;display:none";
/// Of places, which are less than units.
const PLACE_STYLE: &str = "position:absolute;left:0;top:0;pointer-events:none;will-change:transform;\
font-family:'JetBrains Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:11px;\
line-height:1.25;color:rgb(226 233 230 / .72);text-shadow:0 1px 3px #000,0 0 2px #000;white-space:nowrap";
/// Of the graticule, at the edges.
const GRID_STYLE: &str = "position:absolute;left:0;top:0;pointer-events:none;will-change:transform;\
font-family:'JetBrains Mono',ui-monospace,monospace;font-size:10px;line-height:1.2;\
color:rgb(var(--ac-300) / .75);text-shadow:0 1px 2px #000,0 0 2px #000;white-space:nowrap;display:none";
const GRID_FONT_PX: f64 = 10.0;
/// No more than this many of each kind are named in one view.
const MOST_SYMBOLS: usize = 150;
const MOST_SHAPES: usize = 60;
const MOST_PLACES: usize = 100;
const HOVER_STYLE: &str = "position:absolute;left:0;top:0;width:46px;height:46px;margin:-23px 0 0 -23px;\
border-radius:50%;border:1.5px solid rgb(255 255 255 / .85);background:rgb(255 255 255 / .08);\
pointer-events:none;will-change:transform;display:none";

/// What is to be seen, and which units stand out from the rest.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub units: &'a [GlobeUnit],
    pub routes: &'a [GlobeRoute],
    pub marker: Option<&'a GlobeMarker>,
    pub selected: &'a [String],
    pub hovered: Option<&'a str>,
    /// The marks that stand out, by the ids of their points: the one under
    /// the pointer, and the one picked.
    pub marks: [Option<&'a str>; 2],
    pub labels: bool,
    pub shapes: &'a [GlobeShape],
    pub symbols: &'a [GlobeSymbol],
    /// Places to name, the more important first.
    pub places: &'a [Place],
    pub measured: Option<(GeoPoint, GeoPoint)>,
    pub grid: &'a [GridLine],
    pub grid_step: f64,
    /// Left, top, right and bottom: how far in the edges are covered.
    pub insets: [f64; 4],
}

fn el(doc: &Document, tag: &str, style: &str) -> Option<HtmlElement> {
    let e = doc.create_element(tag).ok()?.dyn_into::<HtmlElement>().ok()?;
    let _ = e.set_attribute("style", style);
    Some(e)
}

fn place(e: &HtmlElement, x: f64, y: f64) {
    let _ = e
        .style()
        .set_property("transform", &format!("translate3d({x:.1}px,{y:.1}px,0)"));
}

fn show(e: &HtmlElement, on: bool) {
    let _ = e.style().set_property("display", if on { "block" } else { "none" });
}

fn show_at(e: &HtmlElement, spot: Option<(f64, f64)>) {
    show(e, spot.is_some());
    if let Some((x, y)) = spot {
        place(e, x, y);
    }
}

struct Label {
    root: HtmlElement,
    main: HtmlElement,
    sub: HtmlElement,
    text: (String, Option<String>),
    /// Estimated sizes: both lines, and the first alone.
    w_full: f64,
    h_full: f64,
    w_short: f64,
    /// Where it was put last frame.
    spot: Option<Spot>,
    short: bool,
    /// The text changed: the sub line's display needs setting.
    dirty: bool,
    /// Set on it, if not the style's own.
    color: Option<String>,
}

/// What a label is for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    Unit(String),
    /// A mark on a route, by the numbers of both.
    Mark(usize, usize),
    Shape(String),
    Symbol(String),
    /// By its name and where it is, to a few metres.
    Place(String, i64, i64),
}

impl Named {
    fn style(&self) -> &'static str {
        match self {
            Named::Place(..) => PLACE_STYLE,
            _ => LABEL_STYLE,
        }
    }
}

pub struct Overlay {
    doc: Document,
    root: HtmlElement,
    routes: Option<Routes>,
    labels: BTreeMap<Named, Label>,
    /// One for each selected unit on screen, kept for the next selection.
    rings: Vec<HtmlElement>,
    hover: Option<HtmlElement>,
    marker: Option<Marker>,
    charts: Option<Charts>,
    /// At the edges, kept for the next ones.
    grid: Vec<(HtmlElement, String)>,
}

struct Marker {
    root: HtmlElement,
    tick: HtmlElement,
    main: HtmlElement,
    sub: HtmlElement,
}

impl Overlay {
    pub fn new(root: HtmlElement) -> Option<Self> {
        let doc = web_sys::window()?.document()?;
        // First, so that everything else is above them.
        let charts = Charts::new(doc.clone(), &root);
        let routes = Routes::new(doc.clone(), &root);
        let hover = el(&doc, "div", HOVER_STYLE);
        if let Some(h) = &hover {
            let _ = root.append_child(h);
        }
        Some(Self {
            doc,
            root,
            routes,
            labels: BTreeMap::new(),
            rings: Vec::new(),
            hover,
            marker: None,
            charts,
            grid: Vec::new(),
        })
    }

    fn label(&mut self, of: &Named, main: &str, sub: Option<&str>) -> Option<&Label> {
        self.label_in(of, main, sub, None)
    }

    /// A label, in a colour of its own if `color`.
    fn label_in(&mut self, of: &Named, main: &str, sub: Option<&str>, color: Option<&str>) -> Option<&Label> {
        if !self.labels.contains_key(of) {
            let root = el(&self.doc, "div", of.style())?;
            let main = el(&self.doc, "span", "display:block")?;
            let sub = el(&self.doc, "span", SUB_STYLE)?;
            let _ = root.append_child(&main);
            let _ = root.append_child(&sub);
            let _ = self.root.append_child(&root);
            self.labels.insert(
                of.clone(),
                Label {
                    root,
                    main,
                    sub,
                    text: (String::new(), Some(String::new())),
                    w_full: 0.0,
                    h_full: 0.0,
                    w_short: 0.0,
                    spot: None,
                    short: false,
                    dirty: true,
                    color: None,
                },
            );
        }
        let label = self.labels.get_mut(of)?;
        if label.color.as_deref() != color {
            let _ = label.root.style().set_property("color", color.unwrap_or(""));
            label.color = color.map(str::to_owned);
        }
        if label.text.0 != main || label.text.1.as_deref() != sub {
            let text = (main.to_owned(), sub.map(str::to_owned));
            label.main.set_text_content(Some(&text.0));
            label.sub.set_text_content(text.1.as_deref());
            label.w_short = text_width(&text.0, 11.0);
            let w_sub = text.1.as_deref().map_or(0.0, |s| text_width(s, 10.0));
            label.w_full = label.w_short.max(w_sub);
            label.h_full = MAIN_LINE_PX + if text.1.is_some() { SUB_LINE_PX } else { 0.0 };
            label.dirty = true;
            label.text = text;
        }
        Some(label)
    }

    /// Bring the overlay up to date with this frame. Returns the marks on
    /// routes that can be clicked, as the units are placed.
    pub fn sync(&mut self, pose: &Pose, placed: &[Placed], shown: &Shown<'_>) -> Vec<Placed> {
        let at: BTreeMap<&str, (f64, f64)> =
            placed.iter().map(|p| (p.id.as_str(), (p.x, p.y))).collect();

        let mut obstacles: Vec<Rect> = placed
            .iter()
            .map(|p| Rect::around(p.x, p.y, SYMBOL_HALF_PX))
            .collect();
        let chart = match self.charts.as_mut() {
            Some(c) => c.sync(pose, shown.shapes, shown.symbols, shown.places, shown.measured),
            None => charts::Drawn::default(),
        };
        obstacles.extend(chart.symbols.iter().map(|s| Rect::around(s.x, s.y, charts::SYMBOL_HALF_PX)));
        obstacles.extend(chart.places.iter().map(|s| Rect::around(s.x, s.y, charts::PLACE_HALF_PX)));
        obstacles.extend(chart.measure.map(|[x0, y0, x1, y1]| Rect { x0, y0, x1, y1 }));
        obstacles.extend(self.sync_grid(pose, shown));
        obstacles.extend(self.sync_marker(pose, shown.marker));
        let marks = self.routes.as_mut().map(|r| r.sync(pose, shown.routes, shown.marks)).unwrap_or_default();
        obstacles.extend(marks.iter().map(|m| Rect::around(m.x, m.y, MARK_HALF_PX)));
        obstacles.extend(marks.iter().flat_map(|m| &m.line).map(|(x, y)| Rect::around(*x, *y, 0.5)));

        // Who gets a label first: the unit pointed at, those selected, this
        // viewer's own, the marks on routes, the units already showing one
        // (so labels do not flicker), then the rest. The first gets one even
        // where there is no room, and so does a unit selected alone.
        let alone = shown.selected.len() == 1;
        let mut order: Vec<(u8, Named, (f64, f64))> = Vec::new();
        let mut live: BTreeSet<Named> = BTreeSet::new();
        // One without a label is named by another's.
        for unit in shown.units.iter().filter(|unit| !unit.label.is_empty()) {
            let name = Named::Unit(unit.id.clone());
            let had_one = match self.label(&name, &unit.label, unit.sub.as_deref()) {
                Some(label) => label.spot.is_some(),
                None => continue,
            };
            live.insert(name.clone());
            let Some(&spot) = at.get(unit.id.as_str()) else {
                continue;
            };
            let selected = shown.selected.contains(&unit.id);
            let rank = if shown.hovered == Some(unit.id.as_str()) || (selected && alone) {
                0
            } else if selected {
                1
            } else if unit.own {
                2
            } else if had_one {
                4
            } else {
                5
            };
            order.push((rank, name, spot));
        }
        for mark in &marks {
            let (route, point) = mark.index;
            let name = Named::Mark(route, point);
            let text = shown.routes[route].points[point].mark.as_deref().unwrap_or_default();
            if !text.is_empty() && self.label(&name, text, None).is_some() {
                live.insert(name.clone());
                order.push((3, name, (mark.x, mark.y)));
            }
        }
        // Then what is charted: navaids, airspace and places, each named
        // again first where it was named before.
        let mut charted = |rank: u8, name: Named, text: (&str, Option<&str>, Option<&str>), (x, y): (f64, f64)| {
            let had_one = match self.label_in(&name, text.0, text.1, text.2) {
                Some(label) => label.spot.is_some(),
                None => return,
            };
            live.insert(name.clone());
            order.push((rank + u8::from(!had_one), name, (x, y)));
        };
        for s in chart.symbols.iter().take(MOST_SYMBOLS) {
            let sym = &shown.symbols[s.index];
            if !sym.label.is_empty() {
                let text = (sym.label.as_str(), sym.sub.as_deref(), Some(sym.color.as_str()));
                charted(6, Named::Symbol(sym.id.clone()), text, (s.x, s.y));
            }
        }
        for s in chart.shapes.iter().take(MOST_SHAPES) {
            let shape = &shown.shapes[s.index];
            if !shape.label.is_empty() {
                let text = (shape.label.as_str(), shape.sub.as_deref(), Some(shape.color.as_str()));
                charted(8, Named::Shape(shape.id.clone()), text, (s.x, s.y));
            }
        }
        for s in chart.places.iter().take(MOST_PLACES) {
            let p = &shown.places[s.index];
            let key = |deg: f64| (deg * 1e4).round() as i64;
            let name = Named::Place(p.name.clone(), key(p.lat_deg), key(p.lon_deg));
            charted(10, name, (p.name.as_str(), None, None), (s.x, s.y));
        }
        if !shown.labels {
            order.clear();
        }
        order.sort_by_key(|(rank, _, _)| *rank);

        let wants: Vec<Want> = order
            .iter()
            .filter_map(|(rank, name, (x, y))| {
                let l = self.labels.get(name)?;
                Some(Want {
                    x: *x,
                    y: *y,
                    w_full: l.w_full,
                    h_full: l.h_full,
                    w_short: l.w_short,
                    always: *rank == 0,
                    prefer: l.spot,
                })
            })
            .collect();
        let puts = layout(&wants, &obstacles, pose.width, pose.height);
        let mut put_of: BTreeMap<&Named, (Put, f64, f64)> = BTreeMap::new();
        for ((_, name, (x, y)), put) in order.iter().zip(puts) {
            if let Some(put) = put {
                put_of.insert(name, (put, *x, *y));
            }
        }

        for (name, label) in &mut self.labels {
            let Some(&(put, x, y)) = put_of.get(name) else {
                label.spot = None;
                show(&label.root, false);
                continue;
            };
            show(&label.root, true);
            let (w, h) = if put.short {
                (label.w_short, MAIN_LINE_PX)
            } else {
                (label.w_full, label.h_full)
            };
            let r = put.spot.rect(x, y, w, h);
            let left = put.spot.leftward();
            // Leftward labels are pinned by their right edge, so a wrong
            // width estimate never pushes them onto the symbol.
            let ax = if left { r.x1 } else { r.x0 };
            let shift = if left { " translateX(-100%)" } else { "" };
            let _ = label.root.style().set_property(
                "transform",
                &format!("translate3d({ax:.1}px,{:.1}px,0){shift}", r.y0),
            );
            if label.spot.is_none_or(|s| s.leftward() != left) {
                let _ = label
                    .root
                    .style()
                    .set_property("text-align", if left { "right" } else { "left" });
            }
            if label.dirty || label.spot.is_none() || label.short != put.short {
                show(&label.sub, !put.short && label.text.1.is_some());
                label.short = put.short;
                label.dirty = false;
            }
            label.spot = Some(put.spot);
        }

        self.labels.retain(|name, l| {
            let keep = live.contains(name);
            if !keep {
                l.root.remove();
            }
            keep
        });

        let spots: Vec<(f64, f64)> =
            shown.selected.iter().filter_map(|id| at.get(id.as_str()).copied()).collect();
        while self.rings.len() < spots.len() {
            let Some(ring) = el(&self.doc, "div", RING_STYLE) else {
                break;
            };
            let _ = self.root.append_child(&ring);
            self.rings.push(ring);
        }
        for (i, ring) in self.rings.iter().enumerate() {
            show_at(ring, spots.get(i).copied());
        }
        if let Some(ring) = &self.hover {
            show_at(ring, shown.hovered.and_then(|id| at.get(id).copied()));
        }
        let placed = |mark: Mark| {
            Some(Placed {
                id: mark.id?,
                x: mark.x,
                y: mark.y,
            })
        };
        marks.into_iter().filter_map(placed).collect()
    }

    /// Label the graticule where each line comes in from the edge. Returns
    /// what the labels cover.
    fn sync_grid(&mut self, pose: &Pose, shown: &Shown<'_>) -> Vec<Rect> {
        let [l, t, r, b] = shown.insets;
        let clear = [l + 2.0, t + 2.0, pose.width - r - 2.0, pose.height - b - 2.0];
        let mut wanted: Vec<(Edge, f64, f64, String)> = Vec::new();
        if clear[0] < clear[2] && clear[1] < clear[3] {
            for line in shown.grid {
                let lla: Vec<routes::Lla> =
                    line.points.iter().map(|&(lat, lon)| (lat.to_radians(), lon.to_radians(), 0.0)).collect();
                let seen = routes::spots(pose, &lla);
                if let Some((edge, x, y)) = grid::entry(&seen, line.meridian, clear) {
                    wanted.push((edge, x, y, grid::label(line.value_deg, line.meridian, shown.grid_step)));
                }
            }
        }
        // Two lines can come in at the same place, e.g. in a corner.
        let mut covered: Vec<Rect> = Vec::new();
        let mut shows: Vec<(f64, f64, &'static str, String)> = Vec::new();
        for (edge, x, y, text) in wanted {
            let w = text_width(&text, GRID_FONT_PX);
            let h = GRID_FONT_PX * 1.2;
            let (x0, y0, shift) = match edge {
                Edge::Top => (x - w / 2.0, clear[1] + 2.0, " translateX(-50%)"),
                Edge::Bottom => (x - w / 2.0, clear[3] - h - 2.0, " translateX(-50%)"),
                Edge::Left => (clear[0] + 3.0, y - h / 2.0, ""),
                Edge::Right => (clear[2] - 3.0 - w, y - h / 2.0, ""),
            };
            let rect = Rect {
                x0,
                y0,
                x1: x0 + w,
                y1: y0 + h,
            };
            if covered.iter().any(|c| rect.x0 < c.x1 + 4.0 && c.x0 < rect.x1 + 4.0 && rect.y0 < c.y1 && c.y0 < rect.y1) {
                continue;
            }
            covered.push(rect);
            let ax = if shift.is_empty() { x0 } else { x0 + w / 2.0 };
            shows.push((ax, y0, shift, text));
        }
        while self.grid.len() < shows.len() {
            let Some(e) = el(&self.doc, "div", GRID_STYLE) else { break };
            let _ = self.root.append_child(&e);
            self.grid.push((e, String::new()));
        }
        for (i, (e, text)) in self.grid.iter_mut().enumerate() {
            let Some((x, y, shift, words)) = shows.get(i) else {
                show(e, false);
                continue;
            };
            if text != words {
                e.set_text_content(Some(words));
                *text = words.clone();
            }
            show(e, true);
            let _ = e.style().set_property("transform", &format!("translate3d({x:.1}px,{y:.1}px,0){shift}"));
        }
        covered
    }

    /// Returns what the marker covers, for keeping labels off it.
    fn sync_marker(&mut self, pose: &Pose, marker: Option<&GlobeMarker>) -> Vec<Rect> {
        let Some(m) = marker else {
            if let Some(mk) = &self.marker {
                show(&mk.root, false);
            }
            return Vec::new();
        };
        if self.marker.is_none() {
            let Some(root) = el(
                &self.doc,
                "div",
                "position:absolute;left:0;top:0;width:60px;height:60px;margin:-30px 0 0 -30px;pointer-events:none;will-change:transform",
            ) else {
                return Vec::new();
            };
            let ring = el(
                &self.doc,
                "span",
                "position:absolute;inset:0;border-radius:50%;border:1px dashed currentColor;opacity:.75",
            );
            let dot = el(
                &self.doc,
                "span",
                "position:absolute;left:22px;top:22px;width:16px;height:16px;border-radius:50%;border:2px solid currentColor;box-sizing:border-box;background:color-mix(in srgb, currentColor 25%, transparent)",
            );
            let tick = el(
                &self.doc,
                "span",
                "position:absolute;left:29px;top:-22px;width:2px;height:52px;transform-origin:1px 52px;background:linear-gradient(currentColor,transparent)",
            );
            let text = el(
                &self.doc,
                "span",
                "position:absolute;left:66px;top:12px;white-space:nowrap;font-family:'JetBrains Mono',ui-monospace,monospace;font-size:11px;line-height:1.3;text-shadow:0 1px 3px #000",
            );
            let main = el(&self.doc, "span", "");
            let sub = el(&self.doc, "span", SUB_STYLE.replace("#a9bdb5", "#cfdcd7").as_str());
            let (Some(ring), Some(dot), Some(tick), Some(text), Some(main), Some(sub)) =
                (ring, dot, tick, text, main, sub)
            else {
                return Vec::new();
            };
            let _ = text.append_child(&main);
            let _ = text.append_child(&sub);
            for c in [&ring, &tick, &dot, &text] {
                let _ = root.append_child(c);
            }
            let _ = self.root.append_child(&root);
            self.marker = Some(Marker {
                root,
                tick,
                main,
                sub,
            });
        }
        let Some(mk) = &self.marker else {
            return Vec::new();
        };
        let (lat, lon) = (m.at.lat_deg.to_radians(), m.at.lon_deg.to_radians());
        let p = pose.world(lat, lon, m.alt_m.max(0.0));
        let spot = (!pose.hidden(p)).then(|| pose.project(p)).flatten();
        let Some((x, y)) = spot else {
            show(&mk.root, false);
            return Vec::new();
        };
        show(&mk.root, true);
        place(&mk.root, x, y);
        let _ = mk.root.style().set_property("color", m.side.css());
        mk.main.set_text_content(Some(&format!("NEW · {}", m.label)));
        mk.sub.set_text_content(m.sub.as_deref());
        // The heading as it lies on screen.
        let (fwd, _, _) = pose.axes(lat, lon, m.heading_deg.to_radians(), 0.0, 0.0);
        let ahead = p + fwd * (pose.metres_per_px((p - pose.eye).len()) * 30.0);
        let angle = pose
            .project(ahead)
            .map_or(m.heading_deg, |(ax, ay)| (ax - x).atan2(-(ay - y)).to_degrees());
        let _ = mk
            .tick
            .style()
            .set_property("transform", &format!("rotate({angle:.1}deg)"));
        let title = format!("NEW · {}", m.label);
        let w = text_width(&title, 11.0).max(m.sub.as_deref().map_or(0.0, |s| text_width(s, 10.0)));
        let h = 14.5 + if m.sub.is_some() { 13.0 } else { 0.0 };
        vec![
            Rect::around(x, y, 30.0),
            Rect {
                x0: x + 36.0,
                y0: y - 18.0,
                x1: x + 36.0 + w,
                y1: y - 18.0 + h,
            },
        ]
    }
}

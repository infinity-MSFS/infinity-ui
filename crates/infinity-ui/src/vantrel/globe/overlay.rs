//! Labels, the selection rings and the placement marker: plain DOM above the
//! canvas, moved every frame by writing transforms directly.

use std::collections::{BTreeMap, BTreeSet};

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement};

use super::camera::Pose;
use super::labels::{
    MAIN_LINE_PX, Put, Rect, SUB_LINE_PX, SYMBOL_HALF_PX, Spot, Want, layout, text_width,
};
use super::math::{body_axes, hidden_by_earth, lla_to_ecef};
use super::render::Placed;
use super::routes::{MARK_HALF_PX, Mark, Routes};
use super::{GlobeMarker, GlobeRoute, GlobeUnit};

const LABEL_STYLE: &str = "position:absolute;left:0;top:0;pointer-events:none;will-change:transform;\
font-family:'JetBrains Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:11px;\
line-height:1.25;color:#f1f6f4;text-shadow:0 1px 3px #000,0 0 2px #000;white-space:nowrap";
const SUB_STYLE: &str = "display:block;color:#a9bdb5;font-size:10px";
const RING_STYLE: &str = "position:absolute;left:0;top:0;width:38px;height:38px;margin:-19px 0 0 -19px;\
border-radius:50%;border:1.5px solid rgb(var(--ac-400));box-shadow:0 0 0 4px rgb(var(--ac-400) / .15);\
pointer-events:none;will-change:transform;display:none";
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
}

/// What a label is for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    Unit(String),
    /// A mark on a route, by the numbers of both.
    Mark(usize, usize),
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
        })
    }

    fn label(&mut self, of: &Named, main: &str, sub: Option<&str>) -> Option<&Label> {
        if !self.labels.contains_key(of) {
            let root = el(&self.doc, "div", LABEL_STYLE)?;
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
                },
            );
        }
        let label = self.labels.get_mut(of)?;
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
        let p = lla_to_ecef(lat, lon, m.alt_m.max(0.0));
        let spot = (!hidden_by_earth(pose.eye, p)).then(|| pose.project(p)).flatten();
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
        let (fwd, _, _) = body_axes(lat, lon, m.heading_deg.to_radians(), 0.0, 0.0);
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

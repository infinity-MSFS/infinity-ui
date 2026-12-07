//! Labels, the selection ring and the placement marker: plain DOM above the
//! canvas, moved every frame by writing transforms directly.

use std::collections::BTreeMap;

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement};

use super::camera::Pose;
use super::labels::{
    MAIN_LINE_PX, Put, Rect, SUB_LINE_PX, SYMBOL_HALF_PX, Spot, Want, layout, text_width,
};
use super::math::{body_axes, hidden_by_earth, lla_to_ecef};
use super::render::Placed;
use super::{GlobeMarker, GlobeUnit};

const LABEL_STYLE: &str = "position:absolute;left:0;top:0;pointer-events:none;will-change:transform;\
font-family:'JetBrains Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:11px;\
line-height:1.25;color:#f1f6f4;text-shadow:0 1px 3px #000,0 0 2px #000;white-space:nowrap";
const SUB_STYLE: &str = "display:block;color:#a9bdb5;font-size:10px";
const RING_STYLE: &str = "position:absolute;left:0;top:0;width:38px;height:38px;margin:-19px 0 0 -19px;\
border-radius:50%;border:1.5px solid rgb(var(--ac-400));box-shadow:0 0 0 4px rgb(var(--ac-400) / .15);\
pointer-events:none;will-change:transform;display:none";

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

pub struct Overlay {
    doc: Document,
    root: HtmlElement,
    labels: BTreeMap<String, Label>,
    ring: Option<HtmlElement>,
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
        let ring = el(&doc, "div", RING_STYLE);
        if let Some(r) = &ring {
            let _ = root.append_child(r);
        }
        Some(Self {
            doc,
            root,
            labels: BTreeMap::new(),
            ring,
            marker: None,
        })
    }

    fn label(&mut self, unit: &GlobeUnit) -> Option<&mut Label> {
        if !self.labels.contains_key(&unit.id) {
            let root = el(&self.doc, "div", LABEL_STYLE)?;
            let main = el(&self.doc, "span", "display:block")?;
            let sub = el(&self.doc, "span", SUB_STYLE)?;
            let _ = root.append_child(&main);
            let _ = root.append_child(&sub);
            let _ = self.root.append_child(&root);
            self.labels.insert(
                unit.id.clone(),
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
        let label = self.labels.get_mut(&unit.id)?;
        let text = (unit.label.clone(), unit.sub.clone());
        if label.text != text {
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

    /// Bring the overlay up to date with this frame.
    pub fn sync(
        &mut self,
        pose: &Pose,
        units: &[GlobeUnit],
        placed: &[Placed],
        selected: Option<&str>,
        labels: bool,
        marker: Option<&GlobeMarker>,
    ) {
        let at: BTreeMap<&str, (f64, f64)> =
            placed.iter().map(|p| (p.id.as_str(), (p.x, p.y))).collect();

        let mut obstacles: Vec<Rect> = placed
            .iter()
            .map(|p| Rect::around(p.x, p.y, SYMBOL_HALF_PX))
            .collect();
        obstacles.extend(self.sync_marker(pose, marker));

        // Who gets a label first: the selected unit, this viewer's own,
        // those already showing (so labels do not flicker), then the rest.
        let mut order: Vec<(u8, &GlobeUnit, (f64, f64))> = Vec::new();
        for unit in units {
            if self.label(unit).is_none() {
                continue;
            }
            let Some(&spot) = at.get(unit.id.as_str()) else {
                continue;
            };
            if !labels {
                continue;
            }
            let shown = self.labels.get(&unit.id).is_some_and(|l| l.spot.is_some());
            let rank = if Some(unit.id.as_str()) == selected {
                0
            } else if unit.own {
                1
            } else if shown {
                2
            } else {
                3
            };
            order.push((rank, unit, spot));
        }
        order.sort_by_key(|(rank, _, _)| *rank);

        let wants: Vec<Want> = order
            .iter()
            .filter_map(|(rank, unit, (x, y))| {
                let l = self.labels.get(&unit.id)?;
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
        let mut put_of: BTreeMap<&str, (Put, f64, f64)> = BTreeMap::new();
        for ((_, unit, (x, y)), put) in order.iter().zip(puts) {
            if let Some(put) = put {
                put_of.insert(unit.id.as_str(), (put, *x, *y));
            }
        }

        for (id, label) in &mut self.labels {
            let Some(&(put, x, y)) = put_of.get(id.as_str()) else {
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

        let live: std::collections::BTreeSet<&str> = units.iter().map(|u| u.id.as_str()).collect();
        self.labels.retain(|id, l| {
            let keep = live.contains(id.as_str());
            if !keep {
                l.root.remove();
            }
            keep
        });

        if let Some(ring) = &self.ring {
            match selected.and_then(|s| at.get(s)) {
                Some(&(x, y)) => {
                    show(ring, true);
                    place(ring, x, y);
                }
                None => show(ring, false),
            }
        }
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

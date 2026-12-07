//! Labels, the selection ring and the placement marker: plain DOM above the
//! canvas, moved every frame by writing transforms directly.

use std::collections::BTreeMap;

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement};

use super::camera::Pose;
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

    fn label(&mut self, unit: &GlobeUnit) -> Option<&Label> {
        if !self.labels.contains_key(&unit.id) {
            let root = el(&self.doc, "div", LABEL_STYLE)?;
            let main = el(&self.doc, "span", "")?;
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
                },
            );
        }
        let label = self.labels.get_mut(&unit.id)?;
        let text = (unit.label.clone(), unit.sub.clone());
        if label.text != text {
            label.main.set_text_content(Some(&text.0));
            label.sub.set_text_content(text.1.as_deref());
            show(&label.sub, text.1.is_some());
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
        for unit in units {
            let spot = at.get(unit.id.as_str()).copied();
            let Some(label) = self.label(unit) else {
                continue;
            };
            match spot {
                Some((x, y)) if labels => {
                    show(&label.root, true);
                    place(&label.root, x + 16.0, y - 9.0);
                }
                _ => show(&label.root, false),
            }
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

        self.sync_marker(pose, marker);
    }

    fn sync_marker(&mut self, pose: &Pose, marker: Option<&GlobeMarker>) {
        let Some(m) = marker else {
            if let Some(mk) = &self.marker {
                show(&mk.root, false);
            }
            return;
        };
        if self.marker.is_none() {
            let Some(root) = el(
                &self.doc,
                "div",
                "position:absolute;left:0;top:0;width:60px;height:60px;margin:-30px 0 0 -30px;pointer-events:none;will-change:transform",
            ) else {
                return;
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
                return;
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
        let Some(mk) = &self.marker else { return };
        let (lat, lon) = (m.at.lat_deg.to_radians(), m.at.lon_deg.to_radians());
        let p = lla_to_ecef(lat, lon, m.alt_m.max(0.0));
        let spot = (!hidden_by_earth(pose.eye, p)).then(|| pose.project(p)).flatten();
        let Some((x, y)) = spot else {
            show(&mk.root, false);
            return;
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
    }
}

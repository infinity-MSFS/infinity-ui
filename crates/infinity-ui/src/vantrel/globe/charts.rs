//! What is charted under the units and routes: areas such as airspace,
//! symbols such as navaids, dots for places, and the measuring line. SVG
//! above the canvas, drawn anew every frame; labels are the overlay's.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write;

use web_sys::{Document, Element};

use super::basetile::Place;
use super::camera::Pose;
use super::labels::text_width;
use super::math::{great_circle, inverse, v3};
use super::routes::{Lla, path, spots};
use super::{GeoPoint, GlobeShape, GlobeSymbol, Glyph};

const SVG: &str = "http://www.w3.org/2000/svg";
/// Half a symbol, CSS pixels, for keeping labels off it.
pub const SYMBOL_HALF_PX: f64 = 7.0;
/// And of a place's dot.
pub const PLACE_HALF_PX: f64 = 3.0;
/// Long edges are bent to the Earth this often, in radians: 28 km.
const BEND_RAD: f64 = 0.25 * PI / 180.0;
const MEASURE_FONT_PX: f64 = 11.0;
const NM_M: f64 = 1852.0;

/// Something charted that is on screen: which, and where its label goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub index: usize,
    pub x: f64,
    pub y: f64,
}

/// What a frame put on screen.
#[derive(Debug, Default)]
pub struct Drawn {
    pub shapes: Vec<Spot>,
    pub symbols: Vec<Spot>,
    pub places: Vec<Spot>,
    /// What the measuring line's text covers.
    pub measure: Option<[f64; 4]>,
}

/// A symbol's lines and its solid parts, CSS pixels about its middle.
#[derive(Debug, Default)]
struct Figure {
    outlines: Vec<Vec<(f64, f64)>>,
    solids: Vec<Vec<(f64, f64)>>,
    /// x, y and radius.
    dots: Vec<(f64, f64, f64)>,
}

fn ring(r: f64, n: u32, from_deg: f64) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let a = (from_deg + 360.0 * f64::from(i) / f64::from(n)).to_radians();
            (r * a.cos(), r * a.sin())
        })
        .collect()
}

/// The three blocks on alternate sides of a hexagon of radius `r`, as on a
/// TACAN or VORTAC.
fn lobes(r: f64, depth: f64) -> Vec<Vec<(f64, f64)>> {
    [90.0_f64, 210.0, 330.0]
        .iter()
        .map(|mid| {
            let at = |deg: f64, extra: f64| {
                let (s, c) = deg.to_radians().sin_cos();
                let (ns, nc) = mid.to_radians().sin_cos();
                (r * c + extra * nc, r * s + extra * ns)
            };
            vec![at(mid - 30.0, 0.0), at(mid + 30.0, 0.0), at(mid + 30.0, depth), at(mid - 30.0, depth)]
        })
        .collect()
}

fn figure(glyph: Glyph) -> Figure {
    let centre = (0.0, 0.0, 1.2);
    let square = |h: f64| vec![(-h, -h), (h, -h), (h, h), (-h, h)];
    match glyph {
        Glyph::Dot => Figure {
            dots: vec![(0.0, 0.0, 2.5)],
            ..Figure::default()
        },
        Glyph::Vor => Figure {
            outlines: vec![ring(6.0, 6, 0.0)],
            dots: vec![centre],
            ..Figure::default()
        },
        Glyph::VorDme => Figure {
            outlines: vec![ring(5.0, 6, 0.0), square(6.5)],
            dots: vec![centre],
            ..Figure::default()
        },
        Glyph::Vortac => Figure {
            outlines: vec![ring(5.0, 6, 0.0)],
            solids: lobes(5.0, 3.5),
            dots: vec![centre],
        },
        Glyph::Tacan => {
            let mut outlines = vec![ring(5.0, 6, 0.0)];
            outlines.extend(lobes(5.0, 3.5));
            Figure {
                outlines,
                dots: vec![centre],
                ..Figure::default()
            }
        }
        Glyph::Dme => Figure {
            outlines: vec![square(5.0)],
            dots: vec![centre],
            ..Figure::default()
        },
        Glyph::Ndb => {
            let mut dots: Vec<_> = ring(6.0, 12, 0.0).into_iter().map(|(x, y)| (x, y, 0.8)).collect();
            dots.extend(ring(3.6, 8, 22.5).into_iter().map(|(x, y)| (x, y, 0.7)));
            dots.push((0.0, 0.0, 1.8));
            Figure { dots, ..Figure::default() }
        }
    }
}

const GLYPHS: [Glyph; 7] = [Glyph::Dot, Glyph::Vor, Glyph::VorDme, Glyph::Vortac, Glyph::Tacan, Glyph::Dme, Glyph::Ndb];

fn polygon(d: &mut String, points: &[(f64, f64)], (x, y): (f64, f64)) {
    for (i, (px, py)) in points.iter().enumerate() {
        let _ = write!(d, "{}{:.1} {:.1}", if i == 0 { 'M' } else { 'L' }, x + px, y + py);
    }
    d.push('Z');
}

fn circle(d: &mut String, (x, y): (f64, f64), r: f64) {
    let _ = write!(d, "M{:.1} {:.1}a{r} {r} 0 1 0 {} 0a{r} {r} 0 1 0 -{} 0", x - r, y, 2.0 * r, 2.0 * r);
}

/// A shape's boundary, closed and bent to the Earth, and its middle.
struct Outline {
    line: Vec<Lla>,
    middle: Lla,
}

fn outline(shape: &GlobeShape) -> Outline {
    let pts: Vec<(f64, f64)> =
        shape.points.iter().map(|p| (p.lat_deg.to_radians(), p.lon_deg.to_radians())).collect();
    let mut line: Vec<Lla> = Vec::new();
    for (i, a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        let edge = great_circle(*a, b, BEND_RAD);
        line.extend(edge[..edge.len() - 1].iter().map(|&(lat, lon)| (lat, lon, 0.0)));
    }
    if let Some(first) = line.first().copied() {
        line.push(first);
    }
    // The middle of the points as seen from the Earth's centre.
    let sum = pts.iter().fold(v3(0.0, 0.0, 0.0), |s, &(lat, lon)| {
        let (sl, cl) = f64::sin_cos(lat);
        let (so, co) = f64::sin_cos(lon);
        s + v3(cl * co, cl * so, sl)
    });
    let middle = if sum.len() > 1e-9 {
        let u = sum.norm();
        (u.z.clamp(-1.0, 1.0).asin(), u.y.atan2(u.x), 0.0)
    } else {
        pts.first().map_or((0.0, 0.0, 0.0), |&(lat, lon)| (lat, lon, 0.0))
    };
    Outline { line, middle }
}

/// What the measuring line says: the true bearing there and back, and how
/// far.
pub fn measure_text(from: GeoPoint, to: GeoPoint) -> String {
    let r = |d: f64| d.to_radians();
    let (m, out, last) = inverse(r(from.lat_deg), r(from.lon_deg), r(to.lat_deg), r(to.lon_deg));
    let deg = |a: f64| (a.to_degrees().round() as i64).rem_euclid(360);
    let back = deg(last + PI);
    let amount = |v: f64| {
        if v < 10.0 {
            format!("{v:.2}")
        } else if v < 100.0 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        }
    };
    format!("{:03}°T / {back:03}°T · {} NM · {} km", deg(out), amount(m / NM_M), amount(m / 1000.0))
}

pub struct Charts {
    doc: Document,
    svg: Element,
    /// What `outlines` was worked out from.
    shapes: Vec<GlobeShape>,
    outlines: Vec<Outline>,
    shape_paths: Vec<Element>,
    /// By colour: lines, then solid parts.
    symbol_paths: BTreeMap<String, (Element, Element)>,
    figures: Vec<Figure>,
    places: Element,
    capitals: Element,
    measure: (Element, Element, Element),
}

impl Charts {
    pub fn new(doc: Document, root: &Element) -> Option<Self> {
        let svg = doc.create_element_ns(Some(SVG), "svg").ok()?;
        let _ = svg.set_attribute(
            "style",
            "position:absolute;left:0;top:0;width:100%;height:100%;pointer-events:none;overflow:hidden",
        );
        let _ = root.append_child(&svg);
        let mut charts = Self {
            places: svg.clone(),
            capitals: svg.clone(),
            measure: (svg.clone(), svg.clone(), svg.clone()),
            doc,
            svg,
            shapes: Vec::new(),
            outlines: Vec::new(),
            shape_paths: Vec::new(),
            symbol_paths: BTreeMap::new(),
            figures: GLYPHS.iter().map(|g| figure(*g)).collect(),
        };
        charts.places = charts.element("path", "fill:rgb(232 238 235 / .7)")?;
        charts.capitals =
            charts.element("path", "fill:rgb(0 0 0 / .4);stroke:rgb(232 238 235 / .85);stroke-width:1.5")?;
        charts.measure = (
            charts.element(
                "path",
                "fill:none;stroke:#fff;stroke-width:1.5;stroke-dasharray:6 4;stroke-opacity:.9",
            )?,
            charts.element("path", "fill:#fff;stroke:rgb(0 0 0 / .6);stroke-width:1")?,
            charts.element(
                "text",
                "fill:#fff;font-family:'JetBrains Mono',ui-monospace,monospace;font-size:11px;paint-order:stroke;stroke:rgb(0 0 0 / .85);stroke-width:3px;stroke-linejoin:round",
            )?,
        );
        Some(charts)
    }

    fn element(&self, tag: &str, style: &str) -> Option<Element> {
        let e = self.doc.create_element_ns(Some(SVG), tag).ok()?;
        let _ = e.set_attribute("style", style);
        let _ = self.svg.append_child(&e);
        Some(e)
    }

    /// Bring the chart up to date with this frame.
    pub fn sync(
        &mut self,
        pose: &Pose,
        shapes: &[GlobeShape],
        symbols: &[GlobeSymbol],
        places: &[Place],
        measured: Option<(GeoPoint, GeoPoint)>,
    ) -> Drawn {
        let (w, h) = (pose.width, pose.height);
        let on_screen = |(x, y): (f64, f64)| x >= 0.0 && y >= 0.0 && x <= w && y <= h;
        let mut drawn = Drawn::default();

        if self.shapes != shapes {
            self.outlines = shapes.iter().map(outline).collect();
            self.shapes = shapes.to_vec();
        }
        while self.shape_paths.len() < shapes.len() {
            let Some(e) = self.element("path", "fill:currentColor;fill-opacity:.07;fill-rule:evenodd;stroke:currentColor;stroke-width:1.2;stroke-opacity:.85")
            else {
                break;
            };
            // Under the symbols and the places.
            let _ = self.svg.insert_before(&e, self.svg.first_child().as_ref());
            self.shape_paths.push(e);
        }
        for (i, e) in self.shape_paths.iter().enumerate() {
            let (Some(shape), Some(o)) = (shapes.get(i), self.outlines.get(i)) else {
                let _ = e.set_attribute("d", "");
                continue;
            };
            let seen = spots(pose, &o.line);
            let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for (x, y) in seen.iter().flatten() {
                (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y));
            }
            let visible = x1 >= 0.0 && y1 >= 0.0 && x0 <= w && y0 <= h && (x1 - x0).max(y1 - y0) >= 2.0;
            if !visible {
                let _ = e.set_attribute("d", "");
                continue;
            }
            let whole = seen.iter().all(Option::is_some);
            let mut d = path(seen.into_iter());
            if whole {
                d.push('Z');
            }
            let _ = e.set_attribute("d", &d);
            let _ = e.set_attribute("color", &shape.color);
            let _ = e.set_attribute("stroke-dasharray", if shape.dashed { "6 4" } else { "none" });
            let (lat, lon, alt) = o.middle;
            if let Some(at) = pose.spot(lat, lon, alt).filter(|p| on_screen(*p)) {
                drawn.shapes.push(Spot {
                    index: i,
                    x: at.0,
                    y: at.1,
                });
            }
        }

        let mut by_colour: BTreeMap<&str, (String, String)> = BTreeMap::new();
        for (i, s) in symbols.iter().enumerate() {
            let at = pose.spot(s.at.lat_deg.to_radians(), s.at.lon_deg.to_radians(), 0.0);
            let Some(at) = at.filter(|p| on_screen(*p)) else { continue };
            drawn.symbols.push(Spot {
                index: i,
                x: at.0,
                y: at.1,
            });
            let fig = &self.figures[GLYPHS.iter().position(|g| *g == s.glyph).unwrap_or(0)];
            let (lines, solid) = by_colour.entry(s.color.as_str()).or_default();
            for o in &fig.outlines {
                polygon(lines, o, at);
            }
            for o in &fig.solids {
                polygon(solid, o, at);
            }
            for &(dx, dy, r) in &fig.dots {
                circle(solid, (at.0 + dx, at.1 + dy), r);
            }
        }
        for (colour, (lines, solid)) in &by_colour {
            if !self.symbol_paths.contains_key(*colour) {
                let pair = (
                    self.element("path", "fill:rgb(0 0 0 / .35);stroke:currentColor;stroke-width:1.3"),
                    self.element("path", "fill:currentColor;stroke:none"),
                );
                if let (Some(a), Some(b)) = pair {
                    let _ = a.set_attribute("color", colour);
                    let _ = b.set_attribute("color", colour);
                    self.symbol_paths.insert((*colour).to_owned(), (a, b));
                }
            }
            if let Some((a, b)) = self.symbol_paths.get(*colour) {
                let _ = a.set_attribute("d", lines);
                let _ = b.set_attribute("d", solid);
            }
        }
        for (colour, (a, b)) in &self.symbol_paths {
            if !by_colour.contains_key(colour.as_str()) {
                let _ = a.set_attribute("d", "");
                let _ = b.set_attribute("d", "");
            }
        }

        let (mut dots, mut capitals) = (String::new(), String::new());
        for (i, p) in places.iter().enumerate() {
            let at = pose.spot(p.lat_deg.to_radians(), p.lon_deg.to_radians(), 0.0);
            let Some(at) = at.filter(|p| on_screen(*p)) else { continue };
            if p.capital {
                polygon(&mut capitals, &[(-3.0, -3.0), (3.0, -3.0), (3.0, 3.0), (-3.0, 3.0)], at);
            } else {
                circle(&mut dots, at, 2.0);
            }
            drawn.places.push(Spot {
                index: i,
                x: at.0,
                y: at.1,
            });
        }
        let _ = self.places.set_attribute("d", &dots);
        let _ = self.capitals.set_attribute("d", &capitals);

        let (line, ends, text) = &self.measure;
        let mut shown = false;
        if let Some((a, b)) = measured {
            let r = |g: GeoPoint| (g.lat_deg.to_radians(), g.lon_deg.to_radians());
            let points: Vec<Lla> =
                great_circle(r(a), r(b), BEND_RAD).into_iter().map(|(lat, lon)| (lat, lon, 0.0)).collect();
            let seen = spots(pose, &points);
            let (first, last) = (seen.first().copied().flatten(), seen.last().copied().flatten());
            let _ = line.set_attribute("d", &path(seen.into_iter()));
            let mut d = String::new();
            for end in [first, last].into_iter().flatten() {
                circle(&mut d, end, 3.0);
            }
            let _ = ends.set_attribute("d", &d);
            if let Some((x, y)) = last {
                let words = measure_text(a, b);
                let width = text_width(&words, MEASURE_FONT_PX);
                // Beside the end, kept on screen.
                let tx = (x + 12.0).min(w - width - 4.0).max(4.0);
                let ty = (y - 10.0).clamp(14.0, h - 4.0);
                let _ = text.set_attribute("x", &format!("{tx:.1}"));
                let _ = text.set_attribute("y", &format!("{ty:.1}"));
                text.set_text_content(Some(&words));
                drawn.measure = Some([tx, ty - 11.0, tx + width, ty + 3.0]);
                shown = true;
            }
        } else {
            let _ = line.set_attribute("d", "");
            let _ = ends.set_attribute("d", "");
        }
        if !shown {
            text.set_text_content(None);
        }
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_bearing_both_ways_and_distance() {
        let a = GeoPoint {
            lat_deg: 0.0,
            lon_deg: 0.0,
        };
        let b = GeoPoint {
            lat_deg: 0.0,
            lon_deg: 1.0,
        };
        // A degree of the equator is 60.1 NM.
        assert_eq!(measure_text(a, b), "090°T / 270°T · 60.1 NM · 111 km");
        let north = GeoPoint {
            lat_deg: 0.05,
            lon_deg: 0.0,
        };
        assert_eq!(measure_text(a, north), "000°T / 180°T · 2.99 NM · 5.53 km");
    }

    #[test]
    fn an_outline_is_closed_bent_and_has_a_middle() {
        let shape = GlobeShape {
            points: [(0.0, 0.0), (0.0, 2.0), (2.0, 2.0), (2.0, 0.0)]
                .iter()
                .map(|&(lat_deg, lon_deg)| GeoPoint { lat_deg, lon_deg })
                .collect(),
            ..GlobeShape::default()
        };
        let o = outline(&shape);
        assert_eq!(o.line.first(), o.line.last());
        assert!(o.line.len() > 30, "{}", o.line.len());
        let (lat, lon, _) = o.middle;
        assert!((lat.to_degrees() - 1.0).abs() < 0.01 && (lon.to_degrees() - 1.0).abs() < 0.01);
        assert!(outline(&GlobeShape::default()).line.is_empty());
    }

    #[test]
    fn every_glyph_has_a_figure() {
        for g in GLYPHS {
            let f = figure(g);
            assert!(!f.outlines.is_empty() || !f.dots.is_empty(), "{g:?}");
        }
        assert_eq!(lobes(5.0, 3.0).len(), 3);
    }
}

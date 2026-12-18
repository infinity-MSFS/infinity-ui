//! Lines on the globe: where units are to go. SVG above the canvas, drawn
//! anew every frame.

use web_sys::{Document, Element};

use super::camera::Pose;
use super::math::{V3, hidden_by_earth, lla_to_ecef, ned};
use super::{GeoPoint, Side};

/// A point a [`GlobeRoute`] goes through.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoutePoint {
    pub at: GeoPoint,
    /// Above the WGS-84 ellipsoid.
    pub alt_m: f64,
    /// Drawn as a diamond, with this beside it where there is room.
    pub mark: Option<String>,
    /// What a click on the diamond and the pointer over it are reported as.
    /// It takes neither without one.
    pub id: Option<String>,
}

/// A line through points on the globe, the shortest way from each to the
/// next.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GlobeRoute {
    pub points: Vec<RoutePoint>,
    pub side: Side,
    /// For one that is not settled yet.
    pub dashed: bool,
}

const SVG: &str = "http://www.w3.org/2000/svg";
/// A line is bent to the Earth this often, in radians: 28 km.
const BEND_RAD: f64 = 0.25 * std::f64::consts::PI / 180.0;
/// Half the size of a diamond, CSS pixels.
pub const MARK_HALF_PX: f64 = 5.0;
/// Of one that stands out.
const BIG_MARK_HALF_PX: f64 = 8.0;
/// Its line is kept clear of its label this far out, at points this far
/// apart.
const CLEAR_PX: f64 = 64.0;
const CLEAR_STEP_PX: f64 = 6.0;
/// What is further off the screen than this is not drawn to.
const FAR_OFF_PX: f64 = 1.0e5;

impl RoutePoint {
    fn ecef(&self) -> V3 {
        lla_to_ecef(self.at.lat_deg.to_radians(), self.at.lon_deg.to_radians(), self.alt_m)
    }

    /// Straight up.
    fn up(&self) -> V3 {
        -ned(self.at.lat_deg.to_radians(), self.at.lon_deg.to_radians()).2
    }
}

/// From `a` the shortest way to `b`, which comes last; `a` is left out.
fn leg(a: &RoutePoint, b: &RoutePoint) -> Vec<V3> {
    let (up_a, up_b) = (a.up(), b.up());
    let angle = up_a.cross(up_b).len().atan2(up_a.dot(up_b));
    let steps = (angle / BEND_RAD).ceil().max(1.0) as u32;
    let mut points: Vec<V3> = (1..steps)
        .map(|i| {
            let t = f64::from(i) / f64::from(steps);
            let up = (up_a * ((1.0 - t) * angle).sin() + up_b * (t * angle).sin()).norm();
            lla_to_ecef(up.z.asin(), up.y.atan2(up.x), a.alt_m + (b.alt_m - a.alt_m) * t)
        })
        .collect();
    points.push(b.ecef());
    points
}

fn line(route: &GlobeRoute) -> Vec<V3> {
    let first = route.points.first().map(RoutePoint::ecef);
    first
        .into_iter()
        .chain(route.points.windows(2).flat_map(|ends| leg(&ends[0], &ends[1])))
        .collect()
}

/// An SVG path through points on the screen, broken where there are none.
fn path(points: impl Iterator<Item = Option<(f64, f64)>>) -> String {
    let mut d = String::new();
    let mut drawing = false;
    for point in points {
        if let Some((x, y)) = point {
            d.push_str(&format!("{}{x:.1} {y:.1}", if drawing { 'L' } else { 'M' }));
        }
        drawing = point.is_some();
    }
    d
}

fn diamond((x, y): (f64, f64), r: f64) -> String {
    format!("M{x:.1} {:.1}l{r} {r}l-{r} {r}l-{r} -{r}z", y - r)
}

/// Points along a line from `a` to `b`, where it goes by `mark`.
fn beside(mark: (f64, f64), a: (f64, f64), b: (f64, f64)) -> impl Iterator<Item = (f64, f64)> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy).max(1e-9);
    let (dx, dy) = (dx / length, dy / length);
    let nearest = ((mark.0 - a.0) * dx + (mark.1 - a.1) * dy).clamp(0.0, length);
    let to = (nearest + CLEAR_PX).min(length);
    let steps = std::iter::successors(Some((nearest - CLEAR_PX).max(0.0)), |s| Some(s + CLEAR_STEP_PX));
    steps
        .take_while(move |s| *s <= to)
        .map(move |s| (a.0 + dx * s, a.1 + dy * s))
        .filter(move |p| (p.0 - mark.0).hypot(p.1 - mark.1) <= CLEAR_PX)
}

/// A mark on the screen.
pub struct Mark {
    /// Of its route, and of the point in that.
    pub index: (usize, usize),
    /// The point's.
    pub id: Option<String>,
    pub x: f64,
    pub y: f64,
    /// Where its line is, close by.
    pub line: Vec<(f64, f64)>,
}

pub struct Routes {
    doc: Document,
    svg: Element,
    /// What `lines` was worked out from.
    routes: Vec<GlobeRoute>,
    lines: Vec<Vec<V3>>,
    /// The line and the diamonds of each route, kept for the next ones.
    drawn: Vec<(Element, Element)>,
}

impl Routes {
    pub fn new(doc: Document, root: &Element) -> Option<Self> {
        let svg = doc.create_element_ns(Some(SVG), "svg").ok()?;
        let _ = svg.set_attribute(
            "style",
            "position:absolute;left:0;top:0;width:100%;height:100%;pointer-events:none;overflow:hidden",
        );
        let _ = root.append_child(&svg);
        Some(Self {
            doc,
            svg,
            routes: Vec::new(),
            lines: Vec::new(),
            drawn: Vec::new(),
        })
    }

    fn element(&self, style: &str) -> Option<Element> {
        let e = self.doc.create_element_ns(Some(SVG), "path").ok()?;
        let _ = e.set_attribute("style", style);
        let _ = self.svg.append_child(&e);
        Some(e)
    }

    /// Bring the lines up to date with this frame, with the marks `standing`
    /// out from the rest. Returns the marks that can be seen.
    pub fn sync(&mut self, pose: &Pose, routes: &[GlobeRoute], standing: [Option<&str>; 2]) -> Vec<Mark> {
        if self.routes != routes {
            self.lines = routes.iter().map(line).collect();
            self.routes = routes.to_vec();
        }
        while self.drawn.len() < routes.len() {
            let line = self.element("fill:none;stroke:currentColor;stroke-width:1.5;stroke-opacity:.8");
            let marks = self.element("fill:rgb(0 0 0 / .65);stroke:currentColor;stroke-width:1.5");
            let (Some(line), Some(marks)) = (line, marks) else { break };
            self.drawn.push((line, marks));
        }

        let spot = |p: V3| {
            let seen = (!hidden_by_earth(pose.eye, p)).then(|| pose.project(p)).flatten();
            seen.filter(|(x, y)| x.abs() < FAR_OFF_PX && y.abs() < FAR_OFF_PX)
        };
        let mut all = Vec::new();
        for (i, (line, marks)) in self.drawn.iter().enumerate() {
            let Some(route) = routes.get(i) else {
                let _ = line.set_attribute("d", "");
                let _ = marks.set_attribute("d", "");
                continue;
            };
            let spots: Vec<_> = self.lines[i].iter().map(|p| spot(*p)).collect();
            let mut diamonds = String::new();
            for (j, point) in route.points.iter().enumerate().filter(|(_, p)| p.mark.is_some()) {
                if let Some((x, y)) = spot(point.ecef()) {
                    let big = point.id.is_some() && standing.contains(&point.id.as_deref());
                    diamonds.push_str(&diamond((x, y), if big { BIG_MARK_HALF_PX } else { MARK_HALF_PX }));
                    let ends = spots.windows(2).filter_map(|ends| Some((ends[0]?, ends[1]?)));
                    all.push(Mark {
                        index: (i, j),
                        id: point.id.clone(),
                        x,
                        y,
                        line: ends.flat_map(|(a, b)| beside((x, y), a, b)).collect(),
                    });
                }
            }
            let _ = line.set_attribute("d", &path(spots.into_iter()));
            let _ = line.set_attribute("stroke-dasharray", if route.dashed { "7 5" } else { "none" });
            let _ = marks.set_attribute("d", &diamonds);
            for e in [line, marks] {
                let _ = e.set_attribute("color", route.side.css());
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::super::math::ecef_to_lla;
    use super::*;

    fn point(lat_deg: f64, lon_deg: f64, alt_m: f64) -> RoutePoint {
        RoutePoint {
            at: GeoPoint { lat_deg, lon_deg },
            alt_m,
            ..RoutePoint::default()
        }
    }

    #[test]
    fn a_long_leg_bends_with_the_earth() {
        let (a, b) = (point(50.0, -120.0, 4_000.0), point(50.0, 0.0, 8_000.0));
        let points = leg(&a, &b);
        assert!(points.len() > 250, "{}", points.len());
        let end = points[points.len() - 1];
        assert!((end - b.ecef()).len() < 1e-3);
        // The shortest way goes far north of both, and climbs steadily.
        let (lat, lon, alt) = ecef_to_lla(points[points.len() / 2 - 1]);
        assert!(lat.to_degrees() > 66.0, "{}", lat.to_degrees());
        assert!((lon.to_degrees() + 60.0).abs() < 0.5 && (alt - 6_000.0).abs() < 20.0, "{lon} {alt}");
        // None of it dips under the ground.
        assert!(points.windows(2).all(|p| (p[1] - p[0]).len() < 30_000.0));
        assert_eq!(leg(&a, &a).len(), 1);
    }

    #[test]
    fn a_line_goes_through_all_its_points() {
        let route = GlobeRoute {
            points: vec![point(0.0, 0.0, 0.0), point(0.0, 0.1, 0.0), point(0.1, 0.1, 0.0)],
            ..GlobeRoute::default()
        };
        assert_eq!(line(&route).len(), 3);
        assert!(line(&GlobeRoute::default()).is_empty());
    }

    #[test]
    fn a_line_is_kept_clear_of_only_near_the_mark() {
        let near: Vec<_> = beside((500.0, 100.0), (0.0, 100.0), (90_000.0, 100.0)).collect();
        assert!(near.len() > 18 && near.len() < 24, "{}", near.len());
        assert!(near.iter().all(|(x, y)| (x - 500.0).abs() <= CLEAR_PX && (y - 100.0).abs() < 1e-9));
        // One that ends at the mark, and one that stays away from it.
        assert!(beside((500.0, 100.0), (0.0, 100.0), (500.0, 100.0)).all(|(x, _)| x <= 500.0));
        assert_eq!(beside((500.0, 100.0), (0.0, 200.0), (900.0, 200.0)).count(), 0);
        assert_eq!(beside((5.0, 5.0), (5.0, 5.0), (5.0, 5.0)).count(), 1);
    }

    #[test]
    fn a_path_is_broken_where_it_cannot_be_seen() {
        let points = [Some((1.0, 2.0)), Some((3.0, 4.0)), None, Some((5.0, 6.0)), Some((7.0, 8.0))];
        assert_eq!(path(points.into_iter()), "M1.0 2.0L3.0 4.0M5.0 6.0L7.0 8.0");
        assert_eq!(path([None, None].into_iter()), "");
    }
}

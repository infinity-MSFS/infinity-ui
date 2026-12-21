//! The graticule: meridians and parallels as far apart as suits the view,
//! from 30° down to a minute, and where to label each at the edge of the
//! screen. Pure, so it is tested on the host.

/// Spacings, degrees, widest first.
const STEPS_DEG: [f64; 12] = [
    30.0,
    10.0,
    5.0,
    2.0,
    1.0,
    0.5,
    0.25,
    10.0 / 60.0,
    5.0 / 60.0,
    2.0 / 60.0,
    1.0 / 60.0,
    0.5 / 60.0,
];
/// About this many lines across the view, at least.
const LINES_ACROSS: f64 = 4.0;

/// The spacing for a view this many degrees of latitude high.
pub fn spacing(span_deg: f64) -> f64 {
    STEPS_DEG
        .iter()
        .copied()
        .find(|s| span_deg / s >= LINES_ACROSS)
        .unwrap_or(STEPS_DEG[STEPS_DEG.len() - 1])
}

/// A meridian or a parallel through what is in view, as `(lat, lon)`
/// degrees close enough together to follow the Earth.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLine {
    pub meridian: bool,
    /// Its longitude or latitude.
    pub value_deg: f64,
    pub points: Vec<(f64, f64)>,
}

/// Lines `step` apart over a box. Longitudes may run past ±180.
pub fn lines(south: f64, north: f64, west: f64, east: f64, step: f64) -> Vec<GridLine> {
    let (south, north) = (south.max(-89.999), north.min(89.999));
    // Bent often enough on the globe, and few enough to be cheap.
    let along = |a: f64, b: f64| {
        let n = (((b - a) / (step / 4.0).min(1.0)).ceil() as usize).clamp(1, 720);
        (0..=n).map(move |i| a + (b - a) * i as f64 / n as f64)
    };
    let mut out = Vec::new();
    let first = (west / step).ceil() as i64;
    let last = (east / step).floor() as i64;
    for k in first..=last.min(first + 400) {
        let lon = k as f64 * step;
        out.push(GridLine {
            meridian: true,
            value_deg: lon,
            points: along(south, north).map(|lat| (lat, lon)).collect(),
        });
    }
    let first = (south / step).ceil() as i64;
    let last = (north / step).floor() as i64;
    for k in first..=last.min(first + 400) {
        let lat = k as f64 * step;
        out.push(GridLine {
            meridian: false,
            value_deg: lat,
            points: along(west, east).map(|lon| (lat, lon)).collect(),
        });
    }
    out
}

/// `40°N`, `40°30′N`, `122°15′W`, `0°`, to the precision of the spacing.
pub fn label(value_deg: f64, meridian: bool, step: f64) -> String {
    let v = if meridian { super::math::wrap_deg(value_deg) } else { value_deg };
    let halves = (v.abs() * 120.0).round() as i64;
    let (d, m, half) = (halves / 120, halves / 2 % 60, halves % 2 == 1);
    let hemi = match (meridian, v) {
        (_, v) if v.abs() < 1e-9 => "",
        (true, v) if (v.abs() - 180.0).abs() < 1e-9 => "",
        (true, v) if v > 0.0 => "E",
        (true, _) => "W",
        (false, v) if v > 0.0 => "N",
        (false, _) => "S",
    };
    if step >= 1.0 || (m == 0 && !half) {
        format!("{d}°{hemi}")
    } else if half {
        format!("{d}°{m:02}.5′{hemi}")
    } else {
        format!("{d}°{m:02}′{hemi}")
    }
}

/// Which edge a label sits at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// A clear rectangle on screen: left, top, right, bottom.
pub type Clear = [f64; 4];

/// Where a line drawn through these screen points first crosses into the
/// clear rectangle: the edge and the point. Meridians are labelled along
/// the top or bottom and parallels down the sides, where they can.
pub fn entry(points: &[Option<(f64, f64)>], meridian: bool, clear: Clear) -> Option<(Edge, f64, f64)> {
    let [l, t, r, b] = clear;
    let mut found: Vec<(Edge, f64, f64)> = Vec::new();
    for pair in points.windows(2) {
        let (Some(p), Some(q)) = (pair[0], pair[1]) else { continue };
        let mut cross = |edge: Edge, at: f64, lo: f64, hi: f64, vertical: bool| {
            // Where the segment meets the line x = at (vertical) or y = at.
            let (pa, qa, pb, qb) = if vertical { (p.0, q.0, p.1, q.1) } else { (p.1, q.1, p.0, q.0) };
            if (pa - at) * (qa - at) > 0.0 || (pa - qa).abs() < 1e-9 {
                return;
            }
            let s = (at - pa) / (qa - pa);
            let other = pb + (qb - pb) * s;
            if other >= lo && other <= hi {
                found.push(if vertical { (edge, at, other) } else { (edge, other, at) });
            }
        };
        cross(Edge::Top, t, l, r, false);
        cross(Edge::Bottom, b, l, r, false);
        cross(Edge::Left, l, t, b, true);
        cross(Edge::Right, r, t, b, true);
    }
    let prefer: &[Edge] = if meridian { &[Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] } else { &[Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] };
    prefer.iter().find_map(|e| found.iter().find(|f| f.0 == *e).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_follows_the_view() {
        assert_eq!(spacing(150.0), 30.0);
        assert_eq!(spacing(30.0), 5.0);
        assert_eq!(spacing(1.5), 0.25);
        assert!((spacing(0.2) - 2.0 / 60.0).abs() < 1e-12);
        assert!((spacing(0.0001) - 0.5 / 60.0).abs() < 1e-12);
    }

    #[test]
    fn lines_cover_the_box() {
        let ls = lines(35.3, 37.9, -116.4, -114.1, 1.0);
        let meridians: Vec<f64> = ls.iter().filter(|l| l.meridian).map(|l| l.value_deg).collect();
        let parallels: Vec<f64> = ls.iter().filter(|l| !l.meridian).map(|l| l.value_deg).collect();
        assert_eq!(meridians, [-116.0, -115.0]);
        assert_eq!(parallels, [36.0, 37.0]);
        let m = &ls[0];
        assert_eq!(m.points.first(), Some(&(35.3, -116.0)));
        assert!((m.points.last().unwrap().0 - 37.9).abs() < 1e-12);
    }

    #[test]
    fn labels_read_naturally() {
        assert_eq!(label(40.0, false, 10.0), "40°N");
        assert_eq!(label(-33.5, false, 0.5), "33°30′S");
        assert_eq!(label(-122.25, true, 0.25), "122°15′W");
        assert_eq!(label(0.0, true, 1.0), "0°");
        assert_eq!(label(190.0, true, 10.0), "170°W");
        assert_eq!(label(180.0, true, 10.0), "180°");
        assert_eq!(label(51.0 + 0.5 / 60.0, false, 0.5 / 60.0), "51°00.5′N");
    }

    #[test]
    fn a_line_is_labelled_where_it_comes_in() {
        let clear = [100.0, 50.0, 900.0, 650.0];
        // A meridian straight down the middle.
        let down: Vec<_> = (0..=10).map(|i| Some((500.0, f64::from(i) * 70.0))).collect();
        assert_eq!(entry(&down, true, clear), Some((Edge::Top, 500.0, 50.0)));
        // A parallel across.
        let across: Vec<_> = (0..=10).map(|i| Some((f64::from(i) * 100.0, 300.0))).collect();
        assert_eq!(entry(&across, false, clear), Some((Edge::Left, 100.0, 300.0)));
        // One that misses the clear part.
        let off: Vec<_> = (0..=10).map(|i| Some((50.0, f64::from(i) * 70.0))).collect();
        assert_eq!(entry(&off, true, clear), None);
        // Broken where it cannot be seen.
        assert_eq!(entry(&[Some((500.0, 0.0)), None, Some((500.0, 600.0))], true, clear), None);
    }
}

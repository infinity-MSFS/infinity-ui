//! Smooth moves between views. The camera's signals say where the view
//! should be; the globe flies there instead of jumping. Pure, so it is
//! tested on the host.

use std::f64::consts::PI;

use super::GeoPoint;
use super::math::{V3, v3, wrap_deg};

/// Mean Earth radius, for distances along the surface.
const EARTH_M: f64 = 6_371_000.0;
/// The longest a flight takes.
const MAX_MS: f64 = 1_600.0;

/// What the camera shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub target: GeoPoint,
    pub range_m: f64,
    pub heading_deg: f64,
    pub tilt_deg: f64,
}

fn unit(g: GeoPoint) -> V3 {
    let (sl, cl) = g.lat_deg.to_radians().sin_cos();
    let (so, co) = g.lon_deg.to_radians().sin_cos();
    v3(cl * co, cl * so, sl)
}

fn point(u: V3) -> GeoPoint {
    GeoPoint {
        lat_deg: u.z.clamp(-1.0, 1.0).asin().to_degrees(),
        lon_deg: u.y.atan2(u.x).to_degrees(),
    }
}

/// The angle between two points, seen from the Earth's centre.
fn arc(a: GeoPoint, b: GeoPoint) -> f64 {
    unit(a).dot(unit(b)).clamp(-1.0, 1.0).acos()
}

/// Along the great circle from `a` to `b`.
fn slerp(a: GeoPoint, b: GeoPoint, t: f64) -> GeoPoint {
    let (ua, ub) = (unit(a), unit(b));
    let w = ua.dot(ub).clamp(-1.0, 1.0).acos();
    if w < 1e-9 {
        return b;
    }
    let s = w.sin();
    if s < 1e-9 {
        // Antipodes: no single great circle. Go by latitude and longitude.
        return GeoPoint {
            lat_deg: a.lat_deg + (b.lat_deg - a.lat_deg) * t,
            lon_deg: wrap_deg(a.lon_deg + wrap_deg(b.lon_deg - a.lon_deg) * t),
        };
    }
    point(ua * (((1.0 - t) * w).sin() / s) + ub * ((t * w).sin() / s))
}

fn ease_in_out(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

fn ease_out(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

#[derive(Debug, Clone, Copy)]
pub struct Flight {
    from: View,
    to: View,
    start_ms: f64,
    dur_ms: f64,
    /// How far to climb mid-way (natural log of the factor), so a long move
    /// shows where it goes.
    hop: f64,
    /// Started while already moving: do not slow down first.
    moving: bool,
}

impl Flight {
    pub fn new(from: View, to: View, now_ms: f64, moving: bool, max_range_m: f64) -> Self {
        let dist_m = arc(from.target, to.target) * EARTH_M;
        let near_m = from.range_m.min(to.range_m).max(1.0);
        let screens = dist_m / near_m;
        let zoom = (to.range_m / from.range_m.max(1.0)).ln().abs();
        let turn = wrap_deg(to.heading_deg - from.heading_deg).abs() + (to.tilt_deg - from.tilt_deg).abs();
        let dur_ms = (320.0 + 230.0 * screens.ln_1p() + 60.0 * zoom + turn).min(MAX_MS);
        // High enough mid-way to see both ends.
        let mid = (from.range_m * to.range_m).sqrt();
        let peak = (dist_m * 1.2).min(max_range_m);
        let hop = if peak > mid { (peak / mid).ln() } else { 0.0 };
        Self {
            from,
            to,
            start_ms: now_ms,
            dur_ms,
            hop,
            moving,
        }
    }

    /// The view at a moment, and whether the flight is over.
    pub fn at(&self, now_ms: f64) -> (View, bool) {
        let t = ((now_ms - self.start_ms) / self.dur_ms).clamp(0.0, 1.0);
        if t >= 1.0 {
            return (self.to, true);
        }
        if t <= 0.0 {
            return (self.from, false);
        }
        let e = if self.moving { ease_out(t) } else { ease_in_out(t) };
        let (a, b) = (self.from, self.to);
        let ln_range = a.range_m.ln() + (b.range_m.ln() - a.range_m.ln()) * e + self.hop * (PI * e).sin();
        let view = View {
            target: slerp(a.target, b.target, e),
            range_m: ln_range.exp(),
            heading_deg: (a.heading_deg + wrap_deg(b.heading_deg - a.heading_deg) * e).rem_euclid(360.0),
            tilt_deg: a.tilt_deg + (b.tilt_deg - a.tilt_deg) * e,
        };
        (view, false)
    }
}

/// The view as shown, catching up with where the camera's signals say it
/// should be.
#[derive(Debug, Default)]
pub struct Motion {
    shown: Option<View>,
    goal: Option<View>,
    flight: Option<Flight>,
    /// The next change came from dragging or the wheel: follow it at once.
    snap: bool,
}

impl Motion {
    /// The view to draw now, given where it should end up.
    pub fn advance(&mut self, goal: View, now_ms: f64, max_range_m: f64) -> View {
        let Some(shown) = self.shown else {
            self.shown = Some(goal);
            self.goal = Some(goal);
            return goal;
        };
        if self.goal != Some(goal) {
            if self.snap {
                self.flight = None;
                self.shown = Some(goal);
            } else {
                let moving = self.flight.is_some();
                self.flight = Some(Flight::new(shown, goal, now_ms, moving, max_range_m));
            }
            self.goal = Some(goal);
        }
        self.snap = false;
        if let Some(f) = self.flight {
            let (view, done) = f.at(now_ms);
            self.shown = Some(view);
            if done {
                self.flight = None;
            }
        }
        self.shown.unwrap_or(goal)
    }

    /// The user takes over: stop where the view is, and follow the next
    /// change at once. Returns the view to put back in the signals, if a
    /// flight was cut short.
    pub fn hold(&mut self) -> Option<View> {
        self.snap = true;
        let shown = self.shown?;
        self.flight.take()?;
        self.goal = Some(shown);
        Some(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: f64 = 40_000_000.0;

    fn view(lat: f64, lon: f64, range_m: f64) -> View {
        View {
            target: GeoPoint {
                lat_deg: lat,
                lon_deg: lon,
            },
            range_m,
            heading_deg: 0.0,
            tilt_deg: 0.0,
        }
    }

    #[test]
    fn a_flight_starts_and_ends_where_it_should() {
        let (a, b) = (view(10.0, 20.0, 1.0e6), view(-30.0, 170.0, 2.0e5));
        let f = Flight::new(a, b, 1000.0, false, MAX);
        let (start, done) = f.at(1000.0);
        assert!(!done);
        assert!((start.target.lat_deg - 10.0).abs() < 1e-9 && (start.range_m - 1.0e6).abs() < 1e-3);
        assert_eq!(f.at(1000.0 + MAX_MS + 1.0), (b, true));
    }

    #[test]
    fn a_long_flight_climbs_to_see_both_ends() {
        let (a, b) = (view(50.0, 0.0, 300_000.0), view(35.0, -100.0, 300_000.0));
        let f = Flight::new(a, b, 0.0, false, MAX);
        let (mid, _) = f.at(f.dur_ms / 2.0);
        assert!(mid.range_m > 5.0e6, "{}", mid.range_m);
        assert!(f.dur_ms > 1000.0);
    }

    #[test]
    fn a_zoom_is_quick_and_stays_put() {
        let (a, b) = (view(0.0, 0.0, 1.0e6), view(0.0, 0.0, 6.0e5));
        let f = Flight::new(a, b, 0.0, false, MAX);
        assert!(f.dur_ms < 400.0, "{}", f.dur_ms);
        let (mid, _) = f.at(f.dur_ms / 2.0);
        assert!(mid.range_m < 1.0e6 && mid.range_m > 6.0e5);
        assert!(mid.target.lat_deg.abs() < 1e-9 && mid.target.lon_deg.abs() < 1e-9);
    }

    #[test]
    fn heading_turns_the_short_way() {
        let mut a = view(0.0, 0.0, 1.0e6);
        a.heading_deg = 350.0;
        let b = view(0.0, 0.0, 1.0e6);
        let f = Flight::new(a, b, 0.0, false, MAX);
        let (mid, _) = f.at(f.dur_ms / 2.0);
        assert!(mid.heading_deg > 350.0, "{}", mid.heading_deg);
    }

    #[test]
    fn longitude_crosses_the_date_line_the_short_way() {
        let f = Flight::new(view(0.0, 170.0, 1.0e6), view(0.0, -170.0, 1.0e6), 0.0, false, MAX);
        let (mid, _) = f.at(f.dur_ms / 2.0);
        assert!(mid.target.lon_deg.abs() > 175.0, "{}", mid.target.lon_deg);
    }

    #[test]
    fn dragging_snaps_and_buttons_fly() {
        let mut m = Motion::default();
        let a = view(0.0, 0.0, 1.0e6);
        assert_eq!(m.advance(a, 0.0, MAX), a);

        let b = view(0.0, 0.0, 5.0e5);
        let v = m.advance(b, 16.0, MAX);
        assert_eq!(v, a, "a flight starts where the view was");
        let v = m.advance(b, 116.0, MAX);
        assert!(v.range_m < 1.0e6 && v.range_m > 5.0e5);

        // The user grabs the globe mid-flight.
        let held = m.hold().unwrap();
        assert_eq!(held, v);
        let c = view(1.0, 0.0, held.range_m);
        assert_eq!(m.advance(c, 132.0, MAX), c);
        assert_eq!(m.advance(c, 2000.0, MAX), c);
    }
}

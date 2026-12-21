//! Where the eye is, and how the screen maps to the Earth. Pure f64; the
//! renderer works relative to the eye so nothing jitters close in.
//!
//! Two kinds of view share one interface. On the globe, positions are ECEF
//! and the eye looks at the ellipsoid in perspective. On the flat map they
//! are Web Mercator metres (`x` east, `y` north, `z` up from the ground)
//! seen straight down, and longitudes are taken on the copy of the world
//! nearest the middle of the view, so it can be panned round for ever.

use super::GeoPoint;
use super::math::{
    A, M4, MERCATOR_MAX_LAT_DEG, V3, axes_in, body_axes, ecef_to_lla, hidden_by_earth, lla_to_ecef,
    mercator_lat, mercator_y, ned, ray_ellipsoid, v3, wrap_rad,
};

/// Vertical field of view.
pub const FOV_Y: f64 = 40.0 * std::f64::consts::PI / 180.0;
/// Height of the eye above the flat map. Anything flying is well below.
const FLAT_EYE_M: f64 = 1.0e6;

/// One frame's view.
#[derive(Debug, Clone, Copy)]
pub struct Pose {
    pub eye: V3,
    pub fwd: V3,
    pub right: V3,
    pub up: V3,
    /// Viewport in CSS pixels.
    pub width: f64,
    pub height: f64,
    /// Projection × view rotation, for positions relative to the eye.
    pub view_proj: M4,
    /// Set on the flat map.
    pub flat: Option<Flat>,
    /// What the view is centred on.
    pub target: GeoPoint,
    pub range_m: f64,
}

/// How the flat map is laid out this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flat {
    /// Mercator metres to a CSS pixel.
    pub per_px: f64,
    /// Longitude of the middle of the view, radians: longitudes are taken
    /// within half a turn of it.
    pub lon0: f64,
}

/// Tilt fades out when far away: a tilted whole-Earth view only confuses.
pub fn effective_tilt_deg(tilt_deg: f64, range_m: f64) -> f64 {
    let fade = ((6.0e6 - range_m) / 4.0e6).clamp(0.0, 1.0);
    tilt_deg.clamp(0.0, 80.0) * fade
}

/// Ground metres a CSS pixel spans looking straight down from `range_m`.
pub fn ground_per_px(range_m: f64, height: f64) -> f64 {
    2.0 * range_m * (FOV_Y / 2.0).tan() / height.max(1.0)
}

impl Pose {
    pub fn new(
        target: GeoPoint,
        range_m: f64,
        heading_deg: f64,
        tilt_deg: f64,
        width: f64,
        height: f64,
    ) -> Self {
        let (lat, lon) = (target.lat_deg.to_radians(), target.lon_deg.to_radians());
        let p = lla_to_ecef(lat, lon, 0.0);
        let (n, e, d) = ned(lat, lon);
        let up_local = -d;
        let (sh, ch) = heading_deg.to_radians().sin_cos();
        let ahead = n * ch + e * sh;
        let (st, ct) = effective_tilt_deg(tilt_deg, range_m).to_radians().sin_cos();
        let eye = p + (up_local * ct - ahead * st) * range_m;
        let fwd = (p - eye).norm();
        let screen_up = (ahead * ct + up_local * st).norm();
        let right = fwd.cross(screen_up).norm();
        let up = right.cross(fwd);

        let width = width.max(1.0);
        let height = height.max(1.0);
        let near = (range_m * 0.01).clamp(0.5, 1.0e5);
        let far = range_m + 2.5 * super::math::A;
        let proj = M4::perspective(FOV_Y, width / height, near, far);
        let view_proj = proj.mul(&M4::view_rotation(fwd, up));
        Self {
            eye,
            fwd,
            right,
            up,
            width,
            height,
            view_proj,
            flat: None,
            target,
            range_m,
        }
    }

    /// The flat map, at the scale the globe would show at the same range.
    pub fn flat(target: GeoPoint, range_m: f64, heading_deg: f64, width: f64, height: f64) -> Self {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let lat = target.lat_deg.clamp(-MERCATOR_MAX_LAT_DEG, MERCATOR_MAX_LAT_DEG).to_radians();
        let lon = target.lon_deg.to_radians();
        let per_px = ground_per_px(range_m, height) / lat.cos().max(0.01);
        let eye = v3(A * lon, mercator_y(lat), FLAT_EYE_M);
        let (sh, ch) = heading_deg.to_radians().sin_cos();
        let up = v3(sh, ch, 0.0);
        let fwd = v3(0.0, 0.0, -1.0);
        let right = fwd.cross(up).norm();
        let proj = M4::ortho(per_px * width / 2.0, per_px * height / 2.0, 1.0, 2.0 * FLAT_EYE_M);
        Self {
            eye,
            fwd,
            right,
            up,
            width,
            height,
            view_proj: proj.mul(&M4::view_rotation(fwd, up)),
            flat: Some(Flat { per_px, lon0: lon }),
            target,
            range_m,
        }
    }

    pub fn is_flat(&self) -> bool {
        self.flat.is_some()
    }

    /// A position, radians and metres above the ellipsoid, in this view's
    /// space.
    pub fn world(&self, lat: f64, lon: f64, alt: f64) -> V3 {
        match self.flat {
            None => lla_to_ecef(lat, lon, alt),
            Some(f) => v3(A * (f.lon0 + wrap_rad(lon - f.lon0)), mercator_y(lat), alt),
        }
    }

    /// As [`Pose::world`], but on the flat map with the longitude taken
    /// within half a turn of `near` (radians) instead of of the view, so a
    /// line stays in one piece.
    pub fn world_near(&self, lat: f64, lon: f64, alt: f64, near: f64) -> V3 {
        match self.flat {
            None => lla_to_ecef(lat, lon, alt),
            Some(_) => v3(A * (near + wrap_rad(lon - near)), mercator_y(lat), alt),
        }
    }

    /// The longitude a point on the flat map is drawn at, radians, for
    /// passing on to [`Pose::world_near`].
    pub fn drawn_lon(&self, lon: f64) -> f64 {
        match self.flat {
            None => lon,
            Some(f) => f.lon0 + wrap_rad(lon - f.lon0),
        }
    }

    /// North, east and down at a position.
    pub fn ned(&self, lat: f64, lon: f64) -> (V3, V3, V3) {
        match self.flat {
            None => ned(lat, lon),
            Some(_) => (v3(0.0, 1.0, 0.0), v3(1.0, 0.0, 0.0), v3(0.0, 0.0, -1.0)),
        }
    }

    /// Body axes (forward, right, down) for an attitude at a position.
    pub fn axes(&self, lat: f64, lon: f64, heading: f64, pitch: f64, roll: f64) -> (V3, V3, V3) {
        match self.flat {
            None => body_axes(lat, lon, heading, pitch, roll),
            Some(_) => axes_in(self.ned(lat, lon), heading, pitch, roll),
        }
    }

    /// Whether the Earth is in the way of a point.
    pub fn hidden(&self, p: V3) -> bool {
        self.flat.is_none() && hidden_by_earth(self.eye, p)
    }

    /// A point in this view's space to CSS pixels, if it is in front of the
    /// eye.
    pub fn project(&self, p: V3) -> Option<(f64, f64)> {
        let c = self.view_proj.apply(p - self.eye);
        if c[3] <= 1e-6 {
            return None;
        }
        let (x, y) = (c[0] / c[3], c[1] / c[3]);
        Some(((x * 0.5 + 0.5) * self.width, (0.5 - y * 0.5) * self.height))
    }

    /// Where a point on the ground is on screen, if it can be seen.
    pub fn spot(&self, lat: f64, lon: f64, alt: f64) -> Option<(f64, f64)> {
        let p = self.world(lat, lon, alt);
        if self.hidden(p) {
            return None;
        }
        self.project(p)
    }

    /// The unit ray through a CSS pixel.
    pub fn ray(&self, x: f64, y: f64) -> V3 {
        let t = (FOV_Y / 2.0).tan();
        let nx = 2.0 * x / self.width - 1.0;
        let ny = 1.0 - 2.0 * y / self.height;
        (self.fwd + self.right * (nx * t * self.width / self.height) + self.up * (ny * t)).norm()
    }

    /// The point on the Earth under a CSS pixel. On the flat map there
    /// always is one.
    pub fn pick(&self, x: f64, y: f64) -> Option<GeoPoint> {
        if let Some(f) = self.flat {
            let rel = self.right * ((x - self.width / 2.0) * f.per_px) + self.up * ((self.height / 2.0 - y) * f.per_px);
            let (wx, wy) = (self.eye.x + rel.x, self.eye.y + rel.y);
            return Some(GeoPoint {
                lat_deg: mercator_lat(wy).to_degrees(),
                lon_deg: wrap_rad(wx / A).to_degrees(),
            });
        }
        let d = self.ray(x, y);
        let t = ray_ellipsoid(self.eye, d, 0.0)?;
        let (lat, lon, _) = ecef_to_lla(self.eye + d * t);
        Some(GeoPoint {
            lat_deg: lat.to_degrees(),
            lon_deg: lon.to_degrees(),
        })
    }

    /// This view's units one CSS pixel spans at a distance from the eye:
    /// metres on the globe, Mercator metres (the same everywhere) on the
    /// flat map.
    pub fn metres_per_px(&self, distance_m: f64) -> f64 {
        match self.flat {
            None => 2.0 * distance_m * (FOV_Y / 2.0).tan() / self.height,
            Some(f) => f.per_px,
        }
    }

    /// Ground metres one CSS pixel spans in the middle of the view.
    pub fn ground_per_px(&self) -> f64 {
        match self.flat {
            None => ground_per_px(self.range_m, self.height),
            Some(f) => f.per_px * self.target.lat_deg.to_radians().cos(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_of_screen_is_the_target() {
        for (tilt, heading) in [(0.0, 0.0), (45.0, 30.0), (70.0, 200.0)] {
            let target = GeoPoint {
                lat_deg: 37.0,
                lon_deg: -120.0,
            };
            let pose = Pose::new(target, 50_000.0, heading, tilt, 1200.0, 800.0);
            let g = pose.pick(600.0, 400.0).unwrap();
            assert!((g.lat_deg - 37.0).abs() < 1e-6 && (g.lon_deg + 120.0).abs() < 1e-6, "{g:?}");
        }
    }

    #[test]
    fn project_and_pick_round_trip() {
        let pose = Pose::new(
            GeoPoint {
                lat_deg: 10.0,
                lon_deg: 20.0,
            },
            3.0e6,
            15.0,
            0.0,
            1440.0,
            900.0,
        );
        for (x, y) in [(300.0, 200.0), (720.0, 450.0), (1000.0, 700.0)] {
            let g = pose.pick(x, y).unwrap();
            let p = lla_to_ecef(g.lat_deg.to_radians(), g.lon_deg.to_radians(), 0.0);
            let (px, py) = pose.project(p).unwrap();
            assert!((px - x).abs() < 1e-6 && (py - y).abs() < 1e-6, "{x},{y} -> {px},{py}");
        }
    }

    #[test]
    fn north_is_up_at_heading_zero() {
        let pose = Pose::new(GeoPoint::default(), 1.0e6, 0.0, 0.0, 800.0, 800.0);
        let north = lla_to_ecef(1f64.to_radians(), 0.0, 0.0);
        let (_, y) = pose.project(north).unwrap();
        assert!(y < 400.0);
        let east = lla_to_ecef(0.0, 1f64.to_radians(), 0.0);
        let (x, _) = pose.project(east).unwrap();
        assert!(x > 400.0);
    }

    #[test]
    fn the_flat_map_round_trips_and_keeps_north_up() {
        let target = GeoPoint {
            lat_deg: 36.2,
            lon_deg: -115.0,
        };
        let pose = Pose::flat(target, 200_000.0, 0.0, 1200.0, 800.0);
        let g = pose.pick(600.0, 400.0).unwrap();
        assert!((g.lat_deg - 36.2).abs() < 1e-9 && (g.lon_deg + 115.0).abs() < 1e-9, "{g:?}");
        for (x, y) in [(10.0, 20.0), (1100.0, 700.0)] {
            let g = pose.pick(x, y).unwrap();
            let (px, py) = pose.spot(g.lat_deg.to_radians(), g.lon_deg.to_radians(), 0.0).unwrap();
            assert!((px - x).abs() < 1e-6 && (py - y).abs() < 1e-6, "{x},{y} -> {px},{py}");
        }
        let (_, north_y) = pose.spot(37.0f64.to_radians(), -115.0f64.to_radians(), 0.0).unwrap();
        let (east_x, _) = pose.spot(36.2f64.to_radians(), -114.0f64.to_radians(), 0.0).unwrap();
        assert!(north_y < 400.0 && east_x > 600.0);
    }

    #[test]
    fn both_views_show_the_ground_at_one_scale() {
        let target = GeoPoint {
            lat_deg: 60.0,
            lon_deg: 10.0,
        };
        let globe = Pose::new(target, 100_000.0, 0.0, 0.0, 1000.0, 800.0);
        let flat = Pose::flat(target, 100_000.0, 0.0, 1000.0, 800.0);
        assert!((globe.ground_per_px() / flat.ground_per_px() - 1.0).abs() < 1e-9);
        // Ten pixels east of the middle is about as far on both.
        let east = |pose: &Pose| {
            let g = pose.pick(510.0, 400.0).unwrap();
            (g.lon_deg - 10.0) * 111_320.0 * 60f64.to_radians().cos()
        };
        assert!((east(&globe) / east(&flat) - 1.0).abs() < 0.01, "{} {}", east(&globe), east(&flat));
    }

    #[test]
    fn the_flat_map_wraps_round_the_date_line() {
        let target = GeoPoint {
            lat_deg: 0.0,
            lon_deg: 179.5,
        };
        let pose = Pose::flat(target, 300_000.0, 0.0, 1000.0, 800.0);
        let (x, _) = pose.spot(0.0, (-179.5f64).to_radians(), 0.0).unwrap();
        assert!(x > 500.0 && x < 1000.0, "{x}");
        let g = pose.pick(900.0, 400.0).unwrap();
        assert!(g.lon_deg < -179.0, "{g:?}");
    }
}

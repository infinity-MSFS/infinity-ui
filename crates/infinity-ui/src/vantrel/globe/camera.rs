//! Where the eye is, and how the screen maps to the Earth. Pure f64; the
//! renderer works relative to the eye so nothing jitters close in.

use super::GeoPoint;
use super::math::{M4, V3, ecef_to_lla, lla_to_ecef, ned, ray_ellipsoid};

/// Vertical field of view.
pub const FOV_Y: f64 = 40.0 * std::f64::consts::PI / 180.0;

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
}

/// Tilt fades out when far away: a tilted whole-Earth view only confuses.
pub fn effective_tilt_deg(tilt_deg: f64, range_m: f64) -> f64 {
    let fade = ((6.0e6 - range_m) / 4.0e6).clamp(0.0, 1.0);
    tilt_deg.clamp(0.0, 80.0) * fade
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
        }
    }

    /// A point in ECEF to CSS pixels, if it is in front of the eye.
    pub fn project(&self, p: V3) -> Option<(f64, f64)> {
        let c = self.view_proj.apply(p - self.eye);
        if c[3] <= 1e-6 {
            return None;
        }
        let (x, y) = (c[0] / c[3], c[1] / c[3]);
        Some(((x * 0.5 + 0.5) * self.width, (0.5 - y * 0.5) * self.height))
    }

    /// The unit ray through a CSS pixel.
    pub fn ray(&self, x: f64, y: f64) -> V3 {
        let t = (FOV_Y / 2.0).tan();
        let nx = 2.0 * x / self.width - 1.0;
        let ny = 1.0 - 2.0 * y / self.height;
        (self.fwd + self.right * (nx * t * self.width / self.height) + self.up * (ny * t)).norm()
    }

    /// The point on the Earth under a CSS pixel.
    pub fn pick(&self, x: f64, y: f64) -> Option<GeoPoint> {
        let d = self.ray(x, y);
        let t = ray_ellipsoid(self.eye, d, 0.0)?;
        let (lat, lon, _) = ecef_to_lla(self.eye + d * t);
        Some(GeoPoint {
            lat_deg: lat.to_degrees(),
            lon_deg: lon.to_degrees(),
        })
    }

    /// Metres one CSS pixel spans at a distance from the eye.
    pub fn metres_per_px(&self, distance_m: f64) -> f64 {
        2.0 * distance_m * (FOV_Y / 2.0).tan() / self.height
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
}

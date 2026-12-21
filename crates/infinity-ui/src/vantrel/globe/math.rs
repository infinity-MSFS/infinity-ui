//! f64 geometry for the globe: vectors, 4×4 matrices, WGS-84 and attitude.
//! Pure, so it is tested on the host.

use std::ops::{Add, Mul, Neg, Sub};

/// WGS-84 semi-major axis.
pub const A: f64 = 6_378_137.0;
/// WGS-84 flattening.
pub const F: f64 = 1.0 / 298.257_223_563;
/// WGS-84 semi-minor axis.
pub const B: f64 = A * (1.0 - F);
/// First eccentricity squared.
pub const E2: f64 = F * (2.0 - F);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn v3(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Self) -> Self {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn norm(self) -> Self {
        let l = self.len();
        if l > 0.0 { self * (1.0 / l) } else { self }
    }

    pub fn f32(self) -> [f32; 3] {
        [self.x as f32, self.y as f32, self.z as f32]
    }
}

impl Add for V3 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for V3 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f64> for V3 {
    type Output = Self;
    fn mul(self, s: f64) -> Self {
        v3(self.x * s, self.y * s, self.z * s)
    }
}

impl Neg for V3 {
    type Output = Self;
    fn neg(self) -> Self {
        v3(-self.x, -self.y, -self.z)
    }
}

/// Column-major 4×4, as WebGL wants it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct M4(pub [f64; 16]);

impl M4 {
    pub fn mul(&self, o: &Self) -> Self {
        let a = &self.0;
        let b = &o.0;
        let mut r = [0.0; 16];
        for c in 0..4 {
            for row in 0..4 {
                r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
            }
        }
        Self(r)
    }

    /// Apply to a point; returns clip coordinates (x, y, z, w).
    pub fn apply(&self, p: V3) -> [f64; 4] {
        let m = &self.0;
        let v = [p.x, p.y, p.z, 1.0];
        let mut r = [0.0; 4];
        for (row, out) in r.iter_mut().enumerate() {
            *out = (0..4).map(|k| m[k * 4 + row] * v[k]).sum();
        }
        r
    }

    /// Columns are the given axes, then the translation.
    pub fn from_basis(x: V3, y: V3, z: V3, t: V3) -> Self {
        Self([
            x.x, x.y, x.z, 0.0, y.x, y.y, y.z, 0.0, z.x, z.y, z.z, 0.0, t.x, t.y, t.z, 1.0,
        ])
    }

    /// OpenGL perspective; `fov_y` in radians.
    pub fn perspective(fov_y: f64, aspect: f64, near: f64, far: f64) -> Self {
        let f = 1.0 / (fov_y / 2.0).tan();
        let nf = 1.0 / (near - far);
        Self([
            f / aspect,
            0.0,
            0.0,
            0.0,
            0.0,
            f,
            0.0,
            0.0,
            0.0,
            0.0,
            (far + near) * nf,
            -1.0,
            0.0,
            0.0,
            2.0 * far * near * nf,
            0.0,
        ])
    }

    /// OpenGL orthographic, `half_w` and `half_h` either side of the centre.
    pub fn ortho(half_w: f64, half_h: f64, near: f64, far: f64) -> Self {
        let mut m = [0.0; 16];
        m[0] = 1.0 / half_w;
        m[5] = 1.0 / half_h;
        m[10] = -2.0 / (far - near);
        m[14] = -(far + near) / (far - near);
        m[15] = 1.0;
        Self(m)
    }

    /// A view rotation for an eye at the origin looking along `fwd`.
    pub fn view_rotation(fwd: V3, up: V3) -> Self {
        let f = fwd.norm();
        let r = f.cross(up).norm();
        let u = r.cross(f);
        Self([
            r.x, u.x, -f.x, 0.0, r.y, u.y, -f.y, 0.0, r.z, u.z, -f.z, 0.0, 0.0, 0.0, 0.0, 1.0,
        ])
    }

    pub fn f32(&self) -> [f32; 16] {
        self.0.map(|v| v as f32)
    }
}

/// Geodetic latitude and longitude in radians, altitude above the
/// ellipsoid, to Earth-centred Earth-fixed metres.
pub fn lla_to_ecef(lat: f64, lon: f64, alt: f64) -> V3 {
    let (sl, cl) = lat.sin_cos();
    let n = A / (1.0 - E2 * sl * sl).sqrt();
    v3(
        (n + alt) * cl * lon.cos(),
        (n + alt) * cl * lon.sin(),
        (n * (1.0 - E2) + alt) * sl,
    )
}

/// ECEF to (lat, lon, alt), radians. Bowring's method, a few iterations.
pub fn ecef_to_lla(p: V3) -> (f64, f64, f64) {
    let lon = p.y.atan2(p.x);
    let r = (p.x * p.x + p.y * p.y).sqrt();
    let mut lat = p.z.atan2(r * (1.0 - E2));
    let mut alt = 0.0;
    for _ in 0..5 {
        let sl = lat.sin();
        let n = A / (1.0 - E2 * sl * sl).sqrt();
        alt = if lat.cos().abs() > 1e-9 {
            r / lat.cos() - n
        } else {
            p.z.abs() - B
        };
        lat = p.z.atan2(r * (1.0 - E2 * n / (n + alt)));
    }
    (lat, lon, alt)
}

/// North, east and down at a geodetic position.
pub fn ned(lat: f64, lon: f64) -> (V3, V3, V3) {
    let (sl, cl) = lat.sin_cos();
    let (so, co) = lon.sin_cos();
    (
        v3(-sl * co, -sl * so, cl),
        v3(-so, co, 0.0),
        v3(-cl * co, -cl * so, -sl),
    )
}

/// Body axes (forward, right, down) in ECEF for an attitude at a position.
/// Angles in radians: heading clockwise from north, pitch nose up, roll
/// right wing down.
pub fn body_axes(lat: f64, lon: f64, heading: f64, pitch: f64, roll: f64) -> (V3, V3, V3) {
    let (n, e, d) = ned(lat, lon);
    axes_in((n, e, d), heading, pitch, roll)
}

/// Body axes for an attitude, given north, east and down where it is.
pub fn axes_in((n, e, d): (V3, V3, V3), heading: f64, pitch: f64, roll: f64) -> (V3, V3, V3) {
    let (sh, ch) = heading.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();
    // Columns of the body-to-NED rotation Rz(h) Ry(p) Rx(r).
    let fwd = [cp * ch, cp * sh, -sp];
    let right = [sr * sp * ch - cr * sh, sr * sp * sh + cr * ch, sr * cp];
    let down = [cr * sp * ch + sr * sh, cr * sp * sh - sr * ch, cr * cp];
    let to = |c: [f64; 3]| n * c[0] + e * c[1] + d * c[2];
    (to(fwd), to(right), to(down))
}

/// Nearest distance along a ray (unit or not) from `o` to the ellipsoid
/// raised by `alt`, or `None` if it misses or the ellipsoid is behind.
pub fn ray_ellipsoid(o: V3, d: V3, alt: f64) -> Option<f64> {
    // Scale z so the ellipsoid becomes a sphere of radius a.
    let a = A + alt;
    let k = (A + alt) / (B + alt);
    let os = v3(o.x, o.y, o.z * k);
    let ds = v3(d.x, d.y, d.z * k);
    let qa = ds.dot(ds);
    let qb = os.dot(ds);
    let qc = os.dot(os) - a * a;
    let disc = qb * qb - qa * qc;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    // Stable roots.
    let q = -(qb + qb.signum() * s);
    let (t0, t1) = if q.abs() < f64::EPSILON {
        (-qb / qa, -qb / qa)
    } else {
        let r0 = q / qa;
        let r1 = qc / q;
        (r0.min(r1), r0.max(r1))
    };
    if t0 >= 0.0 {
        Some(t0)
    } else if t1 >= 0.0 {
        Some(t1)
    } else {
        None
    }
}

/// Whether the straight line from `eye` to `p` passes through the Earth
/// before reaching `p`.
pub fn hidden_by_earth(eye: V3, p: V3) -> bool {
    let d = p - eye;
    let dist = d.len();
    if dist <= 0.0 {
        return false;
    }
    // A little inside the surface, so things on the ground still show.
    ray_ellipsoid(eye, d * (1.0 / dist), -30.0).is_some_and(|t| t < dist - 1.0)
}

pub fn wrap_deg(lon: f64) -> f64 {
    (lon + 180.0).rem_euclid(360.0) - 180.0
}

pub fn wrap_rad(lon: f64) -> f64 {
    use std::f64::consts::PI;
    (lon + PI).rem_euclid(2.0 * PI) - PI
}

/// The flat map is Web Mercator on a sphere of radius `A`: `x` east and `y`
/// north in metres at the equator. It stops here.
pub const MERCATOR_MAX_LAT_DEG: f64 = 85.051_128_779_806_59;
/// Its width, once round.
pub const WORLD_M: f64 = 2.0 * std::f64::consts::PI * A;

pub fn mercator_y(lat: f64) -> f64 {
    let lat = lat.clamp(-89.9_f64.to_radians(), 89.9_f64.to_radians());
    A * (std::f64::consts::FRAC_PI_4 + lat / 2.0).tan().ln()
}

pub fn mercator_lat(y: f64) -> f64 {
    2.0 * (y / A).exp().atan() - std::f64::consts::FRAC_PI_2
}

/// Web Mercator tile coordinates, 0..1 across the world: `u` east from
/// 180° W, `v` south from 85° N.
pub fn tile_uv(lat: f64, lon: f64) -> (f64, f64) {
    (0.5 + lon / (2.0 * std::f64::consts::PI), 0.5 - mercator_y(lat) / WORLD_M)
}

/// The latitude at a tile `v`.
pub fn tile_lat(v: f64) -> f64 {
    mercator_lat((0.5 - v) * WORLD_M)
}

/// Distance along the WGS-84 ellipsoid between two points, and the true
/// bearing at each end (the second continuing the way, not back). Radians
/// in, metres and radians out. Vincenty's inverse; nearly antipodal points,
/// where it does not settle, fall back to a sphere.
pub fn inverse(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> (f64, f64, f64) {
    let l = wrap_rad(lon2 - lon1);
    let u1 = ((1.0 - F) * lat1.tan()).atan();
    let u2 = ((1.0 - F) * lat2.tan()).atan();
    let (su1, cu1) = u1.sin_cos();
    let (su2, cu2) = u2.sin_cos();
    let mut lambda = l;
    for _ in 0..200 {
        let (sl, cl) = lambda.sin_cos();
        let sin_sigma = ((cu2 * sl).powi(2) + (cu1 * su2 - su1 * cu2 * cl).powi(2)).sqrt();
        if sin_sigma == 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let cos_sigma = su1 * su2 + cu1 * cu2 * cl;
        let sigma = sin_sigma.atan2(cos_sigma);
        let sin_alpha = cu1 * cu2 * sl / sin_sigma;
        let cos2_alpha = 1.0 - sin_alpha * sin_alpha;
        let cos_2sm = if cos2_alpha == 0.0 { 0.0 } else { cos_sigma - 2.0 * su1 * su2 / cos2_alpha };
        let c = F / 16.0 * cos2_alpha * (4.0 + F * (4.0 - 3.0 * cos2_alpha));
        let next = l + (1.0 - c) * F * sin_alpha
            * (sigma + c * sin_sigma * (cos_2sm + c * cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)));
        if (next - lambda).abs() < 1e-12 {
            lambda = next;
            let u_sq = cos2_alpha * (A * A - B * B) / (B * B);
            let ka = 1.0 + u_sq / 16384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
            let kb = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));
            let delta = kb * sin_sigma
                * (cos_2sm
                    + kb / 4.0
                        * (cos_sigma * (-1.0 + 2.0 * cos_2sm * cos_2sm)
                            - kb / 6.0 * cos_2sm * (-3.0 + 4.0 * sin_sigma * sin_sigma) * (-3.0 + 4.0 * cos_2sm * cos_2sm)));
            let s = B * ka * (sigma - delta);
            let (sl, cl) = lambda.sin_cos();
            let az1 = (cu2 * sl).atan2(cu1 * su2 - su1 * cu2 * cl);
            let az2 = (cu1 * sl).atan2(-su1 * cu2 + cu1 * su2 * cl);
            return (s, az1.rem_euclid(2.0 * std::f64::consts::PI), az2.rem_euclid(2.0 * std::f64::consts::PI));
        }
        lambda = next;
    }
    // A sphere of the mean radius.
    let r = (2.0 * A + B) / 3.0;
    let (s1, c1) = lat1.sin_cos();
    let (s2, c2) = lat2.sin_cos();
    let d = (s1 * s2 + c1 * c2 * l.cos()).clamp(-1.0, 1.0).acos();
    let az1 = (l.sin() * c2).atan2(c1 * s2 - s1 * c2 * l.cos());
    let az2 = (l.sin() * c1).atan2(-c2 * s1 + s2 * c1 * l.cos());
    (r * d, az1.rem_euclid(2.0 * std::f64::consts::PI), az2.rem_euclid(2.0 * std::f64::consts::PI))
}

/// Points along the shortest way from `a` to `b` on a sphere, both
/// included, at most `step` radians apart. Radians in and out.
pub fn great_circle(a: (f64, f64), b: (f64, f64), step: f64) -> Vec<(f64, f64)> {
    let unit = |(lat, lon): (f64, f64)| {
        let (sl, cl) = f64::sin_cos(lat);
        let (so, co) = f64::sin_cos(lon);
        v3(cl * co, cl * so, sl)
    };
    let (ua, ub) = (unit(a), unit(b));
    let angle = ua.cross(ub).len().atan2(ua.dot(ub));
    let steps = (angle / step.max(1e-6)).ceil().max(1.0) as u32;
    (0..=steps)
        .map(|i| {
            let t = f64::from(i) / f64::from(steps);
            let s = angle.sin();
            let u = if s < 1e-12 {
                ua * (1.0 - t) + ub * t
            } else {
                ua * (((1.0 - t) * angle).sin() / s) + ub * ((t * angle).sin() / s)
            }
            .norm();
            (u.z.clamp(-1.0, 1.0).asin(), u.y.atan2(u.x))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn lla_ecef_known_points() {
        let p = lla_to_ecef(0.0, 0.0, 0.0);
        assert!(close(p.x, A, 1e-6) && close(p.y, 0.0, 1e-6) && close(p.z, 0.0, 1e-6));
        let n = lla_to_ecef(90f64.to_radians(), 0.0, 0.0);
        assert!(close(n.z, B, 1e-3), "{n:?}");
        let e = lla_to_ecef(0.0, 90f64.to_radians(), 1000.0);
        assert!(close(e.y, A + 1000.0, 1e-6));
    }

    #[test]
    fn lla_round_trips() {
        for (lat, lon, alt) in [(37.5, -122.1, 9000.0), (-33.9, 151.2, 12.0), (89.0, 10.0, 500.0), (-60.0, -179.9, 0.0)] {
            let p = lla_to_ecef(f64::to_radians(lat), f64::to_radians(lon), alt);
            let (la, lo, al) = ecef_to_lla(p);
            assert!(close(la.to_degrees(), lat, 1e-9), "{lat} {}", la.to_degrees());
            assert!(close(lo.to_degrees(), lon, 1e-9));
            assert!(close(al, alt, 1e-4), "{alt} {al}");
        }
    }

    #[test]
    fn ray_hits_and_misses() {
        let eye = v3(A + 10_000.0, 0.0, 0.0);
        let t = ray_ellipsoid(eye, v3(-1.0, 0.0, 0.0), 0.0).unwrap();
        assert!(close(t, 10_000.0, 1e-6));
        assert!(ray_ellipsoid(eye, v3(1.0, 0.0, 0.0), 0.0).is_none());
        assert!(ray_ellipsoid(eye, v3(0.0, 1.0, 0.0), 0.0).is_none());
        // From the pole straight down.
        let top = v3(0.0, 0.0, B + 500.0);
        let t = ray_ellipsoid(top, v3(0.0, 0.0, -1.0), 0.0).unwrap();
        assert!(close(t, 500.0, 1e-6), "{t}");
    }

    #[test]
    fn hidden_behind_the_earth() {
        let eye = v3(A * 3.0, 0.0, 0.0);
        assert!(hidden_by_earth(eye, lla_to_ecef(0.0, 180f64.to_radians(), 10_000.0)));
        assert!(!hidden_by_earth(eye, lla_to_ecef(0.0, 0.0, 10_000.0)));
        assert!(!hidden_by_earth(eye, lla_to_ecef(0.0, 0.0, 0.0)));
    }

    fn dms(d: f64, m: f64, s: f64) -> f64 {
        (d.abs() + m / 60.0 + s / 3600.0).copysign(d).to_radians()
    }

    #[test]
    fn vincenty_flinders_peak_to_buninyong() {
        let (s, a1, a2) = inverse(dms(-37.0, 57.0, 3.72030), dms(144.0, 25.0, 29.52440), dms(-37.0, 39.0, 10.15610), dms(143.0, 55.0, 35.38390));
        assert!(close(s, 54_972.271, 1e-3), "{s}");
        assert!(close(a1, dms(306.0, 52.0, 5.37), 1e-6), "{}", a1.to_degrees());
        // Vincenty gives the reverse azimuth, 127°10′25.07″.
        assert!(close(a2, dms(307.0, 10.0, 25.07), 1e-6), "{}", a2.to_degrees());
    }

    #[test]
    fn inverse_due_east_and_nearly_antipodal() {
        let (s, a1, _) = inverse(0.0, 0.0, 0.0, 1f64.to_radians());
        assert!(close(s, 111_319.49, 0.01) && close(a1, std::f64::consts::FRAC_PI_2, 1e-9), "{s}");
        let (s, _, _) = inverse(0.0, 0.0, 0.5f64.to_radians(), 179.7f64.to_radians());
        assert!(s > 19_900_000.0 && s < 20_100_000.0, "{s}");
    }

    #[test]
    fn mercator_round_trips() {
        for lat in [-80.0_f64, -33.9, 0.0, 51.5, 85.0] {
            let y = mercator_y(lat.to_radians());
            assert!(close(mercator_lat(y).to_degrees(), lat, 1e-9));
            let (_, v) = tile_uv(lat.to_radians(), 0.0);
            assert!(close(tile_lat(v).to_degrees(), lat, 1e-9));
        }
        let (u, v) = tile_uv(MERCATOR_MAX_LAT_DEG.to_radians(), -std::f64::consts::PI);
        assert!(close(u, 0.0, 1e-12) && close(v, 0.0, 1e-9), "{u} {v}");
    }

    #[test]
    fn great_circle_ends_where_asked() {
        let (a, b) = ((0.1, 0.2), (0.7, -1.5));
        let line = great_circle(a, b, 0.01);
        assert!(line.len() > 100);
        let last = line[line.len() - 1];
        assert!(close(line[0].0, a.0, 1e-12) && close(last.0, b.0, 1e-12) && close(last.1, b.1, 1e-12));
    }

    #[test]
    fn body_axes_point_the_right_way() {
        let (lat, lon) = (0.0, 0.0);
        let (n, e, d) = ned(lat, lon);
        let (f, r, dn) = body_axes(lat, lon, 0.0, 0.0, 0.0);
        assert!((f - n).len() < 1e-12 && (r - e).len() < 1e-12 && (dn - d).len() < 1e-12);
        let (f, _, _) = body_axes(lat, lon, 90f64.to_radians(), 0.0, 0.0);
        assert!((f - e).len() < 1e-12, "heading 90 faces east");
        let (f, _, _) = body_axes(lat, lon, 0.0, 30f64.to_radians(), 0.0);
        assert!(f.dot(-d) > 0.49, "pitch up climbs");
        let (_, r, _) = body_axes(lat, lon, 0.0, 0.0, 30f64.to_radians());
        assert!(r.dot(d) > 0.49, "roll right drops the right wing");
    }
}

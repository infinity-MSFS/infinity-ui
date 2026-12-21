//! The patch of the world the map layers are drawn for: land in detail, the
//! street map and the relief are each drawn once into a texture covering
//! it, in Web Mercator, and the Earth is shaded from those every frame on
//! the globe and on the flat map alike. Pure, so it is tested on the host.
//!
//! Positions here are tile coordinates, 0..1 across the world (`u` east
//! from 180° W, `v` south from 85° N); see `math::tile_uv`.

use super::camera::Pose;
use super::math::{WORLD_M, tile_uv};

/// The window is this many tiles of its zoom across, and down.
pub const TILES: u32 = 8;
/// Coarsest zoom: eight tiles of it are the whole world.
const MIN_Z: u8 = 3;
const MAX_Z: u8 = 21;
/// However far a tilted view reaches, the window covers only this many
/// ranges around what is looked at; beyond, the Earth is plainer.
const REACH_RANGES: f64 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub z: u8,
    /// Its north-west tile at that zoom.
    pub x0: u32,
    pub y0: u32,
}

/// What the view shows, in tile coordinates. `u` is unwrapped about the
/// middle of the view, so it may run past 0 or 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub u_min: f64,
    pub u_max: f64,
    pub v_min: f64,
    pub v_max: f64,
}

impl Extent {
    /// The whole world.
    pub const WORLD: Extent = Extent {
        u_min: 0.0,
        u_max: 1.0,
        v_min: 0.0,
        v_max: 1.0,
    };

    pub fn span(&self) -> f64 {
        (self.u_max - self.u_min).max(self.v_max - self.v_min)
    }

    /// What a view shows of the Earth, found by looking under a grid of
    /// pixels.
    pub fn of(pose: &Pose) -> Extent {
        let (lat0, lon0) = (pose.target.lat_deg.to_radians(), pose.target.lon_deg.to_radians());
        let (cu, cv) = tile_uv(lat0, lon0);
        // Ground metres per unit of `u` where the view is.
        let per_u = WORLD_M * lat0.cos().max(0.02);
        let reach = REACH_RANGES * pose.range_m / per_u;
        let mut e = Extent {
            u_min: cu,
            u_max: cu,
            v_min: cv,
            v_max: cv,
        };
        let (nx, ny) = (12, 8);
        let mut hits = 0;
        for i in 0..=nx {
            for j in 0..=ny {
                let x = pose.width * f64::from(i) / f64::from(nx);
                let y = pose.height * f64::from(j) / f64::from(ny);
                let Some(g) = pose.pick(x, y) else { continue };
                hits += 1;
                let (mut u, v) = tile_uv(g.lat_deg.to_radians(), g.lon_deg.to_radians());
                u -= (u - cu + 0.5).floor();
                let (u, v) = (u.clamp(cu - reach, cu + reach), v.clamp(cv - reach, cv + reach));
                e.u_min = e.u_min.min(u);
                e.u_max = e.u_max.max(u);
                e.v_min = e.v_min.min(v);
                e.v_max = e.v_max.max(v);
            }
        }
        // Most of the grid in space: the whole Earth is in view.
        if hits < (nx + 1) * (ny + 1) / 3 && !pose.is_flat() {
            return Extent::WORLD;
        }
        e.v_min = e.v_min.clamp(0.0, 1.0);
        e.v_max = e.v_max.clamp(0.0, 1.0);
        if e.u_max - e.u_min >= 1.0 {
            e.u_min = cu - 0.5;
            e.u_max = cu + 0.5;
        }
        e
    }
}

impl Window {
    /// Across, in tile coordinates.
    pub fn size(&self) -> f64 {
        f64::from(TILES) / f64::from(1u32 << self.z)
    }

    pub fn u0(&self) -> f64 {
        f64::from(self.x0) / f64::from(1u32 << self.z)
    }

    pub fn v0(&self) -> f64 {
        f64::from(self.y0) / f64::from(1u32 << self.z)
    }

    /// The finest window that holds an extent, with a tile to spare all
    /// round.
    pub fn around(e: &Extent) -> Window {
        let span = e.span().max(1e-9);
        let z = (f64::from(TILES - 2) / span).log2().floor().clamp(f64::from(MIN_Z), f64::from(MAX_Z)) as u8;
        let n = 1i64 << z;
        if z == MIN_Z {
            return Window { z, x0: 0, y0: 0 };
        }
        let centre = |a: f64, b: f64| ((a + b) / 2.0 * n as f64).floor() as i64;
        let half = i64::from(TILES / 2);
        let x0 = (centre(e.u_min, e.u_max) - half + 1).rem_euclid(n) as u32;
        let y0 = (centre(e.v_min, e.v_max) - half + 1).clamp(0, n - i64::from(TILES)) as u32;
        Window { z, x0, y0 }
    }

    /// Whether it holds an extent.
    pub fn holds(&self, e: &Extent) -> bool {
        if self.z == MIN_Z {
            return true;
        }
        let du = (e.u_min - self.u0()).rem_euclid(1.0);
        du + (e.u_max - e.u_min) <= self.size() + 1e-12
            && e.v_min >= self.v0() - 1e-12
            && e.v_max <= self.v0() + self.size() + 1e-12
    }

    /// Keep this window, or move to a better one for an extent: only when
    /// this one no longer holds it or is coarser than it should be.
    pub fn follow(current: Option<Window>, e: &Extent) -> Window {
        let ideal = Window::around(e);
        match current {
            Some(w) if w.z >= ideal.z && w.z <= ideal.z + 1 && w.holds(e) => w,
            _ => ideal,
        }
    }

    /// Where a point falls in it, 0..1 across and down; `u` wraps.
    #[cfg(test)]
    pub fn local(&self, u: f64, v: f64) -> (f64, f64) {
        ((u - self.u0()).rem_euclid(1.0) / self.size(), (v - self.v0()) / self.size())
    }

    /// Where a box whose west edge is at `u` and north edge at `v`, `w`
    /// wide, goes in the window: its left and top, 0..1 across. One that
    /// starts west of the window and reaches into it is put to its left.
    pub fn place(&self, u: f64, v: f64, w: f64) -> (f64, f64) {
        let mut d = (u - self.u0()).rem_euclid(1.0);
        if d + w > 1.0 + 1e-12 {
            d -= 1.0;
        }
        (d / self.size(), (v - self.v0()) / self.size())
    }

    /// The tiles of a zoom that cover an extent, nearest its middle first,
    /// at most `most`: each tile's `x` (wrapped), `y`, and its place in the
    /// window as left, top and size, in units of the window.
    pub fn tiles(&self, z: u8, e: &Extent, most: usize) -> Vec<(u32, u32, [f64; 3])> {
        let n = f64::from(1u32 << z);
        let size = 1.0 / n / self.size();
        let (cu, cv) = ((e.u_min + e.u_max) / 2.0, (e.v_min + e.v_max) / 2.0);
        let (x0, x1) = ((e.u_min * n).floor() as i64, (e.u_max * n).ceil() as i64);
        let (y0, y1) = ((e.v_min * n).floor().max(0.0) as i64, (e.v_max * n).ceil().min(n) as i64);
        let wide = (x1 - x0).min(n as i64);
        let mut out = Vec::new();
        for yi in y0..y1 {
            for xi in x0..x0 + wide {
                let x = xi.rem_euclid(n as i64) as u32;
                let (left, top) = self.place(f64::from(x) / n, yi as f64 / n, 1.0 / n);
                out.push((x, yi as u32, [left, top, size]));
            }
        }
        let away = |(x, y, _): &(u32, u32, [f64; 3])| {
            let u = (f64::from(*x) + 0.5) / n;
            let v = (f64::from(*y) + 0.5) / n;
            let du = (u - cu + 0.5).rem_euclid(1.0) - 0.5;
            du * du + (v - cv) * (v - cv)
        };
        out.sort_by(|a, b| away(a).total_cmp(&away(b)));
        out.truncate(most);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::GeoPoint;
    use super::*;

    fn extent(u: f64, v: f64, half: f64) -> Extent {
        Extent {
            u_min: u - half,
            u_max: u + half,
            v_min: v - half,
            v_max: v + half,
        }
    }

    #[test]
    fn a_window_holds_what_it_was_made_for() {
        for e in [extent(0.3, 0.4, 0.001), extent(0.999, 0.3, 0.004), extent(0.0005, 0.6, 0.0003), extent(0.5, 0.5, 0.2)] {
            let w = Window::around(&e);
            assert!(w.holds(&e), "{e:?} {w:?}");
            assert!(w.size() <= 1.0);
        }
        // Small: finely.
        let w = Window::around(&extent(0.3, 0.4, 0.001));
        assert!(w.size() < 0.008 && w.size() >= 0.002, "{}", w.size());
    }

    #[test]
    fn far_out_is_the_whole_world() {
        let w = Window::around(&Extent::WORLD);
        assert_eq!((w.z, w.x0, w.y0), (3, 0, 0));
        assert!(w.holds(&extent(0.9, 0.5, 0.3)));
    }

    #[test]
    fn a_window_stays_while_it_serves() {
        let e = extent(0.30, 0.40, 0.001);
        let w = Window::around(&e);
        let nudged = extent(0.3002, 0.4001, 0.001);
        assert_eq!(Window::follow(Some(w), &nudged), w);
        // Far away, or much closer in: a new one.
        assert_ne!(Window::follow(Some(w), &extent(0.5, 0.5, 0.001)), w);
        assert_ne!(Window::follow(Some(w), &extent(0.3, 0.4, 0.0001)), w);
    }

    #[test]
    fn local_coordinates_wrap_round_the_world() {
        let w = Window { z: 6, x0: 62, y0: 20 };
        let (x, _) = w.local(0.0, 0.35);
        assert!((x - 0.25).abs() < 1e-12, "{x}");
        let (x, y) = w.local(62.0 / 64.0, 20.0 / 64.0);
        assert!(x.abs() < 1e-12 && y.abs() < 1e-12);
    }

    #[test]
    fn tiles_are_those_in_view_nearest_first() {
        let e = extent(0.3, 0.4, 0.001);
        let w = Window::around(&e);
        let tiles = w.tiles(w.z, &e, 100);
        // Four tiles and a bit across: five each way at most.
        assert!(!tiles.is_empty() && tiles.len() <= 25, "{}", tiles.len());
        let n = f64::from(1u32 << w.z);
        let (x, y, [left, top, size]) = tiles[0];
        assert!(((f64::from(x) + 0.5) / n - 0.3).abs() < 1.0 / n);
        assert!(((f64::from(y) + 0.5) / n - 0.4).abs() < 1.0 / n);
        assert!((size - 1.0 / f64::from(TILES)).abs() < 1e-12 && left >= 0.0 && top >= 0.0);
        // A zoom finer than the window's: more of them.
        let finer = w.tiles(w.z + 1, &e, 100);
        assert!(finer.len() >= tiles.len() * 2, "{} {}", finer.len(), tiles.len());
        assert_eq!(w.tiles(w.z + 1, &e, 3).len(), 3);
        // A coarser one: tiles as big as the window, from left of it, which
        // between them cover the view.
        let coarse = w.tiles(w.z - 3, &e, 100);
        assert!(!coarse.is_empty() && coarse.len() <= 4, "{}", coarse.len());
        let (cu, cv) = w.local(0.3, 0.4);
        assert!(coarse.iter().any(|(_, _, [left, top, size])| {
            (*size - 1.0).abs() < 1e-12 && *left <= cu && cu <= left + size && *top <= cv && cv <= top + size
        }));
    }

    #[test]
    fn the_whole_world_window_places_tiles_in_order() {
        let w = Window::around(&Extent::WORLD);
        assert_eq!(w.place(0.0, 0.0, 0.125), (0.0, 0.0));
        let (left, _) = w.place(0.875, 0.0, 0.125);
        assert!((left - 0.875).abs() < 1e-12);
        assert_eq!(w.tiles(3, &Extent::WORLD, 100).len(), 64);
    }

    #[test]
    fn a_view_finds_its_extent() {
        let target = GeoPoint {
            lat_deg: 36.0,
            lon_deg: -115.0,
        };
        let pose = Pose::new(target, 100_000.0, 0.0, 0.0, 1200.0, 800.0);
        let e = Extent::of(&pose);
        let (u, v) = tile_uv(36f64.to_radians(), -115f64.to_radians());
        assert!(e.u_min < u && u < e.u_max && e.v_min < v && v < e.v_max);
        assert!(e.span() < 0.01, "{}", e.span());
        let far = Pose::new(target, 1.5e7, 0.0, 0.0, 1200.0, 800.0);
        assert_eq!(Extent::of(&far), Extent::WORLD);
        let flat = Pose::flat(target, 100_000.0, 0.0, 1200.0, 800.0);
        let ef = Extent::of(&flat);
        assert!((ef.span() / e.span() - 1.0).abs() < 0.1, "{} {}", ef.span(), e.span());
    }
}

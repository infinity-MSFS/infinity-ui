//! The line-art base map: Natural Earth coastlines, a land mask and the
//! graticule. Formats are described in `tools/globe-data.py`.

use super::math::lla_to_ecef;

static COAST: &[u8] = include_bytes!("data/coast.bin");
static LAND: &[u8] = include_bytes!("data/land.bin");

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn i16_at(b: &[u8], i: usize) -> Option<i16> {
    Some(i16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn push_deg(out: &mut Vec<f32>, lat_deg: f64, lon_deg: f64) {
    let p = lla_to_ecef(lat_deg.to_radians(), lon_deg.to_radians(), 0.0);
    out.extend_from_slice(&p.f32());
}

/// Coastlines as `GL_LINES` vertex pairs, ECEF metres.
pub fn coastlines() -> Vec<f32> {
    let b = COAST;
    let mut out = Vec::new();
    let Some(lines) = u32_at(b, 0) else {
        return out;
    };
    let mut i = 4;
    for _ in 0..lines {
        let Some(n) = u32_at(b, i) else { break };
        i += 4;
        let mut prev: Option<(f64, f64)> = None;
        for _ in 0..n {
            let (Some(lon), Some(lat)) = (i16_at(b, i), i16_at(b, i + 2)) else {
                return out;
            };
            i += 4;
            let p = (
                f64::from(lat) * 90.0 / 32767.0,
                f64::from(lon) * 180.0 / 32767.0,
            );
            if let Some(q) = prev {
                push_deg(&mut out, q.0, q.1);
                push_deg(&mut out, p.0, p.1);
            }
            prev = Some(p);
        }
    }
    out
}

/// Every 10°, as `GL_LINES` vertex pairs.
pub fn graticule() -> Vec<f32> {
    let mut out = Vec::new();
    for lon in (-180..180).step_by(10) {
        for lat in -90..90 {
            push_deg(&mut out, f64::from(lat), f64::from(lon));
            push_deg(&mut out, f64::from(lat + 1), f64::from(lon));
        }
    }
    for lat in (-80..=80).step_by(10) {
        for lon in -180..180 {
            push_deg(&mut out, f64::from(lat), f64::from(lon));
            push_deg(&mut out, f64::from(lat), f64::from(lon + 1));
        }
    }
    out
}

/// The land mask: width, height and one byte per texel (255 land, 0 sea),
/// equirectangular from the north-west corner.
pub fn land_mask() -> (u32, u32, Vec<u8>) {
    let b = LAND;
    let (Some(w), Some(h)) = (u16_at(b, 0), u16_at(b, 2)) else {
        return (1, 1, vec![0]);
    };
    let total = usize::from(w) * usize::from(h);
    let mut out = Vec::with_capacity(total);
    let mut value = 0u8;
    let mut i = 4;
    while let Some(run) = u16_at(b, i) {
        let run = usize::from(run).min(total - out.len());
        out.resize(out.len() + run, value);
        value ^= 255;
        i += 2;
    }
    out.resize(total, 0);
    (u32::from(w), u32::from(h), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_decodes() {
        let c = coastlines();
        assert!(c.len() > 300_000, "{}", c.len());
        assert_eq!(c.len() % 6, 0);
        let (w, h, m) = land_mask();
        assert_eq!((w, h), (4096, 2048));
        assert_eq!(m.len(), (w * h) as usize);
        let at = |lat: f64, lon: f64| {
            let x = ((lon + 180.0) / 360.0 * f64::from(w)) as usize;
            let y = ((90.0 - lat) / 180.0 * f64::from(h)) as usize;
            m[y * w as usize + x]
        };
        assert_eq!(at(40.0, -100.0), 255, "Kansas is land");
        assert_eq!(at(0.0, -140.0), 0, "the Pacific is sea");
        assert_eq!(at(-85.0, 0.0), 255, "Antarctica");
    }
}

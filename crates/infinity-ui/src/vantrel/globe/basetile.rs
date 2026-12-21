//! The detailed base map, one 10° tile at a time: Natural Earth 1:10m
//! coastlines, land, lakes, borders, rivers and places, as the app serves
//! them. Pure, so it is tested on the host.
//!
//! A tile's west edge is `-180 + 10 tx` and its south edge `-90 + 10 ty`.
//! Its bytes, little-endian: u8 version (1), then sections to the end, each
//! u8 kind, u32 item count and the items. Kinds: 1 coastline, 2 land, 3
//! lakes, 4 borders, 5 rivers (lines or rings: u8 rank, u32 point count,
//! then that many u16 x, u16 y, the fraction of the tile east and north
//! times 65535), 6 places (u16 x, u16 y, u8 rank, u8 flags: 1 national
//! capital, 2 regional capital, u8 name length, the name in UTF-8). Rings
//! are closed without repeating their first point and filled even-odd.
//! Lower ranks matter more. No bytes at all is a tile of open sea.

/// The size of a tile, degrees.
pub const TILE_DEG: f64 = 10.0;
/// Tiles round the world, and from pole to pole.
pub const ACROSS: u16 = 36;
pub const UP: u16 = 18;

/// A line or a ring, `(lat, lon)` in degrees.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub rank: u8,
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Place {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub rank: u8,
    pub capital: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct BaseTile {
    pub coast: Vec<Line>,
    pub land: Vec<Line>,
    pub lakes: Vec<Line>,
    pub borders: Vec<Line>,
    /// Most important first.
    pub rivers: Vec<Line>,
    /// Most important first.
    pub places: Vec<Place>,
}

/// The south-west corner of a tile, degrees.
pub fn corner(tx: u16, ty: u16) -> (f64, f64) {
    (-90.0 + TILE_DEG * f64::from(ty), -180.0 + TILE_DEG * f64::from(tx))
}

/// The tile a point is in.
#[cfg(test)]
pub fn tile_of(lat_deg: f64, lon_deg: f64) -> (u16, u16) {
    let tx = ((lon_deg + 180.0) / TILE_DEG).floor().clamp(0.0, f64::from(ACROSS - 1));
    let ty = ((lat_deg + 90.0) / TILE_DEG).floor().clamp(0.0, f64::from(UP - 1));
    (tx as u16, ty as u16)
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }

    fn u16(&mut self) -> Option<u16> {
        let v = u16::from_le_bytes(self.b.get(self.i..self.i + 2)?.try_into().ok()?);
        self.i += 2;
        Some(v)
    }

    fn u32(&mut self) -> Option<u32> {
        let v = u32::from_le_bytes(self.b.get(self.i..self.i + 4)?.try_into().ok()?);
        self.i += 4;
        Some(v)
    }

    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let v = self.b.get(self.i..self.i + n)?;
        self.i += n;
        Some(v)
    }
}

/// A tile from its bytes; `None` if they are not one.
pub fn decode(tx: u16, ty: u16, bytes: &[u8]) -> Option<BaseTile> {
    let mut tile = BaseTile::default();
    if bytes.is_empty() {
        return Some(tile);
    }
    let (south, west) = corner(tx, ty);
    let at = |x: u16, y: u16| {
        (
            south + f64::from(y) / 65535.0 * TILE_DEG,
            west + f64::from(x) / 65535.0 * TILE_DEG,
        )
    };
    let mut r = Reader { b: bytes, i: 0 };
    if r.u8()? != 1 {
        return None;
    }
    while r.i < bytes.len() {
        let kind = r.u8()?;
        let count = r.u32()? as usize;
        if kind == 6 {
            for _ in 0..count {
                let (x, y) = (r.u16()?, r.u16()?);
                let (rank, flags, len) = (r.u8()?, r.u8()?, r.u8()?);
                let name = String::from_utf8_lossy(r.bytes(usize::from(len))?).into_owned();
                let (lat_deg, lon_deg) = at(x, y);
                tile.places.push(Place {
                    lat_deg,
                    lon_deg,
                    rank,
                    capital: flags & 1 != 0,
                    name,
                });
            }
            continue;
        }
        let mut lines = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let rank = r.u8()?;
            let n = r.u32()? as usize;
            if n > bytes.len() / 4 {
                return None;
            }
            let mut points = Vec::with_capacity(n);
            for _ in 0..n {
                let (x, y) = (r.u16()?, r.u16()?);
                points.push(at(x, y));
            }
            lines.push(Line { rank, points });
        }
        match kind {
            1 => tile.coast = lines,
            2 => tile.land = lines,
            3 => tile.lakes = lines,
            4 => tile.borders = lines,
            5 => tile.rivers = lines,
            // A kind from a later version: skipped, its length is known.
            _ => {}
        }
    }
    tile.rivers.sort_by_key(|l| l.rank);
    tile.places.sort_by_key(|p| (p.rank, !p.capital));
    Some(tile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(rank: u8, pts: &[(u16, u16)]) -> Vec<u8> {
        let mut b = vec![rank];
        b.extend((pts.len() as u32).to_le_bytes());
        for (x, y) in pts {
            b.extend(x.to_le_bytes());
            b.extend(y.to_le_bytes());
        }
        b
    }

    fn section(kind: u8, items: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![kind];
        b.extend((items.len() as u32).to_le_bytes());
        for item in items {
            b.extend(item);
        }
        b
    }

    #[test]
    fn decodes_each_kind() {
        let mut b = vec![1u8];
        b.extend(section(1, &[line(0, &[(0, 0), (65535, 65535)])]));
        b.extend(section(2, &[line(0, &[(0, 0), (65535, 0), (65535, 65535), (0, 65535)])]));
        b.extend(section(5, &[line(7, &[(1, 1), (2, 2)]), line(2, &[(3, 3), (4, 4)])]));
        let mut place = Vec::new();
        place.extend(32767u16.to_le_bytes());
        place.extend(0u16.to_le_bytes());
        place.extend([3, 1, 5]);
        place.extend(b"Paris");
        b.extend(section(6, &[place]));
        b.extend(section(9, &[]));
        // Tile 18, 13: 0° to 10° E, 40° to 50° N.
        let t = decode(18, 13, &b).unwrap();
        assert_eq!(t.coast[0].points, vec![(40.0, 0.0), (50.0, 10.0)]);
        assert_eq!(t.land[0].points.len(), 4);
        assert_eq!(t.rivers.iter().map(|l| l.rank).collect::<Vec<_>>(), [2, 7], "most important first");
        let p = &t.places[0];
        assert_eq!((p.name.as_str(), p.rank, p.capital), ("Paris", 3, true));
        assert!((p.lon_deg - 5.0).abs() < 1e-3 && (p.lat_deg - 40.0).abs() < 1e-12);
        assert!(t.lakes.is_empty() && t.borders.is_empty());
    }

    #[test]
    fn empty_is_open_sea_and_garbage_is_refused() {
        assert_eq!(decode(0, 0, &[]), Some(BaseTile::default()));
        assert_eq!(decode(0, 0, &[2]), None);
        assert_eq!(decode(0, 0, &[1, 1, 5, 0, 0, 0]), None, "cut short");
    }

    #[test]
    fn tiles_cover_the_world() {
        assert_eq!(tile_of(-90.0, -180.0), (0, 0));
        assert_eq!(tile_of(90.0, 180.0), (35, 17));
        assert_eq!(tile_of(51.5, -0.1), (17, 14));
        assert_eq!(corner(17, 14), (50.0, -10.0));
    }
}

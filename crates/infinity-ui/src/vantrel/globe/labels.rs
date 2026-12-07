//! Where labels go: beside their unit, clear of each other and of every
//! symbol, or not at all. Pure, so it is tested on the host.

/// Line heights of a label, CSS pixels (11 px and 10 px text at 1.25).
pub const MAIN_LINE_PX: f64 = 14.0;
pub const SUB_LINE_PX: f64 = 12.5;
/// Half the size of a unit's symbol, for keeping labels off it.
pub const SYMBOL_HALF_PX: f64 = 9.0;
/// Space kept between labels.
const PAD_PX: f64 = 2.0;

/// The width of a label's text. The font is monospaced, so it is known
/// without asking the browser to lay it out.
pub fn text_width(text: &str, font_px: f64) -> f64 {
    text.chars().count() as f64 * font_px * 0.6
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn around(x: f64, y: f64, half: f64) -> Self {
        Self {
            x0: x - half,
            y0: y - half,
            x1: x + half,
            y1: y + half,
        }
    }

    fn hits(&self, o: &Rect) -> bool {
        self.x0 < o.x1 + PAD_PX && o.x0 < self.x1 + PAD_PX && self.y0 < o.y1 + PAD_PX && o.y0 < self.y1 + PAD_PX
    }

    fn within(&self, width: f64, height: f64) -> bool {
        self.x0 >= 0.0 && self.y0 >= 0.0 && self.x1 <= width && self.y1 <= height
    }
}

/// Where a label sits around its unit, in order of preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Right,
    Left,
    UpRight,
    DownRight,
    UpLeft,
    DownLeft,
}

const SPOTS: [Spot; 6] = [
    Spot::Right,
    Spot::Left,
    Spot::UpRight,
    Spot::DownRight,
    Spot::UpLeft,
    Spot::DownLeft,
];

impl Spot {
    /// The label hangs to the left of its anchor.
    pub fn leftward(self) -> bool {
        matches!(self, Spot::Left | Spot::UpLeft | Spot::DownLeft)
    }

    /// The box a `w`×`h` label covers here, for a unit at `x`, `y`.
    pub fn rect(self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        let (x0, y0) = match self {
            Spot::Right => (x + 14.0, y - MAIN_LINE_PX / 2.0),
            Spot::Left => (x - 14.0 - w, y - MAIN_LINE_PX / 2.0),
            Spot::UpRight => (x + 8.0, y - 12.0 - h),
            Spot::DownRight => (x + 8.0, y + 12.0),
            Spot::UpLeft => (x - 8.0 - w, y - 12.0 - h),
            Spot::DownLeft => (x - 8.0 - w, y + 12.0),
        };
        Rect {
            x0,
            y0,
            x1: x0 + w,
            y1: y0 + h,
        }
    }
}

/// A label that would like to be shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Want {
    /// The unit, on screen.
    pub x: f64,
    pub y: f64,
    /// Both lines.
    pub w_full: f64,
    pub h_full: f64,
    /// The first line alone.
    pub w_short: f64,
    /// Must be shown even if it overlaps something, e.g. the selected unit.
    pub always: bool,
    /// Where it was last frame; tried first so labels do not hop about.
    pub prefer: Option<Spot>,
}

/// Where a label went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Put {
    pub spot: Spot,
    /// Only the first line fitted.
    pub short: bool,
}

/// Place labels in order: earlier ones win. `obstacles` are the symbols
/// and anything else labels must not cover.
pub fn layout(wants: &[Want], obstacles: &[Rect], width: f64, height: f64) -> Vec<Option<Put>> {
    let mut taken: Vec<Rect> = obstacles.to_vec();
    wants
        .iter()
        .map(|w| {
            let mut order = Vec::with_capacity(SPOTS.len() + 1);
            order.extend(w.prefer);
            order.extend(SPOTS.iter().copied().filter(|s| Some(*s) != w.prefer));
            let shapes = [(false, w.w_full, w.h_full), (true, w.w_short, MAIN_LINE_PX)];
            let mut found = None;
            'search: for (short, lw, lh) in shapes {
                for &spot in &order {
                    let r = spot.rect(w.x, w.y, lw, lh);
                    // Its own symbol is among the obstacles; spots clear it.
                    if r.within(width, height) && !taken.iter().any(|t| t.hits(&r)) {
                        found = Some((Put { spot, short }, r));
                        break 'search;
                    }
                }
            }
            if found.is_none() && w.always {
                let spot = w.prefer.unwrap_or(Spot::Right);
                found = Some((Put { spot, short: false }, spot.rect(w.x, w.y, w.w_full, w.h_full)));
            }
            let (put, r) = found?;
            taken.push(r);
            Some(put)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(x: f64, y: f64) -> Want {
        Want {
            x,
            y,
            w_full: 60.0,
            h_full: MAIN_LINE_PX + SUB_LINE_PX,
            w_short: 40.0,
            always: false,
            prefer: None,
        }
    }

    fn symbols(wants: &[Want]) -> Vec<Rect> {
        wants.iter().map(|w| Rect::around(w.x, w.y, SYMBOL_HALF_PX)).collect()
    }

    #[test]
    fn a_lone_label_goes_right() {
        let w = [want(100.0, 100.0)];
        let put = layout(&w, &symbols(&w), 800.0, 600.0);
        assert_eq!(
            put,
            [Some(Put {
                spot: Spot::Right,
                short: false
            })]
        );
    }

    #[test]
    fn a_label_at_the_right_edge_goes_left() {
        let w = [want(790.0, 100.0)];
        let put = layout(&w, &symbols(&w), 800.0, 600.0);
        assert_eq!(put[0].map(|p| p.spot), Some(Spot::Left));
    }

    #[test]
    fn crowded_labels_move_aside_or_drop_out() {
        // Five units in a tight line abreast.
        let w: Vec<Want> = (0..5).map(|i| want(400.0, 300.0 + f64::from(i) * 12.0)).collect();
        let obstacles = symbols(&w);
        let put = layout(&w, &obstacles, 800.0, 600.0);
        assert!(put[0].is_some());
        assert!(put.iter().any(Option::is_none), "{put:?}");
        // Nothing shown overlaps anything else.
        let mut boxes: Vec<Rect> = Vec::new();
        for (w, p) in w.iter().zip(&put) {
            let Some(p) = p else { continue };
            let (lw, lh) = if p.short { (w.w_short, MAIN_LINE_PX) } else { (w.w_full, w.h_full) };
            let r = p.spot.rect(w.x, w.y, lw, lh);
            assert!(!obstacles.iter().chain(&boxes).any(|o| o.hits(&r)), "{r:?}");
            boxes.push(r);
        }
    }

    #[test]
    fn the_selected_label_is_always_shown() {
        let mut w = [want(400.0, 300.0), want(200.0, 200.0)];
        w[1].always = true;
        // Something covers the whole screen.
        let wall = [Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 800.0,
            y1: 600.0,
        }];
        let put = layout(&w, &wall, 800.0, 600.0);
        assert!(put[0].is_none());
        assert!(put[1].is_some());
    }

    #[test]
    fn the_last_spot_is_kept_while_it_fits() {
        let mut w = [want(100.0, 100.0)];
        w[0].prefer = Some(Spot::DownLeft);
        let put = layout(&w, &symbols(&w), 800.0, 600.0);
        assert_eq!(put[0].map(|p| p.spot), Some(Spot::DownLeft));
    }

    #[test]
    fn widths_follow_the_text() {
        assert!((text_width("VIPER 11", 11.0) - 52.8).abs() < 1e-9);
    }
}

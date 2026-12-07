//! Components made for the vantrel desktop app, behind the `vantrel`
//! feature: the 3D theatre globe and the tactical HUD pieces around it.
//!
//! They follow the accent ramp like everything else, but their unit colours
//! (friendly, hostile, neutral) are fixed: those carry meaning.

pub mod globe;
pub mod hud;

pub use globe::*;
pub use hud::*;

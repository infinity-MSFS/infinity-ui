#![deny(rust_2018_idioms)]
#![warn(missing_debug_implementations)]

pub mod components;
pub mod highlight;
pub mod hooks;
pub mod icons;
pub mod style;
pub mod theme;
#[cfg(feature = "vantrel")]
pub mod vantrel;

pub use components::*;
pub use highlight::Lang;
pub use icons::{Icon, IconData};
pub use theme::{Size, Tone, Variant};

pub mod prelude {
    pub use leptos::prelude::*;

    pub use crate::cn;
    pub use crate::components::*;
    pub use crate::highlight::Lang;
    pub use crate::hooks::*;
    pub use crate::icons::{self, Icon, IconData};
    pub use crate::style::{ClassPart, glass, sunken};
    pub use crate::theme::{Size, Tone, Variant};
}

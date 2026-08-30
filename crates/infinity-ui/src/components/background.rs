//! Animated multi-blob page background.
//!
//! Five soft radial blobs drift on long linear loops over a diagonal base
//! gradient, blended with `hard-light` and passed through a single 14px blur.
//! The banding that a smooth ramp shows on 8-bit displays is broken up by the
//! `iui-dither` noise overlay rather than by an SVG goo filter, which is both
//! smoother and far cheaper on the GPU.
//!
//! Palette values are written as custom properties on the container, so the
//! blobs inherit them and nothing leaks to the document.

use leptos::prelude::*;

use crate::cn;

/// Blob colours and geometry. Channels are bare `r, g, b` triples because the
/// gradients wrap them in `rgba(var(--n), alpha)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlobPalette {
    pub background_start: &'static str,
    pub background_end: &'static str,
    /// The five blob colours, drawn in order.
    pub colors: [&'static str; 5],
    /// Base blob diameter, as a percentage of the container.
    pub size: &'static str,
    pub blend: &'static str,
}

impl Default for BlobPalette {
    fn default() -> Self {
        Self {
            background_start: "rgb(108, 0, 162)",
            background_end: "rgb(0, 17, 82)",
            colors: [
                "18, 113, 255",
                "212, 72, 245",
                "100, 220, 255",
                "235, 115, 55",
                "235, 200, 80",
            ],
            size: "80%",
            blend: "hard-light",
        }
    }
}

impl BlobPalette {
    /// Emerald/teal variant that sits under the accent ramp instead of
    /// fighting it.
    pub const fn accent() -> Self {
        Self {
            background_start: "rgb(6, 78, 59)",
            background_end: "rgb(2, 15, 42)",
            colors: [
                "16, 185, 129",
                "45, 212, 191",
                "100, 220, 255",
                "52, 211, 153",
                "125, 211, 252",
            ],
            size: "80%",
            blend: "hard-light",
        }
    }

    fn style(&self) -> String {
        let [c1, c2, c3, c4, c5] = self.colors;
        format!(
            "--gradient-background-start: {start}; --gradient-background-end: {end}; \
             --first-color: {c1}; --second-color: {c2}; --third-color: {c3}; \
             --fourth-color: {c4}; --fifth-color: {c5}; \
             --size: {size}; --blending-value: {blend};",
            start = self.background_start,
            end = self.background_end,
            size = self.size,
            blend = self.blend,
        )
    }
}

/// One drifting blob: outer element carries the animation and blend mode, the
/// inner element carries the multi-stop radial gradient.
#[component]
fn Blob(
    /// Position + transform-origin + animation utilities.
    position: &'static str,
    /// Diameter as a multiple of `--size`.
    scale: &'static str,
    /// The full `[background:radial-gradient(...)]` arbitrary utility.
    gradient: &'static str,
    opacity: &'static str,
) -> impl IntoView {
    view! {
        <div
            class=cn!(
                "absolute pointer-events-none [mix-blend-mode:var(--blending-value)]",
                position,
            )
            style=format!(
                "width: calc(var(--size) * {scale}); height: calc(var(--size) * {scale});",
            )
        >
            <div class=cn!("w-full h-full", gradient) style=format!("opacity: {opacity};")></div>
        </div>
    }
}

#[component]
pub fn BackgroundGradientAnimation(
    #[prop(optional)] palette: BlobPalette,
    /// Classes for the wrapper that holds `children` above the blobs.
    #[prop(into, optional)]
    class: String,
    /// Classes for the outer container. Defaults to a full-viewport box.
    #[prop(into, optional)]
    container_class: String,
    children: Children,
) -> impl IntoView {
    view! {
        <div
            style=palette.style()
            class=cn!(
                "relative top-0 left-0 h-screen w-screen overflow-hidden iui-dither",
                "bg-[linear-gradient(40deg,var(--gradient-background-start),var(--gradient-background-end))]",
                container_class,
            )
        >
            // Children sit above the blobs so an in-content dimmer paints in
            // front of them, which is what keeps the gradient from reading as
            // chunky banding.
            <div class=cn!("pointer-events-auto relative z-10", class)>{children()}</div>

            <div class="iui-blobs absolute top-0 left-0 h-full w-full blur-[14px]">
                <Blob
                    position="top-1/2 left-1/2 [transform-origin:center_center] animate-first"
                    scale="1.15"
                    gradient="[background:radial-gradient(circle_at_center,_rgba(var(--first-color),_0.95)_0,_rgba(var(--first-color),_0.55)_32%,_rgba(var(--first-color),_0.18)_55%,_rgba(var(--first-color),_0.06)_68%,_transparent_80%)]"
                    opacity="0.78"
                />
                <Blob
                    position="top-1/4 left-1/2 [transform-origin:calc(50%-360px)] animate-second"
                    scale="0.85"
                    gradient="[background:radial-gradient(circle_at_center,_rgba(var(--second-color),_0.78)_0,_rgba(var(--second-color),_0.42)_30%,_rgba(var(--second-color),_0.13)_52%,_rgba(var(--second-color),_0.048)_66%,_transparent_78%)]"
                    opacity="0.68"
                />
                <Blob
                    position="top-1/2 left-1/3 [transform-origin:calc(50%+420px)] animate-third"
                    scale="1.3"
                    gradient="[background:radial-gradient(circle_at_center,_rgba(var(--third-color),_0.9)_0,_rgba(var(--third-color),_0.5)_32%,_rgba(var(--third-color),_0.16)_56%,_rgba(var(--third-color),_0.05)_70%,_transparent_82%)]"
                    opacity="0.76"
                />
                <Blob
                    position="top-2/3 left-2/3 [transform-origin:calc(50%-220px)] animate-fourth"
                    scale="0.72"
                    gradient="[background:radial-gradient(circle_at_center,_rgba(var(--fourth-color),_0.78)_0,_rgba(var(--fourth-color),_0.4)_36%,_rgba(var(--fourth-color),_0.14)_58%,_rgba(var(--fourth-color),_0.05)_70%,_transparent_84%)]"
                    opacity="0.68"
                />
                <Blob
                    position="top-[45%] left-1/4 [transform-origin:calc(50%-320px)_calc(50%+120px)] animate-fifth"
                    scale="0.63"
                    gradient="[background:radial-gradient(circle_at_center,_rgba(var(--fifth-color),_0.78)_0,_rgba(var(--fifth-color),_0.38)_38%,_rgba(var(--fifth-color),_0.14)_60%,_rgba(var(--fifth-color),_0.055)_72%,_transparent_86%)]"
                    opacity="0.68"
                />
            </div>
        </div>
    }
}

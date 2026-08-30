//! Mount animations without a JS animation runtime.
//!
//! These cover what a marketing page normally reaches for framer-motion to
//! do: an element that rises and fades in on mount, and a paragraph whose
//! words fade in one after another. Both are plain CSS keyframes driven by
//! per-element custom properties, so they cost nothing at runtime and survive
//! being rendered before the wasm bundle has warmed up.

use leptos::prelude::*;

use crate::cn;

/// Fade-and-rise on mount.
///
/// `y` is the travel in pixels (0 fades in place), `duration` and `delay` are
/// seconds. The curve is the house ease-out, `cubic-bezier(0.16, 1, 0.3, 1)`.
#[component]
pub fn Reveal(
    #[prop(default = 12.0)] y: f64,
    #[prop(default = 0.6)] duration: f64,
    #[prop(default = 0.0)] delay: f64,
    /// Render as a heading/section instead of a plain div.
    #[prop(into, optional)]
    tag: Option<&'static str>,
    #[prop(into, optional)] class: String,
    children: Children,
) -> impl IntoView {
    let style = format!("--iui-rise-y: {y}px; --iui-d: {duration}s; --iui-delay: {delay}s;");
    let class = cn!(if y == 0.0 { "iui-fade-up" } else { "iui-rise" }, class);

    match tag {
        Some("h1") => view! {
            <h1 class=class style=style>
                {children()}
            </h1>
        }
        .into_any(),
        Some("h2") => view! {
            <h2 class=class style=style>
                {children()}
            </h2>
        }
        .into_any(),
        Some("section") => view! {
            <section class=class style=style>
                {children()}
            </section>
        }
        .into_any(),
        _ => view! {
            <div class=class style=style>
                {children()}
            </div>
        }
        .into_any(),
    }
}

/// Word-by-word fade-in for a block of copy.
///
/// Each word gets the same `duration` fade, offset by `stagger` seconds per
/// word, which reads as the text being written out rather than snapping in.
#[component]
pub fn TextGenerate(
    #[prop(into)] words: String,
    #[prop(default = 3.0)] duration: f64,
    #[prop(default = 0.09)] stagger: f64,
    #[prop(into, optional)] class: String,
    #[prop(into, optional)] text_class: String,
) -> impl IntoView {
    let text_class = if text_class.is_empty() {
        "text-white text-xl leading-snug tracking-wide text-center".to_string()
    } else {
        text_class
    };

    let spans = words
        .split(' ')
        .filter(|w| !w.is_empty())
        .enumerate()
        .map(|(idx, word)| {
            let style = format!(
                "--iui-d: {duration}s; --iui-delay: {:.2}s;",
                idx as f64 * stagger
            );
            view! {
                <span class="iui-word" style=style>
                    {word.to_string()}
                    " "
                </span>
            }
        })
        .collect_view();

    view! {
        <div class=cn!("font-semibold", class)>
            <div class="mt-2">
                <div class=text_class>{spans}</div>
            </div>
        </div>
    }
}

//! Tactical HUD pieces that sit around the globe: floating panels, unit
//! glyphs, layer chips, stat tiles, command buttons, event rows, context
//! menus and the settings rows of the configuration page.
//!
//! Everything here follows the accent ramp. Only [`Side`] colours and
//! [`Level`] colours are fixed, because they carry meaning.

use leptos::prelude::*;

use crate::cn;
use crate::icons::{Icon, IconData};
use crate::style::{FOCUS_RING, TRANSITION};

use super::globe::Side;

/// Small uppercase label, the HUD's eyebrow.
pub const HUD_LABEL: &str = "text-[10.5px] font-semibold uppercase tracking-[0.14em] text-white/50";
/// Monospace for callsigns, codes and numbers.
pub const HUD_MONO: &str = "font-mono tabular-nums";
/// A floating panel over the globe.
pub const HUD_PANEL: &str =
    "rounded-2xl border border-white/10 bg-black/70 shadow-xl shadow-black/40 backdrop-blur-md";
/// A sunken field: inputs, segmented tracks.
pub const HUD_FIELD: &str = "rounded-lg border border-white/10 bg-black/50";
/// A text input drawn the HUD way.
pub const HUD_INPUT: &str = "w-full min-h-[38px] rounded-lg border border-white/10 bg-black/50 px-2.5 py-2 text-[12.5px] text-white outline-none transition duration-150 placeholder:text-white/30 focus:border-accent-400/60 disabled:opacity-50";

/// How healthy something is, for status lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Level {
    Ok,
    Warn,
    Bad,
    /// Not known, or not running.
    #[default]
    Idle,
}

impl Level {
    pub const fn dot(self) -> &'static str {
        match self {
            Level::Ok => "bg-accent-400 shadow-[0_0_8px] shadow-accent-400/70",
            Level::Warn => "bg-amber-400",
            Level::Bad => "bg-orange-400",
            Level::Idle => "bg-white/30",
        }
    }

    pub const fn text(self) -> &'static str {
        match self {
            Level::Ok => "text-accent-300",
            Level::Warn => "text-amber-300",
            Level::Bad => "text-orange-300",
            Level::Idle => "text-white/55",
        }
    }
}

/// A floating panel. Give it its position with `class`.
#[component]
pub fn HudPanel(
    #[prop(into, optional)] class: String,
    #[prop(into, optional)] label: Option<String>,
    children: Children,
) -> impl IntoView {
    view! {
        <section aria-label=label class=cn!(HUD_PANEL, "overflow-hidden", class)>
            {children()}
        </section>
    }
}

/// The symbol for a side: circle friendly, diamond hostile, dashed diamond
/// unfriendly, square neutral.
#[component]
pub fn SideGlyph(
    #[prop(into)] side: Signal<Side>,
    /// Edge length in pixels.
    #[prop(default = 12.0)]
    size: f64,
    #[prop(optional)] outline: bool,
) -> impl IntoView {
    let style = move || {
        let side = side.get();
        let colour = side.css();
        let (shape, scale) = match side {
            Side::Friendly => ("border-radius:50%;", 1.0),
            Side::Hostile | Side::Unfriendly => ("transform:rotate(45deg);", 0.82),
            Side::Neutral => ("", 0.85),
        };
        let edge = size * scale;
        let fill = if side == Side::Unfriendly {
            format!("border:2px dashed {colour};background:transparent;")
        } else if outline {
            format!("border:2px solid {colour};background:transparent;")
        } else {
            format!("background:{colour};")
        };
        let margin = (size - edge) / 2.0 + 1.0;
        format!(
            "display:inline-block;flex:none;box-sizing:border-box;width:{edge}px;height:{edge}px;margin:0 {margin}px;{shape}{fill}"
        )
    };
    view! { <span aria-hidden="true" style=style></span> }
}

/// A round toggle chip for a map layer.
#[component]
pub fn LayerChip(
    #[prop(into)] label: String,
    #[prop(into)] on: Signal<bool>,
    #[prop(into)] on_toggle: Callback<bool>,
    /// CSS colour of the swatch. Accent if not given.
    #[prop(into, optional)]
    swatch: Option<String>,
) -> impl IntoView {
    let swatch = swatch.unwrap_or_else(|| "rgb(var(--ac-400))".to_owned());
    view! {
        <button
            type="button"
            aria-pressed=move || on.get().to_string()
            class=move || {
                cn!(
                    "flex min-h-8 items-center gap-2 rounded-full border px-3 py-1.5 text-xs backdrop-blur-md",
                    TRANSITION, FOCUS_RING,
                    if on.get() {
                        "border-accent-400/40 bg-accent-900/70 text-white"
                    } else {
                        "border-white/10 bg-black/60 text-white/50 hover:text-white/80"
                    },
                )
            }
            on:click=move |_| on_toggle.run(!on.get_untracked())
        >
            <span
                class="h-2 w-2 rounded-[2px]"
                style=move || format!("background:{swatch};opacity:{};", if on.get() { 1.0 } else { 0.3 })
            ></span>
            {label}
        </button>
    }
}

/// One choice of a [`Segmented`] control.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentOption<T> {
    pub value: T,
    pub label: String,
    /// Drawn before the label as that side's glyph.
    pub side: Option<Side>,
}

impl<T> SegmentOption<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            side: None,
        }
    }

    #[must_use]
    pub fn with_side(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }
}

/// A row of mutually exclusive choices (a radio group).
#[component]
pub fn Segmented<T>(
    #[prop(into)] label: String,
    options: Vec<SegmentOption<T>>,
    #[prop(into)] value: Signal<T>,
    #[prop(into)] on_change: Callback<T>,
    /// Stretch the options to share the width equally.
    #[prop(optional)]
    fill: bool,
    #[prop(into, default = Signal::from(false))] disabled: Signal<bool>,
    #[prop(into, optional)] class: String,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let columns = options.len();
    view! {
        <div
            role="radiogroup"
            aria-label=label
            class=cn!(HUD_FIELD, "gap-0.5 p-0.5", if fill { "grid" } else { "inline-flex" }, class)
            style=fill.then(|| format!("grid-template-columns:repeat({columns},minmax(0,1fr));"))
        >
            {options
                .into_iter()
                .map(|o| {
                    let v = o.value.clone();
                    let picked = {
                        let v = v.clone();
                        move || value.with(|x| *x == v)
                    };
                    let p2 = picked.clone();
                    view! {
                        <button
                            type="button"
                            role="radio"
                            aria-checked=move || picked().to_string()
                            disabled=move || disabled.get()
                            class=move || {
                                cn!(
                                    "flex min-h-8 items-center justify-center gap-2 whitespace-nowrap rounded-md px-3 py-1.5 text-xs",
                                    TRANSITION, FOCUS_RING, "disabled:cursor-not-allowed disabled:opacity-50",
                                    if p2() {
                                        "bg-accent-900/80 font-semibold text-white"
                                    } else {
                                        "text-white/60 hover:text-white/90"
                                    },
                                )
                            }
                            on:click=move |_| on_change.run(v.clone())
                        >
                            {o.side.map(|s| view! { <SideGlyph side=s size=9.0 /> })}
                            {o.label}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// A small labelled value: `ALT  FL240`.
#[component]
pub fn StatTile(#[prop(into)] label: String, #[prop(into)] value: Signal<String>) -> impl IntoView {
    view! {
        <div class="min-w-0">
            <div class=cn!(HUD_LABEL, "text-[9.5px]")>{label}</div>
            <div class=cn!(HUD_MONO, "mt-1 truncate text-[13.5px] text-white/90") data-selectable>
                {move || value.get()}
            </div>
        </div>
    }
}

/// A label on the left, text on the right: one line of a unit's systems.
#[component]
pub fn KeyLine(
    #[prop(into)] label: String,
    #[prop(into)] value: Signal<String>,
    #[prop(into, optional)] hint: Option<String>,
) -> impl IntoView {
    view! {
        <div class="flex gap-2.5 text-[12.5px]" title=hint>
            <span class=cn!(HUD_LABEL, "w-[84px] flex-none pt-0.5 text-[9.5px]")>{label}</span>
            <span class="min-w-0 break-words text-white/85" data-selectable>
                {move || value.get()}
            </span>
        </div>
    }
}

/// A command with its key: `I  Intercept…`.
#[component]
pub fn CommandButton(
    #[prop(into)] label: String,
    #[prop(into, optional)] key: Option<String>,
    #[prop(optional)] icon: Option<IconData>,
    #[prop(into)] on_press: Callback<()>,
    #[prop(optional)] danger: bool,
    #[prop(into, default = Signal::from(false))] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <button
            type="button"
            disabled=move || disabled.get()
            class=cn!(
                "flex min-h-10 items-center gap-2 rounded-lg border bg-white/[0.03] px-2.5 py-2 text-left text-[12.5px] text-white/85",
                TRANSITION, FOCUS_RING, "disabled:cursor-not-allowed disabled:opacity-40",
                if danger {
                    "border-orange-400/25 hover:border-orange-400/60 hover:bg-orange-500/10"
                } else {
                    "border-white/10 hover:border-accent-400/60 hover:bg-accent-500/10"
                },
            )
            on:click=move |_| on_press.run(())
        >
            {icon.map(|i| view! { <Icon icon=i class="h-3.5 w-3.5 text-accent-400" /> })}
            {key.map(|k| view! { <span class=cn!(HUD_MONO, "text-[11px] text-accent-400")>{k}</span> })}
            <span class="min-w-0 flex-1 truncate">{label}</span>
        </button>
    }
}

/// One line of an event log: time, a coloured kind tag, the text.
#[component]
pub fn EventRow(
    #[prop(into)] at: String,
    #[prop(into)] kind: String,
    /// CSS colour of the tag.
    #[prop(into)]
    colour: String,
    #[prop(into)] text: String,
) -> impl IntoView {
    view! {
        <div class="flex items-baseline gap-3 border-b border-white/[0.05] py-1 text-[12.5px]">
            <span class=cn!(HUD_MONO, "flex-none text-[11px] text-white/45")>{at}</span>
            <span
                class=cn!(HUD_MONO, "flex-none rounded border px-1.5 py-px text-[9.5px] tracking-[0.08em]")
                style=format!("color:{colour};border-color:{colour};")
            >
                {kind}
            </span>
            <span class="min-w-0 break-words text-white/85" data-selectable>{text}</span>
        </div>
    }
}

/// A coloured light with a label and, to the right, its value.
#[component]
pub fn StatusLight(
    #[prop(into)] label: String,
    #[prop(into)] value: Signal<String>,
    #[prop(into)] level: Signal<Level>,
    #[prop(into, optional)] hint: Option<String>,
) -> impl IntoView {
    view! {
        <div class="flex items-center gap-2.5 text-[12.5px]" title=hint>
            <span class=move || cn!("h-2 w-2 flex-none rounded-full", level.get().dot())></span>
            <span class="flex-1 text-white/85">{label}</span>
            <span class=move || cn!(HUD_MONO, "text-right text-[12px]", level.get().text()) data-selectable>
                {move || value.get()}
            </span>
        </div>
    }
}

/// `−  2  +`
#[component]
pub fn Stepper(
    #[prop(into)] label: String,
    #[prop(into)] value: Signal<u32>,
    #[prop(into)] on_change: Callback<u32>,
    #[prop(default = 1)] min: u32,
    #[prop(default = 8)] max: u32,
) -> impl IntoView {
    let button = "h-9 w-9 flex-none text-base text-white/80 hover:text-white disabled:opacity-30";
    let (lo, hi) = (min, max);
    view! {
        <div class=cn!(HUD_FIELD, "flex min-h-[38px] items-center") role="group" aria-label=label>
            <button
                type="button"
                aria-label="Fewer"
                class=button
                disabled=move || { value.get() <= lo }
                on:click=move |_| on_change.run(value.get_untracked().saturating_sub(1).max(lo))
            >
                "−"
            </button>
            <span class=cn!(HUD_MONO, "flex-1 text-center text-[13px]")>{move || value.get()}</span>
            <button
                type="button"
                aria-label="More"
                class=button
                disabled=move || { value.get() >= hi }
                on:click=move |_| on_change.run((value.get_untracked() + 1).min(hi))
            >
                "+"
            </button>
        </div>
    }
}

/// A square icon button for the view controls stack.
#[component]
pub fn MapButton(
    #[prop(into)] label: String,
    icon: IconData,
    #[prop(into)] on_press: Callback<()>,
    #[prop(optional)] accent: bool,
) -> impl IntoView {
    view! {
        <button
            type="button"
            aria-label=label.clone()
            title=label
            class=cn!(
                HUD_PANEL, "grid h-10 w-10 place-items-center rounded-[10px]", TRANSITION, FOCUS_RING,
                "hover:border-accent-400/50",
            )
            on:click=move |_| on_press.run(())
        >
            <Icon
                icon=icon
                class=cn!("h-4 w-4", if accent { "text-accent-400" } else { "text-white/80" })
            />
        </button>
    }
}

/// A floating menu at a pixel position in its positioned parent. It scrolls
/// rather than reach below the end of that.
#[component]
pub fn HudMenu(
    #[prop(into)] x: Signal<f64>,
    #[prop(into)] y: Signal<f64>,
    #[prop(into)] label: String,
    /// The menu's heading, e.g. coordinates.
    #[prop(optional)]
    header: Option<ViewFn>,
    children: Children,
) -> impl IntoView {
    view! {
        <div
            role="menu"
            aria-label=label
            class="hud-scroll absolute z-30 w-[264px] overflow-y-auto rounded-xl border border-white/15 bg-black/90 p-1.5 shadow-2xl shadow-black/60 backdrop-blur-md"
            style=move || format!("left:{}px;top:{y}px;max-height:calc(100% - {y}px - 8px);", x.get(), y = y.get())
            on:contextmenu=|ev| ev.prevent_default()
        >
            {header
                .map(|h| {
                    view! { <div class="mb-1 border-b border-white/10 px-2.5 pb-2.5 pt-2">{h.run()}</div> }
                })}
            {children()}
        </div>
    }
}

/// One item of a [`HudMenu`].
#[component]
pub fn HudMenuItem(
    #[prop(into)] label: String,
    #[prop(optional)] icon: Option<IconData>,
    /// CSS colour for the icon; accent if not given.
    #[prop(into, optional)]
    icon_colour: Option<String>,
    #[prop(into, optional)] shortcut: Option<String>,
    #[prop(into)] on_press: Callback<()>,
    #[prop(into, default = Signal::from(false))] disabled: Signal<bool>,
) -> impl IntoView {
    let colour = icon_colour.unwrap_or_else(|| "rgb(var(--ac-400))".to_owned());
    view! {
        <button
            type="button"
            role="menuitem"
            disabled=move || disabled.get()
            class=cn!(
                "flex min-h-9 w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-[13px] text-white/90",
                TRANSITION, "hover:bg-accent-900/70 disabled:cursor-not-allowed disabled:opacity-40",
            )
            on:click=move |_| on_press.run(())
        >
            <span class="flex h-4 w-4 flex-none items-center justify-center" style=format!("color:{colour};")>
                {icon.map(|i| view! { <Icon icon=i class="h-[15px] w-[15px]" /> })}
            </span>
            <span class="flex-1">{label}</span>
            {shortcut.map(|s| view! { <span class=cn!(HUD_MONO, "text-[11px] text-white/45")>{s}</span> })}
        </button>
    }
}

/// A thin line between groups of menu items.
#[component]
pub fn HudMenuSeparator() -> impl IntoView {
    view! { <div class="mx-1.5 my-1 h-px bg-white/10"></div> }
}

/// A pill banner, e.g. "Click the globe to place the unit".
#[component]
pub fn HudBanner(#[prop(optional)] icon: Option<IconData>, children: Children) -> impl IntoView {
    view! {
        <div
            role="status"
            class="flex items-center gap-3 rounded-full border border-accent-400/40 bg-accent-900/80 py-2 pl-3.5 pr-2 text-[13px] backdrop-blur-md"
        >
            {icon.map(|i| view! { <Icon icon=i class="h-4 w-4 text-accent-400" /> })}
            {children()}
        </div>
    }
}

/// One tab of [`NavPills`].
#[derive(Debug, Clone, PartialEq)]
pub struct NavPill<T> {
    pub value: T,
    pub label: String,
}

/// The top bar's page switch.
#[component]
pub fn NavPills<T>(
    #[prop(into)] label: String,
    pills: Vec<NavPill<T>>,
    #[prop(into)] current: Signal<T>,
    #[prop(into)] on_change: Callback<T>,
) -> impl IntoView
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    view! {
        <nav aria-label=label class="flex gap-1 rounded-[10px] border border-white/10 bg-black/40 p-[3px]">
            {pills
                .into_iter()
                .map(|p| {
                    let v = p.value.clone();
                    let here = {
                        let v = v.clone();
                        move || current.with(|c| *c == v)
                    };
                    let h2 = here.clone();
                    view! {
                        <button
                            type="button"
                            aria-current=move || here().then_some("page")
                            class=move || {
                                cn!(
                                    "rounded-[7px] px-3.5 py-[7px] text-[13px]", TRANSITION, FOCUS_RING,
                                    if h2() {
                                        "bg-accent-900/80 font-semibold text-white"
                                    } else {
                                        "font-medium text-white/60 hover:text-white/90"
                                    },
                                )
                            }
                            on:click=move |_| on_change.run(v.clone())
                        >
                            {p.label}
                        </button>
                    }
                })
                .collect_view()}
        </nav>
    }
}

/// A card of settings on the configuration page.
#[component]
pub fn SettingsCard(
    #[prop(into)] title: String,
    /// A button in the heading, e.g. "Reconnect".
    #[prop(optional)]
    action: Option<ViewFn>,
    children: Children,
) -> impl IntoView {
    let aria = title.clone();
    view! {
        <section
            aria-label=aria
            class="overflow-hidden rounded-2xl border border-white/10 bg-black/50 backdrop-blur-md"
        >
            <div class="flex items-center gap-2.5 border-b border-white/[0.07] px-4 py-3.5">
                <h2 class=cn!(HUD_LABEL, "m-0 flex-1 text-white/70")>{title}</h2>
                {action.map(|a| a.run())}
            </div>
            <div class="divide-y divide-white/[0.05]">{children()}</div>
        </section>
    }
}

/// One setting: label and description on the left, its control on the
/// right.
#[component]
pub fn SettingRow(
    #[prop(into)] label: String,
    #[prop(into, optional)] description: Option<String>,
    /// The `id` of the control, so the label is tied to it.
    #[prop(into, optional)]
    for_id: Option<String>,
    children: Children,
) -> impl IntoView {
    view! {
        <div class="flex items-center gap-4 px-4 py-3">
            <div class="min-w-0 flex-1">
                <label for=for_id class="block text-[13px] font-medium text-white/90">{label}</label>
                {description
                    .map(|d| view! { <div class="mt-0.5 text-xs leading-[1.45] text-white/50">{d}</div> })}
            </div>
            <div class="flex flex-none items-center">{children()}</div>
        </div>
    }
}

/// A switch drawn the HUD way, for a [`SettingRow`].
#[component]
pub fn HudSwitch(
    #[prop(into, optional)] id: Option<String>,
    #[prop(into)] label: String,
    #[prop(into)] checked: Signal<bool>,
    #[prop(into)] on_change: Callback<bool>,
    #[prop(into, default = Signal::from(false))] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <button
            id=id
            type="button"
            role="switch"
            aria-label=label
            aria-checked=move || checked.get().to_string()
            disabled=move || disabled.get()
            class=move || {
                cn!(
                    "relative h-[26px] w-11 flex-none rounded-full border p-0", TRANSITION, FOCUS_RING,
                    "disabled:cursor-not-allowed disabled:opacity-40",
                    if checked.get() {
                        "border-accent-400 bg-accent-500"
                    } else {
                        "border-white/15 bg-white/[0.06]"
                    },
                )
            }
            on:click=move |_| on_change.run(!checked.get_untracked())
        >
            <span
                class=move || {
                    cn!(
                        "absolute top-[3px] h-[18px] w-[18px] rounded-full", TRANSITION,
                        if checked.get() { "left-[21px] bg-black/85" } else { "left-[3px] bg-white/50" },
                    )
                }
            ></span>
        </button>
    }
}

/// Icons the theatre needs that the general set does not have.
pub mod hud_icons {
    use crate::icons::IconData;

    pub const CROSSHAIR: IconData = IconData::new(
        r#"<circle cx="12" cy="12" r="3"/><path d="M12 2v4M12 18v4M2 12h4M18 12h4"/>"#,
    );
    pub const NORTH: IconData = IconData::new(r#"<path d="M12 3l5 16-5-4-5 4z"/>"#);
    pub const MAP_PIN: IconData = IconData::new(
        r#"<circle cx="12" cy="10" r="3"/><path d="M12 21s-7-6-7-11a7 7 0 0 1 14 0c0 5-7 11-7 11z"/>"#,
    );
    pub const MEASURE: IconData = IconData::new(r#"<path d="M3 17l6-6 4 4 8-8"/>"#);
    pub const SEND_TO: IconData = IconData::new(r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#);
    pub const DROP: IconData = IconData::new(r#"<path d="M12 3c4 5 6 8 6 11a6 6 0 0 1-12 0c0-3 2-6 6-11z"/>"#);
    pub const DIAMOND: IconData = IconData::new(r#"<path d="M12 3l9 9-9 9-9-9z"/>"#);
    pub const TILT: IconData = IconData::new(r#"<path d="M4 18h16M7 18l5-12 5 12"/>"#);
}

/// The vantrel mark: a chevron.
#[component]
pub fn VantrelMark(#[prop(into, optional)] class: String) -> impl IntoView {
    view! {
        <svg aria-hidden="true" viewBox="0 0 24 24" class=cn!("fill-accent-400", class)>
            <path d="M3 4l9 16 9-16h-5l-4 8-4-8z"></path>
        </svg>
    }
}

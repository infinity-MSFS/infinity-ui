//! The signed-in account control for a site header.
//!
//! Two renderings of the same thing: a compact pill that opens a portalled
//! panel (desktop), and the same profile block flattened into a list
//! (inside a mobile navigation panel, where a narrow anchor and a wide menu
//! fight each other). Pass `inline` to pick the second.

use std::time::Duration;

use leptos::html::{Button, Div};
use leptos::portal::Portal;
use leptos::prelude::*;

use crate::cn;
use crate::components::Avatar;
use crate::hooks::{use_click_outside_all, use_escape};
use crate::icons::{Icon, IconData};
use crate::style::{FOCUS_RING, GLASS_RAISED, TRANSITION};
use crate::theme::{Size, Tone};

/// One row in the account menu.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AccountItem {
    pub id: String,
    pub label: String,
    pub icon: Option<IconData>,
    /// `Tone::Danger` renders the destructive treatment (sign out, delete).
    pub tone: Tone,
}

impl AccountItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            tone: Tone::Neutral,
        }
    }

    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    fn row_class(&self) -> &'static str {
        match self.tone {
            Tone::Danger => "text-red-300 hover:bg-red-500/10 hover:text-red-200",
            _ => "text-white/85 hover:bg-white/10 hover:text-white",
        }
    }

    fn glyph_class(&self) -> &'static str {
        match self.tone {
            Tone::Danger => "h-4 w-4",
            _ => "h-4 w-4 text-white/60",
        }
    }
}

#[component]
pub fn AccountMenu(
    #[prop(into)] name: String,
    /// `MaybeProp` throughout: profile fields arrive as `Option`s from a
    /// session, and a caller should not have to unwrap them first.
    #[prop(into, optional)]
    email: MaybeProp<String>,
    #[prop(into, optional)] picture: MaybeProp<String>,
    /// Small pill beside the name — a role, a plan, a beta flag.
    #[prop(into, optional)]
    badge: MaybeProp<(String, Tone)>,
    #[prop(into)] items: Signal<Vec<AccountItem>>,
    #[prop(into)] on_select: Callback<String>,
    /// Render the profile and the rows in place instead of behind a trigger.
    #[prop(optional)]
    inline: bool,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root: NodeRef<Div> = NodeRef::new();
    let panel: NodeRef<Div> = NodeRef::new();
    let trigger: NodeRef<Button> = NodeRef::new();
    let position = RwSignal::new(None::<(f64, f64)>);

    // The panel is portalled out of `root`, so it has to be named separately.
    use_click_outside_all(vec![root, panel], move || open.set(false));
    use_escape(move || open.set(false));

    let name_value = StoredValue::new_local(name);

    let badge_pill = move |extra: &'static str| {
        badge.get().map(|(label, tone)| {
            view! {
                <span class=cn!(
                    "inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] font-semibold tracking-wider uppercase select-none",
                    tone.soft(),
                    extra,
                )>{label}</span>
            }
        })
    };

    let profile = move || {
        view! {
            <div class="flex items-center gap-3">
                <Avatar
                    name=name_value.get_value()
                    src=picture
                    size=Size::Md
                    class="border border-white/15"
                />
                <div class="min-w-0 flex-1">
                    <p class="truncate text-sm font-medium text-white">{name_value.get_value()}</p>
                    {move || {
                        email
                            .get()
                            .map(|email| {
                                view! { <p class="truncate text-xs text-white/60">{email}</p> }
                            })
                    }}
                    {badge_pill("mt-1")}
                </div>
            </div>
        }
    };

    let rows = move || {
        items
            .get()
            .into_iter()
            .map(|item| {
                let id = item.id.clone();
                view! {
                    <button
                        type="button"
                        on:click=move |_| {
                            open.set(false);
                            on_select.run(id.clone());
                        }
                        class=cn!(
                            "flex w-full items-center gap-3 px-4 py-2 text-left text-sm",
                            TRANSITION,
                            item.row_class(),
                            inline.then_some("rounded-lg px-3 py-2.5"),
                        )
                    >
                        {item.icon.map(|i| view! { <Icon icon=i class=item.glyph_class() /> })}
                        <span>{item.label.clone()}</span>
                    </button>
                }
            })
            .collect_view()
    };

    if inline {
        return view! {
            <div class=cn!("flex flex-col gap-1", class)>
                <div class="rounded-lg border border-white/10 bg-white/[0.04] px-3 py-3">
                    {profile()}
                </div>
                {rows()}
            </div>
        }
        .into_any();
    }

    // Anchor the panel to the trigger in viewport coordinates: the header it
    // lives in is usually a backdrop-filter surface, and a filtered ancestor
    // would otherwise clip the panel and kill its own blur.
    Effect::new(move |_| {
        if !open.get() {
            position.set(None);
            return;
        }
        let place = move || {
            if let Some(button) = trigger.get_untracked() {
                let rect = button.get_bounding_client_rect();
                let width = web_sys::window()
                    .and_then(|w| w.inner_width().ok())
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                position.set(Some((rect.bottom() + 8.0, width - rect.right())));
            }
        };
        place();
        set_timeout(place, Duration::from_millis(0));
    });

    let reposition = window_event_listener(leptos::ev::resize, move |_| {
        if open.get_untracked() {
            open.set(false);
        }
    });
    on_cleanup(move || reposition.remove());

    view! {
        <div node_ref=root class=cn!("relative", class)>
            <button
                node_ref=trigger
                type="button"
                aria-haspopup="menu"
                aria-expanded=move || if open.get() { "true" } else { "false" }
                on:click=move |_| open.update(|v| *v = !*v)
                class=cn!(
                    "flex items-center gap-3 rounded-lg border border-white/10 bg-white/5 px-3 py-2",
                    TRANSITION,
                    FOCUS_RING,
                    "hover:bg-white/10",
                )
            >
                <div class="flex items-center gap-2">
                    {badge_pill("")}
                    <span class="hidden text-sm font-medium text-white md:inline">
                        {name_value.get_value()}
                    </span>
                </div>
                <Avatar
                    name=name_value.get_value()
                    src=picture
                    size=Size::Sm
                    class="border-2 border-white/15"
                />
            </button>

            <Portal>
                <Show when=move || open.get() && position.get().is_some()>
                    <div
                        node_ref=panel
                        class=cn!(
                            "iui-pop fixed z-[9999] w-72 overflow-hidden rounded-xl",
                            GLASS_RAISED,
                            "ring-1 ring-white/5",
                        )
                        style=move || {
                            let (top, right) = position.get().unwrap_or((0.0, 0.0));
                            format!(
                                "top: {top}px; right: {right}px; transform-origin: top right;",
                            )
                        }
                    >
                        <div class="pointer-events-none absolute inset-x-0 top-0 h-px bg-gradient-to-r from-transparent via-white/30 to-transparent"></div>
                        <div class="border-b border-white/10 px-4 py-3">{profile()}</div>
                        <div class="py-1.5">{rows()}</div>
                    </div>
                </Show>
            </Portal>
        </div>
    }
    .into_any()
}

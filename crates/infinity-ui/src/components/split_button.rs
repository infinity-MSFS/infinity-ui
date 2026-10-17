//! A primary action with the alternatives one click away.

use leptos::html::Div;
use leptos::prelude::*;

use crate::cn;
use crate::hooks::{use_click_outside, use_escape};
use crate::icons::{CHEVRON_DOWN, Icon, IconData};
use crate::style::{GLASS_RAISED, TRANSITION};
use crate::theme::Tone;

/// One entry in a [`SplitButton`] menu.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MenuAction {
    pub id: String,
    pub label: String,
    /// Right-aligned muted text — a version, a size, a shortcut.
    pub detail: Option<String>,
    /// Navigates instead of firing `on_select` when set.
    pub href: Option<String>,
    pub icon: Option<IconData>,
    pub disabled: bool,
}

impl MenuAction {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            href: None,
            icon: None,
            disabled: false,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn href(mut self, href: impl Into<String>) -> Self {
        self.href = Some(href.into());
        self
    }

    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
}

/// The shape solves a specific problem: a row of equal-weight choices puts
/// every option in front of someone who only ever wanted one of them, and it
/// grows every time you add another. Here the common case is a single click
/// on a button that already names the thing, and the rest stay discoverable
/// without competing for attention.
///
/// With no `primary` the control collapses into one menu trigger, which is
/// the honest rendering when nothing can be pre-selected for this visitor.
#[component]
pub fn SplitButton(
    /// The pre-selected action. `MaybeProp` so a caller can hand over an
    /// `Option` straight from its own resolution logic, or a signal that
    /// re-resolves.
    #[prop(into, optional)]
    primary: MaybeProp<MenuAction>,
    #[prop(into)] actions: Signal<Vec<MenuAction>>,
    #[prop(into, optional)] on_select: Option<Callback<String>>,
    /// Trigger label when there is no primary action.
    #[prop(into, default = "Choose…".to_string())]
    choose_label: String,
    /// Rendered instead of the control while `loading` is true.
    #[prop(into, default = "Loading…".to_string())]
    loading_label: String,
    /// Rendered when there is no primary action and no menu entries.
    #[prop(into, default = "Nothing available".to_string())]
    empty_label: String,
    #[prop(into, default = Signal::from(false))] loading: Signal<bool>,
    #[prop(optional)] tone: Tone,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root: NodeRef<Div> = NodeRef::new();
    use_click_outside(root, move || open.set(false));
    use_escape(move || open.set(false));

    // Read from inside `Show`'s `Fn` children, so it cannot be moved out.
    let choose_label = StoredValue::new_local(choose_label);
    let has_primary = Signal::derive(move || primary.get().is_some());
    let has_menu = Signal::derive(move || actions.with(|list| !list.is_empty()));
    let is_empty = Signal::derive(move || !has_primary.get() && !has_menu.get());
    let has_both = Signal::derive(move || has_primary.get() && has_menu.get());
    let solid = tone.solid();

    let chevron = move || {
        view! {
            <Icon
                icon=CHEVRON_DOWN
                class=cn!("h-4 w-4 transition-transform", open.get().then_some("rotate-180"))
            />
        }
    };

    let fire = move |action: &MenuAction| {
        open.set(false);
        if action.href.is_none() {
            if let Some(cb) = on_select {
                cb.run(action.id.clone());
            }
        }
    };

    let status_class = class.clone();
    let status = move || {
        let text = if loading.get() {
            loading_label.clone()
        } else {
            empty_label.clone()
        };
        view! {
            <div class=cn!(
                "flex items-center justify-center gap-2 rounded-lg border border-white/10 bg-white/[0.06] px-5 py-3 text-sm text-white/50",
                status_class.clone(),
            )>{text}</div>
        }
    };

    view! {
        <Show when=move || !loading.get() && !is_empty.get() fallback=status>
            <div node_ref=root class=cn!("relative", class.clone())>
                <div class="flex">
                    {move || match primary.get() {
                        Some(action) => {
                            let label = action.label.clone();
                            let icon = action.icon;
                            let target = action.clone();
                            view! {
                                <a
                                    href=action.href.clone()
                                    on:click=move |_| fire(&target)
                                    class=move || {
                                        cn!(
                                            "flex flex-1 items-center justify-center gap-2 px-5 py-3 font-semibold shadow-lg",
                                            // Square off only where the menu trigger sits against it.
                                            if has_both.get() { "rounded-l-lg" } else { "rounded-lg" },
                                            solid,
                                            TRANSITION,
                                        )
                                    }
                                >
                                    {icon.map(|i| view! { <Icon icon=i class="h-4 w-4" /> })}
                                    {label}
                                </a>
                            }
                                .into_any()
                        }
                        None => {
                            let label = choose_label.get_value();
                            view! {
                                <button
                                    type="button"
                                    aria-haspopup="menu"
                                    aria-expanded=move || if open.get() { "true" } else { "false" }
                                    on:click=move |_| open.update(|v| *v = !*v)
                                    class=cn!(
                                        "flex flex-1 items-center justify-center gap-2 rounded-lg border border-white/10 bg-white/[0.06] px-5 py-3 font-semibold text-white",
                                        TRANSITION,
                                        "hover:bg-white/[0.10]",
                                    )
                                >
                                    {label}
                                    {chevron()}
                                </button>
                            }
                                .into_any()
                        }
                    }}

                    <Show when=move || has_both.get()>
                        <button
                            type="button"
                            aria-haspopup="menu"
                            aria-label="More options"
                            aria-expanded=move || if open.get() { "true" } else { "false" }
                            on:click=move |_| open.update(|v| *v = !*v)
                            class=cn!(
                                "flex items-center justify-center rounded-r-lg border-l border-white/20 px-3 shadow-lg",
                                solid,
                                TRANSITION,
                            )
                        >
                            {chevron()}
                        </button>
                    </Show>
                </div>

                <Show when=move || open.get()>
                    <div
                        role="menu"
                        class=cn!(
                            "iui-pop absolute right-0 z-20 mt-2 w-max max-w-[min(20rem,90vw)] min-w-full overflow-hidden rounded-lg",
                            GLASS_RAISED,
                        )
                    >
                        {move || {
                            actions
                                .get()
                                .into_iter()
                                .map(|action| {
                                    let target = action.clone();
                                    let disabled = action.disabled;
                                    view! {
                                        <a
                                            href=action.href.clone()
                                            role="menuitem"
                                            aria-disabled=disabled.then_some("true")
                                            on:click=move |_| {
                                                if !disabled {
                                                    fire(&target);
                                                }
                                            }
                                            class=cn!(
                                                "flex items-center gap-2 px-4 py-2.5 text-sm text-white/80",
                                                TRANSITION,
                                                if disabled {
                                                    "pointer-events-none opacity-40"
                                                } else {
                                                    "hover:bg-white/[0.08] hover:text-white"
                                                },
                                            )
                                        >
                                            {action
                                                .icon
                                                .map(|i| view! { <Icon icon=i class="h-3.5 w-3.5" /> })}
                                            <span class="flex-1">{action.label.clone()}</span>
                                            {action
                                                .detail
                                                .clone()
                                                .map(|d| {
                                                    view! { <span class="text-xs text-white/35">{d}</span> }
                                                })}
                                        </a>
                                    }
                                })
                                .collect_view()
                        }}
                    </div>
                </Show>
            </div>
        </Show>
    }
}

//! Site chrome: the frosted top bar that spans a whole marketing site, and
//! the animated hamburger it collapses into.
//!
//! [`TopNav`] renders a brand slot on the left, centred tabs with a sliding
//! underline in the middle, and an actions slot (account pill, sign-in
//! button, …) on the right. Below `breakpoint` the tabs and actions move into
//! a portalled glass panel behind the hamburger.

use std::time::Duration;

use leptos::ev;
use leptos::html::{Div, Nav};
use leptos::portal::Portal;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use crate::cn;
use crate::style::{FOCUS_RING, TRANSITION};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TopNavItem {
    pub label: String,
    pub href: String,
}

impl TopNavItem {
    pub fn new(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: href.into(),
        }
    }

    /// Whether this tab owns `path`. A section tab stays lit for everything
    /// beneath it (`/docs` for `/docs/install`); the root tab only matches
    /// itself, or it would own the whole site.
    pub fn owns(&self, path: &str) -> bool {
        if self.href == "/" {
            path == "/"
        } else {
            path == self.href || path.starts_with(&format!("{}/", self.href))
        }
    }
}

fn window_width() -> f64 {
    web_sys::window()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
}

/// Keeps a node mounted for `exit` after `open` goes false so its exit
/// keyframes can play out.
fn use_presence(open: Signal<bool>, exit: Duration) -> (Signal<bool>, Signal<bool>) {
    let mounted = RwSignal::new(open.get_untracked());
    let exiting = RwSignal::new(false);

    Effect::new(move |prev: Option<bool>| {
        let is_open = open.get();
        if is_open {
            exiting.set(false);
            mounted.set(true);
        } else if prev.is_some() && mounted.get_untracked() {
            exiting.set(true);
            set_timeout(
                move || {
                    if !open.get_untracked() {
                        mounted.set(false);
                        exiting.set(false);
                    }
                },
                exit,
            );
        }
        is_open
    });

    (mounted.into(), exiting.into())
}

#[component]
pub fn TopNav(
    #[prop(into)] items: Signal<Vec<TopNavItem>>,
    /// Href of the current page. Selects the tab the underline sits under.
    #[prop(into)]
    active: Signal<String>,
    #[prop(into)] on_select: Callback<String>,
    /// Left-hand brand block. Clicking it selects the first item's href.
    brand: ViewFn,
    /// Right-hand controls, desktop layout.
    #[prop(optional)]
    actions: Option<ViewFn>,
    /// Right-hand controls inside the mobile panel. Falls back to `actions`.
    #[prop(optional)]
    mobile_actions: Option<ViewFn>,
    /// Viewport width below which the bar collapses to a hamburger.
    #[prop(default = 800.0)]
    breakpoint: f64,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    let width = RwSignal::new(window_width());
    let is_mobile = Signal::derive(move || width.get() < breakpoint);
    let open = RwSignal::new(false);
    // No transition on the first frame after a change, so the underline never
    // slides in from a stale position.
    let snapping = RwSignal::new(true);

    let container: NodeRef<Nav> = NodeRef::new();
    let indicator: NodeRef<Div> = NodeRef::new();
    let toggle_ref: NodeRef<Div> = NodeRef::new();
    let panel_ref: NodeRef<Div> = NodeRef::new();

    // The active tab is found by attribute rather than by holding a ref per
    // item, so the item list can change length without re-wiring anything.
    let measure = move || {
        let (Some(nav), Some(bar)) = (container.get_untracked(), indicator.get_untracked()) else {
            return;
        };
        let Ok(Some(tab)) = nav.query_selector("[data-topnav-tab][data-active='true']") else {
            return;
        };
        let tab_box = tab.get_bounding_client_rect();
        let nav_box = nav.get_bounding_client_rect();
        let style = web_sys::HtmlElement::style(&bar);
        let _ = style.set_property("width", &format!("{}px", tab_box.width()));
        let _ = style.set_property(
            "transform",
            &format!("translateX({}px)", tab_box.left() - nav_box.left()),
        );
    };

    Effect::new(move |_| {
        active.track();
        items.track();
        width.track();
        snapping.set(true);
        measure();
        request_animation_frame(move || snapping.set(false));
    });

    // Tab widths also move when a font finishes loading or the bar reflows
    // without the window resizing.
    let observer =
        StoredValue::new_local(None::<(web_sys::ResizeObserver, Closure<dyn FnMut(js_sys::Array)>)>);
    Effect::new(move |installed: Option<bool>| {
        let Some(nav) = container.get() else {
            return false;
        };
        if installed == Some(true) {
            return true;
        }
        let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |_: js_sys::Array| measure());
        let Ok(ro) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) else {
            return true;
        };
        ro.observe(&nav);
        observer.set_value(Some((ro, callback)));
        true
    });
    on_cleanup(move || {
        observer.update_value(|slot| {
            if let Some((ro, _)) = slot.take() {
                ro.disconnect();
            }
        });
    });

    let resize = window_event_listener(ev::resize, move |_| {
        width.set(window_width());
        measure();
    });
    on_cleanup(move || resize.remove());

    // The toggle and the dropped panel are separate elements, so both have to
    // be whitelisted: a mousedown on the toggle would otherwise close the
    // panel here and the toggle's own click would immediately reopen it.
    let outside = window_event_listener(ev::mousedown, move |ev| {
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()) else {
            return;
        };
        let inside = toggle_ref
            .get_untracked()
            .is_some_and(|el| el.contains(Some(&target)))
            || panel_ref
                .get_untracked()
                .is_some_and(|el| el.contains(Some(&target)));
        if !inside {
            open.set(false);
        }
    });
    on_cleanup(move || outside.remove());

    let select = move |href: String| {
        open.set(false);
        on_select.run(href);
    };

    let panel_open = Signal::derive(move || is_mobile.get() && open.get());
    let (panel_mounted, panel_exiting) = use_presence(panel_open, Duration::from_millis(120));

    let desktop_tabs = move || {
        items
            .get()
            .into_iter()
            .map(|item| {
                let href = item.href.clone();
                let this = item.clone();
                let is_active = Signal::derive(move || this.owns(&active.get()));
                view! {
                    <button
                        type="button"
                        data-topnav-tab=""
                        data-active=move || if is_active.get() { "true" } else { "false" }
                        on:click=move |_| select(href.clone())
                        class=move || {
                            cn!(
                                "rounded-lg px-4 py-2 text-base font-medium", TRANSITION, FOCUS_RING,
                                if is_active.get() { "bg-white/[0.06] text-white" } else {
                                "text-slate-400 hover:bg-white/[0.04] hover:text-gray-200" },
                            )
                        }
                    >
                        {item.label.clone()}
                    </button>
                }
            })
            .collect_view()
    };

    let mobile_tabs = move || {
        items
            .get()
            .into_iter()
            .map(|item| {
                let href = item.href.clone();
                let this = item.clone();
                let is_active = Signal::derive(move || this.owns(&active.get()));
                view! {
                    <button
                        type="button"
                        on:click=move |_| select(href.clone())
                        class=move || {
                            cn!(
                                "rounded-lg px-3 py-2.5 text-left text-base font-medium", TRANSITION,
                                if is_active.get() { "bg-white/[0.08] text-white" } else {
                                "text-slate-300 hover:bg-white/[0.05] hover:text-white" },
                            )
                        }
                    >
                        {item.label.clone()}
                    </button>
                }
            })
            .collect_view()
    };

    let brand_href = Signal::derive(move || {
        items
            .get()
            .first()
            .map(|i| i.href.clone())
            .unwrap_or_else(|| "/".to_string())
    });

    // Both slots are read from inside `Show`/`Portal` children, which are
    // `Fn` closures, so they cannot be moved out of the environment directly.
    let desktop_actions = StoredValue::new_local(actions.clone());
    let panel_actions = StoredValue::new_local(mobile_actions.or(actions));

    view! {
        <nav
            node_ref=container
            style="background-color: rgba(255, 255, 255, 0.03); backdrop-filter: blur(20px) saturate(140%); -webkit-backdrop-filter: blur(20px) saturate(140%);"
            class=cn!(
                "sticky top-0 left-0 z-50 h-16 w-full border-b border-white/10",
                class,
            )
        >
            <div class="relative flex h-full items-center justify-between px-4 md:px-6">
                <button
                    type="button"
                    on:click=move |_| select(brand_href.get_untracked())
                    class=cn!(
                        "flex shrink-0 items-center gap-2 text-lg font-bold text-white",
                        FOCUS_RING,
                    )
                >
                    {brand.run()}
                </button>

                <Show when=move || !is_mobile.get()>
                    <div class="absolute left-1/2 flex -translate-x-1/2 items-center gap-6">
                        {desktop_tabs()}
                    </div>
                </Show>

                <div class="ml-auto flex items-center gap-3">
                    <Show when=move || !is_mobile.get()>
                        {desktop_actions.get_value().map(|a| a.run())}
                    </Show>
                    <Show when=move || is_mobile.get()>
                        <div node_ref=toggle_ref class="flex items-center">
                            <Hamburger
                                open=open
                                on_toggle=Callback::new(move |next| open.set(next))
                            />
                        </div>
                    </Show>
                </div>

                <Show when=move || !is_mobile.get()>
                    <div
                        node_ref=indicator
                        class=move || {
                            cn!(
                                "absolute bottom-0 left-0 h-0.5 bg-white", (!snapping.get())
                                .then_some("transition-all duration-300 ease-out"),
                            )
                        }
                        style="width: 0px;"
                    ></div>
                </Show>
            </div>

            // Portalled so the bar's own backdrop-filter does not suppress the
            // panel's blur.
            <Portal>
                <Show when=move || panel_mounted.get()>
                    <div
                        node_ref=panel_ref
                        style="background-color: rgba(0, 0, 0, 0.55); backdrop-filter: blur(20px) saturate(150%); -webkit-backdrop-filter: blur(20px) saturate(150%);"
                        class=move || {
                            cn!(
                                "fixed top-16 right-0 left-0 z-40 border-b border-white/10", if
                                panel_exiting.get() { "iui-panel-out" } else { "iui-panel-in" },
                            )
                        }
                    >
                        <div class="flex flex-col gap-1 px-4 py-3">
                            {mobile_tabs()}
                            {panel_actions
                                .get_value()
                                .map(|a| {
                                    view! {
                                        <div class="mt-2 border-t border-white/10 pt-3">
                                            {a.run()}
                                        </div>
                                    }
                                })}
                        </div>
                    </div>
                </Show>
            </Portal>
        </nav>
    }
}

/// Geometry for the three-bar hamburger, mirroring the proportions the
/// `hamburger-react` "tilt" variant derives from its `size`.
struct BurgerGeometry {
    area: f64,
    width: f64,
    room: f64,
    bar: f64,
    margin: f64,
    top: f64,
    shift: f64,
}

fn burger_geometry(size: f64) -> BurgerGeometry {
    let area = 48.0;
    let width = size.clamp(12.0, area);
    let room = ((area - width) / 2.0).round();
    let bar_raw = width / 12.0;
    let bar = bar_raw.round();
    // `distance: md` in the original.
    let margin_raw = width / (3.0 * 1.5);
    let margin = margin_raw.round();
    let height = bar * 3.0 + margin * 2.0;
    let top = ((area - height) / 2.0).round();
    let deviation = (bar_raw - bar) + (margin_raw - margin);
    let shift = ((width / 4.6325 - deviation / (4.0 / 3.0)) * 100.0).round() / 100.0;

    BurgerGeometry {
        area,
        width,
        room,
        bar,
        margin,
        top,
        shift,
    }
}

#[component]
pub fn Hamburger(
    #[prop(into)] open: Signal<bool>,
    #[prop(into)] on_toggle: Callback<bool>,
    #[prop(default = 22.0)] size: f64,
    #[prop(into, default = "#ffffff".to_string())] color: String,
    #[prop(into, default = 0.4)] duration: f64,
) -> impl IntoView {
    let g = burger_geometry(size);
    let easing = "cubic-bezier(0, 0, 0, 1)";
    let (area, width, room, bar, margin, top, shift) =
        (g.area, g.width, g.room, g.bar, g.margin, g.top, g.shift);

    let bar_style = move |offset: f64, transform: String| {
        format!(
            "background: {color}; height: {bar}px; left: {room}px; position: absolute; \
             width: {width}px; top: {offset}px; transition: {duration}s {easing}; \
             transform: {transform};"
        )
    };

    let root_style = move || {
        let transform = if open.get() { "rotate(-90deg)" } else { "none" };
        format!(
            "cursor: pointer; height: {area}px; width: {area}px; position: relative; \
             transition: {duration}s {easing}; user-select: none; outline: none; \
             transform: {transform};"
        )
    };

    let top_bar = {
        let bar_style = bar_style.clone();
        move || {
            let transform = if open.get() {
                format!("rotate(-45deg) translate({}px, {shift}px)", -shift)
            } else {
                "none".to_string()
            };
            bar_style(top, transform)
        }
    };
    let middle_bar = {
        let bar_style = bar_style.clone();
        move || {
            let transform = if open.get() { "scaleX(0)" } else { "none" };
            bar_style(top + bar + margin, transform.to_string())
        }
    };
    let bottom_bar = move || {
        let transform = if open.get() {
            format!("rotate(45deg) translate({}px, {}px)", -shift, -shift)
        } else {
            "none".to_string()
        };
        bar_style(top + bar * 2.0 + margin * 2.0, transform)
    };

    let toggle = move || on_toggle.run(!open.get_untracked());

    view! {
        <div
            class="iui-burger"
            role="button"
            tabindex="0"
            aria-label="Toggle navigation"
            aria-expanded=move || if open.get() { "true" } else { "false" }
            style=root_style
            on:click=move |_| toggle()
            on:keyup=move |ev: ev::KeyboardEvent| {
                if ev.key() == "Enter" {
                    toggle();
                }
            }
        >
            <div style=top_bar></div>
            <div style=middle_bar></div>
            <div style=bottom_bar></div>
        </div>
    }
}

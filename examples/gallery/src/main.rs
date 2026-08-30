//! infinity-ui gallery.
//!
//! Every component in one page — and the page itself is built out of the
//! library's documentation shell, so the gallery is also the largest single
//! test that the shell works.
//!
//!     trunk serve --open

use infinity_ui::prelude::*;

mod sections;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let doc = sections::gallery_doc();

    view! {
        <div class="min-h-screen bg-black text-white">
            <Header />
            <AnimatedPage class="px-4 pb-16 pt-6 md:px-8">
                <div class="mx-auto max-w-[1400px]">
                    <DocPage doc=doc base_path="/" />
                </div>
            </AnimatedPage>
        </div>
    }
}

/// The sticky bar from the docs surface: a label, a document picker, and a
/// GitHub link that collapses to an icon on small screens.
#[component]
fn Header() -> impl IntoView {
    let doc = RwSignal::new("gallery".to_string());
    let groups = Signal::derive(|| {
        vec![
            SelectGroup::new(
                "Guide",
                vec![
                    SelectOption::new("gallery", "Component gallery"),
                    SelectOption::new("install", "Installation").disabled(),
                ],
            ),
            SelectGroup::new(
                "Reference",
                vec![SelectOption::new("tokens", "Design tokens").disabled()],
            ),
        ]
    });

    view! {
        <StickyBar top="top-0">
            <span class="hidden shrink-0 text-xs font-medium uppercase tracking-[0.18em] text-white/35 lg:inline">
                "infinity-ui / Leptos"
            </span>
            <Select
                value=doc
                on_change=Callback::new(move |v| doc.set(v))
                groups=groups
                class="min-w-0 flex-1 lg:w-96 lg:flex-none"
            />
            <div class="ml-auto flex shrink-0 items-center gap-2">
                <StatusDot tone=Tone::Accent pulse=true label="v0.1.0" />
                <Button
                    variant=Variant::Glass
                    size=Size::Sm
                    href="https://github.com/infinity-MSFS"
                    target="_blank"
                    trailing_icon=icons::ARROW_UP_RIGHT
                >
                    "GitHub"
                </Button>
            </div>
        </StickyBar>
    }
}

//! Media gallery: a stage, a thumbnail strip, and a lightbox.
//!
//! Product pages, changelogs and documentation all end up needing the same
//! thing — cycle through screenshots, let someone open one full size, and get
//! out of the way when the item is a video. The gallery owns the selection,
//! the cross-fade, the auto-advance timer and the overlay; the caller only
//! supplies the items.

use leptos::portal::Portal;
use std::time::Duration;

use leptos::prelude::*;

use crate::cn;
use crate::icons::{CHEVRON_LEFT, CHEVRON_RIGHT, Icon, PAUSE, PLAY, X, ZOOM_IN};
use crate::style::TRANSITION;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MediaKind {
    #[default]
    Image,
    /// Embedded player (YouTube, Streamable, …). Videos are never
    /// auto-advanced past and never open in the lightbox.
    Video,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MediaItem {
    pub kind: MediaKind,
    pub url: String,
    /// Poster frame for a video, or an alternate still for an image.
    pub thumbnail: Option<String>,
    pub alt: Option<String>,
}

impl MediaItem {
    pub fn image(url: impl Into<String>) -> Self {
        Self {
            kind: MediaKind::Image,
            url: url.into(),
            thumbnail: None,
            alt: None,
        }
    }

    pub fn video(url: impl Into<String>) -> Self {
        Self {
            kind: MediaKind::Video,
            url: url.into(),
            thumbnail: None,
            alt: None,
        }
    }

    pub fn thumbnail(mut self, thumbnail: impl Into<String>) -> Self {
        self.thumbnail = Some(thumbnail.into());
        self
    }

    pub fn alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = Some(alt.into());
        self
    }

    fn is_video(&self) -> bool {
        self.kind == MediaKind::Video
    }

    /// What the thumbnail strip should show: the poster for a video, the
    /// image itself otherwise.
    fn thumb_src(&self) -> String {
        match (&self.thumbnail, self.is_video()) {
            (Some(thumb), _) => thumb.clone(),
            (None, true) => String::new(),
            (None, false) => self.url.clone(),
        }
    }
}

/// Cross-fade length when the stage changes item.
const FADE: Duration = Duration::from_millis(300);

#[component]
pub fn MediaGallery(
    #[prop(into)] items: Signal<Vec<MediaItem>>,
    /// Alt-text prefix — items without their own `alt` become
    /// "`label` 1", "`label` 2", …
    #[prop(into, default = "Media".to_string())]
    label: String,
    /// Dwell between auto-advances. `0` leaves the gallery manual.
    #[prop(default = 5000)]
    autoplay_ms: u64,
    /// Whether clicking the stage opens the full-size overlay.
    #[prop(default = true)]
    lightbox: bool,
    #[prop(into, optional)] class: String,
) -> impl IntoView {
    let selected = RwSignal::new(0usize);
    let fading = RwSignal::new(false);
    let playing = RwSignal::new(autoplay_ms > 0);
    let zoomed = RwSignal::new(false);

    let count = Signal::derive(move || items.with(Vec::len));
    let current = Signal::derive(move || {
        items.with(|list| list.get(selected.get()).or_else(|| list.first()).cloned())
    });
    let is_video = Signal::derive(move || current.get().is_some_and(|item| item.is_video()));
    // A bare `>` inside a `when` closure would close the tag as far as the
    // view macro is concerned, so the comparisons live in named signals.
    let has_many = Signal::derive(move || count.get() > 1);
    let can_autoplay = Signal::derive(move || autoplay_ms > 0 && has_many.get() && !is_video.get());
    let has_previous = Signal::derive(move || selected.get() > 0);
    let has_next = Signal::derive(move || selected.get() + 1 < count.get());

    // A selection change fades out, swaps, and fades back in.
    let show = move |index: usize| {
        fading.set(true);
        set_timeout(
            move || {
                selected.set(index);
                fading.set(false);
            },
            FADE,
        );
    };

    // Auto-advance pauses while the overlay is open, while a video holds the
    // stage, and whenever the viewer stops it.
    let timer = StoredValue::new_local(None::<IntervalHandle>);
    let clear_timer = move || {
        timer.update_value(|handle| {
            if let Some(handle) = handle.take() {
                handle.clear();
            }
        });
    };
    Effect::new(move |_| {
        clear_timer();
        let total = count.get();
        if autoplay_ms == 0 || total <= 1 || zoomed.get() || !playing.get() || is_video.get() {
            return;
        }
        let handle = set_interval_with_handle(
            move || show((selected.get_untracked() + 1) % total.max(1)),
            Duration::from_millis(autoplay_ms),
        );
        timer.set_value(handle.ok());
    });
    on_cleanup(clear_timer);

    let alt_for = {
        let label = label.clone();
        move |item: &MediaItem, index: usize| {
            item.alt
                .clone()
                .unwrap_or_else(|| format!("{label} {}", index + 1))
        }
    };

    let strip = {
        let alt_for = alt_for.clone();
        move |thumb_class: &'static str, badge: &'static str| {
            let alt_for = alt_for.clone();
            move || {
                items
                    .get()
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let is_video = item.is_video();
                        let src = item.thumb_src();
                        let alt = alt_for(&item, index);
                        view! {
                            <button
                                type="button"
                                on:click=move |ev| {
                                    ev.stop_propagation();
                                    show(index);
                                }
                                class=move || {
                                    cn!(
                                        "relative transform overflow-hidden border-2", TRANSITION,
                                        thumb_class, if selected.get() == index {
                                        "border-accent-400 shadow-lg shadow-accent-400/40" } else {
                                        "border-white/20 hover:border-white/40" },
                                    )
                                }
                            >
                                <img src=src alt=alt class="h-full w-full object-cover" />
                                {is_video
                                    .then(|| {
                                        view! {
                                            <span class="absolute inset-0 flex items-center justify-center bg-black/30">
                                                <Icon icon=PLAY class=badge />
                                            </span>
                                        }
                                    })}
                            </button>
                        }
                    })
                    .collect_view()
            }
        }
    };

    let stage_strip = strip(
        "aspect-video rounded-lg hover:scale-105",
        "h-8 w-8 text-white",
    );
    let overlay_strip = strip("h-16 w-16 shrink-0 rounded", "h-4 w-4 text-white");
    let stage_alt = alt_for.clone();

    view! {
        <div class=cn!("space-y-4", class)>
            <div
                class=move || {
                    cn!(
                        "group relative aspect-video overflow-hidden rounded-xl border border-white/10 bg-white/5",
                        (lightbox && !is_video.get()).then_some("cursor-zoom-in"),
                    )
                }
                on:click=move |_| {
                    if lightbox && !is_video.get_untracked() {
                        zoomed.set(true);
                    }
                }
            >
                {move || {
                    let Some(item) = current.get() else {
                        return ().into_any();
                    };
                    let index = selected.get();
                    if item.is_video() {
                        return view! {
                            <iframe
                                class="h-full w-full"
                                src=item.url.clone()
                                title=stage_alt(&item, index)
                                allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
                                allowfullscreen
                            ></iframe>
                        }
                            .into_any();
                    }
                    view! {
                        <img
                            src=item.url.clone()
                            alt=stage_alt(&item, index)
                            class=move || {
                                cn!(
                                    "h-full w-full object-cover transition-all duration-500 group-hover:scale-105",
                                    if fading.get() { "opacity-0" } else { "opacity-100" },
                                )
                            }
                        />
                        {lightbox
                            .then(|| {
                                view! {
                                    <div class="absolute inset-0 flex items-center justify-center bg-black/0 transition-all duration-300 group-hover:bg-black/20">
                                        <div class="rounded-full bg-white/10 p-4 opacity-0 backdrop-blur-sm transition-opacity duration-300 group-hover:opacity-100">
                                            <Icon icon=ZOOM_IN class="h-8 w-8 text-white" />
                                        </div>
                                    </div>
                                }
                            })}
                    }
                        .into_any()
                }}

                <Show when=move || !is_video.get()>
                    <div class="absolute right-4 bottom-4 rounded-full bg-black/60 px-3 py-1 text-sm backdrop-blur-sm">
                        {move || format!("{} / {}", selected.get() + 1, count.get())}
                    </div>
                </Show>

                <Show when=move || can_autoplay.get()>
                    <button
                        type="button"
                        aria-label=move || {
                            if playing.get() { "Pause slideshow" } else { "Play slideshow" }
                        }
                        on:click=move |ev| {
                            ev.stop_propagation();
                            playing.update(|p| *p = !*p);
                        }
                        class="absolute bottom-4 left-4 z-10 rounded-full bg-black/60 p-2 opacity-0 backdrop-blur-sm transition-all group-hover:opacity-100 hover:bg-black/80"
                    >
                        {move || {
                            let glyph = if playing.get() { PAUSE } else { PLAY };
                            view! { <Icon icon=glyph class="h-5 w-5 text-white" /> }
                        }}
                    </button>
                </Show>
            </div>

            <Show when=move || has_many.get()>
                <div
                    class="grid max-h-[200px] grid-cols-4 gap-2 overflow-x-hidden overflow-y-auto scroll-smooth"
                    style="scrollbar-width: thin;"
                >
                    {stage_strip.clone()}
                </div>
            </Show>

            // Portalled to `<body>`: inside the page a transformed or
            // filtered ancestor would make `fixed` relative to it (the
            // viewer then grows with the page past the viewport) and trap
            // its z-index under later content.
            <Show when=move || zoomed.get()>
                {
                    let overlay_strip = overlay_strip.clone();
                    view! {
                <Portal>
                <div
                    class="iui-fade fixed inset-0 z-[1000] flex h-dvh w-screen items-center justify-center overflow-hidden overscroll-contain bg-black p-4"
                    role="dialog"
                    aria-modal="true"
                    on:click=move |_| zoomed.set(false)
                >
                    <button
                        type="button"
                        aria-label="Close"
                        on:click=move |_| zoomed.set(false)
                        class="group absolute top-4 right-4 z-10 rounded-full bg-white/10 p-3 backdrop-blur-sm transition-all hover:bg-white/20"
                    >
                        <Icon
                            icon=X
                            class="h-6 w-6 text-white transition-transform duration-300 group-hover:rotate-90"
                        />
                    </button>

                    <div class="absolute top-4 left-4 z-10 rounded-lg bg-white/10 px-4 py-2 text-white backdrop-blur-sm">
                        <span class="font-semibold">
                            {move || format!("{} / {}", selected.get() + 1, count.get())}
                        </span>
                    </div>

                    <Show when=move || has_previous.get()>
                        <button
                            type="button"
                            aria-label="Previous"
                            on:click=move |ev| {
                                ev.stop_propagation();
                                show(selected.get_untracked().saturating_sub(1));
                            }
                            class="absolute top-1/2 left-4 z-10 -translate-y-1/2 rounded-full bg-white/10 p-4 backdrop-blur-sm transition-all hover:bg-white/20"
                        >
                            <Icon icon=CHEVRON_LEFT class="h-6 w-6 text-white" />
                        </button>
                    </Show>

                    <Show when=move || has_next.get()>
                        <button
                            type="button"
                            aria-label="Next"
                            on:click=move |ev| {
                                ev.stop_propagation();
                                show(selected.get_untracked() + 1);
                            }
                            class="absolute top-1/2 right-4 z-10 -translate-y-1/2 rounded-full bg-white/10 p-4 backdrop-blur-sm transition-all hover:bg-white/20"
                        >
                            <Icon icon=CHEVRON_RIGHT class="h-6 w-6 text-white" />
                        </button>
                    </Show>

                    // Leaves room for the counter above and the strip below.
                    <div class="relative flex max-h-[calc(100dvh-11rem)] max-w-[calc(100vw-9rem)] items-center justify-center" on:click=|ev| ev.stop_propagation()>
                        <img
                            src=move || current.get().map(|item| item.url)
                            alt=move || {
                                current.get().and_then(|item| item.alt).unwrap_or_default()
                            }
                            class=move || {
                                cn!(
                                    "block h-auto max-h-[calc(100dvh-11rem)] w-auto max-w-full rounded-lg object-contain shadow-2xl transition-opacity duration-500",
                                    if fading.get() { "opacity-0" } else { "opacity-100" },
                                )
                            }
                        />
                    </div>

                    <div class="absolute bottom-4 left-1/2 max-w-[90vw] -translate-x-1/2 overflow-hidden">
                        <div class="flex flex-wrap justify-center gap-2 rounded-lg bg-black/60 p-2 backdrop-blur-sm">
                            {overlay_strip.clone()}
                        </div>
                    </div>
                </div>
                </Portal>
                    }
                }
            </Show>
        </div>
    }
}

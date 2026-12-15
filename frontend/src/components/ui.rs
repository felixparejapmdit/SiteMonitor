//! Small, reusable building blocks in the Notion-like visual language.

use dioxus::prelude::*;
use shared::Tone;

use crate::components::dialog_focus::{trap_tab, use_dialog_focus};
use crate::services::media_canvas;
use crate::state::use_app;

/// The open tab of each tabbed page (by page key). The page's tab bar and the
/// sidebar's sub-items both read and set it, so they always agree.
pub static PAGE_TABS: GlobalSignal<std::collections::HashMap<&'static str, &'static str>> = Signal::global(std::collections::HashMap::new);

/// The open tab of `page` (the first one until someone picks another).
pub fn current_tab(page: &'static str, tabs: &[&'static str]) -> &'static str {
    PAGE_TABS.read().get(page).copied().filter(|t| tabs.contains(t)).or(tabs.first().copied()).unwrap_or("")
}

/// A page's own tab bar: plain text tabs with an underline on the open one.
#[component]
pub fn PageTabs(page: &'static str, tabs: Vec<&'static str>) -> Element {
    let open = current_tab(page, &tabs);
    rsx! {
        div { class: "page-tabs no-scrollbar no-print", role: "tablist", "aria-label": "Sections",
            for t in tabs {
                button {
                    key: "{t}",
                    role: "tab",
                    "aria-selected": open == t,
                    "data-testid": "tab-{t}",
                    class: if open == t { "page-tab active" } else { "page-tab" },
                    onclick: move |_| { PAGE_TABS.write().insert(page, t); },
                    "{t}"
                }
            }
        }
    }
}

/// Line icons (24×24, 1.75 stroke).
#[component]
pub fn Icon(name: &'static str, #[props(default = 16)] size: u32, #[props(default)] class: String) -> Element {
    let paths: &[&str] = match name {
        "home" => &["M3 10.5 12 3l9 7.5", "M5 9.5V21h14V9.5", "M10 21v-6h4v6"],
        "calendar" => &["M4 6h16v15H4z", "M4 10h16", "M8 3v4", "M16 3v4"],
        "users" => &["M16 20v-1.5A3.5 3.5 0 0 0 12.5 15h-5A3.5 3.5 0 0 0 4 18.5V20", "M10 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z", "M20 20v-1.5a3.5 3.5 0 0 0-2.5-3.35", "M15.5 4.2a3.5 3.5 0 0 1 0 6.6"],
        "truck" => &["M3 6h11v10H3z", "M14 10h4l3 3v3h-7", "M7 19a2 2 0 1 0 0-4 2 2 0 0 0 0 4z", "M17 19a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"],
        "alert" => &["M12 3 2 20h20L12 3z", "M12 10v4", "M12 17.5v.01"],
        "map" => &["M9 4 3 6v14l6-2 6 2 6-2V4l-6 2-6-2z", "M9 4v14", "M15 6v14"],
        "archive" => &["M3 5h18v4H3z", "M5 9v11h14V9", "M10 13h4"],
        "check" => &["M5 12.5 10 17l9-10"],
        "clipboard" => &["M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z", "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2", "M9 12h6", "M9 16h4"],
        "x" => &["M6 6l12 12", "M18 6 6 18"],
        "plus" => &["M12 5v14", "M5 12h14"],
        "minus" => &["M5 12h14"],
        "pause" => &["M9 5v14", "M15 5v14"],
        "more" => &["M5 12h.01", "M12 12h.01", "M19 12h.01"],
        "send" => &["M22 2 11 13", "M22 2l-7 20-4-9-9-4 20-7z"],
        "log-out" => &["M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4", "M16 17l5-5-5-5", "M21 12H9"],
        "key" => &["M15 7a4 4 0 1 1-3.9 4.9L3 20v-3h3v-3h3l1.1-1.1A4 4 0 0 1 15 7z", "M16 8h.01"],
        "shield" => &["M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6l8-3z", "M9 12l2 2 4-4"],
        "phone" => &["M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2z"],
        "message" => &["M4 5h16v11H8l-4 4V5z"],
        "camera" => &["M4 8h3l2-3h6l2 3h3v11H4z", "M12 17a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z"],
        "chevron-right" => &["M9 6l6 6-6 6"],
        "chevron-left" => &["M15 6l-6 6 6 6"],
        "chevron-down" => &["M6 9l6 6 6-6"],
        "arrow-right" => &["M5 12h14", "M13 6l6 6-6 6"],
        "wifi-off" => &["M3 3l18 18", "M8.5 16.5a5 5 0 0 1 7 0", "M5 13a10 10 0 0 1 5-2.7", "M19 13a10 10 0 0 0-2.2-1.7", "M2 9.5a15 15 0 0 1 4.5-2.8", "M22 9.5A15 15 0 0 0 11 5.6", "M12 20h.01"],
        "refresh" => &["M20 11a8 8 0 0 0-14.9-3.5L4 9", "M4 4v5h5", "M4 13a8 8 0 0 0 14.9 3.5L20 15", "M20 20v-5h-5"],
        "zoom-in" => &["M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z", "M20 20l-4-4", "M11 8v6", "M8 11h6"],
        "zoom-out" => &["M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z", "M20 20l-4-4", "M8 11h6"],
        "maximize" => &["M4 9V4h5", "M20 9V4h-5", "M4 15v5h5", "M20 15v5h-5"],
        "layers" => &["M12 3 3 8l9 5 9-5-9-5z", "M3 13l9 5 9-5"],
        "landmark" => &["M3 21h18", "M4 9h16", "M12 3 20 8H4z", "M6 9v9", "M10 9v9", "M14 9v9", "M18 9v9"],
        "pin" => &["M12 21s-6-5.5-6-11a6 6 0 0 1 12 0c0 5.5-6 11-6 11z", "M12 12a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"],
        "clock" => &["M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z", "M12 7v5l3 2"],
        "wrench" => &["M14.5 6.5a4 4 0 0 0 5 5L12 19a2.1 2.1 0 0 1-3-3l7.5-7.5", "M14.5 6.5 17 4l3 3-2.5 2.5"],
        "battery" => &["M3 8h15v8H3z", "M21 11v2", "M6 11v2"],
        "sparkles" => &["M12 3l1.8 4.7L18.5 9.5l-4.7 1.8L12 16l-1.8-4.7L5.5 9.5l4.7-1.8z", "M19 15l.8 2 2 .8-2 .8-.8 2-.8-2-2-.8 2-.8z"],
        "search" => &["M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14z", "M20 20l-4-4"],
        "star" => &["M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9L12 3.5z"],
        "move" => &["M12 3v18", "M3 12h18", "M9 6l3-3 3 3", "M9 18l3 3 3-3", "M6 9l-3 3 3 3", "M18 9l3 3-3 3"],
        "link" => &["M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1", "M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"],
        "unlink" => &["M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7", "M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7", "M4 4l16 16"],
        "upload" => &["M12 16V4", "M7 9l5-5 5 5", "M4 20h16"],
        "edit" => &["M4 20h4L19 9l-4-4L4 16v4z", "M14 6l4 4"],
        "bell" => &["M6 16V11a6 6 0 0 1 12 0v5l2 2H4l2-2z", "M10 20a2 2 0 0 0 4 0"],
        "info" => &["M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z", "M12 11v5", "M12 8h.01"],
        "flag" => &["M5 21V4", "M5 4h11l-2 4 2 4H5"],
        "image" => &["M4 5h16v14H4z", "M4 16l5-5 4 4 3-3 4 4", "M15 9h.01"],
        "hard-hat" => &["M3 18h18", "M5 18v-3a7 7 0 0 1 14 0v3", "M10 8V5h4v3"],
        "grip" => &["M9 6h.01", "M15 6h.01", "M9 12h.01", "M15 12h.01", "M9 18h.01", "M15 18h.01"],
        "undo" => &["M9 14 4 9l5-5", "M4 9h11a5 5 0 0 1 0 10h-3"],
        "eye" => &["M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z", "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"],
        "pen-tool" => &["M12 19l7-7 3 3-7 7-3-3z", "M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z", "M2 2l7.6 7.6", "M11 13a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"],
        "settings" => &["M4 6h9", "M17 6h3", "M15 4v4", "M4 12h3", "M11 12h9", "M9 10v4", "M4 18h11", "M19 18h1", "M17 16v4"],
        "trash" => &["M4 7h16", "M10 11v6", "M14 11v6", "M6 7l1 13h10l1-13", "M9 7V4h6v3"],
        "chevron-up" => &["M6 15l6-6 6 6"],
        "dashboard" => &["M3 3h7v9H3z", "M14 3h7v5h-7z", "M14 12h7v9h-7z", "M3 16h7v5H3z"],
        _ => &["M12 12h.01"],
    };
    rsx! {
        svg {
            class: "shrink-0 {class}",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.75",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for d in paths.iter() {
                path { d: "{d}" }
            }
        }
    }
}

/// Pastel status tag.
#[component]
pub fn Pill(tone: Tone, #[props(into)] text: String, #[props(default)] dot: bool) -> Element {
    let class = tone.pill_class();
    rsx! {
        span { class: "pill {class}",
            if dot {
                span { class: "inline-block w-1.5 h-1.5 rounded-full bg-current opacity-80" }
            }
            "{text}"
        }
    }
}

/// A thin bar. `label` names it for screen readers; `planned` draws where it should be by now — pass it
/// only from a real baseline (none exists before Phase 30), never an estimate.
#[component]
pub fn ProgressBar(
    value: u8,
    #[props(default)] tone: Option<Tone>,
    #[props(default)] live: bool,
    #[props(default)] planned: Option<u8>,
    #[props(default, into)] label: String,
) -> Element {
    let color = match tone {
        Some(Tone::Amber) => " progress-amber",
        Some(Tone::Green) => " progress-green",
        Some(Tone::Red) => " progress-red",
        _ => "",
    };
    rsx! {
        div {
            class: "progress-track",
            role: "progressbar",
            "aria-valuenow": "{value}",
            "aria-valuemin": "0",
            "aria-valuemax": "100",
            "aria-label": if !label.is_empty() { "{label}" },
            div { class: if live { "progress-fill progress-live{color}" } else { "progress-fill{color}" }, style: "width:{value}%" }
            if let Some(p) = planned {
                div { class: "progress-planned", "aria-hidden": "true", style: "left:{p.min(100)}%" }
            }
        }
    }
}

/// The open/close button of a row that expands in place. Kept apart from the row's own link, so
/// opening the details never navigates; `controls` is the id of the region it shows.
#[component]
pub fn Disclosure(open: bool, #[props(into)] controls: String, #[props(into)] label: String, on_toggle: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "btn-icon btn-ghost h-8 w-8 shrink-0",
            "aria-expanded": open,
            "aria-controls": "{controls}",
            "aria-label": "{label}",
            title: "{label}",
            "data-testid": "disclosure",
            onclick: move |_| on_toggle.call(()),
            span { class: if open { "disclosure-chevron open" } else { "disclosure-chevron" }, Icon { name: "chevron-right", size: 16 } }
        }
    }
}

/// Centered dialog with a soft backdrop.
#[component]
pub fn Modal(#[props(into)] title: String, on_close: EventHandler<()>, children: Element, #[props(default)] wide: bool) -> Element {
    use_dialog_focus();
    let width = if wide { "max-w-2xl" } else { "max-w-lg" };
    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-end sm:items-center justify-center p-0 sm:p-6",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "{title}",
            tabindex: "-1",
            // Move focus into the dialog (unless a field inside already took it) so Escape works straight away.
            onmounted: move |_| {
                document::eval(
                    "setTimeout(() => { const d = [...document.querySelectorAll('[role=dialog]')].pop(); if (d && !d.contains(document.activeElement)) d.focus(); }, 0)",
                );
            },
            onkeydown: move |e: KeyboardEvent| {
                if e.key() == Key::Escape {
                    on_close.call(());
                }
                trap_tab(&e);
            },
            div {
                class: "absolute inset-0 bg-scrim/30 fade-in",
                onclick: move |_| on_close.call(()),
            }
            div { class: "relative w-full {width} max-h-[92vh] overflow-y-auto bg-surface rounded-t-2xl sm:rounded-xl shadow-pop scale-in safe-bottom",
                div { class: "sticky top-0 z-10 flex items-center justify-between gap-4 px-5 h-14 bg-surface/95 backdrop-blur border-b border-line",
                    h2 { class: "text-base font-semibold truncate", "{title}" }
                    button {
                        class: "btn-icon btn-ghost",
                        "aria-label": "Close",
                        onclick: move |_| on_close.call(()),
                        Icon { name: "x" }
                    }
                }
                div { class: "p-5", {children} }
            }
        }
    }
}

#[component]
pub fn EmptyState(icon: &'static str, #[props(into)] title: String, #[props(default, into)] body: String) -> Element {
    rsx! {
        div { class: "flex flex-col items-center justify-center text-center py-10 px-6 fade-in",
            div { class: "w-10 h-10 rounded-full bg-hover text-muted flex items-center justify-center mb-3",
                Icon { name: icon, size: 18 }
            }
            p { class: "text-sm font-medium text-ink", "{title}" }
            if !body.is_empty() {
                p { class: "text-sm text-muted mt-1 max-w-sm", "{body}" }
            }
        }
    }
}

/// Placeholder blocks shown only on the very first load.
#[component]
pub fn SkeletonPage() -> Element {
    rsx! {
        div { class: "space-y-4 py-2",
            div { class: "skeleton h-8 w-64" }
            div { class: "skeleton h-4 w-96 max-w-full" }
            div { class: "skeleton h-64 w-full mt-6" }
            div { class: "grid sm:grid-cols-2 gap-3",
                div { class: "skeleton h-24" }
                div { class: "skeleton h-24" }
            }
        }
    }
}

#[component]
pub fn Spinner(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg { class: "animate-spin", width: "{size}", height: "{size}", view_box: "0 0 24 24", fill: "none",
            circle { cx: "12", cy: "12", r: "9", stroke: "currentColor", stroke_opacity: "0.2", stroke_width: "3" }
            path { d: "M21 12a9 9 0 0 0-9-9", stroke: "currentColor", stroke_width: "3", stroke_linecap: "round" }
        }
    }
}

/// Camera / gallery button that returns a 16:9-cropped, compressed photo.
#[component]
pub fn PhotoCapture(
    id: String,
    photo: Signal<Option<String>>,
    #[props(default = "Take or choose a photo".to_string(), into)] label: String,
) -> Element {
    let app = use_app();
    let mut busy = use_signal(|| false);
    let input_id = id.clone();
    rsx! {
        div { class: "space-y-2",
            input {
                id: "{id}",
                r#type: "file",
                accept: "image/*",
                capture: "environment",
                class: "sr-only",
                "data-testid": "photo-input",
                onchange: move |_| {
                    let input_id = input_id.clone();
                    let mut photo = photo;
                    async move {
                        busy.set(true);
                        match media_canvas::crop_from_input(&input_id).await {
                            Ok(Some(data)) => photo.set(Some(data)),
                            Ok(None) => {}
                            Err(e) => app.error(e),
                        }
                        busy.set(false);
                    }
                },
            }
            match photo() {
                Some(src) => rsx! {
                    div { class: "relative aspect-video rounded-lg overflow-hidden border border-line bg-hover fade-in",
                        img { src: "{src}", alt: "Photo preview (cropped to 16:9)", class: "w-full h-full object-cover" }
                        div { class: "absolute bottom-2 right-2 flex gap-2",
                            label { r#for: "{id}", class: "photo-action cursor-pointer", "data-testid": "photo-retake", Icon { name: "camera" } "Retake" }
                            button {
                                r#type: "button",
                                class: "photo-action-danger",
                                "data-testid": "photo-remove-single",
                                onclick: move |_| photo.set(None),
                                Icon { name: "x" }
                                "Remove"
                            }
                        }
                        span { class: "absolute top-2 left-2 pill bg-surface/90 text-ink", "16:9" }
                    }
                },
                None => rsx! {
                    label {
                        r#for: "{id}",
                        class: "flex items-center justify-center gap-2 aspect-[16/6] rounded-lg border border-dashed border-muted/30 bg-sidebar text-sm text-muted cursor-pointer hover:bg-hover transition-colors",
                        if busy() {
                            Spinner {}
                            "Preparing photo…"
                        } else {
                            Icon { name: "camera", size: 18 }
                            "{label}"
                        }
                    }
                },
            }
        }
    }
}

/// Camera / gallery picker for several 16:9 photos: pick again to add more, remove any before saving.
/// No `capture` attribute, so phones offer the gallery (with multi-select) as well as the camera.
#[component]
pub fn PhotoCaptureMany(
    id: String,
    photos: Signal<Vec<String>>,
    #[props(default = "Take or choose photos".to_string(), into)] label: String,
) -> Element {
    let app = use_app();
    let mut busy = use_signal(|| false);
    let input_id = id.clone();
    let max = media_canvas::MAX_PHOTOS;
    let count = photos.read().len();
    rsx! {
        div { class: "space-y-2",
            input {
                id: "{id}",
                r#type: "file",
                accept: "image/*",
                multiple: true,
                class: "sr-only",
                "data-testid": "photos-input",
                disabled: busy() || count >= max,
                onchange: move |_| {
                    let input_id = input_id.clone();
                    let mut photos = photos;
                    async move {
                        busy.set(true);
                        let room = max.saturating_sub(photos.peek().len());
                        let (added, problems) = media_canvas::crop_all_from_input(&input_id, room).await;
                        photos.write().extend(added);
                        if !problems.is_empty() {
                            app.error(problems.join(" "));
                        }
                        busy.set(false);
                    }
                },
            }
            if count == 0 {
                label {
                    r#for: "{id}",
                    class: "flex items-center justify-center gap-2 aspect-[16/6] rounded-lg border border-dashed border-muted/30 bg-sidebar text-sm text-muted cursor-pointer hover:bg-hover transition-colors",
                    if busy() {
                        Spinner {}
                        "Preparing photos…"
                    } else {
                        Icon { name: "camera", size: 18 }
                        "{label}"
                    }
                }
            } else {
                div { class: "grid grid-cols-2 sm:grid-cols-3 gap-2",
                    for (i, src) in photos().into_iter().enumerate() {
                        div { key: "{i}", class: "relative aspect-video rounded-lg overflow-hidden border border-line bg-hover fade-in", "data-testid": "photo-tile",
                            img { src: "{src}", alt: "Photo {i + 1} preview (cropped to 16:9)", class: "w-full h-full object-cover" }
                            button {
                                r#type: "button",
                                class: "photo-action-danger absolute top-1.5 right-1.5 w-10 px-0",
                                "aria-label": "Remove photo {i + 1}",
                                "data-testid": "photo-remove",
                                onclick: move |_| {
                                    let mut photos = photos;
                                    photos.write().remove(i);
                                },
                                Icon { name: "x" }
                            }
                        }
                    }
                    if count < max {
                        label {
                            r#for: "{id}",
                            class: "flex flex-col items-center justify-center gap-1 aspect-video rounded-lg border border-dashed border-muted/30 bg-sidebar text-sm text-muted cursor-pointer hover:bg-hover transition-colors",
                            "data-testid": "photos-add-more",
                            if busy() {
                                Spinner {}
                                "Preparing…"
                            } else {
                                Icon { name: "plus", size: 18 }
                                "Add more"
                            }
                        }
                    }
                }
                p { class: "hint", "{count} of {max} photos · each is cropped to 16:9" }
            }
        }
    }
}

/// Numbered avatar circle with initials.
#[component]
pub fn Avatar(#[props(into)] name: String, #[props(default = 28)] size: u32) -> Element {
    let initials: String = name
        .split_whitespace()
        .filter(|w| w.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false))
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect();
    let font = size as f32 * 0.4;
    // Everyone gets their own colour, the same on every page.
    const TINTS: [&str; 8] = [
        "avatar-tint-0",
        "avatar-tint-1",
        "avatar-tint-2",
        "avatar-tint-3",
        "avatar-tint-4",
        "avatar-tint-5",
        "avatar-tint-6",
        "avatar-tint-7",
    ];
    let tint = TINTS[name.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) % TINTS.len()];
    rsx! {
        span {
            class: "inline-flex items-center justify-center rounded-full font-semibold shrink-0 {tint}",
            style: "width:{size}px;height:{size}px;font-size:{font}px",
            "{initials}"
        }
    }
}

//! Settings → Appearance: each person's own interface design, colour appearance
//! and window presentation. A choice shows at once (only `<html>` attributes
//! change, so nothing reloads and nothing typed elsewhere is lost) and is saved
//! to the account in the background; a failed save never undoes it.

use dioxus::prelude::*;
use shared::*;

use crate::api;
use crate::services::appearance;
use crate::state::use_app;

#[component]
pub fn AppearanceSettings() -> Element {
    let app = use_app();
    let mut now = use_signal(appearance::current);
    // Takes the change, not the result: the current value is read (and its borrow
    // released) in its own statement, before `now` is written below.
    let mut choose = move |change: &dyn Fn(Appearance) -> Appearance| {
        let current = *now.peek();
        let next = change(current);
        if next == current {
            return;
        }
        appearance::apply(next);
        now.set(next);
        spawn(async move {
            let body = serde_json::to_value(next).unwrap_or_default();
            if let Err(e) = api::send_raw("PUT", "/auth/appearance", Some(&body)).await {
                app.error(format!("This look is on for now, but it couldn't be saved to your account: {}", e.message()));
            }
        });
    };
    let a = now();
    let classic = a.design == InterfaceDesign::Classic;
    let option = |on: bool| if on { "chip-on rounded-md px-3 h-9 text-sm font-medium" } else { "btn-secondary" };

    rsx! {
        div { class: "space-y-8 max-w-3xl", "data-testid": "appearance-settings",
            section { class: "space-y-3",
                h2 { class: "section-title", id: "design-heading", "Interface design" }
                div { class: "grid sm:grid-cols-2 gap-3", role: "radiogroup", "aria-labelledby": "design-heading",
                    for d in InterfaceDesign::ALL {
                        button {
                            key: "{d.attr()}",
                            role: "radio",
                            "aria-checked": a.design == d,
                            "data-testid": "design-{d.attr()}",
                            class: if a.design == d { "card text-left p-4 ring-2 ring-accent" } else { "card card-hover text-left p-4" },
                            onclick: move |_| choose(&|a| Appearance { design: d, ..a }),
                            DesignPreview { design: d }
                            p { class: "font-medium mt-3", "{d.label()}" }
                            p { class: "text-sm text-muted",
                                match d {
                                    InterfaceDesign::Classic => "The original SiteMonitor look: calm, light and emerald.",
                                    InterfaceDesign::GoldenGate => "Mac-style: system colours and type, a flush sidebar, light or dark.",
                                }
                            }
                        }
                    }
                }
            }
            section { class: "space-y-3",
                h2 { class: "section-title", id: "color-heading", "Color appearance" }
                div { class: "flex flex-wrap gap-2", role: "radiogroup", "aria-labelledby": "color-heading",
                    for c in ColorAppearance::ALL {
                        button {
                            key: "{c.attr()}",
                            role: "radio",
                            "aria-checked": a.color == c,
                            "data-testid": "color-{c.attr()}",
                            class: option(a.color == c),
                            onclick: move |_| choose(&|a| Appearance { color: c, ..a }),
                            "{c.label()}"
                        }
                    }
                }
                p { class: "hint", "data-testid": "color-hint",
                    if classic { "Golden Gate only: SiteMonitor Classic always keeps its original light look. Your choice is kept for when you switch." } else { "Auto follows your device's light or dark setting." }
                }
            }
            section { class: "space-y-3",
                h2 { class: "section-title", id: "window-heading", "Window presentation" }
                div { class: "flex flex-wrap gap-2", role: "radiogroup", "aria-labelledby": "window-heading",
                    for w in WindowPresentation::ALL {
                        button {
                            key: "{w.attr()}",
                            role: "radio",
                            "aria-checked": a.window == w,
                            "data-testid": "window-{w.attr()}",
                            class: option(a.window == w),
                            onclick: move |_| choose(&|a| Appearance { window: w, ..a }),
                            "{w.label()}"
                        }
                    }
                }
                p { class: "hint", "The desktop-style window is a Golden Gate option for screens at least 1,024 pixels wide. Phones, tablets and SiteMonitor Classic always use the full screen." }
            }
            p { class: "text-sm text-muted", "Your appearance follows your account to every device and never changes anyone else's." }
        }
    }
}

/// A small picture of each design. Its colours are fixed on purpose: it shows
/// that design, whichever one is on screen.
#[component]
fn DesignPreview(design: InterfaceDesign) -> Element {
    let (frame, side, accent, radius) = match design {
        InterfaceDesign::Classic => ("#ffffff", "#f7f7f5", "#064e3b", "8px"),
        InterfaceDesign::GoldenGate => ("#ffffff", "#fbfbfb", "#007aff", "12px"),
    };
    rsx! {
        div {
            class: "h-24 w-full overflow-hidden border border-line flex",
            style: "background: {frame}; border-radius: {radius};",
            "aria-hidden": "true",
            div { class: "w-1/3 h-full p-2 space-y-1.5", style: "background: {side};",
                div { class: "h-2 w-3/4 rounded-full", style: "background: {accent};" }
                div { class: "h-2 w-1/2 rounded-full", style: "background: rgba(0,0,0,.12);" }
                div { class: "h-2 w-2/3 rounded-full", style: "background: rgba(0,0,0,.12);" }
            }
            div { class: "flex-1 p-2 space-y-1.5",
                div { class: "h-3 w-1/2 rounded", style: "background: rgba(0,0,0,.16);" }
                div { class: "h-2 w-5/6 rounded", style: "background: rgba(0,0,0,.08);" }
                div { class: "h-5 w-16 mt-2", style: "background: {accent}; border-radius: {radius};" }
            }
        }
    }
}

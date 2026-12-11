//! First-visit help on the Financial pages (Phase 16D; BMP-452-01/02/04, 589-08/12): a banner on the overview, a one-line
//! hint bar on a project, and a tip toast once per browser. Each is remembered on this device. There is no "Load sample
//! data": sample data exists only for tests and demos. All three stay off paper.

use dioxus::prelude::*;

use crate::components::ui::{Icon, PAGE_TABS};
use crate::shortcuts::Rows;
use crate::state::{use_app, ToastTone};
use crate::util::{storage_get, storage_set};
use crate::Route;

pub(crate) const BANNER_KEY: &str = "fin-onboarding-dismissed";
pub(crate) const HINTS_KEY: &str = "fin-hints-dismissed";
pub(crate) const TIP_KEY: &str = "fin-tip-shown";

/// Bumped by "Show the first-visit help again" so an open banner comes back.
static REPLAY: GlobalSignal<u32> = Signal::global(|| 0);

/// Forgets the dismissals so the banner and the hint bar show again; the tip toast stays once per browser.
pub(crate) fn replay() {
    for k in [BANNER_KEY, HINTS_KEY] {
        if let Some(s) = crate::util::window().local_storage().ok().flatten() {
            let _ = s.remove_item(k);
        }
    }
    *REPLAY.write() += 1;
}

/// The overview's welcome: where the look is chosen and how to see the keys.
#[component]
pub(crate) fn FirstVisitBanner() -> Element {
    let nav = use_navigator();
    let mut shown = use_signal(|| storage_get(BANNER_KEY).is_none());
    use_effect(move || {
        if REPLAY() > 0 {
            shown.set(true);
        }
    });
    if !shown() {
        return rsx! {};
    }
    rsx! {
        div { class: "card p-4 flex flex-wrap items-center gap-3 no-print", "data-testid": "fin-onboarding",
            Icon { name: "info" }
            p { class: "text-sm flex-1 min-w-0", "Welcome to Financial. Press ", kbd { class: "text-xs border border-line rounded px-1.5", "?" }, " any time to see the keyboard shortcuts, and Ctrl+K to search projects, purchases and suppliers." }
            button {
                class: "btn-secondary text-sm",
                "data-testid": "fin-onboarding-appearance",
                onclick: move |_| {
                    PAGE_TABS.write().insert("settings", "Appearance");
                    nav.push(Route::Settings {});
                },
                "Appearance settings"
            }
            button {
                class: "btn-ghost text-sm",
                "data-testid": "fin-onboarding-dismiss",
                onclick: move |_| {
                    storage_set(BANNER_KEY, "1");
                    shown.set(false);
                },
                "Dismiss"
            }
        }
    }
}

/// The keys worth knowing for what is on screen.
pub(crate) fn hint_for(rows: Rows) -> &'static str {
    match rows {
        Rows::Purchases => "\u{2191}\u{2193} move \u{b7} Space tick \u{b7} E edit \u{b7} P next stage \u{b7} ? keys",
        Rows::Boq => "\u{2191}\u{2193} move \u{b7} E edit \u{b7} Ctrl+D duplicate \u{b7} ? keys",
        Rows::Ledger => "\u{2191}\u{2193} move \u{b7} Space files \u{b7} E edit \u{b7} ? keys",
        Rows::None => "G then L, B or P switch tab \u{b7} N then P new purchase \u{b7} ? keys",
    }
}

/// One line on a project page; the words follow the open tab.
#[component]
pub(crate) fn HintBar() -> Element {
    let mut shown = use_signal(|| storage_get(HINTS_KEY).is_none());
    use_effect(move || {
        if REPLAY() > 0 {
            shown.set(true);
        }
    });
    if !shown() {
        return rsx! {};
    }
    rsx! {
        div { class: "flex items-center gap-2 text-sm text-muted no-print", "data-testid": "fin-hints",
            span { class: "flex-1 min-w-0 truncate", "data-testid": "fin-hints-text", {hint_for(*super::financial_keys::ROWS.read())} }
            button {
                class: "btn-ghost text-xs",
                "data-testid": "fin-hints-dismiss",
                onclick: move |_| {
                    storage_set(HINTS_KEY, "1");
                    shown.set(false);
                },
                "Dismiss"
            }
        }
    }
}

/// "Press ? for keyboard shortcuts", once per browser, on the first Financial page.
pub(crate) fn use_tip() {
    let app = use_app();
    use_hook(move || {
        if storage_get(TIP_KEY).is_none() {
            storage_set(TIP_KEY, "1");
            app.toast(ToastTone::Info, "Press ? for keyboard shortcuts", None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_names_the_keys_of_what_is_on_screen() {
        assert!(hint_for(Rows::Purchases).contains("P next stage"));
        assert!(hint_for(Rows::Boq).contains("Ctrl+D"));
        assert!(hint_for(Rows::Ledger).contains("Space files"));
        assert!(hint_for(Rows::None).contains("N then P"));
        for r in [Rows::Purchases, Rows::Boq, Rows::Ledger, Rows::None] {
            assert!(hint_for(r).ends_with("? keys"), "every line ends by pointing at the help");
        }
    }
}

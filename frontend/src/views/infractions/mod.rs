//! Infraction & disciplinary management (IDM, Phase 23): the cases list, a case with each respondent's own finding and
//! actions, the statement workspace (original beside a typed transcription), a person's history, repeat monitoring,
//! settings and the print pages. Everything is online-only: writes are disabled offline, nothing is queued. No text is
//! ever generated: transcriptions are typed by a person.

use chrono::NaiveDate;
use dioxus::prelude::*;
use shared::infractions::*;
use shared::{Permission, Tone};

use crate::api::ApiFail;
use crate::components::ui::{current_tab, EmptyState, Modal, PageTabs, Pill, PAGE_TABS};
use crate::services::sync::INFRACTIONS_EPOCH;
use crate::state::{use_app, AppState};

pub mod cases;
pub mod detail;
pub mod history;
pub mod people;
pub mod print;
pub mod settings;
pub mod statements;
pub mod workspace;

/// Page key of the tab bar (`ui::PAGE_TABS`).
pub const PAGE: &str = "infractions";

/// A page reads this in its resource so a change from anyone (or this tab's own write) reloads it.
pub fn epoch() -> u64 {
    INFRACTIONS_EPOCH()
}

/// The live feed skips this tab's own writes, so a write tells the page itself.
pub fn refresh() {
    *INFRACTIONS_EPOCH.write() += 1;
}

pub fn offline() -> bool {
    !(consume_context::<AppState>().is_online)()
}

pub fn encode(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

pub fn parse_day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

/// What a person reads for a refused request: 403 is "no access", the rest is the server's own message.
pub fn words(e: &ApiFail) -> String {
    match e {
        ApiFail::Server(403, _) => "You don't have access".into(),
        other => other.message(),
    }
}

/// A finished write: on success the pages reload; on failure the words go to `problem` (a 409 also reloads, so the
/// person sees what changed).
pub fn settle<T>(r: Result<T, ApiFail>, mut problem: Signal<Option<String>>) -> Option<T> {
    match r {
        Ok(v) => {
            problem.set(None);
            refresh();
            Some(v)
        }
        Err(e) => {
            if matches!(e, ApiFail::Server(409, _)) {
                refresh();
            }
            problem.set(Some(words(&e)));
            None
        }
    }
}

pub fn severity_tone(s: Severity) -> Tone {
    match s {
        Severity::Light => Tone::Gray,
        Severity::LessGrave => Tone::Blue,
        Severity::Grave => Tone::Amber,
        Severity::VeryGrave => Tone::Red,
    }
}

pub fn case_tone(s: CaseStatus) -> Tone {
    match s {
        CaseStatus::Reported => Tone::Gray,
        CaseStatus::Investigation | CaseStatus::Findings => Tone::Blue,
        CaseStatus::ActionApproval | CaseStatus::Implementation => Tone::Amber,
        CaseStatus::Closed => Tone::Green,
        CaseStatus::Dismissed => Tone::Gray,
    }
}

pub fn finding_tone(s: Option<FindingStatus>) -> Tone {
    match s {
        None | Some(FindingStatus::Pending) => Tone::Gray,
        Some(FindingStatus::Confirmed) => Tone::Red,
        Some(FindingStatus::Cleared) => Tone::Green,
        Some(FindingStatus::Dismissed) => Tone::Gray,
        Some(FindingStatus::Overturned) => Tone::Amber,
    }
}

pub fn action_tone(s: ActionStatus) -> Tone {
    match s {
        ActionStatus::Proposed => Tone::Amber,
        ActionStatus::Approved | ActionStatus::Implemented => Tone::Blue,
        ActionStatus::Completed => Tone::Green,
        ActionStatus::Rejected | ActionStatus::Cancelled => Tone::Gray,
    }
}

pub fn finding_label(s: Option<FindingStatus>) -> &'static str {
    s.map(|f| f.label()).unwrap_or("No finding yet")
}

pub fn case_pill(s: CaseStatus) -> Element {
    rsx! { Pill { tone: case_tone(s), text: s.label() } }
}

pub fn severity_pill(s: Severity) -> Element {
    rsx! { Pill { tone: severity_tone(s), text: s.label() } }
}

pub fn finding_pill(s: Option<FindingStatus>) -> Element {
    rsx! { Pill { tone: finding_tone(s), text: finding_label(s) } }
}

/// The red line under a form or a section when a request was refused.
#[component]
pub fn Problem(problem: Signal<Option<String>>) -> Element {
    rsx! {
        if let Some(p) = problem() {
            p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "problem", "{p}" }
        }
    }
}

/// Shown under write buttons while the browser is offline.
#[component]
pub fn NeedsConnection() -> Element {
    rsx! {
        if offline() {
            p { class: "hint", "data-testid": "needs-connection", "Needs a connection" }
        }
    }
}

/// A reason is asked for and sent with the move (dismissing, reopening, stepping back, removing, rejecting).
#[component]
pub fn ReasonModal(#[props(into)] title: String, #[props(into)] confirm: String, on_confirm: EventHandler<String>, on_close: EventHandler<()>, #[props(default)] busy: bool) -> Element {
    let mut reason = use_signal(String::new);
    let empty = reason().trim().is_empty();
    let too_long = reason().chars().count() > MAX_REASON;
    rsx! {
        Modal { title, on_close: move |_| on_close.call(()),
            form { class: "space-y-4",
                onsubmit: move |e| {
                    e.prevent_default();
                    if !reason().trim().is_empty() {
                        on_confirm.call(reason().trim().to_string());
                    }
                },
                div {
                    label { class: "label", r#for: "idm-reason", "Reason (required)" }
                    textarea { id: "idm-reason", class: "field", rows: "3", "data-testid": "reason-input", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                    if too_long { p { class: "text-sm text-tag-red-text", role: "alert", "Keep the reason under {MAX_REASON} characters." } }
                }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "reason-confirm", disabled: empty || too_long || busy || offline(), "{confirm}" }
                }
            }
        }
    }
}

/// The tabs this person may open; the page and the sidebar share them.
pub fn tabs(app: AppState) -> Vec<&'static str> {
    let mut tabs = vec!["Cases"];
    if app.can(Permission::ViewRepeatInfractions) {
        tabs.push("Repeat");
    }
    if app.can(Permission::ManageInfractionSettings) {
        tabs.push("Settings");
    }
    tabs
}

/// The tab bar and the open tab (`/infractions?tab=Repeat` opens Repeat).
#[component]
pub fn InfractionsView(tab: String) -> Element {
    let app = use_app();
    let tabs = tabs(app);
    let wanted = tabs.clone();
    use_effect(use_reactive!(|tab| if let Some(t) = wanted.iter().find(|t| **t == tab) {
        PAGE_TABS.write().insert(PAGE, *t);
    }));
    let open = current_tab(PAGE, &tabs);
    rsx! {
        div { class: "space-y-5", "data-testid": "infractions-page",
            div {
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Infractions" }
                p { class: "text-sm text-muted mt-1", "Confidential. Cases, findings and disciplinary actions, one person at a time." }
            }
            if tabs.len() > 1 { PageTabs { page: PAGE, tabs: tabs.clone() } }
            match open {
                "Repeat" => rsx! { history::RepeatTab {} },
                "Settings" => rsx! { settings::SettingsTab {} },
                _ => rsx! { cases::CasesTab {} },
            }
        }
    }
}

/// A page that needs `ViewInfractions`, else the usual no-access screen.
pub fn gate(app: AppState, page: &str) -> Option<Element> {
    if app.can(Permission::ViewInfractions) {
        None
    } else {
        Some(rsx! { EmptyState { icon: "alert", title: format!("You don't have access to {page}"), body: "Ask the Office Admin to give you \u{201c}See infraction cases\u{201d}." } })
    }
}

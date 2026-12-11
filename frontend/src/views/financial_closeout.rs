//! Closing a Financial project out and reopening it (Phase 16B; D-86; BMP-201-11, 222-01..04). Closeout is audited
//! (a date, an auditor, notes) or completed (also the money returned, its date and a reference). The server holds the
//! rules (the surplus, the future date, the open review items); the form shows its words beside the field they name.

use chrono::{DateTime, FixedOffset, Utc};
use dioxus::prelude::*;
use shared::financial::{CloseoutRequest, CloseoutStatus, FieldErrors, ProjectRow, ReopenRequest};
use shared::money::Cents;
use shared::residential::manila_today;
use shared::Tone;

use super::financial::{date, parse_day, refresh, word_for};
use super::financial_guard::{use_guard, use_snapshot};
use crate::api;
use crate::components::ui::{Modal, Pill};

/// A moment as a Manila calendar day, e.g. `Mar 5, 2026`.
pub(crate) fn manila_day(dt: DateTime<Utc>) -> String {
    date(Some(dt.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")).date_naive()))
}

/// The status pill's tone and words; any other status is shown as stored.
pub(crate) fn status_look(status: &str) -> (Tone, String) {
    match status {
        "audited" => (Tone::Blue, "Audited".into()),
        "completed" => (Tone::Green, "Completed".into()),
        other => (Tone::Gray, other.to_string()),
    }
}

pub(crate) fn is_closed(status: Option<&str>) -> bool {
    matches!(status, Some("audited" | "completed"))
}

/// The field a server refusal is about, from its words (the closeout route answers one sentence).
fn field_of(words: &str) -> Option<&'static str> {
    let w = words.to_lowercase();
    [("return date", "return_date"), ("returned amount", "returned"), ("auditor", "auditor"), ("reference", "reference"), ("notes", "notes")]
        .into_iter()
        .find(|(needle, _)| w.contains(needle))
        .map(|(_, field)| field)
}

/// What the form can already refuse before the server does: a future return date and an amount above the surplus.
fn check(status: CloseoutStatus, returned: &str, day: &str, surplus: Cents, today: chrono::NaiveDate) -> FieldErrors {
    let mut errs = FieldErrors::new();
    if status != CloseoutStatus::Completed {
        return errs;
    }
    if !day.trim().is_empty() {
        match parse_day(day) {
            None => {
                errs.insert("return_date".into(), "Pick a real date.".into());
            }
            Some(d) if d > today => {
                errs.insert("return_date".into(), "The return date can't be in the future.".into());
            }
            Some(_) => {}
        }
    }
    if !returned.trim().is_empty() {
        match Cents::parse_input(returned) {
            Err(e) => {
                errs.insert("returned".into(), format!("Returned amount: {e}"));
            }
            Ok(c) if c > surplus.at_least_zero() => {
                errs.insert("returned".into(), format!("The returned amount can't be more than the surplus, {}.", surplus.at_least_zero().format()));
            }
            Ok(_) => {}
        }
    }
    errs
}

/// "Audit & closeout": the figures, then the status and what each status records.
#[component]
pub(crate) fn CloseoutModal(project: ProjectRow, income: Cents, paid: Cents, on_close: EventHandler<()>) -> Element {
    let today = manila_today(Utc::now());
    let surplus = project.surplus;
    let version = project.version;
    let id = project.id;
    let mut status = use_signal(|| if project.status.as_deref() == Some("completed") { CloseoutStatus::Completed } else { CloseoutStatus::Audited });
    let mut returned = use_signal(|| project.returned.as_ref().map(|a| a.text.clone()).unwrap_or_else(|| surplus.at_least_zero().format()));
    let mut day = use_signal(|| project.closed_at.map(|d| d.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")).date_naive()).unwrap_or(today).format("%Y-%m-%d").to_string());
    let mut reference = use_signal(|| project.return_ref.clone());
    let mut auditor = use_signal(|| project.auditor.clone());
    let mut notes = use_signal(|| project.closeout_notes.clone());
    let mut errs = use_signal(FieldErrors::new);
    let mut form_error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let completed = status() == CloseoutStatus::Completed;
    let save = move |_| async move {
        let bad = check(status(), &returned(), &day(), surplus, today);
        errs.set(bad.clone());
        form_error.set(None);
        if !bad.is_empty() {
            return;
        }
        busy.set(true);
        let full = status() == CloseoutStatus::Completed;
        let req = CloseoutRequest {
            version,
            status: status(),
            returned: if full { returned() } else { String::new() },
            return_date: if full { parse_day(&day()) } else { None },
            reference: if full { reference() } else { String::new() },
            auditor: auditor(),
            notes: notes(),
        };
        let result = api::post::<CloseoutRequest, ProjectRow>(&format!("/financial/projects/{id}/closeout"), &req).await;
        busy.set(false);
        match result {
            Ok(_) => {
                refresh();
                on_close.call(());
            }
            Err(e) => {
                let words = e.message();
                match field_of(&words) {
                    Some(field) => {
                        let mut shown = FieldErrors::new();
                        shown.insert(field.into(), words);
                        errs.set(shown);
                    }
                    None => form_error.set(Some(words)),
                }
            }
        }
    };
    let guard = use_guard(use_snapshot((status(), returned(), day(), reference(), auditor(), notes())), on_close);
    rsx! {
        Modal { title: "Audit & closeout", on_close: move |_| guard.request.call(()),
            div { class: "space-y-4", "data-testid": "fin-co-form",
                div { class: "grid grid-cols-3 gap-2 text-sm",
                    p { "Income " span { class: "block tabular-nums font-medium", "data-testid": "fin-co-income", "data-cents": "{income.0}", "{income.format()}" } }
                    p { "Disbursed " span { class: "block tabular-nums font-medium", "data-testid": "fin-co-disbursed", "data-cents": "{paid.0}", "{paid.format()}" } }
                    p { "Surplus " span { class: "block tabular-nums font-medium", "data-testid": "fin-co-surplus", "data-cents": "{surplus.0}", "{surplus.format()}" } }
                }
                div {
                    label { class: "label", r#for: "fin-co-status-input", "Status" }
                    select { id: "fin-co-status-input", class: "field w-full", "data-testid": "fin-co-status",
                        onchange: move |e| status.set(if e.value() == "Completed" { CloseoutStatus::Completed } else { CloseoutStatus::Audited }),
                        option { value: "Audited", selected: !completed, disabled: project.status.as_deref() == Some("completed"), "Audited" }
                        option { value: "Completed", selected: completed, "Completed" }
                    }
                    if project.status.as_deref() == Some("completed") {
                        p { class: "hint", "A completed project goes back to Audited only through Reopen." }
                    }
                }
                if completed {
                    div { class: "space-y-3", "data-testid": "fin-co-completed",
                        div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                            div {
                                label { class: "label", r#for: "fin-co-returned-input", "Returned amount" }
                                input { id: "fin-co-returned-input", class: "field w-full", "data-testid": "fin-co-returned", inputmode: "decimal", value: "{returned}", oninput: move |e| returned.set(e.value()) }
                                if let Some(w) = word_for(errs, "returned") {
                                    p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-co-error-returned", "{w}" }
                                }
                            }
                            div {
                                label { class: "label", r#for: "fin-co-date-input", "Return date" }
                                input { id: "fin-co-date-input", r#type: "date", class: "field w-full", "data-testid": "fin-co-date", max: "{today.format(\"%Y-%m-%d\")}", value: "{day}", oninput: move |e| day.set(e.value()) }
                                if let Some(w) = word_for(errs, "return_date") {
                                    p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-co-error-date", "{w}" }
                                }
                            }
                        }
                        div {
                            label { class: "label", r#for: "fin-co-reference-input", "Reference" }
                            input { id: "fin-co-reference-input", class: "field w-full", "data-testid": "fin-co-reference", value: "{reference}", oninput: move |e| reference.set(e.value()) }
                            if let Some(w) = word_for(errs, "reference") {
                                p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-co-error-reference", "{w}" }
                            }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-co-auditor-input", "Auditor" }
                    input { id: "fin-co-auditor-input", class: "field w-full", "data-testid": "fin-co-auditor", value: "{auditor}", oninput: move |e| auditor.set(e.value()) }
                    if let Some(w) = word_for(errs, "auditor") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-co-error-auditor", "{w}" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-co-notes-input", "Notes" }
                    textarea { id: "fin-co-notes-input", class: "field w-full", rows: "3", "data-testid": "fin-co-notes", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                    if let Some(w) = word_for(errs, "notes") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-co-error-notes", "{w}" }
                    }
                }
                if let Some(p) = form_error() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-co-form-error", "{p}" }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "fin-co-cancel", onclick: move |_| guard.request.call(()), "Cancel" }
                    button { class: "btn-primary", "data-testid": "fin-co-save", disabled: busy(), onclick: save, if completed { "Complete project" } else { "Mark audited" } }
                }
            }
        }
        {guard.dialog()}
    }
}

/// The Dashboard's closeout card for an audited or completed project; approvers can reopen it.
#[component]
pub(crate) fn CloseoutCard(project: ProjectRow, approve: bool) -> Element {
    let mut reopening = use_signal(|| false);
    if !is_closed(project.status.as_deref()) {
        return rsx! {};
    }
    let (tone, words) = status_look(project.status.as_deref().unwrap_or_default());
    let dash = || "\u{2014}".to_string();
    let row = |id: &'static str, label: &'static str, value: String| {
        rsx! {
            div { class: "flex flex-wrap gap-x-3",
                dt { class: "text-muted w-32", "{label}" }
                dd { "data-testid": "fin-co-card-{id}", "{value}" }
            }
        }
    };
    let blank = |t: &str| if t.trim().is_empty() { dash() } else { t.to_string() };
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "fin-co-card", "data-status": "{project.status.clone().unwrap_or_default()}",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                h2 { class: "text-sm font-semibold", "Closeout" }
                div { class: "flex items-center gap-2",
                    span { "data-testid": "fin-co-card-status", Pill { tone: tone, text: words } }
                    if approve {
                        button { class: "btn-secondary text-sm", "data-testid": "fin-co-reopen", onclick: move |_| reopening.set(true), "Reopen" }
                    }
                }
            }
            dl { class: "space-y-1 text-sm",
                {row("audited", "Audited", project.audited_at.map(manila_day).unwrap_or_else(dash))}
                {row("closed", "Closed", project.closed_at.map(manila_day).unwrap_or_else(dash))}
                {row("returned", "Returned", project.returned.as_ref().map(|a| a.text.clone()).unwrap_or_else(dash))}
                {row("reference", "Reference", blank(&project.return_ref))}
                {row("auditor", "Auditor", blank(&project.auditor))}
                {row("notes", "Notes", blank(&project.closeout_notes))}
            }
            if reopening() {
                ReopenDialog { project: project.clone(), on_done: move |_| reopening.set(false) }
            }
        }
    }
}

/// Reopening asks for a reason first, as a delete does; it returns the project to active.
#[component]
pub(crate) fn ReopenDialog(project: ProjectRow, on_done: EventHandler<bool>) -> Element {
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let (id, version) = (project.id, project.version);
    let confirm = move |_| async move {
        busy.set(true);
        problem.set(None);
        match api::post::<ReopenRequest, ProjectRow>(&format!("/financial/projects/{id}/reopen"), &ReopenRequest { version, reason: reason() }).await {
            Ok(_) => {
                busy.set(false);
                refresh();
                on_done.call(true);
            }
            Err(e) => {
                problem.set(Some(e.message()));
                busy.set(false);
            }
        }
    };
    rsx! {
        Modal { title: "Reopen this project?", on_close: move |_| on_done.call(false),
            div { class: "space-y-3", "data-testid": "fin-co-reopen-dialog", "data-fin-confirm": "1",
                p { class: "text-sm", "The project goes back to active. The closeout dates, the returned amount and the reference are cleared; the auditor and notes are kept." }
                div {
                    label { class: "label", r#for: "fin-co-reopen-reason-input", "Why is it being reopened?" }
                    textarea { id: "fin-co-reopen-reason-input", class: "field", rows: "3", "data-testid": "fin-co-reopen-reason", placeholder: "Required: the reason stays in the history", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                if let Some(p) = problem() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-co-reopen-error", "{p}" }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_done.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "fin-co-reopen-confirm", disabled: busy() || reason().trim().is_empty(), onclick: confirm, "Reopen" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 10).unwrap()
    }

    #[test]
    fn a_server_refusal_lands_beside_the_field_it_names() {
        assert_eq!(field_of("The return date can't be in the future."), Some("return_date"));
        assert_eq!(field_of("The returned amount can't be more than the surplus, \u{20b1}400.00."), Some("returned"));
        assert_eq!(field_of("Returned amount: Enter a real amount."), Some("returned"));
        assert_eq!(field_of("The auditor's name is too long."), Some("auditor"));
        assert_eq!(field_of("Settle the open review items first: they change the totals a closeout records."), None, "a refusal about the whole project is shown on the form");
    }

    #[test]
    fn the_form_refuses_a_future_date_and_an_amount_above_the_surplus_for_completed_only() {
        let s = Cents(40_000);
        assert!(check(CloseoutStatus::Completed, "", "", s, today()).is_empty(), "blank means the surplus and today");
        assert!(check(CloseoutStatus::Completed, "400", "2026-03-10", s, today()).is_empty(), "exactly the surplus, today");
        assert!(check(CloseoutStatus::Completed, "400.01", "", s, today()).contains_key("returned"));
        assert!(check(CloseoutStatus::Completed, "-1", "", s, today()).contains_key("returned"));
        assert!(check(CloseoutStatus::Completed, "1", "2026-03-11", s, today()).contains_key("return_date"));
        assert!(check(CloseoutStatus::Completed, "1", "x", s, today()).contains_key("return_date"));
        assert!(check(CloseoutStatus::Audited, "999", "2030-01-01", s, today()).is_empty(), "Audited records no return, so nothing there is checked");
        assert!(check(CloseoutStatus::Completed, "1", "", Cents(-500), today()).contains_key("returned"), "a negative surplus returns nothing");
    }

    #[test]
    fn the_status_pill_follows_the_status() {
        assert_eq!(status_look("audited").1, "Audited");
        assert_eq!(status_look("completed"), (Tone::Green, "Completed".to_string()));
        assert_eq!(status_look("active").1, "active");
        assert!(is_closed(Some("audited")) && is_closed(Some("completed")));
        assert!(!is_closed(Some("active")) && !is_closed(None));
    }
}

//! A case's statements and the original files (PDF or pictures) behind them. Originals are checked in the browser
//! first (kind and size) with a clear message; the server checks the file's first bytes again.

use dioxus::prelude::*;
use shared::infractions::*;
use shared::{Permission, Tone};
use uuid::Uuid;

use super::{encode, offline, parse_day, settle, today, NeedsConnection, Problem, ReasonModal};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Pill};
use crate::state::use_app;
use crate::util;
use crate::views::financial_receipts::picked;
use crate::Route;

const UPLOAD_ID: &str = "idm-upload";

pub fn size_words(bytes: i64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{} KB", (bytes + 1023) / 1024)
    }
}

/// Why this file can't be an original, if it can't (the server decides again).
pub fn refusal(name: &str, mime: &str, bytes: f64) -> Option<String> {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let kind_ok = ALLOWED_MIME.contains(&mime) || (mime.is_empty() && matches!(ext.as_str(), "pdf" | "jpg" | "jpeg" | "png" | "webp"));
    if !kind_ok {
        return Some(format!("{name} isn't allowed. Originals must be a PDF, JPEG, PNG or WebP file."));
    }
    if bytes > MAX_UPLOAD_BYTES as f64 {
        return Some(format!("{name} is {:.1} MB. The limit is {} MB.", bytes / 1_048_576.0, MAX_UPLOAD_BYTES / 1_048_576));
    }
    None
}

pub fn status_pill(s: Option<TranscriptionStatus>) -> Element {
    match s {
        None => rsx! { Pill { tone: Tone::Gray, text: "Not transcribed" } },
        Some(TranscriptionStatus::Draft) => rsx! { Pill { tone: Tone::Amber, text: "Draft" } },
        Some(TranscriptionStatus::Verified) => rsx! { Pill { tone: Tone::Green, text: "Verified" } },
    }
}

#[component]
pub fn StatementsSection(case: CaseDetail) -> Element {
    let app = use_app();
    let case_id = case.id;
    let can_add = app.can(Permission::RecordInfractions);
    let mut adding = use_signal(|| false);
    let mut removing = use_signal(|| None::<Uuid>);
    let mut target = use_signal(String::new);
    let first = case.statements.first().map(|s| s.id);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let upload = move |_| async move {
        let files = picked(UPLOAD_ID);
        if files.is_empty() {
            return;
        }
        let mut problem = problem;
        // Every original belongs to a statement; the first one is preselected.
        let statement = Uuid::parse_str(&target()).ok().or_else(|| first);
        let (mut uploaded, mut refused) = (0, Vec::new());
        busy.set(true);
        // Several pages may be picked at once; each is checked and uploaded on its own.
        for file in files {
            if let Some(why) = refusal(&file.name(), &file.type_(), file.size()) {
                refused.push(why);
                continue;
            }
            let mut path = format!("/infractions/cases/{case_id}/attachments?file_name={}", encode(&file.name()));
            if let Some(s) = statement {
                path.push_str(&format!("&statement_id={s}"));
            }
            match settle(api::upload(&path, &file, &[]).await, problem) {
                Some(_) => uploaded += 1,
                None => refused.push(format!("{}: {}", file.name(), problem().unwrap_or_default())),
            }
        }
        busy.set(false);
        problem.set((!refused.is_empty()).then(|| refused.join(" ")));
        match uploaded {
            0 => {}
            1 => app.success("Original uploaded"),
            n => app.success(format!("{n} originals uploaded")),
        }
    };
    let remove = move |reason: String| async move {
        let Some(id) = removing() else { return };
        busy.set(true);
        let r = api::send_raw("POST", &format!("/infractions/attachments/{id}/remove"), Some(&serde_json::json!({ "reason": reason }))).await;
        busy.set(false);
        if settle(r, problem).is_some() {
            removing.set(None);
        }
    };
    rsx! {
        section { class: "space-y-3", "data-testid": "case-statements",
            div { class: "flex items-center justify-between gap-3",
                h2 { class: "text-lg font-semibold", "Statements and originals" }
                if can_add {
                    button { class: "btn-secondary", "data-testid": "statement-add", disabled: offline(), onclick: move |_| adding.set(true), Icon { name: "plus" } "Add statement" }
                }
            }
            if case.statements.is_empty() { div { class: "card", EmptyState { icon: "message", title: "No statements yet", body: "Add a statement, then upload the original and type it next to it." } } }
            for s in case.statements.iter().cloned() {
                article { key: "{s.id}", class: "card p-4 space-y-3", "data-testid": "statement-row", "data-id": "{s.id}",
                    div { class: "flex flex-wrap items-center gap-2",
                        Link { to: Route::InfractionStatement { id: s.id }, class: "font-semibold underline", "data-testid": "statement-open", "{s.title}" }
                        span { "data-testid": "statement-transcription", {status_pill(s.transcription)} }
                        span { class: "hint ml-auto", "{s.statement_date}" if !s.person.is_empty() { " \u{2014} {s.person}" } }
                    }
                    if s.attachments.is_empty() { p { class: "hint", "No original uploaded yet." } }
                    ul { class: "divide-y divide-line",
                        for a in s.attachments.iter().cloned() {
                            li { key: "{a.id}", class: "py-2 flex flex-wrap items-center gap-2 text-sm", "data-testid": "original-row", "data-id": "{a.id}",
                                Icon { name: match a.mime == "application/pdf" { true => "clipboard", false => "image" } }
                                span { class: "font-medium break-all", "{a.file_name}" }
                                span { class: "hint", "{size_words(a.size_bytes)} \u{2014} {a.uploaded_by}, {util::day(a.uploaded_at)}" }
                                span { class: "ml-auto flex gap-1",
                                    Link { to: Route::InfractionStatement { id: s.id }, class: "btn-ghost h-8", "Open" }
                                    if can_add { button { class: "btn-ghost h-8", "data-testid": "original-remove", disabled: offline(), onclick: move |_| removing.set(Some(a.id)), "Remove" } }
                                }
                            }
                        }
                    }
                }
            }
            if can_add && first.is_none() { p { class: "hint", "Add a statement first, then upload its original." } }
            if can_add && first.is_some() {
                div { class: "card p-4 space-y-2",
                    h3 { class: "text-sm font-semibold", "Upload an original" }
                    div { class: "flex flex-wrap items-end gap-3",
                        div {
                            label { class: "label", r#for: "upload-target", "Attach to" }
                            select { id: "upload-target", class: "field", "data-testid": "upload-target", onchange: move |e| target.set(e.value()),
                                for s in case.statements.iter() { option { key: "{s.id}", value: "{s.id}", selected: target() == s.id.to_string(), "{s.title}" } }
                            }
                        }
                        div {
                            label { class: "label", r#for: "{UPLOAD_ID}", "Files (PDF, JPEG, PNG or WebP, up to 25 MB each)" }
                            input { id: "{UPLOAD_ID}", class: "field py-1.5 h-10", r#type: "file", multiple: true, accept: "application/pdf,image/jpeg,image/png,image/webp", "data-testid": "upload-original", disabled: busy() || offline(), onchange: upload }
                        }
                    }
                    if busy() { p { class: "hint", "Uploading\u{2026}" } }
                    NeedsConnection {}
                }
            }
            Problem { problem }
        }
        if adding() { StatementModal { case_id, people: case.people.clone(), on_close: move |_| adding.set(false) } }
        if removing().is_some() {
            ReasonModal { title: "Remove this original", confirm: "Remove", busy: busy(), on_close: move |_| removing.set(None), on_confirm: move |r: String| { spawn(remove(r)); } }
        }
    }
}

#[component]
fn StatementModal(case_id: Uuid, people: Vec<CasePerson>, on_close: EventHandler<()>) -> Element {
    let mut title = use_signal(String::new);
    let mut date = use_signal(|| today().to_string());
    let mut person = use_signal(String::new);
    let mut tried = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let error = if title().trim().is_empty() { Some("Give the statement a title.") } else if parse_day(&date()).is_none() { Some("Choose the statement date.") } else { None };
    let save = move |_| async move {
        tried.set(true);
        let Some(statement_date) = parse_day(&date()) else { return };
        if error.is_some() {
            return;
        }
        busy.set(true);
        let body = StatementInput { case_person_id: Uuid::parse_str(&person()).ok(), title: title().trim().to_string(), statement_date };
        let r = api::post::<_, StatementRow>(&format!("/infractions/cases/{case_id}/statements"), &body).await;
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: "Add a statement", on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "statement-title", "Title" }
                    input { id: "statement-title", class: "field", "data-testid": "statement-title", value: "{title}", oninput: move |e| title.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "statement-person", "Given by (optional)" }
                    select { id: "statement-person", class: "field", "data-testid": "statement-person", onchange: move |e| person.set(e.value()),
                        option { value: "", "Not tied to one person" }
                        for p in people.iter() { option { key: "{p.id}", value: "{p.id}", "{p.name} ({p.role.label()})" } }
                    }
                }
                div {
                    label { class: "label", r#for: "statement-date", "Statement date" }
                    input { id: "statement-date", class: "field", r#type: "date", "data-testid": "statement-date", value: "{date}", oninput: move |e| date.set(e.value()) }
                }
                if tried() { if let Some(m) = error { p { class: "text-sm text-tag-red-text", role: "alert", "{m}" } } }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "statement-save", disabled: busy() || offline(), onclick: save, "Add statement" }
                }
            }
        }
    }
}

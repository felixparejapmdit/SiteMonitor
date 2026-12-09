//! The cases list: search, filters, paging, and the "New case" form (also used to edit a case).

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::{case_pill, encode, epoch, offline, parse_day, severity_pill, today, words, NeedsConnection, Problem};
use crate::api;
use crate::components::ui::{EmptyState, Modal, SkeletonPage};
use crate::state::use_app;
use crate::Route;

/// How long the search waits for typing to pause.
const PAUSE_MS: u32 = 300;

/// The list's query string (only what is set).
pub fn query(q: &str, status: &str, category: &str, severity: &str, from: &str, to: &str, archived: bool, page: u64) -> String {
    let mut p = vec![format!("page={page}")];
    for (k, v) in [("q", q), ("status", status), ("category_id", category), ("severity", severity), ("from", from), ("to", to)] {
        if !v.trim().is_empty() {
            p.push(format!("{k}={}", encode(v.trim())));
        }
    }
    if archived {
        p.push("archived=true".into());
    }
    p.join("&")
}

#[component]
pub fn CasesTab() -> Element {
    let app = use_app();
    let mut typed = use_signal(String::new);
    let mut q = use_signal(String::new);
    let mut status = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut severity = use_signal(String::new);
    let mut from = use_signal(String::new);
    let mut to = use_signal(String::new);
    let mut archived = use_signal(|| false);
    let mut page = use_signal(|| 1u64);
    let mut adding = use_signal(|| false);
    let mut pause = use_signal(|| 0u32);
    let nav = navigator();
    let catalogs = use_resource(move || async move {
        let _ = epoch();
        api::get::<Catalogs>("/infractions/catalogs").await.ok()
    });
    let list = use_resource(move || async move {
        let _ = epoch();
        let path = query(&q(), &status(), &category(), &severity(), &from(), &to(), archived(), page());
        api::get::<CasePage>(&format!("/infractions/cases?{path}")).await.map_err(|e| words(&e))
    });
    let cats = catalogs.read().clone().flatten().unwrap_or_default().categories;
    let can_record = app.can(Permission::RecordInfractions);
    let body = match &*list.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the cases", body: e.clone() } },
        Some(Ok(p)) if p.rows.is_empty() => rsx! { div { class: "card p-6", EmptyState { icon: "flag", title: "No cases", body: "Nothing matches these filters." } } },
        Some(Ok(p)) => {
            let last = p.total.div_ceil(p.page_size.max(1)).max(1);
            let rows = p.rows.clone();
            let (total, current) = (p.total, p.page);
            rsx! {
                p { class: "text-sm text-muted", "{total} cases" }
                div { class: "card overflow-x-auto",
                    table { class: "w-full min-w-[56rem] text-sm text-left", "data-testid": "case-table",
                        thead {
                            tr { class: "text-muted",
                                th { class: "py-2 px-3 font-medium", "Reference" }
                                th { class: "py-2 px-3 font-medium", "Incident" }
                                th { class: "py-2 px-3 font-medium", "Category" }
                                th { class: "py-2 px-3 font-medium", "Severity" }
                                th { class: "py-2 px-3 font-medium", "Status" }
                                th { class: "py-2 px-3 font-medium", "Respondents" }
                                th { class: "py-2 px-3 font-medium", "Open" }
                            }
                        }
                        tbody {
                            for r in rows {
                                {
                                    let id = r.id;
                                    let open = r.status.is_open();
                                    rsx! {
                                        tr { key: "{id}", class: "align-top border-t border-line hover:bg-hover cursor-pointer", "data-testid": "case-row", "data-id": "{id}", "data-reference": "{r.reference}",
                                            onclick: move |_| { nav.push(Route::InfractionCase { id }); },
                                            td { class: "py-2 px-3 font-medium",
                                                Link { to: Route::InfractionCase { id }, class: "underline", "{r.reference}" }
                                                if r.archived { span { class: "hint block", "Archived" } }
                                            }
                                            td { class: "py-2 px-3 whitespace-nowrap tabular", "{r.incident_date}" }
                                            td { class: "py-2 px-3", "{r.category}" }
                                            td { class: "py-2 px-3", {severity_pill(r.severity)} }
                                            td { class: "py-2 px-3", {case_pill(r.status)} }
                                            td { class: "py-2 px-3", if r.respondents.is_empty() { span { class: "text-muted", "None tagged" } } else { "{r.respondents.join(\", \")}" } }
                                            td { class: "py-2 px-3 whitespace-nowrap", if open { "Open" } else { "Closed" } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between gap-3",
                    button { class: "btn-secondary", "data-testid": "case-prev", disabled: current <= 1, onclick: move |_| page.set(current.saturating_sub(1).max(1)), "Previous" }
                    span { class: "text-sm text-muted tabular", "Page {current} of {last}" }
                    button { class: "btn-secondary", "data-testid": "case-next", disabled: current >= last, onclick: move |_| page.set(current + 1), "Next" }
                }
            }
        }
    };
    rsx! {
        div { class: "space-y-4",
            div { class: "flex flex-wrap items-end gap-3",
                div { class: "grow min-w-[12rem]",
                    label { class: "label", r#for: "case-search", "Search" }
                    input { id: "case-search", class: "field", r#type: "search", placeholder: "Reference, location or person", "data-testid": "case-search", value: "{typed}",
                        oninput: move |e| {
                            typed.set(e.value());
                            let mine = pause() + 1;
                            pause.set(mine);
                            spawn(async move {
                                TimeoutFuture::new(PAUSE_MS).await;
                                if *pause.peek() == mine {
                                    q.set(typed.peek().clone());
                                    page.set(1);
                                }
                            });
                        } }
                }
                div {
                    label { class: "label", r#for: "case-filter-status", "Status" }
                    select { id: "case-filter-status", class: "field", "data-testid": "case-filter-status", onchange: move |e| { status.set(e.value()); page.set(1); },
                        option { value: "", "All statuses" }
                        for s in CaseStatus::ALL { option { key: "{s.as_str()}", value: "{s.as_str()}", selected: status() == s.as_str(), "{s.label()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "case-filter-category", "Category" }
                    select { id: "case-filter-category", class: "field", "data-testid": "case-filter-category", onchange: move |e| { category.set(e.value()); page.set(1); },
                        option { value: "", "All categories" }
                        for c in cats.iter() { option { key: "{c.id}", value: "{c.id}", selected: category() == c.id.to_string(), "{c.name}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "case-filter-severity", "Severity" }
                    select { id: "case-filter-severity", class: "field", "data-testid": "case-filter-severity", onchange: move |e| { severity.set(e.value()); page.set(1); },
                        option { value: "", "Any severity" }
                        for s in Severity::ALL { option { key: "{s.as_str()}", value: "{s.as_str()}", selected: severity() == s.as_str(), "{s.label()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "case-filter-from", "From" }
                    input { id: "case-filter-from", class: "field", r#type: "date", "data-testid": "case-filter-from", value: "{from}", oninput: move |e| { from.set(e.value()); page.set(1); } }
                }
                div {
                    label { class: "label", r#for: "case-filter-to", "To" }
                    input { id: "case-filter-to", class: "field", r#type: "date", "data-testid": "case-filter-to", value: "{to}", oninput: move |e| { to.set(e.value()); page.set(1); } }
                }
                label { class: "flex items-center gap-2 text-sm h-10",
                    input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "case-filter-archived", checked: archived(), onchange: move |e| { archived.set(e.checked()); page.set(1); } }
                    "Include archived"
                }
                if can_record {
                    button { class: "btn-primary", "data-testid": "case-new", disabled: offline(), onclick: move |_| adding.set(true), "New case" }
                }
            }
            if can_record { NeedsConnection {} }
            {body}
            if adding() {
                CaseFormModal { categories: cats.clone(), on_close: move |_| adding.set(false), on_saved: move |d: CaseDetail| { adding.set(false); nav.push(Route::InfractionCase { id: d.id }); } }
            }
        }
    }
}

/// A new case, or (with `existing`) its basic facts. Active categories only (the case's own stays when editing).
#[component]
pub fn CaseFormModal(categories: Vec<Category>, existing: Option<CaseDetail>, on_close: EventHandler<()>, on_saved: EventHandler<CaseDetail>) -> Element {
    let editing = existing.is_some();
    let ex = existing.clone();
    let usable: Vec<Category> = categories.iter().filter(|c| c.active || ex.as_ref().is_some_and(|e| e.category_id == c.id)).cloned().collect();
    let first = ex.as_ref().map(|e| e.category_id).or_else(|| usable.first().map(|c| c.id));
    let start_sev = ex.as_ref().map(|e| e.severity).or_else(|| usable.first().map(|c| c.default_severity)).unwrap_or(Severity::Light);
    let mut incident = use_signal(|| ex.as_ref().map(|e| e.incident_date.to_string()).unwrap_or_else(|| today().to_string()));
    let mut reported = use_signal(|| ex.as_ref().map(|e| e.reported_date.to_string()).unwrap_or_else(|| today().to_string()));
    let mut location = use_signal(|| ex.as_ref().map(|e| e.location.clone()).unwrap_or_default());
    let mut category = use_signal(|| first.map(|c| c.to_string()).unwrap_or_default());
    let mut severity = use_signal(|| start_sev);
    let mut reporter = use_signal(|| ex.as_ref().map(|e| e.reporter.clone()).unwrap_or_default());
    let mut description = use_signal(|| ex.as_ref().map(|e| e.description.clone()).unwrap_or_default());
    let mut remarks = use_signal(|| ex.as_ref().map(|e| e.remarks.clone()).unwrap_or_default());
    let mut tried = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let defaults = usable.clone();
    let version = ex.as_ref().map(|e| e.version);
    let id = ex.as_ref().map(|e| e.id);
    let dates = (parse_day(&incident()), parse_day(&reported()));
    let errors = [
        (dates.0.is_none(), "Choose the incident date."),
        (dates.1.is_none(), "Choose the date it was reported."),
        (location().trim().is_empty(), "Say where it happened."),
        (Uuid::parse_str(&category()).is_err(), "Choose a category."),
        (description().trim().is_empty(), "Describe what happened."),
        (description().chars().count() > MAX_DESCRIPTION, "The description is too long."),
    ];
    let first_error = errors.iter().find(|(bad, _)| *bad).map(|(_, m)| *m);
    let save = move |_| async move {
        tried.set(true);
        let (Some(i), Some(r), Ok(c)) = (parse_day(&incident()), parse_day(&reported()), Uuid::parse_str(&category())) else { return };
        if first_error.is_some() {
            return;
        }
        let input = CaseInput {
            incident_date: i,
            reported_date: r,
            location: location().trim().to_string(),
            category_id: c,
            severity: severity(),
            reporter: reporter().trim().to_string(),
            description: description().trim().to_string(),
            remarks: remarks().trim().to_string(),
        };
        busy.set(true);
        let saved = match (id, version) {
            (Some(id), Some(version)) => api::put::<_, CaseDetail>(&format!("/infractions/cases/{id}"), &CaseUpdate { input, version }).await,
            _ => api::post::<_, CaseDetail>("/infractions/cases", &input).await,
        };
        busy.set(false);
        if let Some(d) = super::settle(saved, problem) {
            on_saved.call(d);
        }
    };
    rsx! {
        Modal { title: if editing { "Edit case" } else { "New case" }, wide: true, on_close: move |_| on_close.call(()),
            form { class: "space-y-4", "data-testid": "case-form", onsubmit: move |e| e.prevent_default(),
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "case-incident", "Incident date" }
                        input { id: "case-incident", class: "field", r#type: "date", "data-testid": "case-incident", value: "{incident}", oninput: move |e| incident.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "case-reported", "Reported on" }
                        input { id: "case-reported", class: "field", r#type: "date", "data-testid": "case-reported", value: "{reported}", oninput: move |e| reported.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "case-location", "Location" }
                        input { id: "case-location", class: "field", "data-testid": "case-location", value: "{location}", oninput: move |e| location.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "case-category", "Category" }
                        select { id: "case-category", class: "field", "data-testid": "case-category",
                            onchange: move |e| {
                                category.set(e.value());
                                if let Some(c) = defaults.iter().find(|c| c.id.to_string() == e.value()) {
                                    severity.set(c.default_severity);
                                }
                            },
                            for c in usable.iter() { option { key: "{c.id}", value: "{c.id}", selected: category() == c.id.to_string(), "{c.name}" } }
                        }
                        if usable.is_empty() { p { class: "hint", "No active categories. Add one in Settings." } }
                    }
                    div {
                        label { class: "label", r#for: "case-severity", "Severity" }
                        select { id: "case-severity", class: "field", "data-testid": "case-severity", onchange: move |e| if let Some(s) = Severity::parse(&e.value()) { severity.set(s) },
                            for s in Severity::ALL { option { key: "{s.as_str()}", value: "{s.as_str()}", selected: severity() == *s, "{s.label()}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "case-reporter", "Reporter (if not tagged below)" }
                        input { id: "case-reporter", class: "field", "data-testid": "case-reporter", value: "{reporter}", oninput: move |e| reporter.set(e.value()) }
                    }
                }
                div {
                    label { class: "label", r#for: "case-description", "Description" }
                    textarea { id: "case-description", class: "field", rows: "5", "data-testid": "case-description", value: "{description}", oninput: move |e| description.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "case-remarks", "Remarks" }
                    textarea { id: "case-remarks", class: "field", rows: "2", "data-testid": "case-remarks", value: "{remarks}", oninput: move |e| remarks.set(e.value()) }
                }
                if tried() {
                    if let Some(m) = first_error { p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "case-invalid", "{m}" } }
                }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "case-save", disabled: busy() || offline(), onclick: save, if editing { "Save changes" } else { "Open case" } }
                }
            }
        }
    }
}

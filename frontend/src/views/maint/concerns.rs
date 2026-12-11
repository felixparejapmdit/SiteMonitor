//! Concerns: every maintenance problem in one register (from SM-F02 slips and
//! SM-F01 defects), with its history, observations and triage.

use chrono::NaiveDate;
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::*;
use uuid::Uuid;

use super::{worker_name, zone_choices, MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

/// Closed concerns per page (the server's history page).
const HISTORY_PAGE: usize = 200;

#[component]
pub fn ConcernsPage() -> Element {
    rsx! { MaintGate { ConcernsView {} } }
}

#[component]
fn ConcernsView() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let mut adding = use_signal(|| false);
    let mut open = use_signal(|| super::take_open("concerns"));
    let mut active_only = use_signal(|| true);
    let mut zone = use_signal(super::take_zone);
    // Every active concern. With "Active only" off, the closed and cancelled
    // ones follow, newest first, a page at a time ("Show older").
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<Concern>>("/maintenance/concerns?active=true").await.ok()
    });
    let history = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        if active_only() {
            Some(vec![])
        } else {
            api::get::<Vec<Concern>>("/maintenance/concerns?active=false").await.ok()
        }
    });
    let mut older = use_signal(Vec::<Vec<Concern>>::new);
    let mut fetching = use_signal(|| false);
    // Counts first pages, so a page asked for before a refresh isn't appended after it.
    let mut generation = use_signal(|| 0u32);
    // A fresh first page replaces the older pages read after it.
    use_effect(move || {
        let _ = history.read();
        older.set(vec![]);
        *generation.write() += 1;
    });
    let first_len = history().flatten().map_or(0, |h| h.len());
    let more = !active_only() && older.read().last().map_or(first_len, |p| p.len()) == HISTORY_PAGE;
    let closed: Vec<Concern> = if active_only() { vec![] } else { history().flatten().unwrap_or_default().into_iter().chain(older().into_iter().flatten()).collect() };
    let show_older = move |_| async move {
        let last = match older.peek().last() {
            Some(page) => page.last().cloned(),
            None => history.peek().as_ref().and_then(|h| h.as_ref()).and_then(|h| h.last().cloned()),
        };
        let Some(last) = last else { return };
        let asked_at = *generation.peek();
        fetching.set(true);
        let cursor = format!("{},{}", last.created_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true), last.id);
        let page = api::get::<Vec<Concern>>(&format!("/maintenance/concerns?active=false&before={cursor}")).await;
        fetching.set(false);
        if *generation.peek() != asked_at {
            return;
        }
        match page {
            Ok(page) => older.write().push(page),
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Concerns" }
                p { class: "text-[15px] text-muted", "Every maintenance problem, from SM-F02 slips and SM-F01 defects. Internal to the office; nothing goes to the owner unless it is sent on purpose." }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-center gap-3",
                    label { class: "flex items-center gap-2 text-sm",
                        input { r#type: "checkbox", "data-testid": "concerns-active-only", checked: active_only(), onchange: move |e| active_only.set(e.checked()) }
                        "Active only"
                    }
                    if let Some(z) = zone() {
                        span { class: "pill text-xs flex items-center gap-1", "data-testid": "zone-filter",
                            "Zone: {z.label}"
                            button { class: "btn-ghost btn-icon h-5 w-5", "aria-label": "Show every zone", "data-testid": "zone-filter-clear", onclick: move |_| zone.set(None), Icon { name: "x", size: 12 } }
                        }
                    }
                    div { class: "flex-1" }
                    if app.can(Permission::EncodeInspections) {
                        button { class: "btn-primary", "data-testid": "concern-add", onclick: move |_| adding.set(true), Icon { name: "plus" } "Encode SM-F02" }
                    }
                }
                match list().flatten() {
                    None => rsx! { Spinner {} },
                    Some(active) => {
                        let rows: Vec<Concern> = active
                            .into_iter()
                            .chain(closed.iter().cloned())
                            .filter(|c| zone.read().as_ref().is_none_or(|z| z.areas.contains(&c.area_id)))
                            .collect();
                        if rows.is_empty() {
                            rsx! { EmptyState { icon: "check", title: "No concerns", body: "Defects from inspections and SM-F02 slips appear here." } }
                        } else {
                            rsx! {
                                div { class: "overflow-x-auto",
                                    table { class: "w-full text-sm", "data-testid": "concerns",
                                        thead { tr { class: "text-left text-muted",
                                            th { class: "py-2 pr-3", "Priority" } th { class: "py-2 pr-3", "Concern" } th { class: "py-2 pr-3", "Zone" }
                                            th { class: "py-2 pr-3", "Status" } th { class: "py-2 pr-3", "Owner" } th { class: "py-2 pr-3", "Target" } th { class: "py-2" }
                                        } }
                                        tbody { class: "divide-y divide-line",
                                            for c in rows {
                                                tr { key: "{c.id}", "data-testid": "concern-row", "data-status": "{c.detail.status:?}", "data-priority": "{c.detail.priority.as_str()}",
                                                    td { class: "py-2 pr-3 font-semibold", "{c.detail.priority.as_str()}" }
                                                    td { class: "py-2 pr-3",
                                                        span { class: "font-medium", "{c.title}" }
                                                        if !c.detail.f02_serial.is_empty() { span { class: "block text-xs text-muted font-mono", "{c.detail.f02_serial}" } }
                                                        if c.observations > 1 { span { class: "block text-xs text-muted", "{c.observations} observations" } }
                                                    }
                                                    td { class: "py-2 pr-3", "{c.area_label}" }
                                                    td { class: "py-2 pr-3", span { class: "pill text-xs", "{c.detail.status.label()}" }
                                                        if c.decision_status.is_some() { span { class: "block text-xs text-muted", "In the owner's queue" } } }
                                                    td { class: "py-2 pr-3",
                                                        {if c.detail.owner_worker_id.is_some() { worker_name(&people, c.detail.owner_worker_id) } else if !c.detail.owner_department.is_empty() { c.detail.owner_department.clone() } else { "\u{2014}".into() }}
                                                    }
                                                    td { class: "py-2 pr-3 tabular", {c.detail.target_date.map(|d| d.to_string()).unwrap_or_default()} }
                                                    td { class: "py-2 text-right",
                                                        button { class: "btn-ghost text-sm", "data-testid": "concern-open", onclick: { let id = c.id; move |_| open.set(Some(id)) }, "Open" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !active_only() {
                    if history().is_none() {
                        Spinner {}
                    } else if more {
                        div { class: "flex justify-center",
                            button { class: "btn-secondary", "data-testid": "concerns-show-older", disabled: fetching(), onclick: show_older,
                                if fetching() { "Loading\u{2026}" } else { "Show older" }
                            }
                        }
                    }
                }
            }
        }
        if adding() {
            NewConcernModal { on_close: move |saved: bool| { adding.set(false); if saved { reload += 1; } } }
        }
        if let Some(id) = open() {
            ConcernModal { id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

#[component]
fn NewConcernModal(on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let zones = zone_choices(app);
    let mut area = use_signal(|| None::<Uuid>);
    let mut title = use_signal(String::new);
    let mut description = use_signal(String::new);
    let mut priority = use_signal(|| None::<Priority>);
    let mut location = use_signal(String::new);
    let mut reporter = use_signal(String::new);
    let mut discovered = use_signal(String::new);
    let mut action = use_signal(String::new);
    let mut notified = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let mut related = use_signal(String::new);
    let mut reviewer = use_signal(String::new);
    let mut received = use_signal(|| crate::util::to_input(chrono::Utc::now()));
    let save = move |_| async move {
        let body = serde_json::json!({
            "area_id": area(), "title": title(), "description": description(), "priority": priority(), "location_detail": location(),
            "reporter_name": reporter(), "discovered_at": crate::util::from_input(&discovered()), "immediate_action": action(),
            "notified": notified(), "f02_serial": serial(), "received_at": crate::util::from_input(&received()),
            "related_f01_serial": related(), "reviewer_name": reviewer()
        });
        match api::post::<_, Concern>("/maintenance/concerns", &body).await {
            Ok(_) => {
                app.success("Concern recorded");
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        Modal { title: "Encode an SM-F02 concern slip", wide: true, on_close: move |_| on_close.call(false),
            div { class: "grid sm:grid-cols-2 gap-3", "data-testid": "concern-form",
                div {
                    label { class: "label", r#for: "cf-serial", "SM-F02 serial" }
                    input { id: "cf-serial", class: "field font-mono", "data-testid": "cf-serial", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-priority", "Suggested priority" }
                    select { id: "cf-priority", class: "field", "data-testid": "cf-priority", onchange: move |e| priority.set(Priority::ALL.into_iter().find(|p| p.as_str() == e.value())),
                        option { value: "", "Choose\u{2026}" }
                        for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", "{p.label()}" } }
                    }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "cf-area", "Zone or sub-zone" }
                    select { id: "cf-area", class: "field", "data-testid": "cf-area", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Choose\u{2026}" }
                        for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                    }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "cf-title", "Short title" }
                    input { id: "cf-title", class: "field", "data-testid": "cf-title", value: "{title}", oninput: move |e| title.set(e.value()) }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "cf-desc", "Factual description (as written)" }
                    textarea { id: "cf-desc", class: "field", rows: "3", value: "{description}", oninput: move |e| description.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-loc", "Exact location / asset" }
                    input { id: "cf-loc", class: "field", value: "{location}", oninput: move |e| location.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-rep", "Reporter (as written)" }
                    input { id: "cf-rep", class: "field", "data-testid": "cf-reporter", value: "{reporter}", oninput: move |e| reporter.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-disc", "Discovered" }
                    input { id: "cf-disc", r#type: "datetime-local", class: "field", value: "{discovered}", oninput: move |e| discovered.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-notified", "Who was notified / when" }
                    input { id: "cf-notified", class: "field", value: "{notified}", oninput: move |e| notified.set(e.value()) }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "cf-action", "Immediate protective action" }
                    input { id: "cf-action", class: "field", value: "{action}", oninput: move |e| action.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-related", "Related SM-F01 serial" }
                    input { id: "cf-related", class: "field font-mono", "data-testid": "cf-related", value: "{related}", oninput: move |e| related.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-reviewer", "Reviewed by (zone monitor, as signed)" }
                    input { id: "cf-reviewer", class: "field", "data-testid": "cf-reviewer", value: "{reviewer}", oninput: move |e| reviewer.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "cf-received", "Received at the office" }
                    input { id: "cf-received", r#type: "datetime-local", class: "field", value: "{received}", oninput: move |e| received.set(e.value()) }
                }
                div { class: "sm:col-span-2 flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "cf-save", onclick: save, "Record concern" }
                }
            }
        }
    }
}

#[component]
fn ConcernModal(id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let mut epoch = use_signal(|| 0u32);
    let full = use_resource(move || async move {
        let _ = (EPOCH(), epoch());
        api::get::<ConcernFull>(&format!("/maintenance/concerns/{id}")).await.ok()
    });
    let mut priority = use_signal(|| None::<Priority>);
    let mut owner = use_signal(|| None::<Uuid>);
    let mut dept = use_signal(String::new);
    let mut target = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut disposition = use_signal(String::new);
    let mut close_reason = use_signal(String::new);
    let mut project = use_signal(|| None::<Uuid>);
    let mut owner_reason = use_signal(String::new);
    let mut loaded = use_signal(|| -1i32);
    use_effect(move || {
        let Some(f) = full().flatten() else { return };
        if *loaded.peek() == f.concern.detail.version {
            return;
        }
        loaded.set(f.concern.detail.version);
        priority.set(Some(f.concern.detail.priority));
        owner.set(f.concern.detail.owner_worker_id);
        dept.set(f.concern.detail.owner_department.clone());
        target.set(f.concern.detail.target_date.map(|d| d.to_string()).unwrap_or_default());
    });
    let Some(f) = full().flatten() else {
        return rsx! { Modal { title: "Concern", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let c = f.concern.clone();
    let version = c.detail.version;
    let triage = move |_| async move {
        let body = serde_json::json!({
            "priority": priority(), "owner_worker_id": owner(), "owner_department": dept(),
            "target_date": NaiveDate::parse_from_str(&target(), "%Y-%m-%d").ok(), "reason": reason(), "version": version
        });
        match api::post::<_, Concern>(&format!("/maintenance/concerns/{id}/triage"), &body).await {
            Ok(_) => {
                app.success("Saved");
                reason.set(String::new());
                epoch += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let close = move |_| async move {
        let body = serde_json::json!({ "disposition": disposition(), "reason": close_reason(), "version": version });
        match api::post::<_, Concern>(&format!("/maintenance/concerns/{id}/close"), &body).await {
            Ok(_) => {
                app.success("Concern closed");
                epoch += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let to_owner = move |_| async move {
        let Some(w) = project() else {
            app.error("Pick the project the owner decides on.");
            return;
        };
        match api::post::<_, Concern>(&format!("/maintenance/concerns/{id}/to-owner"), &serde_json::json!({ "work_item_id": w, "reason": owner_reason() })).await {
            Ok(_) => {
                app.success("Sent to the office review queue (not published to the owner yet)");
                epoch += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let people = workers.read().clone().unwrap_or_default();
    let projects: Vec<WorkItem> = app.work_items.read().clone().unwrap_or_default();
    let can_triage = app.can(Permission::ManageIssues) && c.detail.status.is_active();
    let can_send = can_triage && app.can(Permission::PublishDecisions) && c.decision_status.is_none();
    rsx! {
        Modal { title: "{c.title}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-4", "data-testid": "concern-detail",
                div { class: "text-sm space-y-1",
                    p { span { class: "font-semibold", "{c.detail.priority.label()}" } " \u{b7} {c.detail.status.label()} \u{b7} {c.area_label}" }
                    if !c.detail.location_detail.is_empty() { p { class: "text-muted", "Location: {c.detail.location_detail}" } }
                    if !c.description.is_empty() { p { "{c.description}" } }
                    p { class: "text-muted", "Reported by {c.detail.reporter_name}"
                        {c.detail.discovered_at.map(|t| format!(" \u{b7} discovered {}", crate::util::day_time(t))).unwrap_or_default()}
                        {if c.detail.f02_serial.is_empty() { String::new() } else { format!(" \u{b7} slip {}", c.detail.f02_serial) }}
                    }
                    if !c.detail.immediate_action.is_empty() { p { class: "text-muted", "Immediate action: {c.detail.immediate_action}" } }
                    if !c.detail.related_f01_serial.is_empty() || !c.detail.reviewer_name.is_empty() {
                        p { class: "text-muted", "Related SM-F01: {c.detail.related_f01_serial} \u{b7} reviewed by {c.detail.reviewer_name}" }
                    }
                    if !c.detail.disposition.is_empty() {
                        p { class: "font-medium", "data-testid": "concern-disposition", "Closed as \u{201c}{c.detail.disposition}\u{201d}: {c.detail.disposition_reason}" }
                    }
                    if let Some(s) = c.decision_status.as_ref() {
                        p { class: "text-muted", "In the owner's decision queue ({s})" }
                    }
                }
                if !f.observations.is_empty() {
                    div { class: "space-y-1",
                        p { class: "eyebrow", "Observations" }
                        ul { class: "text-sm divide-y divide-line", "data-testid": "concern-observations",
                            for o in f.observations.iter() {
                                li { key: "{o.inspection_id}-{o.item_key}", class: "py-1",
                                    span { class: "font-mono text-xs", "{o.serial}" } " \u{b7} {o.observation}"
                                }
                            }
                        }
                    }
                }
                if can_triage {
                    div { class: "grid sm:grid-cols-2 gap-3 border-t border-line pt-3", "data-testid": "triage-form",
                        div {
                            label { class: "label", r#for: "tr-priority", "Priority" }
                            select { id: "tr-priority", class: "field", "data-testid": "tr-priority", onchange: move |e| priority.set(Priority::ALL.into_iter().find(|p| p.as_str() == e.value())),
                                for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", selected: priority() == Some(p), "{p.label()}" } }
                            }
                        }
                        div {
                            label { class: "label", r#for: "tr-target", "Target date" }
                            input { id: "tr-target", r#type: "date", class: "field", "data-testid": "tr-target", value: "{target}", oninput: move |e| target.set(e.value()) }
                        }
                        div {
                            label { class: "label", r#for: "tr-owner", "Responsible person" }
                            select { id: "tr-owner", class: "field", "data-testid": "tr-owner", onchange: move |e| owner.set(Uuid::parse_str(&e.value()).ok()),
                                option { value: "", "\u{2014}" }
                                for w in people.iter().filter(|w| !w.archived) { option { key: "{w.id}", value: "{w.id}", selected: owner() == Some(w.id), "{w.name}" } }
                            }
                        }
                        div {
                            label { class: "label", r#for: "tr-dept", "Crew / department" }
                            input { id: "tr-dept", class: "field", "data-testid": "tr-dept", value: "{dept}", oninput: move |e| dept.set(e.value()) }
                        }
                        div { class: "sm:col-span-2",
                            label { class: "label", r#for: "tr-reason", "Reason (needed to change the priority or a target)" }
                            input { id: "tr-reason", class: "field", "data-testid": "tr-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                        }
                        div { class: "sm:col-span-2 flex justify-end",
                            button { class: "btn-primary", "data-testid": "tr-save", onclick: triage, "Save" }
                        }
                    }
                    div { class: "grid sm:grid-cols-3 gap-2 border-t border-line pt-3", "data-testid": "close-form",
                        p { class: "sm:col-span-3 eyebrow", "Close without a work order (authorized disposition)" }
                        select { class: "field", "data-testid": "cl-disposition", "aria-label": "Disposition", onchange: move |e| disposition.set(e.value()),
                            option { value: "", "How it is closed\u{2026}" }
                            for d in DISPOSITIONS { option { key: "{d}", value: "{d}", "{d}" } }
                        }
                        input { class: "field sm:col-span-2", "data-testid": "cl-reason", placeholder: "Reason (kept in the history)", value: "{close_reason}", oninput: move |e| close_reason.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end",
                            button { class: "btn-secondary", "data-testid": "cl-save", onclick: close, "Close concern" }
                        }
                    }
                }
                if can_send {
                    div { class: "grid sm:grid-cols-3 gap-2 border-t border-line pt-3", "data-testid": "owner-form",
                        p { class: "sm:col-span-3 eyebrow", "Send to the owner's decision queue (the office reviews before anything is published)" }
                        select { class: "field", "data-testid": "ow-project", "aria-label": "Project", onchange: move |e| project.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Project\u{2026}" }
                            for w in projects.iter() { option { key: "{w.id}", value: "{w.id}", "{w.title}" } }
                        }
                        input { class: "field sm:col-span-2", "data-testid": "ow-reason", placeholder: "Why the owner needs to decide", value: "{owner_reason}", oninput: move |e| owner_reason.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end",
                            button { class: "btn-secondary", "data-testid": "ow-send", onclick: to_owner, "Send to the review queue" }
                        }
                    }
                }
                div { class: "space-y-1 border-t border-line pt-3",
                    p { class: "eyebrow", "History" }
                    ul { class: "text-sm space-y-1", "data-testid": "concern-history",
                        for e in f.events.iter() {
                            li { key: "{e.id}", span { class: "text-muted tabular", {crate::util::day_time(e.at)} } " \u{b7} {e.kind}"
                                if !e.reason.is_empty() { " \u{b7} {e.reason}" } }
                        }
                    }
                }
            }
        }
    }
}

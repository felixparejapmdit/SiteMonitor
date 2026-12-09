//! Work orders: who was assigned, who actually worked (SM-F05), what was used,
//! and the independent verification (SM-F06) that closes it.

use std::collections::HashSet;

use chrono::NaiveDate;
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::maintenance::WorkStatus;
use shared::*;
use uuid::Uuid;

use super::{esc, print_foot, print_head, worker_name, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::{use_app, AppState};
use crate::views::personnel::{ShowMore, ROWS_AT_ONCE};
use crate::views::workforce_ops::use_workers;

#[component]
pub fn WorkOrdersPage() -> Element {
    rsx! { MaintGate { WorkOrdersView {} } }
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// The list's query. Every filter, the zone included, applies on the server
/// before its cap; the zone (`areas[0]`) brings everything inside it.
fn list_path(filters: &[(&str, String)], status: &str, zone: Option<&super::ZoneFilter>) -> String {
    let mut q: Vec<String> = filters.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}")).collect();
    match status {
        "open" => q.push("open=true".into()),
        "all" => {}
        s => q.push(format!("status={s}")),
    }
    if let Some(root) = zone.and_then(|z| z.areas.first()) {
        q.push(format!("area={root}"));
    }
    if q.is_empty() {
        "/maintenance/work-orders".into()
    } else {
        format!("/maintenance/work-orders?{}", q.join("&"))
    }
}

#[component]
fn WorkOrdersView() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let mut open = use_signal(|| super::take_open("work-orders"));
    let mut creating = use_signal(|| false);
    let mut status = use_signal(|| "open".to_string());
    let mut zone = use_signal(super::take_zone);
    let mut asset = use_signal(String::new);
    let mut project = use_signal(String::new);
    let mut from = use_signal(String::new);
    let mut to = use_signal(String::new);
    // Rows drawn at once (S5 has thousands of orders); the filters still cover all of them.
    let limit = use_signal(|| ROWS_AT_ONCE);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        let path = list_path(&[("asset", asset()), ("project", project()), ("from", from()), ("to", to())], &status(), zone().as_ref());
        api::get::<Vec<WorkOrderRow>>(&path).await.ok()
    });
    let assets: Vec<shared::Asset> = app.assets.read().as_ref().map(|a| a.assets.clone()).unwrap_or_default();
    let projects: Vec<WorkItem> = app.work_items.read().clone().unwrap_or_default();
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Work orders" }
                p { class: "text-[15px] text-muted", "Assignment is not proof of work: each person's actual contribution is recorded, and an independent verifier closes the work." }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-end gap-2", "data-testid": "wo-filters",
                    select { class: "field", "aria-label": "Status", "data-testid": "wo-filter-status", onchange: move |e| status.set(e.value()),
                        option { value: "open", "Open" }
                        option { value: "all", "All" }
                        for s in [WorkStatus::AwaitingAssessment, WorkStatus::Assigned, WorkStatus::InProgress, WorkStatus::AwaitingMaterials, WorkStatus::AwaitingApproval, WorkStatus::AwaitingContractor, WorkStatus::Mitigated, WorkStatus::AwaitingVerification, WorkStatus::FailedVerification, WorkStatus::Closed, WorkStatus::Cancelled] {
                            option { key: "{s:?}", value: "{s:?}", "{s.label()}" }
                        }
                    }
                    select { class: "field", "aria-label": "Equipment", onchange: move |e| asset.set(e.value()),
                        option { value: "", "Any equipment" }
                        for a in assets.iter().filter(|a| !a.is_retired) { option { key: "{a.id}", value: "{a.id}", "{a.name}" } }
                    }
                    select { class: "field", "aria-label": "Project", onchange: move |e| project.set(e.value()),
                        option { value: "", "Any project" }
                        for w in projects.iter() { option { key: "{w.id}", value: "{w.id}", "{w.title}" } }
                    }
                    input { class: "field", r#type: "date", "aria-label": "Raised from", value: "{from}", onchange: move |e| from.set(e.value()) }
                    input { class: "field", r#type: "date", "aria-label": "Raised to", value: "{to}", onchange: move |e| to.set(e.value()) }
                    if let Some(z) = zone() {
                        span { class: "pill text-xs flex items-center gap-1 self-center", "data-testid": "zone-filter",
                            "Zone: {z.label}"
                            button { class: "btn-ghost btn-icon h-5 w-5", "aria-label": "Show every zone", "data-testid": "zone-filter-clear", onclick: move |_| zone.set(None), Icon { name: "x", size: 12 } }
                        }
                    }
                    div { class: "flex-1" }
                    if app.can(Permission::AssignWork) {
                        button { class: "btn-primary", "data-testid": "wo-new", onclick: move |_| creating.set(true), Icon { name: "plus" } "New work order" }
                    }
                }
                match list().flatten() {
                    None => rsx! { Spinner {} },
                    Some(rows) => {
                        let rows: Vec<WorkOrderRow> = rows
                            .into_iter()
                            .filter(|r| status() != "open" || r.order.status.is_open())
                            .collect();
                        let total = rows.len();
                        if rows.is_empty() {
                            rsx! { EmptyState { icon: "wrench", title: "No work orders", body: "Create one from open concerns." } }
                        } else {
                            rsx! {
                                div { class: "overflow-x-auto",
                                    table { class: "w-full text-sm", "data-testid": "work-orders",
                                        thead { tr { class: "text-left text-muted",
                                            th { class: "py-2 pr-3", "Number" } th { class: "py-2 pr-3", "Work" } th { class: "py-2 pr-3", "Zone" }
                                            th { class: "py-2 pr-3", "Lead" } th { class: "py-2 pr-3", "Status" } th { class: "py-2 pr-3", "Target" } th { class: "py-2" }
                                        } }
                                        tbody { class: "divide-y divide-line",
                                            for r in rows.into_iter().take(limit()) {
                                                tr { key: "{r.order.id}", "data-testid": "wo-row", "data-status": "{r.order.status:?}", "data-number": "{r.order.wo_number}",
                                                    td { class: "py-2 pr-3 font-mono", "{r.order.wo_number}" }
                                                    td { class: "py-2 pr-3", span { class: "font-medium", "{r.order.title}" } span { class: "block text-xs text-muted", "{r.order.priority.as_str()} \u{b7} {r.issue_ids.len()} concern(s)" } }
                                                    td { class: "py-2 pr-3", "{r.area_label}" }
                                                    td { class: "py-2 pr-3", {worker_name(&people, r.order.lead_worker_id)} }
                                                    td { class: "py-2 pr-3", span { class: "pill text-xs", "{r.order.status.label()}" } if !r.order.status_reason.is_empty() { span { class: "block text-xs text-muted", "{r.order.status_reason}" } } }
                                                    td { class: "py-2 pr-3 tabular", {r.order.target_date.map(|d| d.to_string()).unwrap_or_default()} }
                                                    td { class: "py-2 text-right", button { class: "btn-ghost text-sm", "data-testid": "wo-open", onclick: { let id = r.order.id; move |_| open.set(Some(id)) }, "Open" } }
                                                }
                                            }
                                        }
                                    }
                                }
                                ShowMore { total, limit, testid: "wo-show-more" }
                            }
                        }
                    }
                }
            }
        }
        if creating() {
            NewWorkOrder { on_close: move |id: Option<Uuid>| { creating.set(false); reload += 1; if id.is_some() { open.set(id); } } }
        }
        if let Some(id) = open() {
            WorkOrderModal { id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

/// Search box plus checkboxes over everyone in Personnel (not cut off).
#[component]
fn CrewPicker(picked: Signal<HashSet<Uuid>>, testid: &'static str) -> Element {
    let workers = use_workers();
    let mut q = use_signal(String::new);
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    let needle = q().trim().to_lowercase();
    let shown: Vec<Worker> = people.into_iter().filter(|w| needle.is_empty() || w.name.to_lowercase().contains(&needle) || w.a_number.contains(&needle)).collect();
    let total = shown.len();
    rsx! {
        div { class: "space-y-2", "data-testid": "{testid}",
            input { class: "field", "data-testid": "{testid}-search", placeholder: "Search people by name or number", value: "{q}", oninput: move |e| q.set(e.value()) }
            div { class: "max-h-40 overflow-y-auto flex flex-wrap gap-2",
                for w in shown.into_iter().take(200) {
                    label { key: "{w.id}", class: "flex items-center gap-1 text-sm border border-line rounded-md px-2 py-1",
                        input { r#type: "checkbox", checked: picked().contains(&w.id),
                            onchange: { let id = w.id; move |e: dioxus::prelude::FormEvent| { if e.checked() { picked.write().insert(id); } else { picked.write().remove(&id); } } } }
                        "{w.name}"
                    }
                }
            }
            if total > 200 { p { class: "text-xs text-muted", "Showing 200 of {total}: search to narrow it down." } }
        }
    }
}

#[component]
fn NewWorkOrder(on_close: EventHandler<Option<Uuid>>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let concerns = use_resource(move || async move { api::get::<Vec<Concern>>("/maintenance/concerns?active=true").await.unwrap_or_default() });
    let mut picked = use_signal(HashSet::<Uuid>::new);
    let mut title = use_signal(String::new);
    let mut scope_text = use_signal(String::new);
    let mut lead = use_signal(|| None::<Uuid>);
    let crew = use_signal(HashSet::<Uuid>::new);
    let mut safety = use_signal(String::new);
    let mut target = use_signal(String::new);
    let mut supervisor = use_signal(String::new);
    let mut contractor = use_signal(String::new);
    let mut materials = use_signal(String::new);
    let mut priority = use_signal(String::new);
    let mut asset = use_signal(String::new);
    let mut project = use_signal(String::new);
    let save = move |_| async move {
        let body = serde_json::json!({
            "issue_ids": picked().into_iter().collect::<Vec<_>>(), "title": title(), "scope": scope_text(), "lead_worker_id": lead(),
            "assignees": crew().into_iter().collect::<Vec<_>>(), "safety_notes": safety(), "target_date": date(&target()),
            "supervisor_name": supervisor(), "contractor": contractor(), "materials_estimate": materials(),
            "priority": if priority().is_empty() { None } else { Some(priority()) },
            "asset_id": Uuid::parse_str(&asset()).ok(), "work_item_id": Uuid::parse_str(&project()).ok()
        });
        match api::post::<_, WorkOrderFull>("/maintenance/work-orders", &body).await {
            Ok(w) => {
                app.success(format!("{} created", w.row.order.wo_number));
                on_close.call(Some(w.row.order.id));
            }
            Err(e) => app.error(e.message()),
        }
    };
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    let open: Vec<Concern> = concerns().unwrap_or_default().into_iter().filter(|c| c.detail.status.is_active()).collect();
    // A work order covers one zone: once a concern is picked, only concerns in its zone stay pickable.
    let zone = open.iter().find(|c| picked().contains(&c.id)).map(|c| c.area_id);
    let assets: Vec<shared::Asset> = app.assets.read().as_ref().map(|a| a.assets.clone()).unwrap_or_default();
    let projects: Vec<WorkItem> = app.work_items.read().clone().unwrap_or_default();
    rsx! {
        Modal { title: "New work order (SM-F04)", wide: true, on_close: move |_| on_close.call(None),
            div { class: "space-y-3", "data-testid": "wo-form",
                div {
                    p { class: "label", "Concerns it covers (one zone per work order)" }
                    div { class: "max-h-48 overflow-y-auto border border-line rounded-md divide-y divide-line",
                        for c in open {
                            label { key: "{c.id}", class: "flex items-center gap-2 px-2 py-1.5 text-sm", "data-testid": "wo-concern",
                                input { r#type: "checkbox", checked: picked().contains(&c.id), disabled: zone.is_some_and(|z| z != c.area_id),
                                    onchange: { let id = c.id; move |e: dioxus::prelude::FormEvent| { if e.checked() { picked.write().insert(id); } else { picked.write().remove(&id); } } } }
                                span { class: "font-semibold", "{c.detail.priority.as_str()}" }
                                span { class: "flex-1", "{c.title}" }
                                span { class: "text-muted text-xs", "{c.area_label}" }
                            }
                        }
                    }
                }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div { class: "sm:col-span-2",
                        label { class: "label", r#for: "wo-title", "Title" }
                        input { id: "wo-title", class: "field", "data-testid": "wo-title", value: "{title}", oninput: move |e| title.set(e.value()) }
                    }
                    div { class: "sm:col-span-2",
                        label { class: "label", r#for: "wo-scope", "Scope of work" }
                        textarea { id: "wo-scope", class: "field", rows: "2", value: "{scope_text}", oninput: move |e| scope_text.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "wo-lead", "Lead" }
                        select { id: "wo-lead", class: "field", "data-testid": "wo-lead", onchange: move |e| lead.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Assess first (no lead yet)" }
                            for w in people.iter() { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "wo-priority", "Priority" }
                        select { id: "wo-priority", class: "field", onchange: move |e| priority.set(e.value()),
                            option { value: "", "From the concerns" }
                            for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", "{p.label()}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "wo-target", "Target date" }
                        input { id: "wo-target", r#type: "date", class: "field", value: "{target}", oninput: move |e| target.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "wo-supervisor", "Supervisor" }
                        input { id: "wo-supervisor", class: "field", "data-testid": "wo-supervisor", value: "{supervisor}", oninput: move |e| supervisor.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "wo-contractor", "Contractor (if any)" }
                        input { id: "wo-contractor", class: "field", value: "{contractor}", oninput: move |e| contractor.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "wo-materials", "Materials estimate" }
                        input { id: "wo-materials", class: "field", "data-testid": "wo-materials", value: "{materials}", oninput: move |e| materials.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "wo-asset", "Equipment" }
                        select { id: "wo-asset", class: "field", onchange: move |e| asset.set(e.value()),
                            option { value: "", "From the concerns" }
                            for a in assets.iter().filter(|a| !a.is_retired) { option { key: "{a.id}", value: "{a.id}", "{a.name}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "wo-project", "Linked project (warranty, follow-up)" }
                        select { id: "wo-project", class: "field", onchange: move |e| project.set(e.value()),
                            option { value: "", "None" }
                            for w in projects.iter() { option { key: "{w.id}", value: "{w.id}", "{w.title}" } }
                        }
                    }
                    div { class: "sm:col-span-2",
                        p { class: "label", "Assigned crew (assignment only; what each person did is recorded separately)" }
                        CrewPicker { picked: crew, testid: "wo-crew" }
                    }
                    div { class: "sm:col-span-2",
                        label { class: "label", r#for: "wo-safety", "Safety constraints" }
                        input { id: "wo-safety", class: "field", value: "{safety}", oninput: move |e| safety.set(e.value()) }
                    }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(None), "Cancel" }
                    button { class: "btn-primary", "data-testid": "wo-save", onclick: save, "Create work order" }
                }
            }
        }
    }
}

/// SM-F04 (work order), SM-F05 (accomplishment) and SM-F06 (verification) on
/// A4: what was recorded is printed; blank rows are left for the paper.
fn work_html(app: AppState, w: &WorkOrderFull, people: &[Worker]) -> String {
    let o = &w.row.order;
    let name = |id: Option<Uuid>| esc(&worker_name(people, id));
    let t = |x: Option<chrono::DateTime<chrono::Utc>>| x.map(crate::util::day_time).unwrap_or_default();
    let concerns: String = w
        .concerns
        .iter()
        .map(|c| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", c.detail.priority.as_str(), esc(&c.detail.f02_serial), esc(&c.title), esc(&c.area_label)))
        .collect();
    let crew: String = w.row.assignees.iter().map(|a| name(Some(*a))).collect::<Vec<_>>().join(", ");
    let mut logs: String = w
        .logs
        .iter()
        .map(|l| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td></td></tr>", name(Some(l.worker_id)), esc(&l.task), crate::util::day_time(l.started_at), crate::util::day_time(l.ended_at)))
        .collect();
    for _ in 0..6usize.saturating_sub(w.logs.len()) {
        logs.push_str("<tr><td>&nbsp;</td><td></td><td></td><td></td><td></td></tr>");
    }
    let mut mats: String = w.materials.iter().map(|m| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&m.item), m.quantity, esc(&m.unit), esc(&m.batch))).collect();
    for _ in 0..4usize.saturating_sub(w.materials.len()) {
        mats.push_str("<tr><td>&nbsp;</td><td></td><td></td><td></td></tr>");
    }
    let verification = match w.verifications.last() {
        Some(v) => format!(
            "<tr><td class=k>Verifier</td><td>{}</td></tr><tr><td class=k>Criteria</td><td>{}</td></tr><tr><td class=k>Tests</td><td>{}</td></tr>\
             <tr><td class=k>Result</td><td>{}</td></tr><tr><td class=k>Remaining defects</td><td>{}</td></tr><tr><td class=k>Follow-up</td><td>{}</td></tr>\
             <tr><td class=k>Recorded</td><td>{}</td></tr>",
            name(Some(v.verifier_worker_id)),
            esc(&v.criteria),
            esc(&v.tests),
            if v.passed { "Pass" } else { "Fail" },
            esc(&v.remaining_defects),
            esc(&v.follow_up),
            crate::util::day_time(v.recorded_at)
        ),
        None => "<tr><td class=k>Verifier</td><td></td></tr><tr><td class=k>Criteria</td><td></td></tr><tr><td class=k>Tests</td><td></td></tr>\
                 <tr><td class=k>Result</td><td>\u{2610} Pass &nbsp; \u{2610} Fail</td></tr><tr><td class=k>Remaining defects</td><td></td></tr><tr><td class=k>Follow-up</td><td></td></tr>"
            .to_string(),
    };
    let serial = &o.wo_number;
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>{num}</title><style>{PRINT_CSS}</style></head><body>\
         <div class=page>{h4}\
         <table class=meta><tr><td class=k>Work</td><td colspan=3>{title}</td></tr><tr><td class=k>Zone</td><td>{area}</td><td class=k>Priority</td><td>{prio}</td></tr>\
         <tr><td class=k>Lead</td><td>{lead}</td><td class=k>Target</td><td>{target}</td></tr><tr><td class=k>Assigned crew</td><td colspan=3>{crew}</td></tr>\
         <tr><td class=k>Supervisor</td><td>{supervisor}</td><td class=k>Contractor</td><td>{contractor}</td></tr>\
         <tr><td class=k>Scope</td><td colspan=3>{scope}</td></tr><tr><td class=k>Safety</td><td colspan=3>{safety}</td></tr>\
         <tr><td class=k>Materials estimate</td><td colspan=3>{estimate}</td></tr></table>\
         <p class=note><b>Concerns covered</b></p><table><tr><th>P</th><th>SM-F02</th><th>Concern</th><th>Zone</th></tr>{concerns}</table>\
         <table class=sig><tr><td>Authorized by (pangalan / lagda / petsa)</td><td>Lead: received (lagda / oras)</td></tr></table>{f1}</div>\
         <div class=page>{h5}<p class=note>Isulat ang bawat taong aktuwal na gumawa, ang ginawa at ang oras. Hindi sapat ang pagka-assign.</p>\
         <table><tr><th>Contributor</th><th>Task</th><th>Start</th><th>End</th><th>Lagda</th></tr>{logs}</table>\
         <p class=note><b>Materials used</b></p><table><tr><th>Item</th><th>Qty</th><th>Unit</th><th>Batch</th></tr>{mats}</table>\
         <table class=meta><tr><td class=k>Results / deviations</td><td>{results}</td></tr><tr><td class=k>Completed at</td><td>{completed}</td></tr>\
         <tr><td class=k>Supervisor</td><td>{supervisor}</td></tr></table>\
         <table class=sig><tr><td>Supervisor (lagda / oras)</td><td>Warranty until: {warranty}</td></tr></table>{f2}</div>\
         <div class=page>{h6}<p class=note>Ang verifier ay hindi dapat gumawa o nanguna sa trabaho.</p>\
         <table class=meta>{verification}</table>\
         <table class=sig><tr><td>Independent verifier (pangalan / lagda)</td><td>Date / time</td><td>Closure recommendation</td></tr></table>{f3}</div>\
         </body></html>",
        num = esc(serial),
        h4 = print_head("SM-F04", "1", "Work Order", serial),
        h5 = print_head("SM-F05", "1", "Work Accomplishment", serial),
        h6 = print_head("SM-F06", "1", "Verification", serial),
        f1 = print_foot(app, serial, 1, 3),
        f2 = print_foot(app, serial, 2, 3),
        f3 = print_foot(app, serial, 3, 3),
        title = esc(&o.title),
        area = esc(&w.row.area_label),
        prio = o.priority.label(),
        lead = name(o.lead_worker_id),
        target = o.target_date.map(|d| d.to_string()).unwrap_or_default(),
        scope = esc(&o.scope),
        safety = esc(&o.safety_notes),
        supervisor = esc(&o.supervisor_name),
        contractor = esc(&o.contractor),
        estimate = esc(&o.materials_estimate),
        results = esc(&o.completion_results),
        completed = t(o.completed_at),
        warranty = o.warranty_until.map(|d| d.to_string()).unwrap_or_default(),
    )
}

#[component]
fn WorkOrderModal(id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let mut epoch = use_signal(|| 0u32);
    let data = use_resource(move || async move {
        let _ = (EPOCH(), epoch());
        api::get::<WorkOrderFull>(&format!("/maintenance/work-orders/{id}")).await.ok()
    });
    let mut reason = use_signal(String::new);
    let mut log_worker = use_signal(|| None::<Uuid>);
    let mut log_task = use_signal(String::new);
    let mut log_start = use_signal(String::new);
    let mut log_end = use_signal(String::new);
    let mut log_notes = use_signal(String::new);
    let mut mat_item = use_signal(String::new);
    let mut mat_qty = use_signal(String::new);
    let mut mat_unit = use_signal(String::new);
    let mut mat_batch = use_signal(String::new);
    let mut verifier = use_signal(|| None::<Uuid>);
    let mut defects = use_signal(String::new);
    let mut criteria = use_signal(String::new);
    let mut tests = use_signal(String::new);
    let mut follow_up = use_signal(String::new);
    let mut results = use_signal(String::new);
    let mut warranty = use_signal(String::new);
    let mut lead = use_signal(|| None::<Uuid>);
    let crew = use_signal(HashSet::<Uuid>::new);
    let mut adding_crew = use_signal(|| false);
    let mut preview = use_signal(|| None::<String>);
    let post = move |path: String, body: serde_json::Value, ok: &'static str| async move {
        match api::post::<_, WorkOrderFull>(&path, &body).await {
            Ok(_) => {
                app.success(ok);
                reason.set(String::new());
                epoch += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let Some(w) = data().flatten() else {
        return rsx! { Modal { title: "Work order", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let o = w.row.order.clone();
    let v = o.version;
    let people = workers.read().clone().unwrap_or_default();
    let can_assign = app.can(Permission::AssignWork);
    let can_log = app.can(Permission::LogWork);
    let can_verify = app.can(Permission::VerifyWork);
    let moves: Vec<WorkStatus> = [WorkStatus::InProgress, WorkStatus::AwaitingMaterials, WorkStatus::AwaitingApproval, WorkStatus::AwaitingContractor, WorkStatus::Mitigated]
        .into_iter()
        .filter(|s| o.status.can_move(*s))
        .collect();
    let print_html = work_html(app, &w, &people);
    rsx! {
        Modal { title: "{o.wo_number} \u{b7} {o.title}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-4 text-sm", "data-testid": "wo-detail", "data-status": "{o.status:?}",
                div { class: "flex flex-wrap items-center gap-2",
                    span { class: "pill", "{o.status.label()}" }
                    span { "{o.priority.label()} \u{b7} {w.row.area_label}" }
                    div { class: "flex-1" }
                    button { class: "btn-secondary", "data-testid": "wo-print", onclick: move |_| preview.set(Some(print_html.clone())), "Print SM-F04/05/06" }
                }
                if !o.status_reason.is_empty() { p { class: "text-muted", "{o.status_reason}" } }
                div { class: "grid sm:grid-cols-2 gap-2",
                    p { "Lead: " span { class: "font-medium", {worker_name(&people, o.lead_worker_id)} } }
                    p { "data-testid": "wo-assignees", "Assigned: " {w.row.assignees.iter().map(|a| worker_name(&people, Some(*a))).collect::<Vec<_>>().join(", ")} }
                    p { "data-testid": "wo-contributors", "Actually worked: " {if w.row.contributors.is_empty() { "nobody recorded yet".to_string() } else { w.row.contributors.iter().map(|a| worker_name(&people, Some(*a))).collect::<Vec<_>>().join(", ") }} }
                    p { "Concerns: " {w.concerns.iter().map(|c| c.title.clone()).collect::<Vec<_>>().join("; ")} }
                    if !o.supervisor_name.is_empty() { p { "Supervisor: {o.supervisor_name}" } }
                    if !o.contractor.is_empty() { p { "Contractor: {o.contractor}" } }
                    if !o.materials_estimate.is_empty() { p { "Materials estimate: {o.materials_estimate}" } }
                    if !o.safety_notes.is_empty() { p { "Safety: {o.safety_notes}" } }
                    if !o.completion_results.is_empty() { p { class: "sm:col-span-2", "data-testid": "wo-results", "Results: {o.completion_results}" } }
                }
                if o.status.is_open() {
                    div { class: "flex flex-wrap items-end gap-2 border-t border-line pt-3",
                        input { class: "field flex-1 min-w-[14rem]", "data-testid": "wo-reason", placeholder: "Reason (needed for waiting, mitigation, reopening, cancelling)", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                        if can_assign && o.status == WorkStatus::AwaitingAssessment {
                            select { class: "field", "data-testid": "wo-assign-lead", onchange: move |e| lead.set(Uuid::parse_str(&e.value()).ok()),
                                option { value: "", "Lead\u{2026}" }
                                for p in people.iter().filter(|p| !p.archived) { option { key: "{p.id}", value: "{p.id}", "{p.name}" } }
                            }
                            button { class: "btn-primary", "data-testid": "wo-assign",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/status"), serde_json::json!({ "to": WorkStatus::Assigned, "lead_worker_id": lead(), "version": v }), "Assigned"),
                                "Assign"
                            }
                        }
                        if can_assign {
                            for s in moves {
                                button { key: "{s:?}", class: "btn-secondary", "data-testid": "wo-move-{s:?}",
                                    onclick: move |_| post(format!("/maintenance/work-orders/{id}/status"), serde_json::json!({ "to": s, "reason": reason(), "version": v }), "Updated"),
                                    "{s.label()}"
                                }
                            }
                            button { class: "btn-ghost", "data-testid": "wo-add-crew", onclick: move |_| adding_crew.set(!adding_crew()), "Add crew" }
                        }
                        if can_assign && app.can(Permission::ManageIssues) {
                            button { class: "btn-ghost", "data-testid": "wo-cancel",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/cancel"), serde_json::json!({ "reason": reason(), "version": v }), "Cancelled"),
                                "Cancel order"
                            }
                        }
                    }
                    if adding_crew() {
                        div { class: "space-y-2 border border-line rounded-md p-2",
                            CrewPicker { picked: crew, testid: "wo-crew-add" }
                            div { class: "flex justify-end",
                                button { class: "btn-secondary", "data-testid": "wo-crew-save",
                                    onclick: move |_| async move {
                                        let add: Vec<Uuid> = crew().into_iter().collect();
                                        match api::post::<_, WorkOrderFull>(&format!("/maintenance/work-orders/{id}/assignees"), &serde_json::json!({ "add": add })).await {
                                            Ok(_) => { app.success("Crew added"); adding_crew.set(false); epoch += 1; }
                                            Err(e) => app.error(e.message()),
                                        }
                                    },
                                    "Add to the crew"
                                }
                            }
                        }
                    }
                }
                if can_log && o.status.is_open() && o.status != WorkStatus::AwaitingAssessment {
                    div { class: "grid sm:grid-cols-5 gap-2 border-t border-line pt-3", "data-testid": "wo-log-form",
                        p { class: "sm:col-span-5 eyebrow", "Record a contribution (SM-F05)" }
                        select { class: "field", "data-testid": "log-worker", onchange: move |e| log_worker.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Who worked\u{2026}" }
                            for p in people.iter().filter(|p| !p.archived) { option { key: "{p.id}", value: "{p.id}", "{p.name}" } }
                        }
                        input { class: "field sm:col-span-2", "data-testid": "log-task", placeholder: "Task done", value: "{log_task}", oninput: move |e| log_task.set(e.value()) }
                        input { class: "field", r#type: "datetime-local", "data-testid": "log-start", "aria-label": "Start", value: "{log_start}", oninput: move |e| log_start.set(e.value()) }
                        input { class: "field", r#type: "datetime-local", "data-testid": "log-end", "aria-label": "End", value: "{log_end}", oninput: move |e| log_end.set(e.value()) }
                        input { class: "field sm:col-span-4", placeholder: "Notes (optional)", value: "{log_notes}", oninput: move |e| log_notes.set(e.value()) }
                        button { class: "btn-secondary", "data-testid": "log-save",
                            onclick: move |_| post(format!("/maintenance/work-orders/{id}/logs"), serde_json::json!({
                                "worker_id": log_worker(), "task": log_task(), "notes": log_notes(),
                                "started_at": crate::util::from_input(&log_start()), "ended_at": crate::util::from_input(&log_end())
                            }), "Contribution recorded"),
                            "Add contribution"
                        }
                        p { class: "sm:col-span-5 eyebrow pt-2", "Materials used" }
                        input { class: "field sm:col-span-2", placeholder: "Material", value: "{mat_item}", oninput: move |e| mat_item.set(e.value()) }
                        input { class: "field", placeholder: "Quantity", inputmode: "decimal", value: "{mat_qty}", oninput: move |e| mat_qty.set(e.value()) }
                        input { class: "field", placeholder: "Unit", value: "{mat_unit}", oninput: move |e| mat_unit.set(e.value()) }
                        input { class: "field", placeholder: "Batch (if any)", value: "{mat_batch}", oninput: move |e| mat_batch.set(e.value()) }
                        div { class: "sm:col-span-5 flex justify-end",
                            button { class: "btn-secondary",
                                onclick: move |_| async move {
                                    let Ok(qty) = mat_qty().trim().parse::<f64>() else {
                                        app.error("Write the quantity as a number.");
                                        return;
                                    };
                                    match api::post::<_, WorkOrderFull>(&format!("/maintenance/work-orders/{id}/materials"), &serde_json::json!({ "item": mat_item(), "quantity": qty, "unit": mat_unit(), "batch": mat_batch() })).await {
                                        Ok(_) => { app.success("Material recorded"); epoch += 1; }
                                        Err(e) => app.error(e.message()),
                                    }
                                },
                                "Add material"
                            }
                        }
                    }
                }
                if can_log && matches!(o.status, WorkStatus::InProgress | WorkStatus::Mitigated | WorkStatus::FailedVerification | WorkStatus::Assigned) {
                    div { class: "grid sm:grid-cols-3 gap-2 border-t border-line pt-3", "data-testid": "wo-complete-form",
                        p { class: "sm:col-span-3 eyebrow", "Complete (SM-F05 results)" }
                        textarea { class: "field sm:col-span-2", rows: "2", "data-testid": "wo-complete-results", placeholder: "Results, and any deviation from the work order", value: "{results}", oninput: move |e| results.set(e.value()) }
                        input { class: "field", r#type: "date", "aria-label": "Warranty until", value: "{warranty}", oninput: move |e| warranty.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end",
                            button { class: "btn-primary", "data-testid": "wo-complete",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/complete"), serde_json::json!({ "results": results(), "warranty_until": date(&warranty()), "version": v }), "Completed; waiting for verification"),
                                "Mark complete"
                            }
                        }
                    }
                }
                if can_verify && o.status == WorkStatus::AwaitingVerification {
                    div { class: "grid sm:grid-cols-3 gap-2 border-t border-line pt-3", "data-testid": "wo-verify-form",
                        p { class: "sm:col-span-3 eyebrow", "Independent verification (SM-F06)" }
                        select { class: "field", "data-testid": "verify-worker", onchange: move |e| verifier.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Verifier\u{2026}" }
                            for p in people.iter().filter(|p| !p.archived) { option { key: "{p.id}", value: "{p.id}", "{p.name}" } }
                        }
                        input { class: "field sm:col-span-2", "data-testid": "verify-criteria", placeholder: "Acceptance criteria (required to pass)", value: "{criteria}", oninput: move |e| criteria.set(e.value()) }
                        input { class: "field sm:col-span-3", "data-testid": "verify-tests", placeholder: "Tests done (required to pass)", value: "{tests}", oninput: move |e| tests.set(e.value()) }
                        input { class: "field sm:col-span-2", "data-testid": "verify-defects", placeholder: "Remaining defects (required to fail)", value: "{defects}", oninput: move |e| defects.set(e.value()) }
                        input { class: "field", placeholder: "Follow-up", value: "{follow_up}", oninput: move |e| follow_up.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end gap-2",
                            button { class: "btn-secondary", "data-testid": "verify-fail",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/verify"), serde_json::json!({
                                    "verifier_worker_id": verifier(), "passed": false, "remaining_defects": defects(), "criteria": criteria(), "tests": tests(), "follow_up": follow_up(), "version": v
                                }), "Failed: back to work"),
                                "Fail"
                            }
                            button { class: "btn-primary", "data-testid": "verify-pass",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/verify"), serde_json::json!({
                                    "verifier_worker_id": verifier(), "passed": true, "criteria": criteria(), "tests": tests(), "follow_up": follow_up(), "version": v
                                }), "Verified and closed"),
                                "Pass"
                            }
                        }
                    }
                }
                if can_assign && o.status == WorkStatus::Closed {
                    div { class: "flex flex-wrap gap-2 border-t border-line pt-3",
                        input { class: "field flex-1", placeholder: "Why it is reopened", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                        button { class: "btn-secondary", "data-testid": "wo-reopen",
                            onclick: move |_| post(format!("/maintenance/work-orders/{id}/reopen"), serde_json::json!({ "reason": reason(), "version": v }), "Reopened"),
                            "Reopen"
                        }
                    }
                }
                div { class: "border-t border-line pt-3 space-y-1",
                    p { class: "eyebrow", "Contributions" }
                    if w.logs.is_empty() { p { class: "text-muted", "None recorded." } }
                    ul { "data-testid": "wo-logs",
                        for l in w.logs.iter() {
                            li { key: "{l.id}", {worker_name(&people, Some(l.worker_id))} " \u{b7} {l.task} \u{b7} " {crate::util::day_time(l.started_at)} "\u{2013}" {crate::util::time(l.ended_at)}
                                if !l.notes.is_empty() { " \u{b7} {l.notes}" }
                            }
                        }
                    }
                    p { class: "eyebrow pt-2", "Materials" }
                    if w.materials.is_empty() { p { class: "text-muted", "None recorded." } }
                    ul { "data-testid": "wo-materials-list",
                        for m in w.materials.iter() {
                            li { key: "{m.id}", "{m.item}: {m.quantity} {m.unit}" if !m.batch.is_empty() { " (batch {m.batch})" } }
                        }
                    }
                    p { class: "eyebrow pt-2", "Verifications" }
                    if w.verifications.is_empty() { p { class: "text-muted", "None yet." } }
                    ul { "data-testid": "wo-verifications",
                        for x in w.verifications.iter() {
                            li { key: "{x.id}",
                                {if x.passed { "Pass" } else { "Fail" }} " \u{b7} " {worker_name(&people, Some(x.verifier_worker_id))} " \u{b7} " {crate::util::day_time(x.recorded_at)}
                                if !x.criteria.is_empty() { " \u{b7} criteria: {x.criteria}" }
                                if !x.tests.is_empty() { " \u{b7} tests: {x.tests}" }
                                if !x.remaining_defects.is_empty() { " \u{b7} still wrong: {x.remaining_defects}" }
                            }
                        }
                    }
                    p { class: "eyebrow pt-2", "History" }
                    ul { "data-testid": "wo-history",
                        for e in w.events.iter() {
                            li { key: "{e.id}", span { class: "text-muted tabular", {crate::util::day_time(e.at)} } " \u{b7} {e.kind}" if !e.reason.is_empty() { " \u{b7} {e.reason}" } }
                        }
                    }
                }
            }
        }
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::maint::ZoneFilter;

    #[test]
    fn the_zone_goes_to_the_server_with_the_other_filters() {
        let (root, inner) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let zone = ZoneFilter { label: "Garden".into(), areas: vec![root, inner] };
        let filters = [("asset", String::new()), ("project", "p".to_string())];
        assert_eq!(list_path(&filters, "Closed", Some(&zone)), format!("/maintenance/work-orders?project=p&status=Closed&area={root}"));
        assert_eq!(list_path(&filters, "open", None), "/maintenance/work-orders?project=p&open=true");
        assert_eq!(list_path(&[], "all", None), "/maintenance/work-orders");
    }
}

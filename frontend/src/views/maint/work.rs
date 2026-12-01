//! Work orders: who was assigned, who actually worked (SM-F05), what was used,
//! and the independent verification (SM-F06) that closes it.

use std::collections::HashSet;

use chrono::NaiveDate;
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::maintenance::WorkStatus;
use shared::*;
use uuid::Uuid;

use super::{esc, worker_name, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

#[component]
pub fn WorkOrdersPage() -> Element {
    rsx! { MaintGate { WorkOrdersView {} } }
}

#[component]
fn WorkOrdersView() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let mut open = use_signal(|| None::<Uuid>);
    let mut creating = use_signal(|| false);
    let mut open_only = use_signal(|| true);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<WorkOrderRow>>("/maintenance/work-orders").await.ok()
    });
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Work orders" }
                p { class: "text-[15px] text-muted", "Assignment is not proof of work: each person's actual contribution is recorded, and an independent verifier closes the work." }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-center gap-3",
                    label { class: "flex items-center gap-2 text-sm",
                        input { r#type: "checkbox", checked: open_only(), onchange: move |e| open_only.set(e.checked()) }
                        "Open only"
                    }
                    div { class: "flex-1" }
                    if app.can(Permission::AssignWork) {
                        button { class: "btn-primary", "data-testid": "wo-new", onclick: move |_| creating.set(true), Icon { name: "plus" } "New work order" }
                    }
                }
                match list().flatten() {
                    None => rsx! { Spinner {} },
                    Some(rows) => {
                        let rows: Vec<WorkOrderRow> = rows.into_iter().filter(|r| !open_only() || r.order.status.is_open()).collect();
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
                                            for r in rows {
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

#[component]
fn NewWorkOrder(on_close: EventHandler<Option<Uuid>>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let concerns = use_resource(move || async move { api::get::<Vec<Concern>>("/maintenance/concerns").await.unwrap_or_default() });
    let mut picked = use_signal(HashSet::<Uuid>::new);
    let mut title = use_signal(String::new);
    let mut scope_text = use_signal(String::new);
    let mut lead = use_signal(|| None::<Uuid>);
    let mut crew = use_signal(HashSet::<Uuid>::new);
    let mut safety = use_signal(String::new);
    let mut target = use_signal(String::new);
    let save = move |_| async move {
        let body = serde_json::json!({
            "issue_ids": picked().into_iter().collect::<Vec<_>>(), "title": title(), "scope": scope_text(), "lead_worker_id": lead(),
            "assignees": crew().into_iter().collect::<Vec<_>>(), "safety_notes": safety(), "target_date": NaiveDate::parse_from_str(&target(), "%Y-%m-%d").ok()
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
    rsx! {
        Modal { title: "New work order", wide: true, on_close: move |_| on_close.call(None),
            div { class: "space-y-3", "data-testid": "wo-form",
                div {
                    p { class: "label", "Concerns it covers" }
                    div { class: "max-h-48 overflow-y-auto border border-line rounded-md divide-y divide-line",
                        for c in open {
                            label { key: "{c.id}", class: "flex items-center gap-2 px-2 py-1.5 text-sm", "data-testid": "wo-concern",
                                input { r#type: "checkbox", checked: picked().contains(&c.id),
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
                        label { class: "label", r#for: "wo-target", "Target date" }
                        input { id: "wo-target", r#type: "date", class: "field", value: "{target}", oninput: move |e| target.set(e.value()) }
                    }
                    div { class: "sm:col-span-2",
                        p { class: "label", "Assigned crew (assignment only; contributions are recorded separately)" }
                        div { class: "flex flex-wrap gap-2",
                            for w in people.iter().take(60) {
                                label { key: "{w.id}", class: "flex items-center gap-1 text-sm border border-line rounded-md px-2 py-1",
                                    input { r#type: "checkbox", checked: crew().contains(&w.id),
                                        onchange: { let id = w.id; move |e: dioxus::prelude::FormEvent| { if e.checked() { crew.write().insert(id); } else { crew.write().remove(&id); } } } }
                                    "{w.name}"
                                }
                            }
                        }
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

/// SM-F04 (work order), SM-F05 (accomplishment) and SM-F06 (verification) on A4.
fn work_html(w: &WorkOrderFull, people: &[Worker]) -> String {
    let o = &w.row.order;
    let name = |id: Option<Uuid>| esc(&worker_name(people, id));
    let concerns: String = w.concerns.iter().map(|c| format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", c.detail.priority.as_str(), esc(&c.title), esc(&c.area_label))).collect();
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
    let head = |code: &str, title: &str| {
        format!("<div class=head><div><div class=code>{code} \u{b7} SiteMonitor Maintenance</div><h1>{title}</h1></div><div class=serial>{}</div></div>", esc(&o.wo_number))
    };
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>{num}</title><style>{PRINT_CSS}</style></head><body>\
         <div class=page>{h4}\
         <table class=meta><tr><td class=k>Work</td><td colspan=3>{title}</td></tr><tr><td class=k>Zone</td><td>{area}</td><td class=k>Priority</td><td>{prio}</td></tr>\
         <tr><td class=k>Lead</td><td>{lead}</td><td class=k>Target</td><td>{target}</td></tr><tr><td class=k>Assigned crew</td><td colspan=3>{crew}</td></tr>\
         <tr><td class=k>Scope</td><td colspan=3>{scope}</td></tr><tr><td class=k>Safety</td><td colspan=3>{safety}</td></tr></table>\
         <p class=note><b>Concerns covered</b></p><table><tr><th>P</th><th>Concern</th><th>Zone</th></tr>{concerns}</table>\
         <table class=sig><tr><td>Authorized by (pangalan / lagda / petsa)</td><td>Lead: received (lagda / oras)</td></tr></table></div>\
         <div class=page>{h5}<p class=note>Isulat ang bawat taong aktuwal na gumawa, ang ginawa at ang oras. Hindi sapat ang pagkaka-assign.</p>\
         <table><tr><th>Contributor</th><th>Task</th><th>Start</th><th>End</th><th>Lagda</th></tr>{logs}</table>\
         <p class=note><b>Materials used</b></p><table><tr><th>Item</th><th>Qty</th><th>Unit</th><th>Batch</th></tr>{mats}</table>\
         <table class=sig><tr><td>Deviations / results</td><td>Supervisor (lagda / oras)</td><td>Completed at</td></tr></table></div>\
         <div class=page>{h6}<p class=note>Ang verifier ay hindi dapat gumawa o nanguna sa trabaho.</p>\
         <table class=meta><tr><td class=k>Criteria</td><td></td></tr><tr><td class=k>Tests</td><td></td></tr>\
         <tr><td class=k>Result</td><td>\u{2610} Pass &nbsp; \u{2610} Fail</td></tr><tr><td class=k>Remaining defects</td><td></td></tr><tr><td class=k>Follow-up</td><td></td></tr></table>\
         <table class=sig><tr><td>Independent verifier (pangalan / lagda)</td><td>Date / time</td><td>Closure recommendation</td></tr></table></div>\
         </body></html>",
        num = esc(&o.wo_number),
        h4 = head("SM-F04", "Work Order"),
        h5 = head("SM-F05", "Work Accomplishment"),
        h6 = head("SM-F06", "Verification"),
        title = esc(&o.title),
        area = esc(&w.row.area_label),
        prio = o.priority.label(),
        lead = name(o.lead_worker_id),
        target = o.target_date.map(|d| d.to_string()).unwrap_or_default(),
        scope = esc(&o.scope),
        safety = esc(&o.safety_notes),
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
    let mut mat_item = use_signal(String::new);
    let mut mat_qty = use_signal(String::new);
    let mut mat_unit = use_signal(String::new);
    let mut verifier = use_signal(|| None::<Uuid>);
    let mut lead = use_signal(|| None::<Uuid>);
    let mut defects = use_signal(String::new);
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
    let print_html = work_html(&w, &people);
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
                    p { "Assigned: " {w.row.assignees.iter().map(|a| worker_name(&people, Some(*a))).collect::<Vec<_>>().join(", ")} }
                    p { "data-testid": "wo-contributors", "Actually worked: " {if w.row.contributors.is_empty() { "nobody recorded yet".to_string() } else { w.row.contributors.iter().map(|a| worker_name(&people, Some(*a))).collect::<Vec<_>>().join(", ") }} }
                    p { "Concerns: " {w.concerns.iter().map(|c| c.title.clone()).collect::<Vec<_>>().join("; ")} }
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
                        }
                        if can_log && matches!(o.status, WorkStatus::InProgress | WorkStatus::Mitigated | WorkStatus::FailedVerification | WorkStatus::Assigned) {
                            button { class: "btn-primary", "data-testid": "wo-complete",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/complete"), serde_json::json!({ "version": v }), "Completed; waiting for verification"),
                                "Mark complete"
                            }
                        }
                        if can_assign && app.can(Permission::ManageIssues) {
                            button { class: "btn-ghost", "data-testid": "wo-cancel",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/cancel"), serde_json::json!({ "reason": reason(), "version": v }), "Cancelled"),
                                "Cancel order"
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
                        input { class: "field", r#type: "datetime-local", "data-testid": "log-start", value: "{log_start}", oninput: move |e| log_start.set(e.value()) }
                        input { class: "field", r#type: "datetime-local", "data-testid": "log-end", value: "{log_end}", oninput: move |e| log_end.set(e.value()) }
                        div { class: "sm:col-span-5 flex justify-end",
                            button { class: "btn-secondary", "data-testid": "log-save",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/logs"), serde_json::json!({
                                    "worker_id": log_worker(), "task": log_task(), "started_at": crate::util::from_input(&log_start()), "ended_at": crate::util::from_input(&log_end())
                                }), "Contribution recorded"),
                                "Add contribution"
                            }
                        }
                        p { class: "sm:col-span-5 eyebrow pt-2", "Materials used" }
                        input { class: "field sm:col-span-2", placeholder: "Material", value: "{mat_item}", oninput: move |e| mat_item.set(e.value()) }
                        input { class: "field", placeholder: "Quantity", value: "{mat_qty}", oninput: move |e| mat_qty.set(e.value()) }
                        input { class: "field", placeholder: "Unit", value: "{mat_unit}", oninput: move |e| mat_unit.set(e.value()) }
                        button { class: "btn-secondary",
                            onclick: move |_| post(format!("/maintenance/work-orders/{id}/materials"), serde_json::json!({ "item": mat_item(), "quantity": mat_qty().trim().parse::<f64>().unwrap_or(0.0), "unit": mat_unit() }), "Material recorded"),
                            "Add material"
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
                        input { class: "field sm:col-span-2", "data-testid": "verify-defects", placeholder: "Remaining defects (required to fail)", value: "{defects}", oninput: move |e| defects.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end gap-2",
                            button { class: "btn-secondary", "data-testid": "verify-fail",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/verify"), serde_json::json!({ "verifier_worker_id": verifier(), "passed": false, "remaining_defects": defects(), "version": v }), "Failed: back to work"),
                                "Fail"
                            }
                            button { class: "btn-primary", "data-testid": "verify-pass",
                                onclick: move |_| post(format!("/maintenance/work-orders/{id}/verify"), serde_json::json!({ "verifier_worker_id": verifier(), "passed": true, "version": v }), "Verified and closed"),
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
                            li { key: "{l.id}", {worker_name(&people, Some(l.worker_id))} " \u{b7} {l.task} \u{b7} " {crate::util::day_time(l.started_at)} "\u{2013}" {crate::util::time(l.ended_at)} }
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

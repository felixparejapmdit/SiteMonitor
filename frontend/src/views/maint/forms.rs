//! Paper forms: plan inspections, issue numbered SM-F01 forms, and keep the
//! register honest (returned, reprinted, void, missing), plus the checklist
//! versions and schedules behind them.

use std::collections::HashSet;

use chrono::{Duration, Local, NaiveDate};
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::*;
use uuid::Uuid;

use super::{esc, print_foot, print_head, sm_f01_html, worker_name, zone_choices, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner, current_tab, PAGE_TABS};
use crate::state::{use_app, AppState};
use crate::views::workforce_ops::use_workers;

/// Page key of the tab bar (`ui::PAGE_TABS`), shared with the sidebar.
pub const PAGE: &str = "maint-forms";
pub const TABS: [&str; 5] = ["Inspections", "Register", "Zone consolidation", "Checklists", "Schedules"];

#[component]
pub fn FormsPage() -> Element {
    rsx! { MaintGate { FormsView {} } }
}

#[component]
fn FormsView() -> Element {
    let tab = move || current_tab(PAGE, &TABS);
    let mut preview = use_signal(|| None::<String>);
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Paper forms" }
                p { class: "text-[15px] text-muted", "Plan inspections, issue numbered forms, and track every form until it is back and encoded. Serials are never reused." }
            }
            div { class: "page-tabs no-scrollbar", role: "tablist", "aria-label": "Paper forms",
                for t in TABS {
                    button { key: "{t}", role: "tab", "aria-selected": tab() == t, "data-testid": "mf-tab-{t}",
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| { PAGE_TABS.write().insert(PAGE, t); }, "{t}" }
                }
            }
            match tab() {
                "Inspections" => rsx! { InspectionsTab { on_print: move |h| preview.set(Some(h)) } },
                "Register" => rsx! { RegisterTab { on_print: move |h| preview.set(Some(h)) } },
                "Zone consolidation" => rsx! { ConsolidationTab { on_print: move |h| preview.set(Some(h)) } },
                "Checklists" => rsx! { ChecklistsTab {} },
                _ => rsx! { SchedulesTab {} },
            }
        }
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
        }
    }
}

fn status_class(s: &str) -> &'static str {
    match s {
        "Missing" | "Void" => "pill text-xs text-danger",
        _ => "pill text-xs",
    }
}

/// A one-field reason prompt, used for void, missing, reprint and except.
#[component]
fn ReasonModal(title: String, label: String, placeholder: String, action: String, on_submit: EventHandler<String>, on_close: EventHandler<()>) -> Element {
    let mut text = use_signal(String::new);
    rsx! {
        Modal { title: "{title}", on_close: move |_| on_close.call(()),
            div { class: "space-y-3", "data-testid": "reason-form",
                div {
                    label { class: "label", r#for: "reason-input", "{label}" }
                    input { id: "reason-input", class: "field", "data-testid": "reason-input", placeholder: "{placeholder}", value: "{text}", oninput: move |e| text.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(()), "Cancel" }
                    button { class: "btn-primary", "data-testid": "reason-save", onclick: move |_| on_submit.call(text()), "{action}" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ inspections

#[component]
fn InspectionsTab(on_print: EventHandler<String>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let today = Local::now().date_naive();
    let mut from = use_signal(move || today);
    let mut to = use_signal(move || today + Duration::days(6));
    let mut reload = use_signal(|| 0u32);
    let mut picked = use_signal(HashSet::<Uuid>::new);
    let mut excepting = use_signal(|| None::<Uuid>);
    let mut busy = use_signal(|| false);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<Occurrence>>(&format!("/maintenance/occurrences?from={}&to={}", from(), to())).await.ok()
    });
    let can_issue = app.can(Permission::IssueForms);
    let flat = app.flat_areas();
    let generate = move |_| async move {
        busy.set(true);
        match api::post::<_, serde_json::Value>("/maintenance/occurrences/generate", &serde_json::json!({ "from": from(), "to": to() })).await {
            Ok(v) => {
                let skipped = v["skipped_unpublished"].as_array().map(|a| a.len()).unwrap_or(0);
                let mut msg = format!("{} inspections planned", v["created"]);
                if v["unassigned"].as_u64().unwrap_or(0) > 0 {
                    msg.push_str(&format!(", {} with no monitor", v["unassigned"]));
                }
                if skipped > 0 {
                    msg.push_str(" (some checklists are not published)");
                }
                app.success(msg);
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    let issue = move |_| async move {
        let ids: Vec<Uuid> = picked().into_iter().collect();
        if ids.is_empty() {
            return;
        }
        busy.set(true);
        match api::post::<_, Vec<FormPrint>>("/maintenance/forms/issue", &serde_json::json!({ "occurrence_ids": ids })).await {
            Ok(prints) => {
                app.success(format!("{} forms issued", prints.len()));
                picked.write().clear();
                reload += 1;
                let people = workers.read().clone().unwrap_or_default();
                on_print.call(sm_f01_html(&prints, &people));
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "inspections",
            div { class: "flex flex-wrap items-end gap-3",
                div {
                    label { class: "label", r#for: "occ-from", "From" }
                    input { id: "occ-from", r#type: "date", class: "field", value: "{from()}", oninput: move |e| if let Ok(d) = NaiveDate::parse_from_str(&e.value(), "%Y-%m-%d") { from.set(d) } }
                }
                div {
                    label { class: "label", r#for: "occ-to", "To" }
                    input { id: "occ-to", r#type: "date", class: "field", value: "{to()}", oninput: move |e| if let Ok(d) = NaiveDate::parse_from_str(&e.value(), "%Y-%m-%d") { to.set(d) } }
                }
                div { class: "flex-1" }
                if can_issue {
                    button { class: "btn-secondary", "data-testid": "occ-generate", disabled: busy(), onclick: generate, Icon { name: "refresh" } "Plan inspections" }
                    button { class: "btn-primary", "data-testid": "occ-issue", disabled: busy() || picked().is_empty(), onclick: issue,
                        Icon { name: "check" } "Issue & print ({picked().len()})" }
                }
            }
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { EmptyState { icon: "calendar", title: "Nothing planned in these dates", body: "Set up a schedule, then plan inspections." } },
                Some(rows) => rsx! {
                    div { class: "overflow-x-auto",
                        table { class: "w-full text-sm", "data-testid": "occurrences",
                            thead { tr { class: "text-left text-muted",
                                th { class: "py-2 pr-2 w-8" } th { class: "py-2 pr-3", "Due" } th { class: "py-2 pr-3", "Zone" }
                                th { class: "py-2 pr-3", "Inspector" } th { class: "py-2 pr-3", "Status" } th { class: "py-2" }
                            } }
                            tbody { class: "divide-y divide-line",
                                for o in rows {
                                    tr { key: "{o.id}", "data-testid": "occ-row", "data-status": "{o.status.label()}",
                                        td { class: "py-2 pr-2",
                                            if can_issue && o.status == OccurrenceStatus::Scheduled {
                                                input { r#type: "checkbox", "aria-label": "Select", "data-testid": "occ-select", checked: picked().contains(&o.id),
                                                    onchange: { let id = o.id; move |e: dioxus::prelude::FormEvent| { if e.checked() { picked.write().insert(id); } else { picked.write().remove(&id); } } } }
                                            }
                                        }
                                        td { class: "py-2 pr-3 tabular", "{o.due_on} {o.due_time}" }
                                        td { class: "py-2 pr-3", {crate::util::area_path_label(&flat, o.area_id)} }
                                        td { class: "py-2 pr-3", if o.assignee_worker_id.is_none() { span { class: "text-danger", "No monitor" } } else { {worker_name(&people, o.assignee_worker_id)} } }
                                        td { class: "py-2 pr-3", span { class: status_class(o.status.label()), "{o.status.label()}" } if !o.reason.is_empty() { span { class: "block text-xs text-muted", "{o.reason}" } } }
                                        td { class: "py-2 text-right",
                                            if can_issue && o.status == OccurrenceStatus::Scheduled {
                                                button { class: "btn-ghost text-sm", "data-testid": "occ-except", onclick: { let id = o.id; move |_| excepting.set(Some(id)) }, "Not applicable" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some(id) = excepting() {
            ReasonModal { title: "Inspection not applicable", label: "Reason", placeholder: "e.g. Holiday; area closed for an event", action: "Save",
                on_close: move |_| excepting.set(None),
                on_submit: move |reason: String| {
                    spawn(async move {
                        match api::post::<_, Occurrence>(&format!("/maintenance/occurrences/{id}/except"), &serde_json::json!({ "reason": reason })).await {
                            Ok(_) => { excepting.set(None); reload += 1; }
                            Err(e) => app.error(e.message()),
                        }
                    });
                }
            }
        }
    }
}

// ------------------------------------------------------------------ register

/// The paper came back: who received it and when (the actual receipt time,
/// which can be earlier than the moment it is encoded).
#[component]
fn ReturnModal(id: Uuid, on_done: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut by = use_signal(String::new);
    let mut at = use_signal(|| crate::util::to_input(chrono::Utc::now()));
    let save = move |_| async move {
        let body = serde_json::json!({ "received_by": by(), "returned_at": crate::util::from_input(&at()) });
        match api::post::<_, PaperForm>(&format!("/maintenance/forms/{id}/return"), &body).await {
            Ok(_) => on_done.call(true),
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        Modal { title: "Form returned", on_close: move |_| on_done.call(false),
            div { class: "space-y-3", "data-testid": "return-form",
                div {
                    label { class: "label", r#for: "ret-by", "Received at the office by" }
                    input { id: "ret-by", class: "field", "data-testid": "reason-input", placeholder: "Name, as written on the form", value: "{by}", oninput: move |e| by.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "ret-at", "Received at (actual time)" }
                    input { id: "ret-at", r#type: "datetime-local", class: "field", "data-testid": "return-at", value: "{at}", oninput: move |e| at.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_done.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "reason-save", onclick: save, "Save" }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Reprint,
    Return,
    Void,
    Missing,
}

#[component]
fn RegisterTab(on_print: EventHandler<String>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut filter = use_signal(String::new);
    let mut reload = use_signal(|| 0u32);
    let mut acting = use_signal(|| None::<(Uuid, Act)>);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        let q = if filter().is_empty() { String::new() } else { format!("?status={}", filter()) };
        api::get::<Vec<FormRow>>(&format!("/maintenance/forms{q}")).await.ok()
    });
    let can_issue = app.can(Permission::IssueForms);
    let print = move |id: Uuid| async move {
        match api::get::<FormPrint>(&format!("/maintenance/forms/{id}/print")).await {
            Ok(p) => on_print.call(sm_f01_html(&[p], &workers.read().clone().unwrap_or_default())),
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "register",
            div { class: "flex flex-wrap items-end gap-3",
                div {
                    label { class: "label", r#for: "form-status-filter", "Status" }
                    select { id: "form-status-filter", class: "field", "data-testid": "form-status-filter", onchange: move |e| filter.set(e.value()),
                        option { value: "", "All" }
                        for s in ["Issued", "Returned", "Encoded", "Missing", "Void"] { option { key: "{s}", value: "{s}", "{s}" } }
                    }
                }
            }
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { EmptyState { icon: "archive", title: "No forms", body: "Issue forms from the Inspections tab." } },
                Some(rows) => rsx! {
                    div { class: "overflow-x-auto",
                        table { class: "w-full text-sm", "data-testid": "forms",
                            thead { tr { class: "text-left text-muted",
                                th { class: "py-2 pr-3", "Serial" } th { class: "py-2 pr-3", "Zone" } th { class: "py-2 pr-3", "Inspector" }
                                th { class: "py-2 pr-3", "Due" } th { class: "py-2 pr-3", "Status" } th { class: "py-2" }
                            } }
                            tbody { class: "divide-y divide-line",
                                for r in rows {
                                    {
                                        let f = r.form.clone();
                                        let late = matches!((f.returned_at, f.due_on), (Some(at), Some(due)) if at.with_timezone(&Local).date_naive() > due);
                                        rsx! {
                                            tr { key: "{f.id}", "data-testid": "form-row", "data-serial": "{f.serial}", "data-status": "{f.status.label()}",
                                                td { class: "py-2 pr-3 font-mono", "{f.serial}" span { class: "block text-xs text-muted", "{f.form_code} rev. {r.template_version}" } }
                                                td { class: "py-2 pr-3", "{r.area_label}" }
                                                td { class: "py-2 pr-3", {worker_name(&people, f.assignee_worker_id)} }
                                                td { class: "py-2 pr-3 tabular", {f.due_on.map(|d| d.to_string()).unwrap_or_default()} }
                                                td { class: "py-2 pr-3",
                                                    span { class: status_class(f.status.label()), "{f.status.label()}" }
                                                    if late { span { class: "pill text-xs ml-1", "data-testid": "form-late", "Late" } }
                                                    if f.print_count > 1 { span { class: "block text-xs text-muted", "printed {f.print_count}\u{d7}" } }
                                                    if !f.reason.is_empty() { span { class: "block text-xs text-muted", "{f.reason}" } }
                                                }
                                                td { class: "py-2 text-right whitespace-nowrap",
                                                    button { class: "btn-ghost text-sm", "data-testid": "form-print", onclick: { let id = f.id; move |_| print(id) }, "Print" }
                                                    if can_issue && f.status == FormStatus::Issued {
                                                        button { class: "btn-ghost text-sm", "data-testid": "form-reprint", onclick: { let id = f.id; move |_| acting.set(Some((id, Act::Reprint))) }, "Reprint" }
                                                        button { class: "btn-ghost text-sm", "data-testid": "form-void", onclick: { let id = f.id; move |_| acting.set(Some((id, Act::Void))) }, "Void" }
                                                        button { class: "btn-ghost text-sm", "data-testid": "form-missing", onclick: { let id = f.id; move |_| acting.set(Some((id, Act::Missing))) }, "Missing" }
                                                    }
                                                    if can_issue && matches!(f.status, FormStatus::Issued | FormStatus::Missing) {
                                                        button { class: "btn-ghost text-sm", "data-testid": "form-return", onclick: { let id = f.id; move |_| acting.set(Some((id, Act::Return))) }, "Returned" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some((id, Act::Return)) = acting() {
            ReturnModal { id, on_done: move |ok: bool| { acting.set(None); if ok { reload += 1; } } }
        } else if let Some((id, act)) = acting() {
            {
                let (title, label, placeholder, action) = match act {
                    Act::Reprint => ("Reprint the same serial", "Why", "e.g. Original got wet", "Reprint"),
                    Act::Return => ("Form returned", "Received at the office by", "Name, as written on the form", "Save"),
                    Act::Void => ("Void this form", "Why", "e.g. Printed for the wrong zone", "Void"),
                    Act::Missing => ("Mark as missing", "What was done to find it", "e.g. Asked the zone monitor; not found", "Mark missing"),
                };
                rsx! {
                    ReasonModal { title, label, placeholder, action,
                        on_close: move |_| acting.set(None),
                        on_submit: move |text: String| {
                            spawn(async move {
                                let res = match act {
                                    Act::Reprint => api::post::<_, FormPrint>(&format!("/maintenance/forms/{id}/reprint"), &serde_json::json!({ "reason": text })).await.map(|p| {
                                        on_print.call(sm_f01_html(&[p], &workers.read().clone().unwrap_or_default()));
                                    }),
                                    Act::Return => api::post::<_, PaperForm>(&format!("/maintenance/forms/{id}/return"), &serde_json::json!({ "received_by": text })).await.map(|_| ()),
                                    Act::Void => api::post::<_, PaperForm>(&format!("/maintenance/forms/{id}/void"), &serde_json::json!({ "reason": text })).await.map(|_| ()),
                                    Act::Missing => api::post::<_, PaperForm>(&format!("/maintenance/forms/{id}/missing"), &serde_json::json!({ "reason": text })).await.map(|_| ()),
                                };
                                match res {
                                    Ok(()) => { acting.set(None); reload += 1; }
                                    Err(e) => app.error(e.message()),
                                }
                            });
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ zone consolidation (SM-F03)

fn f03_html(app: AppState, c: &Consolidation, area_label: &str) -> String {
    let forms: String = c
        .forms
        .iter()
        .map(|f| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&f.serial), f.due_on.map(|d| d.to_string()).unwrap_or_default(), esc(&f.area_label), esc(&f.status)))
        .collect();
    let refs: String = c
        .defect_refs
        .iter()
        .map(|d| format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", d.priority.as_str(), esc(&d.f02_serial), esc(&d.title), d.status.label()))
        .collect();
    let serial = format!("SM-F03 {} {}", area_label, c.period_from);
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>SM-F03</title><style>{PRINT_CSS}</style></head><body><div class=page>{head}\
         <table class=meta><tr><td class=k>Zone</td><td>{zone}</td><td class=k>Period</td><td>{from} to {to}</td></tr>\
         <tr><td class=k>Zone monitor</td><td>{monitor}</td><td class=k>Submitted</td><td>{submitted}</td></tr>\
         <tr><td class=k>Forms expected / received / missing</td><td colspan=3>{expected} / {received} / {missing}</td></tr></table>\
         <p class=note><b>Forms</b></p><table><tr><th>Serial</th><th>Due</th><th>Sub-zone</th><th>Status</th></tr>{forms}</table>\
         <p class=note><b>Concern references</b></p><table><tr><th>P</th><th>SM-F02</th><th>Concern</th><th>Status</th></tr>{refs}</table>\
         <table class=meta><tr><td class=k>Unresolved risks</td><td>{risks}</td></tr><tr><td class=k>Endorsement</td><td>{endorsement}</td></tr></table>\
         <table class=sig><tr><td>Zone monitor (pangalan / lagda / oras)</td><td>Received by office (lagda / oras)</td></tr></table>{foot}</div></body></html>",
        head = print_head("SM-F03", "1", "Zone Consolidation", &c.period_from.to_string()),
        foot = print_foot(app, &serial, 1, 1),
        zone = esc(area_label),
        from = c.period_from,
        to = c.period_to,
        monitor = esc(&c.zone_monitor_name),
        submitted = crate::util::day_time(c.submitted_at),
        expected = c.expected,
        received = c.received,
        missing = c.missing,
        risks = esc(&c.unresolved_risks),
        endorsement = esc(&c.endorsement),
    )
}

/// SM-F03: what the register shows for a zone and period, checked and
/// endorsed by the zone monitor, then recorded with its submission time.
#[component]
fn ConsolidationTab(on_print: EventHandler<String>) -> Element {
    let app = use_app();
    let zones = zone_choices(app);
    let mut reload = use_signal(|| 0u32);
    let mut area = use_signal(|| None::<Uuid>);
    let today = Local::now().date_naive().to_string();
    let mut from = use_signal({ let t = today.clone(); move || t });
    let mut to = use_signal(move || today);
    let mut monitor = use_signal(String::new);
    let mut risks = use_signal(String::new);
    let mut endorsement = use_signal(String::new);
    let mut submitted = use_signal(|| crate::util::to_input(chrono::Utc::now()));
    let summary = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        let Some(a) = area() else { return None };
        api::get::<ConsolidationSummary>(&format!("/maintenance/consolidation?area_id={a}&from={}&to={}", from(), to())).await.ok()
    });
    let recorded = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<Consolidation>>("/maintenance/consolidations").await.unwrap_or_default()
    });
    let can_record = app.can(Permission::ReviewInspections) || app.can(Permission::IssueForms);
    let save = move |_| async move {
        let Some(a) = area() else {
            app.error("Pick the zone.");
            return;
        };
        let body = serde_json::json!({
            "area_id": a, "period_from": from(), "period_to": to(), "zone_monitor_name": monitor(),
            "unresolved_risks": risks(), "endorsement": endorsement(), "submitted_at": crate::util::from_input(&submitted())
        });
        match api::post::<_, Consolidation>("/maintenance/consolidations", &body).await {
            Ok(_) => {
                app.success("Zone consolidation recorded");
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let flat = app.flat_areas();
    let label_of = move |id: Uuid| crate::util::area_path_label(&flat, id);
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "f03-form",
            p { class: "font-semibold", "Zone consolidation (SM-F03)" }
            div { class: "grid sm:grid-cols-3 gap-2",
                select { class: "field", "data-testid": "f03-area", "aria-label": "Zone", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                    option { value: "", "Zone\u{2026}" }
                    for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                }
                input { class: "field", r#type: "date", "data-testid": "f03-from", "aria-label": "From", value: "{from}", oninput: move |e| from.set(e.value()) }
                input { class: "field", r#type: "date", "data-testid": "f03-to", "aria-label": "To", value: "{to}", oninput: move |e| to.set(e.value()) }
            }
            match summary().flatten() {
                None => rsx! { p { class: "text-sm text-muted", "Pick a zone and the period." } },
                Some(s) => rsx! {
                    div { class: "space-y-2 text-sm", "data-testid": "f03-summary",
                        p { class: "font-medium", "data-testid": "f03-counts", "Expected {s.expected} \u{b7} received {s.received} \u{b7} missing {s.missing}" }
                        ul { class: "divide-y divide-line",
                            for f in s.forms.iter() {
                                li { key: "{f.serial}-{f.area_label}-{f.status}", class: "py-1", span { class: "font-mono", "{f.serial}" } " \u{b7} {f.area_label} \u{b7} {f.status}" }
                            }
                        }
                        if !s.defect_refs.is_empty() {
                            p { class: "eyebrow", "Concern references" }
                            ul { "data-testid": "f03-refs",
                                for d in s.defect_refs.iter() { li { key: "{d.issue_id}", "{d.priority.as_str()} \u{b7} {d.f02_serial} {d.title} ({d.status.label()})" } }
                            }
                        }
                        if !s.open_risks.is_empty() {
                            p { class: "eyebrow", "Open P1/P2 concerns in the zone" }
                            ul { for d in s.open_risks.iter() { li { key: "{d.issue_id}", "{d.priority.as_str()} \u{b7} {d.title}" } } }
                        }
                    }
                },
            }
            if can_record {
                div { class: "grid sm:grid-cols-2 gap-2",
                    input { class: "field", "data-testid": "f03-monitor", placeholder: "Zone monitor (as signed)", value: "{monitor}", oninput: move |e| monitor.set(e.value()) }
                    input { class: "field", r#type: "datetime-local", "aria-label": "Submitted at", value: "{submitted}", oninput: move |e| submitted.set(e.value()) }
                    textarea { class: "field sm:col-span-2", rows: "2", placeholder: "Unresolved risks (as written)", value: "{risks}", oninput: move |e| risks.set(e.value()) }
                    input { class: "field sm:col-span-2", placeholder: "Endorsement (as written)", value: "{endorsement}", oninput: move |e| endorsement.set(e.value()) }
                }
                div { class: "flex justify-end", button { class: "btn-primary", "data-testid": "f03-save", onclick: save, "Record SM-F03" } }
            }
        }
        section { class: "card p-4 space-y-2",
            p { class: "font-semibold", "Recorded consolidations" }
            match recorded() {
                None => rsx! { Spinner {} },
                Some(list) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "None yet." } },
                Some(list) => rsx! {
                    ul { class: "divide-y divide-line text-sm", "data-testid": "f03-list",
                        for c in list {
                            li { key: "{c.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "f03-row",
                                span { class: "flex-1", {label_of(c.area_id)} " \u{b7} {c.period_from} to {c.period_to} \u{b7} {c.expected}/{c.received}/{c.missing} \u{b7} {c.zone_monitor_name}" }
                                button { class: "btn-ghost text-sm", "data-testid": "f03-print", onclick: { let html = f03_html(app, &c, &label_of(c.area_id)); move |_| on_print.call(html.clone()) }, "Print" }
                            }
                        }
                    }
                },
            }
        }
    }
}

// ------------------------------------------------------------------ checklists

#[component]
fn ChecklistsTab() -> Element {
    let app = use_app();
    let mut reload = use_signal(|| 0u32);
    let mut editing = use_signal(|| None::<ChecklistTemplate>);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<ChecklistTemplate>>("/maintenance/templates").await.ok()
    });
    let can = app.can(Permission::ManageInspectionTemplates);
    let publish = move |id: Uuid| async move {
        match api::post::<_, ChecklistTemplate>(&format!("/maintenance/templates/{id}/publish"), &serde_json::json!({})).await {
            Ok(t) => {
                app.success(format!("{} version {} published", t.form_code, t.version));
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "checklists",
            p { class: "text-sm text-muted", "Published versions never change. A change is a new version; forms keep the version they were printed with. The exact checklist needs management approval before publishing." }
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) => rsx! {
                    ul { class: "divide-y divide-line",
                        for t in rows {
                            li { key: "{t.id}", class: "py-3 flex flex-wrap items-center gap-3", "data-testid": "tpl-row", "data-status": "{t.status:?}", "data-version": "{t.version}",
                                div { class: "flex-1 min-w-[14rem]",
                                    p { class: "font-medium", "{t.form_code} \u{b7} {t.name}" }
                                    p { class: "text-xs text-muted", "Version {t.version} \u{b7} {t.items.len()} items \u{b7} {t.status:?}" }
                                }
                                if can && t.status == TemplateStatus::Draft {
                                    button { class: "btn-primary", "data-testid": "tpl-publish", onclick: { let id = t.id; move |_| publish(id) }, "Publish" }
                                }
                                if can && t.status == TemplateStatus::Published {
                                    button { class: "btn-secondary", "data-testid": "tpl-new-version", onclick: { let t = t.clone(); move |_| editing.set(Some(t.clone())) }, "New version" }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some(t) = editing() {
            TemplateEditor { base: t, on_close: move |saved: bool| { editing.set(None); if saved { reload += 1; } } }
        }
    }
}

#[component]
fn TemplateEditor(base: ChecklistTemplate, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut name = use_signal(|| base.name.clone());
    let mut items = use_signal(|| base.items.iter().map(|i| i.label.clone()).collect::<Vec<_>>().join("\n"));
    let (slug, code) = (base.slug.clone(), base.form_code.clone());
    let save = move |_| {
        let (slug, code) = (slug.clone(), code.clone());
        async move {
            let list: Vec<serde_json::Value> = items().lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| serde_json::json!({ "key": "", "label": l })).collect();
            let body = serde_json::json!({ "slug": slug, "form_code": code, "name": name(), "items": list });
            match api::post::<_, ChecklistTemplate>("/maintenance/templates", &body).await {
                Ok(t) => {
                    app.success(format!("Draft version {} saved; publish it when approved", t.version));
                    on_close.call(true);
                }
                Err(e) => app.error(e.message()),
            }
        }
    };
    rsx! {
        Modal { title: "New checklist version", wide: true, on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "tpl-editor",
                div {
                    label { class: "label", r#for: "tpl-name", "Name" }
                    input { id: "tpl-name", class: "field", value: "{name}", oninput: move |e| name.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "tpl-items", "Items, one per line" }
                    textarea { id: "tpl-items", class: "field font-mono text-sm", rows: "14", "data-testid": "tpl-items", value: "{items}", oninput: move |e| items.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "tpl-save", onclick: save, "Save draft" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ schedules

const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[component]
fn SchedulesTab() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let mut ending = use_signal(|| None::<Uuid>);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<InspectionSchedule>>("/maintenance/schedules").await.ok()
    });
    let templates = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<ChecklistTemplate>>("/maintenance/templates").await.unwrap_or_default()
    });
    let published: Vec<ChecklistTemplate> = templates().unwrap_or_default().into_iter().filter(|t| t.status == TemplateStatus::Published).collect();
    let can = app.can(Permission::ManageInspectionTemplates);
    let flat = app.flat_areas();
    let zones = zone_choices(app);
    let mut slug = use_signal(String::new);
    let mut area = use_signal(|| None::<Uuid>);
    let mut weekly = use_signal(|| false);
    let mut weekday = use_signal(|| 0i16);
    let mut due = use_signal(|| "16:55".to_string());
    let mut who = use_signal(|| None::<Uuid>);
    let mut starts = use_signal(|| Local::now().date_naive().to_string());
    let add = move |_| async move {
        let Some(a) = area() else {
            app.error("Pick the zone or sub-zone.");
            return;
        };
        let body = serde_json::json!({
            "id": Uuid::nil(), "template_slug": slug(), "area_id": a, "frequency": if weekly() { "Weekly" } else { "Daily" },
            "weekday": if weekly() { Some(weekday()) } else { None }, "due_time": due(), "assignee_worker_id": who(), "starts_on": starts()
        });
        match api::post::<_, InspectionSchedule>("/maintenance/schedules", &body).await {
            Ok(_) => {
                app.success("Schedule added");
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let name_of = |s: &str| published.iter().find(|t| t.slug == s).map(|t| format!("{} {}", t.form_code, t.name)).unwrap_or_else(|| s.to_string());
    rsx! {
        if can {
            section { class: "card p-4 space-y-3", "data-testid": "sched-form",
                p { class: "font-semibold", "Add an inspection schedule" }
                if published.is_empty() {
                    p { class: "text-sm text-muted", "Publish a checklist first (Checklists tab)." }
                } else {
                    div { class: "grid sm:grid-cols-3 gap-3",
                        div {
                            label { class: "label", r#for: "sc-tpl", "Checklist" }
                            select { id: "sc-tpl", class: "field", "data-testid": "sc-tpl", onchange: move |e| slug.set(e.value()),
                                option { value: "", "Choose\u{2026}" }
                                for t in published.clone() { option { key: "{t.slug}", value: "{t.slug}", "{t.form_code} \u{b7} {t.name} (v{t.version})" } }
                            }
                        }
                        div { class: "sm:col-span-2",
                            label { class: "label", r#for: "sc-area", "Zone or sub-zone" }
                            select { id: "sc-area", class: "field", "data-testid": "sc-area", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                                option { value: "", "Choose\u{2026}" }
                                for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                            }
                        }
                        div {
                            label { class: "label", r#for: "sc-freq", "How often" }
                            select { id: "sc-freq", class: "field", "data-testid": "sc-freq", onchange: move |e| weekly.set(e.value() == "Weekly"),
                                option { value: "Daily", "Daily" } option { value: "Weekly", "Weekly" }
                            }
                        }
                        if weekly() {
                            div {
                                label { class: "label", r#for: "sc-day", "Day" }
                                select { id: "sc-day", class: "field", onchange: move |e| weekday.set(e.value().parse().unwrap_or(0)),
                                    for (i, d) in WEEKDAYS.iter().enumerate() { option { key: "{i}", value: "{i}", "{d}" } }
                                }
                            }
                        }
                        div {
                            label { class: "label", r#for: "sc-due", "Due back by" }
                            input { id: "sc-due", r#type: "time", class: "field", "data-testid": "sc-due", value: "{due}", oninput: move |e| due.set(e.value()) }
                        }
                        div {
                            label { class: "label", r#for: "sc-who", "Inspector" }
                            select { id: "sc-who", class: "field", onchange: move |e| who.set(Uuid::parse_str(&e.value()).ok()),
                                option { value: "", "The zone's monitor on the day" }
                                for w in people.iter().filter(|w| !w.archived) { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                            }
                        }
                        div {
                            label { class: "label", r#for: "sc-start", "Starts" }
                            input { id: "sc-start", r#type: "date", class: "field", value: "{starts}", oninput: move |e| starts.set(e.value()) }
                        }
                        div { class: "sm:col-span-3 flex justify-end",
                            button { class: "btn-primary", "data-testid": "sc-save", onclick: add, Icon { name: "plus" } "Add schedule" }
                        }
                    }
                }
            }
        }
        section { class: "card p-4 space-y-3",
            p { class: "font-semibold", "Schedules" }
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { p { class: "text-sm text-muted", "No schedules yet." } },
                Some(rows) => rsx! {
                    ul { class: "divide-y divide-line", "data-testid": "schedules",
                        for s in rows {
                            li { key: "{s.id}", class: "py-2 flex flex-wrap items-center gap-3", "data-testid": "sched-row",
                                div { class: "flex-1 min-w-[14rem]",
                                    p { class: "font-medium", {name_of(&s.template_slug)} }
                                    p { class: "text-xs text-muted",
                                        {crate::util::area_path_label(&flat, s.area_id)}
                                        " \u{b7} "
                                        {match (s.frequency, s.weekday) { (Frequency::Weekly, Some(w)) => format!("every {}", WEEKDAYS[w.clamp(0, 6) as usize]), _ => "daily".into() }}
                                        " \u{b7} due {s.due_time} \u{b7} "
                                        {if s.assignee_worker_id.is_some() { worker_name(&people, s.assignee_worker_id) } else { "zone monitor".into() }}
                                        " \u{b7} from {s.starts_on}"
                                        {s.ended_on.map(|d| format!(" to {d}")).unwrap_or_default()}
                                    }
                                }
                                if can && s.ended_on.is_none() {
                                    button { class: "btn-ghost text-sm", "data-testid": "sched-end", onclick: { let id = s.id; move |_| ending.set(Some(id)) }, "End" }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some(id) = ending() {
            ReasonModal { title: "End this schedule", label: "Last day (YYYY-MM-DD)", placeholder: "{Local::now().date_naive()}", action: "End",
                on_close: move |_| ending.set(None),
                on_submit: move |day: String| {
                    spawn(async move {
                        match api::post::<_, InspectionSchedule>(&format!("/maintenance/schedules/{id}/end"), &serde_json::json!({ "ended_on": day.trim() })).await {
                            Ok(_) => { app.success("Schedule ended; later planned inspections are marked not applicable"); ending.set(None); reload += 1; }
                            Err(e) => app.error(e.message()),
                        }
                    });
                }
            }
        }
    }
}

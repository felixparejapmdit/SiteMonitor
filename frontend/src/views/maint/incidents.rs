//! Phase 5: Emergency response. Night incidents (SM-F07) tied to the
//! Overnight Duty roster, and the morning turnover (SM-F12). The app records
//! the response; calls go through DECT, security and emergency services.

use chrono::Utc;
use dioxus::prelude::*;
use shared::incidents::*;
use shared::maintenance::Priority;
use shared::{Permission, Worker};
use uuid::Uuid;

use super::{can_see_incidents, esc, print_foot, print_head, worker_name, zone_choices, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner, current_tab, PAGE_TABS};
use crate::state::{use_app, AppState};
use crate::views::workforce_ops::use_workers;

/// Page key of the tab bar (`ui::PAGE_TABS`), shared with the sidebar.
pub const PAGE: &str = "maint-emergency";
pub const TABS: [&str; 2] = ["Incidents", "Turnover"];

#[component]
pub fn EmergencyPage() -> Element {
    rsx! { MaintGate { incidents: true, EmergencyView {} } }
}

#[component]
fn EmergencyView() -> Element {
    let app = use_app();
    let tab = move || current_tab(PAGE, &TABS);
    if !can_see_incidents(app) {
        return rsx! { EmptyState { icon: "lock", title: "Restricted", body: "Incident records are limited to the people your office named." } };
    }
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Emergency response" }
                p { class: "text-[15px] text-muted", "Record night incidents against the Overnight Duty roster and hand over each morning. In an emergency, call through the approved DECT, security and emergency channels first; this page is the record, not the alarm." }
            }
            div { class: "page-tabs no-scrollbar", role: "tablist", "aria-label": "Emergency response",
                for t in TABS {
                    button { key: "{t}", role: "tab", "aria-selected": tab() == t, "data-testid": "er-tab-{t}",
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| { PAGE_TABS.write().insert(PAGE, t); }, "{t}" }
                }
            }
            if tab() == "Incidents" { IncidentsTab {} } else { TurnoverTab {} }
        }
    }
}

fn status_class(s: IncidentStatus) -> &'static str {
    match s {
        IncidentStatus::Open | IncidentStatus::Responding => "pill text-xs text-danger",
        _ => "pill text-xs",
    }
}

#[component]
fn IncidentsTab() -> Element {
    let app = use_app();
    let mut reload = use_signal(|| 0u32);
    let mut open = use_signal(|| super::take_open("emergency"));
    let mut creating = use_signal(|| false);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<IncidentFull>>("/maintenance/incidents").await.ok()
    });
    rsx! {
        section { class: "card p-4 space-y-3",
            div { class: "flex items-center",
                p { class: "font-semibold flex-1", "Incidents" }
                if app.can(Permission::ManageIncidents) {
                    button { class: "btn-primary", "data-testid": "inc-new", onclick: move |_| creating.set(true), "Record incident" }
                }
            }
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { EmptyState { icon: "alert", title: "No incidents", body: "Night incidents recorded from SM-F07 appear here." } },
                Some(rows) => rsx! {
                    div { class: "overflow-x-auto",
                        table { class: "w-full text-sm", "data-testid": "incidents",
                            thead { tr { class: "text-left text-muted",
                                th { class: "py-2 pr-3", "Number" } th { class: "py-2 pr-3", "What" } th { class: "py-2 pr-3", "Where" }
                                th { class: "py-2 pr-3", "Duty night" } th { class: "py-2 pr-3", "Status" } th { class: "py-2" }
                            } }
                            tbody { class: "divide-y divide-line",
                                for f in rows {
                                    tr { key: "{f.incident.id}", "data-testid": "inc-row", "data-status": "{f.incident.status:?}",
                                        td { class: "py-2 pr-3 font-mono", "{f.incident.number}" }
                                        td { class: "py-2 pr-3", span { class: "font-medium", "{f.incident.priority.as_str()} \u{b7} {f.incident.description}" }
                                            span { class: "block text-xs text-muted", {crate::util::day_time(f.incident.occurred_at)} " \u{b7} reported by {f.incident.reporter_name}" }
                                        }
                                        td { class: "py-2 pr-3", "{f.area_label}" }
                                        td { class: "py-2 pr-3 tabular", "{f.incident.duty_date}"
                                            if f.incident.outside_duty_hours { span { class: "block text-xs warn-ink", "Outside rostered hours" } }
                                        }
                                        td { class: "py-2 pr-3", span { class: status_class(f.incident.status), "{f.incident.status.label()}" } }
                                        td { class: "py-2 text-right", button { class: "btn-ghost text-sm", "data-testid": "inc-open", onclick: { let id = f.incident.id; move |_| open.set(Some(id)) }, "Open" } }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if creating() {
            NewIncidentModal { on_close: move |id: Option<Uuid>| { creating.set(false); reload += 1; if id.is_some() { open.set(id); } } }
        }
        if let Some(id) = open() {
            IncidentModal { id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

#[component]
fn NewIncidentModal(on_close: EventHandler<Option<Uuid>>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let zones = zone_choices(app);
    let mut when = use_signal(|| crate::util::to_input(Utc::now()));
    let mut area = use_signal(|| None::<Uuid>);
    let mut location = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut what = use_signal(String::new);
    let mut priority = use_signal(|| Priority::P2);
    let mut reporter = use_signal(String::new);
    let mut officer = use_signal(|| None::<Uuid>);
    let mut officer_name = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let save = move |_| async move {
        let body = serde_json::json!({
            "occurred_at": crate::util::from_input(&when()), "area_id": area(), "location_detail": location(), "category": category(),
            "description": what(), "priority": priority(), "reporter_name": reporter(), "form_serial": serial(),
            "duty_officer_worker_id": officer(), "duty_officer_name": officer_name()
        });
        match api::post::<_, IncidentFull>("/maintenance/incidents", &body).await {
            Ok(f) => {
                app.success(format!("{} recorded", f.incident.number));
                on_close.call(Some(f.incident.id));
            }
            Err(e) => app.error(e.message()),
        }
    };
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    rsx! {
        Modal { title: "Record incident (SM-F07)", wide: true, on_close: move |_| on_close.call(None),
            div { class: "space-y-3", "data-testid": "inc-form",
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "inc-when", "When it happened" }
                        input { id: "inc-when", r#type: "datetime-local", class: "field", "data-testid": "inc-when", value: "{when}", oninput: move |e| when.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "inc-area", "Where" }
                        select { id: "inc-area", class: "field", "data-testid": "inc-area", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Zone or sub-zone\u{2026}" }
                            for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                        }
                    }
                    input { class: "field", placeholder: "Exact location", value: "{location}", oninput: move |e| location.set(e.value()) }
                    input { class: "field", placeholder: "Kind (e.g. water leak, power failure)", value: "{category}", oninput: move |e| category.set(e.value()) }
                    textarea { class: "field sm:col-span-2", rows: "2", "data-testid": "inc-what", placeholder: "What happened", value: "{what}", oninput: move |e| what.set(e.value()) }
                    select { class: "field", "data-testid": "inc-priority", "aria-label": "Priority", onchange: move |e| if let Some(p) = Priority::ALL.into_iter().find(|p| p.as_str() == e.value()) { priority.set(p) },
                        for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", selected: priority() == p, "{p.label()}" } }
                    }
                    input { class: "field", "data-testid": "inc-reporter", placeholder: "Reported by (as written)", value: "{reporter}", oninput: move |e| reporter.set(e.value()) }
                    select { class: "field", "data-testid": "inc-officer", "aria-label": "Duty officer", onchange: move |e| officer.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Duty officer (from Personnel)\u{2026}" }
                        for w in people.iter() { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                    }
                    input { class: "field", placeholder: "Duty officer (as written, if not in Personnel)", value: "{officer_name}", oninput: move |e| officer_name.set(e.value()) }
                    input { class: "field", placeholder: "SM-F07 serial (if written)", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                }
                p { class: "text-xs text-muted", "The duty night and who was rostered are taken from Overnight Duty automatically." }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(None), "Cancel" }
                    button { class: "btn-primary", "data-testid": "inc-save", onclick: save, "Record" }
                }
            }
        }
    }
}

fn f07_html(app: AppState, f: &IncidentFull, people: &[Worker]) -> String {
    let i = &f.incident;
    let t = |x: Option<chrono::DateTime<Utc>>| x.map(crate::util::day_time).unwrap_or_default();
    let roster: String = i.on_duty.iter().map(|s| format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&s.duty_area_name), esc(&s.shift_time), esc(&s.name))).collect();
    let responders = f.responders.iter().map(|r| esc(&worker_name(people, Some(*r)))).collect::<Vec<_>>().join(", ");
    let officer = if i.duty_officer_worker_id.is_some() { worker_name(people, i.duty_officer_worker_id) } else { i.duty_officer_name.clone() };
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>{num}</title><style>{PRINT_CSS}</style></head><body><div class=page>{head}\
         <table class=meta><tr><td class=k>Duty night</td><td>{night}</td><td class=k>Priority</td><td>{prio}</td></tr>\
         <tr><td class=k>Occurred</td><td>{occ}</td><td class=k>Where</td><td>{area} {loc}</td></tr>\
         <tr><td class=k>Reported by</td><td>{rep}</td><td class=k>Duty officer</td><td>{officer}</td></tr>\
         <tr><td class=k>What happened</td><td colspan=3>{desc}</td></tr>\
         <tr><td class=k>Dispatched</td><td>{disp}</td><td class=k>Acknowledged</td><td>{ack}</td></tr>\
         <tr><td class=k>Arrived</td><td>{arr}</td><td class=k>Made safe</td><td>{mit_at}</td></tr>\
         <tr><td class=k>Responders</td><td colspan=3>{responders}</td></tr>\
         <tr><td class=k>External contact</td><td>{ext}</td><td class=k>Called at</td><td>{ext_at}</td></tr>\
         <tr><td class=k>Actions</td><td colspan=3>{actions}</td></tr>\
         <tr><td class=k>How made safe</td><td colspan=3>{mit}</td></tr>\
         <tr><td class=k>Turnover</td><td colspan=3>{handover}</td></tr></table>\
         <p class=note><b>On duty that night</b></p><table><tr><th>Post</th><th>Shift</th><th>Name</th></tr>{roster}</table>\
         <table class=sig><tr><td>Duty officer (lagda / oras)</td><td>Received by office (lagda / oras)</td></tr></table>{foot}</div></body></html>",
        num = esc(&i.number),
        head = print_head("SM-F07", "1", "Night Incident", &i.number),
        foot = print_foot(app, &i.number, 1, 1),
        night = i.duty_date,
        prio = i.priority.label(),
        occ = crate::util::day_time(i.occurred_at),
        area = esc(&f.area_label),
        loc = esc(&i.location_detail),
        rep = esc(&i.reporter_name),
        officer = esc(&officer),
        desc = esc(&i.description),
        disp = t(i.dispatched_at),
        ack = t(i.acknowledged_at),
        arr = t(i.arrived_at),
        mit_at = t(i.mitigated_at),
        ext = esc(&i.external_contact),
        ext_at = t(i.external_at),
        actions = esc(&i.actions),
        mit = esc(&i.mitigation),
        handover = esc(&i.handover_notes),
    )
}

/// One recorded time: the paper's time (defaults to now) and a Save button.
#[component]
fn TimeField(label: &'static str, field: &'static str, current: Option<chrono::DateTime<Utc>>, on_save: EventHandler<(&'static str, Option<chrono::DateTime<Utc>>)>) -> Element {
    let mut value = use_signal(move || crate::util::to_input(current.unwrap_or_else(Utc::now)));
    let mut edited = use_signal(|| false);
    rsx! {
        div { class: "rounded-md border border-line p-2 space-y-1", "data-testid": "inc-time-{field}",
            p { class: "text-xs text-muted", "{label}" }
            p { class: "tabular", {current.map(crate::util::time).unwrap_or_else(|| "\u{2014}".into())} }
            input { class: "field text-xs", r#type: "datetime-local", "aria-label": "{label} time", value: "{value}", oninput: move |e| { edited.set(true); value.set(e.value()); } }
            button { class: "btn-ghost text-xs w-full", "data-testid": "inc-set-{field}",
                // Untouched default: record the click time, not when the editor was built, to the
                // minute like typed times (else a time typed later in that minute reads as earlier).
                onclick: move |_| on_save.call((field, crate::util::from_input(&if current.is_none() && !edited() { crate::util::to_input(Utc::now()) } else { value() }))),
                if current.is_some() { "Correct" } else { "Record" }
            }
        }
    }
}

#[component]
fn IncidentModal(id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let mut epoch = use_signal(|| 0u32);
    let data = use_resource(move || async move {
        let _ = (EPOCH(), epoch());
        api::get::<IncidentFull>(&format!("/maintenance/incidents/{id}")).await.ok()
    });
    let mut preview = use_signal(|| None::<String>);
    let Some(f) = data().flatten() else {
        return rsx! { Modal { title: "Incident", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let i = f.incident.clone();
    let people = workers.read().clone().unwrap_or_default();
    let print_html = f07_html(app, &f, &people);
    rsx! {
        Modal { title: "{i.number} \u{b7} {i.priority.as_str()}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-4 text-sm", "data-testid": "inc-detail", "data-status": "{i.status:?}",
                div { class: "flex flex-wrap items-center gap-2",
                    span { class: status_class(i.status), "{i.status.label()}" }
                    span { "{f.area_label} {i.location_detail}" }
                    div { class: "flex-1" }
                    button { class: "btn-secondary", "data-testid": "inc-print", onclick: move |_| preview.set(Some(print_html.clone())), "Print SM-F07" }
                }
                p { "{i.description}" }
                div { class: "grid sm:grid-cols-2 gap-2", "data-testid": "inc-roster",
                    p { "Duty night: " span { class: "font-medium tabular", "{i.duty_date}" } if i.outside_duty_hours { span { class: "warn-ink", " (outside rostered hours)" } } }
                    p { "On duty: "
                        if i.on_duty.is_empty() { "no roster for that night" }
                        {i.on_duty.iter().map(|s| format!("{} ({})", s.name, s.duty_area_name)).collect::<Vec<_>>().join(", ")}
                    }
                    p { "Duty officer: " {if i.duty_officer_worker_id.is_some() { worker_name(&people, i.duty_officer_worker_id) } else if i.duty_officer_name.is_empty() { "\u{2014}".to_string() } else { i.duty_officer_name.clone() }} }
                    p { "Responded: " {if f.responders.is_empty() { "\u{2014}".to_string() } else { f.responders.iter().map(|r| worker_name(&people, Some(*r))).collect::<Vec<_>>().join(", ") }} }
                    p { "Concern: " {if i.issue_id.is_some() { "linked" } else { "none" }} }
                }
                // The editor shows the times only to people who can still change them.
                if !(app.can(Permission::ManageIncidents) && i.status != IncidentStatus::Closed) {
                    div { class: "grid sm:grid-cols-5 gap-2 tabular", "data-testid": "inc-times",
                        for (label, t) in [("Dispatched", i.dispatched_at), ("Acknowledged", i.acknowledged_at), ("Arrived", i.arrived_at), ("Made safe", i.mitigated_at), ("Closed", i.closed_at)] {
                            div { key: "{label}", class: "rounded-md border border-line p-2",
                                p { class: "text-xs text-muted", "{label}" }
                                p { {t.map(crate::util::time).unwrap_or_else(|| "\u{2014}".into())} }
                            }
                        }
                    }
                }
                for k in std::iter::once(i.version) {
                    IncidentEditor { key: "{k}", full: f.clone(), on_saved: move |_| epoch += 1 }
                }
                div { class: "border-t border-line pt-3 space-y-1",
                    p { class: "eyebrow", "Timeline" }
                    ul { "data-testid": "inc-timeline",
                        for e in f.events.iter() {
                            li { key: "{e.id}", span { class: "text-muted tabular", {crate::util::day_time(e.at)} } " \u{b7} {e.kind}" if !e.note.is_empty() { " \u{b7} {e.note}" } }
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

/// The editable part of an incident, rebuilt from the stored record each time
/// it changes: nothing recorded is ever blanked by a save.
#[component]
fn IncidentEditor(full: IncidentFull, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let i = full.incident.clone();
    let id = i.id;
    let v = i.version;
    let mut actions = use_signal({ let x = i.actions.clone(); move || x });
    let mut mitigation = use_signal({ let x = i.mitigation.clone(); move || x });
    let mut handover = use_signal({ let x = i.handover_notes.clone(); move || x });
    let mut external = use_signal({ let x = i.external_contact.clone(); move || x });
    let mut external_at = use_signal({ let x = i.external_at.map(crate::util::to_input).unwrap_or_default(); move || x });
    let mut officer = use_signal(move || i.duty_officer_worker_id);
    let mut note = use_signal(String::new);
    let mut responder = use_signal(|| None::<Uuid>);
    let mut repair_title = use_signal(String::new);
    let mut repair_what = use_signal(String::new);
    let send = move |body: serde_json::Value, ok: &'static str| async move {
        match api::post::<_, IncidentFull>(&format!("/maintenance/incidents/{id}/update"), &body).await {
            Ok(_) => {
                app.success(ok);
                on_saved.call(());
            }
            Err(e) => app.error(e.message()),
        }
    };
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    let can = app.can(Permission::ManageIncidents);
    let open = i.status != IncidentStatus::Closed;
    let current = full.responders.clone();
    let save_time = move |(field, at): (&'static str, Option<chrono::DateTime<Utc>>)| {
        let mut body = serde_json::json!({ "version": v, "note": note() });
        body[field] = serde_json::json!(at);
        if field == "dispatched_at" && i.status == IncidentStatus::Open {
            body["status"] = serde_json::json!("Responding");
        }
        spawn(send(body, "Time recorded"));
    };
    rsx! {
        if can && open {
            div { class: "space-y-3 border-t border-line pt-3", "data-testid": "inc-editor",
                p { class: "eyebrow", "Times (as written on SM-F07; a correction needs a note)" }
                div { class: "grid sm:grid-cols-5 gap-2 tabular", "data-testid": "inc-times",
                    TimeField { label: "Dispatched", field: "dispatched_at", current: i.dispatched_at, on_save: save_time }
                    TimeField { label: "Acknowledged", field: "acknowledged_at", current: i.acknowledged_at, on_save: save_time }
                    TimeField { label: "Arrived", field: "arrived_at", current: i.arrived_at, on_save: save_time }
                    TimeField { label: "Made safe", field: "mitigated_at", current: i.mitigated_at, on_save: save_time }
                    TimeField { label: "Closed", field: "closed_at", current: i.closed_at, on_save: save_time }
                }
                input { class: "field", "data-testid": "inc-note", placeholder: "Note (needed to correct a time already recorded)", value: "{note}", oninput: move |e| note.set(e.value()) }
                div { class: "grid sm:grid-cols-3 gap-2",
                    select { class: "field", "data-testid": "inc-responder", "aria-label": "Responder", onchange: move |e| responder.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Add a responder\u{2026}" }
                        for p in people.iter() { option { key: "{p.id}", value: "{p.id}", "{p.name}" } }
                    }
                    button { class: "btn-secondary", "data-testid": "inc-add-responder",
                        onclick: move |_| { let mut list = current.clone(); if let Some(r) = responder() { list.push(r); } spawn(send(serde_json::json!({ "version": v, "responders": list }), "Responders updated")); },
                        "Add responder"
                    }
                    select { class: "field", "data-testid": "inc-officer-edit", "aria-label": "Duty officer", onchange: move |e| officer.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Duty officer\u{2026}" }
                        for p in people.iter() { option { key: "{p.id}", value: "{p.id}", selected: officer() == Some(p.id), "{p.name}" } }
                    }
                    input { class: "field", placeholder: "External contact (e.g. fire, utility, contractor)", value: "{external}", oninput: move |e| external.set(e.value()) }
                    input { class: "field", r#type: "datetime-local", "aria-label": "External call time", value: "{external_at}", oninput: move |e| external_at.set(e.value()) }
                    textarea { class: "field sm:col-span-3", rows: "2", "data-testid": "inc-actions", placeholder: "Actions taken", value: "{actions}", oninput: move |e| actions.set(e.value()) }
                    div { class: "sm:col-span-3 flex justify-end",
                        button { class: "btn-secondary", "data-testid": "inc-save-actions",
                            onclick: move |_| {
                                let mut body = serde_json::json!({ "version": v, "actions": actions(), "external_contact": external(), "note": note() });
                                if let Some(at) = crate::util::from_input(&external_at()) { body["external_at"] = serde_json::json!(at); }
                                if let Some(o) = officer() { body["duty_officer_worker_id"] = serde_json::json!(o); }
                                spawn(send(body, "Saved"));
                            },
                            "Save details"
                        }
                    }
                    input { class: "field sm:col-span-2", "data-testid": "inc-mitigation", placeholder: "How it was made safe", value: "{mitigation}", oninput: move |e| mitigation.set(e.value()) }
                    button { class: "btn-secondary", "data-testid": "inc-mitigated",
                        onclick: move |_| {
                            let at = i.mitigated_at.unwrap_or_else(Utc::now);
                            spawn(send(serde_json::json!({ "version": v, "mitigated_at": at, "mitigation": mitigation(), "status": "Mitigated", "note": note() }), "Made safe"));
                        },
                        "Mark made safe"
                    }
                    input { class: "field sm:col-span-2", "data-testid": "inc-handover", placeholder: "Turnover notes (what is still outstanding)", value: "{handover}", oninput: move |e| handover.set(e.value()) }
                    button { class: "btn-primary", "data-testid": "inc-close",
                        onclick: move |_| {
                            let at = i.closed_at.unwrap_or_else(Utc::now);
                            spawn(send(serde_json::json!({ "version": v, "closed_at": at, "handover_notes": handover(), "status": "Closed", "note": note() }), "Closed"));
                        },
                        "Close"
                    }
                }
            }
        }
        if can && i.issue_id.is_none() && (app.can(Permission::ManageIssues) || app.can(Permission::EncodeInspections)) {
            div { class: "grid sm:grid-cols-3 gap-2 border-t border-line pt-3", "data-testid": "inc-repair",
                p { class: "sm:col-span-3 eyebrow", "Repair concern (seen by maintenance staff; the incident itself stays restricted)" }
                input { class: "field", "data-testid": "inc-repair-title", placeholder: "Repair needed (short)", value: "{repair_title}", oninput: move |e| repair_title.set(e.value()) }
                input { class: "field sm:col-span-2", "data-testid": "inc-repair-what", placeholder: "What to fix (no incident details)", value: "{repair_what}", oninput: move |e| repair_what.set(e.value()) }
                div { class: "sm:col-span-3 flex justify-end",
                    button { class: "btn-ghost", "data-testid": "inc-concern",
                        onclick: move |_| async move {
                            match api::post::<_, IncidentFull>(&format!("/maintenance/incidents/{id}/concern"), &serde_json::json!({ "title": repair_title(), "description": repair_what() })).await {
                                Ok(_) => { app.success("Concern opened for the repair"); on_saved.call(()); }
                                Err(e) => app.error(e.message()),
                            }
                        },
                        "Open a concern for the repair"
                    }
                }
            }
        }
    }
}

fn f12_html(app: AppState, t: &Turnover, incidents: &[IncidentFull]) -> String {
    let rows: String = t
        .open_incidents
        .iter()
        .map(|id| match incidents.iter().find(|f| f.incident.id == *id) {
            Some(f) => format!("<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&f.incident.number), f.incident.priority.as_str(), esc(&f.area_label), f.incident.status.label()),
            None => "<tr><td colspan=4>(an incident outside your zones)</td></tr>".into(),
        })
        .collect();
    let ack = t.acknowledged_at.map(crate::util::day_time).unwrap_or_else(|| "Not yet acknowledged".into());
    let serial = format!("SM-F12 {}", t.duty_date);
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>SM-F12</title><style>{PRINT_CSS}</style></head><body><div class=page>{head}\
         <table class=meta><tr><td class=k>Duty night</td><td>{night}</td><td class=k>Written</td><td>{written}</td></tr>\
         <tr><td class=k>Outgoing duty</td><td>{out}</td><td class=k>Incoming duty</td><td>{inc}</td></tr>\
         <tr><td class=k>Unresolved issues</td><td colspan=3>{unresolved}</td></tr>\
         <tr><td class=k>Restricted areas</td><td colspan=3>{restricted}</td></tr>\
         <tr><td class=k>Pending actions</td><td colspan=3>{pending}</td></tr>\
         <tr><td class=k>Responsible</td><td colspan=3>{responsible}</td></tr></table>\
         <p class=note><b>Incidents still open</b></p><table><tr><th>Number</th><th>P</th><th>Where</th><th>Status</th></tr>{rows}</table>\
         <table class=meta><tr><td class=k>Acknowledged</td><td>{ack}</td></tr></table>\
         <table class=sig><tr><td>Outgoing (lagda / oras)</td><td>Incoming (lagda / oras)</td></tr></table>{foot}</div></body></html>",
        head = print_head("SM-F12", "1", "Daily Turnover", &t.duty_date.to_string()),
        foot = print_foot(app, &serial, 1, 1),
        night = t.duty_date,
        written = crate::util::day_time(t.created_at),
        out = esc(&t.outgoing_name),
        inc = esc(&t.incoming_name),
        unresolved = esc(&t.unresolved),
        restricted = esc(&t.restricted_areas),
        pending = esc(&t.pending_actions),
        responsible = esc(&t.responsible),
    )
}

#[component]
fn DesignateIncoming(turnover: Turnover, on_done: EventHandler<()>) -> Element {
    let app = use_app();
    let mut incoming = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let id = turnover.id;
    let area = turnover.area_id;
    let people = use_resource(move || async move {
        let query = area.map(|id| format!("?area_id={id}")).unwrap_or_default();
        api::get::<Vec<TurnoverPerson>>(&format!("/maintenance/turnover-people{query}")).await.unwrap_or_default()
    });
    let Some(choices) = people() else { return rsx! {} };
    // D-55: the picker lists who can acknowledge now; a named account still in it keeps the turnover.
    if turnover.incoming_user_id.is_some_and(|n| choices.iter().any(|p| p.id == n)) {
        return rsx! {};
    }
    let hint = if turnover.incoming_user_id.is_some() {
        "The named account can no longer acknowledge this turnover. Choose who receives it instead."
    } else {
        "Choose who receives this turnover before it can be acknowledged."
    };
    rsx! {
        div { class: "rounded-lg border border-line p-3 space-y-2", "data-testid": "to-designate",
            p { class: "text-sm text-muted", "{hint}" }
            select { class: "field", "aria-label": "Incoming account for earlier turnover", value: "{incoming}", onchange: move |e| incoming.set(e.value()),
                option { value: "", "Choose an account" }
                for person in choices.into_iter().filter(|p| Some(p.id) != turnover.created_by) {
                    option { value: "{person.id}", "{person.name}" }
                }
            }
            input { class: "field", "aria-label": "Reason for incoming account", placeholder: "Reason for this designation", value: "{reason}", oninput: move |e| reason.set(e.value()) }
            button { class: "btn-secondary text-sm", disabled: busy(), onclick: move |_| async move {
                let Ok(incoming_id) = incoming().parse::<Uuid>() else { app.error("Choose an account first."); return; };
                if reason().trim().is_empty() { app.error("Write a reason for this designation."); return; }
                busy.set(true);
                let body = serde_json::json!({"incoming_user_id": incoming_id, "reason": reason()});
                match api::send_raw("POST", &format!("/maintenance/turnovers/{id}/incoming"), Some(&body)).await {
                    Ok(_) => { app.success("Incoming duty designated"); on_done.call(()); }
                    Err(e) => app.error(e.message()),
                }
                busy.set(false);
            }, "Designate incoming duty" }
        }
    }
}

#[component]
fn TurnoverTab() -> Element {
    let app = use_app();
    let mut reload = use_signal(|| 0u32);
    let mut preview = use_signal(|| None::<String>);
    let mut shown = use_signal(|| None::<Uuid>);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<Turnover>>("/maintenance/turnovers").await.unwrap_or_default()
    });
    let incidents = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<IncidentFull>>("/maintenance/incidents").await.unwrap_or_default()
    });
    let roster = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<serde_json::Value>("/maintenance/duty/roster").await.ok()
    });
    let mut outgoing = use_signal(String::new);
    let mut incoming = use_signal(String::new);
    let mut area = use_signal(String::new);
    let eligible = use_resource(move || async move {
        let area = area();
        if !app.can(Permission::ManageIncidents) { return vec![]; }
        let query = if area.is_empty() { String::new() } else { format!("?area_id={area}") };
        api::get::<Vec<TurnoverPerson>>(&format!("/maintenance/turnover-people{query}")).await.unwrap_or_default()
    });
    let zones: Vec<_> = super::zone_choices(app).into_iter().filter(|(id, _, _)| app.can_work_in(*id)).collect();
    let mut unresolved = use_signal(String::new);
    let mut restricted = use_signal(String::new);
    let mut pending = use_signal(String::new);
    let mut responsible = use_signal(String::new);
    let me = app.current_user.read().as_ref().map(|u| u.id);
    let save = move |_| async move {
        let Ok(incoming_id) = incoming().parse::<Uuid>() else {
            app.error("Choose the incoming duty's account.");
            return;
        };
        let body = serde_json::json!({
            "area_id": area().parse::<Uuid>().ok(), "incoming_user_id": incoming_id,
            "outgoing_name": outgoing(), "unresolved": unresolved(), "restricted_areas": restricted(),
            "pending_actions": pending(), "responsible": responsible()
        });
        match api::post::<_, Turnover>("/maintenance/turnovers", &body).await {
            Ok(t) => {
                app.success(format!("Turnover recorded with {} open incident(s)", t.open_incidents.len()));
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let slots: Vec<String> = roster()
        .flatten()
        .and_then(|r| r["slots"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|s| format!("{} \u{b7} {} {}", s["duty_area_name"].as_str().unwrap_or(""), s["shift_time"].as_str().unwrap_or(""), s["name"].as_str().unwrap_or("")))
        .collect();
    let all_incidents = incidents().unwrap_or_default();
    rsx! {
        section { class: "card p-4 space-y-2", "data-testid": "er-roster",
            p { class: "font-semibold", "Tonight's Overnight Duty" }
            if slots.is_empty() { p { class: "text-sm text-muted", "No roster for tonight in Overnight Duty." } }
            ul { class: "text-sm", for s in slots { li { key: "{s}", "{s}" } } }
        }
        if app.can(Permission::ManageIncidents) {
            section { class: "card p-4 space-y-3", "data-testid": "to-form",
                p { class: "font-semibold", "Morning turnover (SM-F12)" }
                div { class: "grid sm:grid-cols-2 gap-3",
                    input { class: "field", "data-testid": "to-outgoing", placeholder: "Outgoing duty", value: "{outgoing}", oninput: move |e| outgoing.set(e.value()) }
                    select { class: "field", "data-testid": "to-area", "aria-label": "Turnover zone", value: "{area}", onchange: move |e| { area.set(e.value()); incoming.set(String::new()); },
                        option { value: "", if app.is_admin() { "Whole estate" } else { "Choose a zone" } }
                        for (id, name, depth) in zones {
                            option { value: "{id}", {format!("{}{}", "  ".repeat(depth), name)} }
                        }
                    }
                    select { class: "field sm:col-span-2", "data-testid": "to-incoming", "aria-label": "Incoming duty account", value: "{incoming}", onchange: move |e| incoming.set(e.value()),
                        option { value: "", "Choose the incoming duty's account" }
                        for person in eligible().unwrap_or_default().into_iter().filter(|p| Some(p.id) != me) {
                            option { value: "{person.id}", "{person.name}" }
                        }
                    }
                    textarea { class: "field sm:col-span-2", rows: "2", placeholder: "Unresolved issues", value: "{unresolved}", oninput: move |e| unresolved.set(e.value()) }
                    input { class: "field", placeholder: "Restricted areas", value: "{restricted}", oninput: move |e| restricted.set(e.value()) }
                    input { class: "field", placeholder: "Pending actions", value: "{pending}", oninput: move |e| pending.set(e.value()) }
                    input { class: "field sm:col-span-2", placeholder: "Responsible person", value: "{responsible}", oninput: move |e| responsible.set(e.value()) }
                }
                p { class: "text-xs text-muted", "Open incidents in the selected zone are listed on the turnover automatically. The incoming duty reads it here and acknowledges it under their own account." }
                div { class: "flex justify-end", button { class: "btn-primary", "data-testid": "to-save", onclick: save, "Record turnover" } }
            }
        }
        section { class: "card p-4 space-y-2",
            p { class: "font-semibold", "Turnovers" }
            match list() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { p { class: "text-sm text-muted", "None recorded yet." } },
                Some(rows) => rsx! {
                    ul { class: "divide-y divide-line text-sm", "data-testid": "turnovers",
                        for t in rows {
                            li { key: "{t.id}", class: "py-2 space-y-1", "data-testid": "to-row",
                                div { class: "flex flex-wrap items-center gap-2",
                                    span { class: "tabular", "{t.duty_date}" }
                                    span { class: "flex-1", "{t.outgoing_name} \u{2192} {t.incoming_name} \u{b7} {t.open_incidents.len()} open incident(s)" }
                                    button { class: "btn-ghost text-sm", "data-testid": "to-read", onclick: { let id = t.id; move |_| shown.set(if shown() == Some(id) { None } else { Some(id) }) }, "Read" }
                                    button { class: "btn-ghost text-sm", "data-testid": "to-print", onclick: { let html = f12_html(app, &t, &all_incidents); move |_| preview.set(Some(html.clone())) }, "Print SM-F12" }
                                    if let Some(at) = t.acknowledged_at {
                                        span { class: "text-muted", "Acknowledged " {crate::util::day_time(at)} }
                                    } else if app.can(Permission::ManageIncidents) && t.created_by != me && t.incoming_user_id == me {
                                        button { class: "btn-secondary text-sm", "data-testid": "to-ack", onclick: { let id = t.id; move |_| async move {
                                            match api::post::<_, Turnover>(&format!("/maintenance/turnovers/{id}/acknowledge"), &serde_json::json!({})).await {
                                                Ok(_) => { app.success("Acknowledged"); reload += 1; }
                                                Err(e) => app.error(e.message()),
                                            }
                                        } }, "Acknowledge" }
                                    } else {
                                        span { class: "text-tag-amber-text", "Waiting for the incoming duty" }
                                    }
                                }
                                if t.acknowledged_at.is_none() && app.is_admin() && app.can(Permission::ManageIncidents) {
                                    DesignateIncoming { turnover: t.clone(), on_done: move |_| reload += 1 }
                                }
                                if shown() == Some(t.id) {
                                    div { class: "rounded-md border border-line p-2 space-y-1", "data-testid": "to-detail",
                                        if !t.unresolved.is_empty() { p { b { "Unresolved: " } "{t.unresolved}" } }
                                        if !t.restricted_areas.is_empty() { p { b { "Restricted areas: " } "{t.restricted_areas}" } }
                                        if !t.pending_actions.is_empty() { p { b { "Pending actions: " } "{t.pending_actions}" } }
                                        if !t.responsible.is_empty() { p { b { "Responsible: " } "{t.responsible}" } }
                                        p { b { "Open incidents: " }
                                            {t.open_incidents.iter().map(|id| all_incidents.iter().find(|f| f.incident.id == *id).map(|f| format!("{} ({})", f.incident.number, f.incident.status.label())).unwrap_or_else(|| "(outside your zones)".into())).collect::<Vec<_>>().join(", ")}
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
        }
    }
}

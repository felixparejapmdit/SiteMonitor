//! Phase 5: Emergency response. Night incidents (SM-F07) tied to the
//! Overnight Duty roster, and the morning turnover (SM-F12). The app records
//! the response; calls go through DECT, security and emergency services.

use chrono::Utc;
use dioxus::prelude::*;
use shared::incidents::*;
use shared::maintenance::Priority;
use shared::{Permission, Worker};
use uuid::Uuid;

use super::{esc, worker_name, zone_choices, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

const TABS: [&str; 2] = ["Incidents", "Turnover"];

#[component]
pub fn EmergencyPage() -> Element {
    rsx! { MaintGate { EmergencyView {} } }
}

#[component]
fn EmergencyView() -> Element {
    let app = use_app();
    let mut tab = use_signal(|| "Incidents");
    if !(app.can(Permission::ViewIncidents) || app.can(Permission::ManageIncidents)) {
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
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| tab.set(t), "{t}" }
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
    let mut open = use_signal(|| None::<Uuid>);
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
                                            if f.incident.outside_duty_hours { span { class: "block text-xs text-amber-600", "Outside rostered hours" } }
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
    let zones = zone_choices(app);
    let mut when = use_signal(|| crate::util::to_input(Utc::now()));
    let mut area = use_signal(|| None::<Uuid>);
    let mut location = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut what = use_signal(String::new);
    let mut priority = use_signal(|| Priority::P2);
    let mut reporter = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let save = move |_| async move {
        let body = serde_json::json!({
            "occurred_at": crate::util::from_input(&when()), "area_id": area(), "location_detail": location(), "category": category(),
            "description": what(), "priority": priority(), "reporter_name": reporter(), "form_serial": serial()
        });
        match api::post::<_, IncidentFull>("/maintenance/incidents", &body).await {
            Ok(f) => {
                app.success(format!("{} recorded", f.incident.number));
                on_close.call(Some(f.incident.id));
            }
            Err(e) => app.error(e.message()),
        }
    };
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
                    select { class: "field", "data-testid": "inc-priority", onchange: move |e| if let Some(p) = Priority::ALL.into_iter().find(|p| p.as_str() == e.value()) { priority.set(p) },
                        for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", selected: priority() == p, "{p.label()}" } }
                    }
                    input { class: "field", "data-testid": "inc-reporter", placeholder: "Reported by (as written)", value: "{reporter}", oninput: move |e| reporter.set(e.value()) }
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

fn f07_html(f: &IncidentFull, people: &[Worker]) -> String {
    let i = &f.incident;
    let t = |x: Option<chrono::DateTime<Utc>>| x.map(crate::util::day_time).unwrap_or_default();
    let roster: String = i.on_duty.iter().map(|s| format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&s.duty_area_name), esc(&s.shift_time), esc(&s.name))).collect();
    let responders = f.responders.iter().map(|r| esc(&worker_name(people, Some(*r)))).collect::<Vec<_>>().join(", ");
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>{num}</title><style>{PRINT_CSS}</style></head><body><div class=page>\
         <div class=head><div><div class=code>SM-F07 \u{b7} SiteMonitor Maintenance</div><h1>Night Incident</h1></div><div class=serial>{num}</div></div>\
         <table class=meta><tr><td class=k>Duty night</td><td>{night}</td><td class=k>Priority</td><td>{prio}</td></tr>\
         <tr><td class=k>Occurred</td><td>{occ}</td><td class=k>Where</td><td>{area} {loc}</td></tr>\
         <tr><td class=k>Reported by</td><td>{rep}</td><td class=k>Duty officer</td><td>{officer}</td></tr>\
         <tr><td class=k>What happened</td><td colspan=3>{desc}</td></tr>\
         <tr><td class=k>Dispatched</td><td>{disp}</td><td class=k>Arrived</td><td>{arr}</td></tr>\
         <tr><td class=k>Responders</td><td colspan=3>{responders}</td></tr>\
         <tr><td class=k>External contact</td><td colspan=3>{ext}</td></tr>\
         <tr><td class=k>Actions</td><td colspan=3>{actions}</td></tr>\
         <tr><td class=k>Made safe</td><td>{mit_at}</td><td colspan=2>{mit}</td></tr>\
         <tr><td class=k>Turnover</td><td colspan=3>{handover}</td></tr></table>\
         <p class=note><b>On duty that night</b></p><table><tr><th>Post</th><th>Shift</th><th>Name</th></tr>{roster}</table>\
         <table class=sig><tr><td>Duty officer (lagda / oras)</td><td>Received by office (lagda / oras)</td></tr></table></div></body></html>",
        num = esc(&i.number),
        night = i.duty_date,
        prio = i.priority.label(),
        occ = crate::util::day_time(i.occurred_at),
        area = esc(&f.area_label),
        loc = esc(&i.location_detail),
        rep = esc(&i.reporter_name),
        officer = esc(if i.duty_officer_name.is_empty() { "" } else { &i.duty_officer_name }),
        desc = esc(&i.description),
        disp = t(i.dispatched_at),
        arr = t(i.arrived_at),
        ext = esc(&i.external_contact),
        actions = esc(&i.actions),
        mit_at = t(i.mitigated_at),
        mit = esc(&i.mitigation),
        handover = esc(&i.handover_notes),
    )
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
    let mut actions = use_signal(String::new);
    let mut mitigation = use_signal(String::new);
    let mut handover = use_signal(String::new);
    let mut external = use_signal(String::new);
    let mut responder = use_signal(|| None::<Uuid>);
    let mut preview = use_signal(|| None::<String>);
    let send = move |body: serde_json::Value, ok: &'static str| async move {
        match api::post::<_, IncidentFull>(&format!("/maintenance/incidents/{id}/update"), &body).await {
            Ok(_) => {
                app.success(ok);
                epoch += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let Some(f) = data().flatten() else {
        return rsx! { Modal { title: "Incident", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let i = f.incident.clone();
    let v = i.version;
    let people = workers.read().clone().unwrap_or_default();
    let can = app.can(Permission::ManageIncidents) && i.status != IncidentStatus::Closed;
    let responders = f.responders.clone();
    let current = f.responders.clone();
    let print_html = f07_html(&f, &people);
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
                    p { "Duty night: " span { class: "font-medium tabular", "{i.duty_date}" } if i.outside_duty_hours { span { class: "text-amber-600", " (outside rostered hours)" } } }
                    p { "On duty: "
                        if i.on_duty.is_empty() { "no roster for that night" }
                        {i.on_duty.iter().map(|s| format!("{} ({})", s.name, s.duty_area_name)).collect::<Vec<_>>().join(", ")}
                    }
                    p { "Responded: " {if responders.is_empty() { "\u{2014}".to_string() } else { responders.iter().map(|r| worker_name(&people, Some(*r))).collect::<Vec<_>>().join(", ") }} }
                    p { "Concern: " {if i.issue_id.is_some() { "linked" } else { "none" }} }
                }
                div { class: "grid sm:grid-cols-5 gap-2 tabular", "data-testid": "inc-times",
                    for (label, t) in [("Dispatched", i.dispatched_at), ("Acknowledged", i.acknowledged_at), ("Arrived", i.arrived_at), ("Made safe", i.mitigated_at), ("Closed", i.closed_at)] {
                        div { key: "{label}", class: "rounded-md border border-line p-2",
                            p { class: "text-xs text-muted", "{label}" }
                            p { {t.map(crate::util::time).unwrap_or_else(|| "\u{2014}".into())} }
                        }
                    }
                }
                if can {
                    div { class: "flex flex-wrap gap-2 border-t border-line pt-3",
                        if i.dispatched_at.is_none() {
                            button { class: "btn-primary", "data-testid": "inc-dispatched", onclick: move |_| send(serde_json::json!({ "version": v, "dispatched_at": Utc::now(), "status": "Responding" }), "Dispatch recorded"), "Dispatched now" }
                        } else {
                            if i.acknowledged_at.is_none() { button { class: "btn-secondary", "data-testid": "inc-acknowledged", onclick: move |_| send(serde_json::json!({ "version": v, "acknowledged_at": Utc::now() }), "Acknowledgment recorded"), "Acknowledged now" } }
                            if i.arrived_at.is_none() { button { class: "btn-secondary", "data-testid": "inc-arrived", onclick: move |_| send(serde_json::json!({ "version": v, "arrived_at": Utc::now() }), "Arrival recorded"), "Arrived now" } }
                        }
                    }
                    div { class: "grid sm:grid-cols-3 gap-2",
                        select { class: "field", "data-testid": "inc-responder", onchange: move |e| responder.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Add a responder\u{2026}" }
                            for p in people.iter().filter(|p| !p.archived) { option { key: "{p.id}", value: "{p.id}", "{p.name}" } }
                        }
                        button { class: "btn-secondary", "data-testid": "inc-add-responder",
                            onclick: move |_| { let mut list = current.clone(); if let Some(r) = responder() { list.push(r); } send(serde_json::json!({ "version": v, "responders": list }), "Responders updated") },
                            "Add responder"
                        }
                        input { class: "field", placeholder: "External contact (e.g. fire, utility, contractor)", value: "{external}", oninput: move |e| external.set(e.value()) }
                        textarea { class: "field sm:col-span-3", rows: "2", "data-testid": "inc-actions", placeholder: "Actions taken", value: "{actions}", oninput: move |e| actions.set(e.value()) }
                        div { class: "sm:col-span-3 flex justify-end",
                            button { class: "btn-secondary", "data-testid": "inc-save-actions",
                                onclick: move |_| send(serde_json::json!({ "version": v, "actions": actions(), "external_contact": if external().is_empty() { None } else { Some(external()) } }), "Saved"),
                                "Save actions"
                            }
                        }
                        input { class: "field sm:col-span-2", "data-testid": "inc-mitigation", placeholder: "How it was made safe", value: "{mitigation}", oninput: move |e| mitigation.set(e.value()) }
                        button { class: "btn-secondary", "data-testid": "inc-mitigated",
                            onclick: move |_| send(serde_json::json!({ "version": v, "mitigated_at": Utc::now(), "mitigation": mitigation(), "status": "Mitigated" }), "Made safe"),
                            "Made safe now"
                        }
                        input { class: "field sm:col-span-2", "data-testid": "inc-handover", placeholder: "Turnover notes (what is still outstanding)", value: "{handover}", oninput: move |e| handover.set(e.value()) }
                        button { class: "btn-primary", "data-testid": "inc-close",
                            onclick: move |_| send(serde_json::json!({ "version": v, "closed_at": Utc::now(), "handover_notes": handover(), "status": "Closed" }), "Closed"),
                            "Close"
                        }
                    }
                    if i.issue_id.is_none() && (app.can(Permission::ManageIssues) || app.can(Permission::EncodeInspections)) {
                        div { class: "flex justify-end",
                            button { class: "btn-ghost", "data-testid": "inc-concern",
                                onclick: move |_| async move {
                                    match api::post::<_, IncidentFull>(&format!("/maintenance/incidents/{id}/concern"), &serde_json::json!({})).await {
                                        Ok(_) => { app.success("Concern opened for the repair"); epoch += 1; }
                                        Err(e) => app.error(e.message()),
                                    }
                                },
                                "Open a concern for the repair"
                            }
                        }
                    }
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

#[component]
fn TurnoverTab() -> Element {
    let app = use_app();
    let mut reload = use_signal(|| 0u32);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<Turnover>>("/maintenance/turnovers").await.unwrap_or_default()
    });
    let roster = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<serde_json::Value>("/maintenance/duty/roster").await.ok()
    });
    let mut outgoing = use_signal(String::new);
    let mut incoming = use_signal(String::new);
    let mut unresolved = use_signal(String::new);
    let mut restricted = use_signal(String::new);
    let mut pending = use_signal(String::new);
    let mut responsible = use_signal(String::new);
    let me = app.current_user.read().as_ref().map(|u| u.id);
    let save = move |_| async move {
        let body = serde_json::json!({
            "outgoing_name": outgoing(), "incoming_name": incoming(), "unresolved": unresolved(), "restricted_areas": restricted(),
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
                    input { class: "field", "data-testid": "to-incoming", placeholder: "Incoming duty", value: "{incoming}", oninput: move |e| incoming.set(e.value()) }
                    textarea { class: "field sm:col-span-2", rows: "2", placeholder: "Unresolved issues", value: "{unresolved}", oninput: move |e| unresolved.set(e.value()) }
                    input { class: "field", placeholder: "Restricted areas", value: "{restricted}", oninput: move |e| restricted.set(e.value()) }
                    input { class: "field", placeholder: "Pending actions", value: "{pending}", oninput: move |e| pending.set(e.value()) }
                    input { class: "field sm:col-span-2", placeholder: "Responsible person", value: "{responsible}", oninput: move |e| responsible.set(e.value()) }
                }
                p { class: "text-xs text-muted", "Every incident still open is listed on the turnover automatically. The incoming duty acknowledges it under their own account." }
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
                            li { key: "{t.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "to-row",
                                span { class: "tabular", "{t.duty_date}" }
                                span { class: "flex-1", "{t.outgoing_name} \u{2192} {t.incoming_name} \u{b7} {t.open_incidents.len()} open incident(s)" }
                                if let Some(at) = t.acknowledged_at {
                                    span { class: "text-muted", "Acknowledged " {crate::util::day_time(at)} }
                                } else if app.can(Permission::ManageIncidents) && t.created_by != me {
                                    button { class: "btn-secondary text-sm", "data-testid": "to-ack", onclick: { let id = t.id; move |_| async move {
                                        match api::post::<_, Turnover>(&format!("/maintenance/turnovers/{id}/acknowledge"), &serde_json::json!({})).await {
                                            Ok(_) => { app.success("Acknowledged"); reload += 1; }
                                            Err(e) => app.error(e.message()),
                                        }
                                    } }, "Acknowledge" }
                                } else {
                                    span { class: "text-amber-600", "Waiting for the incoming duty" }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

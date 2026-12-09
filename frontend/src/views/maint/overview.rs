//! Phase 6: Alerts & reports. Live maintenance counts (last seven days),
//! alerts (acknowledge, or snooze with a reason), and the frozen reports:
//! 06:00 night turnover, 18:00 daily, weekly and monthly, each with its
//! revision, approval, confidentiality, print and CSV.

use chrono::{Duration, Local, Utc};
use dioxus::prelude::*;
use shared::maint_alerts::*;
use shared::Permission;

use super::{esc, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Spinner};
use crate::state::use_app;

#[component]
pub fn AlertsReportsPage() -> Element {
    rsx! { MaintGate { AlertsReportsView {} } }
}

fn snapshot_html(s: &ReportSnapshot) -> String {
    let body: String = s.stats.rows().into_iter().map(|(k, v)| format!("<tr><td class=k>{}</td><td>{}</td></tr>", esc(k), esc(&v))).collect();
    let notes: String = KPI_NOTES.iter().map(|(k, v)| format!("<p class=note><b>{}:</b> {}</p>", esc(k), esc(v))).collect();
    let approved = s.approved_at.map(|t| crate::util::day_time(t)).unwrap_or_else(|| "Not yet approved".into());
    let period = format!("{} to {}", s.period_start, s.period_end.map(|d| d.to_string()).unwrap_or_default());
    let revision = if s.revision_reason.is_empty() { s.revision.to_string() } else { format!("{} ({})", s.revision, esc(&s.revision_reason)) };
    let risk = if s.stats.critical_risk() { "<p class=note style='font-size:11pt;border:2px solid #000;padding:4px'><b>CRITICAL RISK:</b> an open P1 concern or an escalated alert. It outweighs any favourable figure below.</p>" } else { "" };
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>Maintenance report {key}</title><style>{PRINT_CSS}</style></head><body><div class=page>\
         <div class=head><div><div class=code>Maintenance report \u{b7} {kind} \u{b7} {conf}</div><h1>{key}</h1></div><div class=serial>Rev. {rev}</div></div>\
         <table class=meta><tr><td class=k>Period</td><td>{period}</td><td class=k>Taken</td><td>{taken}</td></tr>\
         <tr><td class=k>Revision</td><td>{revision}</td><td class=k>Approved</td><td>{approved}</td></tr></table>\
         {risk}<table class=meta>{body}</table>{notes}\
         <p class=note>Counts are frozen when the report is taken. Later data appears in a new revision, never by rewriting this one.</p>\
         <div class=foot><span>{conf}</span><span>Pahina 1 ng 1</span></div></div></body></html>",
        key = esc(&s.period_key),
        kind = s.kind.label(),
        conf = esc(&s.confidentiality),
        rev = s.revision,
        taken = crate::util::day_time(s.taken_at),
    )
}

/// Which page opens an alert's record directly (the rest open their list).
fn record_page(rule: AlertRule, link: &str) -> Option<&'static str> {
    match rule {
        AlertRule::UnacknowledgedConcern | AlertRule::OverdueConcern => Some("concerns"),
        AlertRule::StaleWork | AlertRule::UnverifiedWork | AlertRule::AwaitingMaterials | AlertRule::OverdueWorkOrder => Some("work-orders"),
        AlertRule::OpenIncident => Some("emergency"),
        AlertRule::ServiceDue | AlertRule::CertificateDue => Some("equipment"),
        AlertRule::Recurrence if link.contains("work-orders") => Some("work-orders"),
        AlertRule::Recurrence => Some("equipment"),
        _ => None,
    }
}

#[component]
fn AlertsReportsView() -> Element {
    let app = use_app();
    let nav = use_navigator();
    let mut reload = use_signal(|| 0u32);
    let mut preview = use_signal(|| None::<String>);
    let mut reason = use_signal(String::new);
    let mut snap_kind = use_signal(|| SnapshotKind::Weekly);
    let mut snap_day = use_signal(|| Local::now().date_naive().to_string());
    let mut snap_reason = use_signal(String::new);
    let stats = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<MaintStats>("/maintenance/dashboard").await.ok()
    });
    // The figures' boxes before they arrive (with the incident row when it will be
    // there), so the alerts below don't jump down when the figures come in.
    let incidents = super::can_see_incidents(app).then_some(0);
    let pending = MaintStats { incidents_open: incidents, incidents_in_period: incidents, ..Default::default() };
    let alerts = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<MaintAlert>>("/maintenance/alerts").await.ok()
    });
    // Estate-wide reports are for the office: the server refuses zone-scoped roles (Site Monitor, Office Staff).
    let office = app.current_user.read().as_ref().is_some_and(|u| !u.role.zone_scoped()) && app.can(Permission::ViewMaintenance);
    let me = app.current_user.read().as_ref().map(|u| u.id);
    let snapshots = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        if office { api::get::<Vec<ReportSnapshot>>("/maintenance/snapshots").await.unwrap_or_default() } else { vec![] }
    });
    let check = move |_| async move {
        match api::post::<_, serde_json::Value>("/maintenance/alerts/sweep", &serde_json::json!({})).await {
            Ok(v) => {
                app.success(v["summary"].as_str().unwrap_or("Checked").to_string());
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let take = move |_| async move {
        let body = serde_json::json!({ "kind": snap_kind(), "day": snap_day(), "reason": snap_reason() });
        match api::post::<_, ReportSnapshot>("/maintenance/snapshots", &body).await {
            Ok(s) => {
                app.success(format!("Report {} saved (revision {})", s.period_key, s.revision));
                snap_reason.set(String::new());
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let now = Utc::now();
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Alerts & reports" }
                p { class: "text-[15px] text-muted", "What needs attention now, and the reports frozen at 06:00 (the night), 18:00 (the day), Monday 07:00 (the prior week) and the 1st at 08:00 (the prior month). Alerts escalate from their original age until acknowledged; emergencies still go through the duty and security chain." }
            }
            section { class: "card p-4 space-y-3",
                p { class: "font-semibold", "Last seven days" }
                match stats().flatten() {
                    None => rsx! {
                        div { class: "grid sm:grid-cols-3 gap-2 text-sm", "aria-busy": "true",
                            for (k, _) in pending.rows() {
                                div { key: "{k}", class: "rounded-md border border-line p-2",
                                    p { class: "text-xs text-muted", "{k}" }
                                    p { class: "font-semibold tabular text-muted", "\u{2026}" }
                                }
                            }
                        }
                    },
                    Some(s) => rsx! {
                        if s.critical_risk() {
                            p { class: "rounded-md border-2 critical-note font-semibold px-3 py-2 text-sm", "data-testid": "mx-critical",
                                "Critical risk: an open P1 concern or an escalated alert. It outweighs any favourable figure below."
                            }
                        }
                        div { class: "grid sm:grid-cols-3 gap-2 text-sm", "data-testid": "mx-stats",
                            for (k, v) in s.rows() {
                                div { key: "{k}", class: "rounded-md border border-line p-2",
                                    p { class: "text-xs text-muted", "{k}" }
                                    p { class: "font-semibold tabular", "{v}" }
                                }
                            }
                        }
                    },
                }
                details { class: "text-xs text-muted",
                    summary { class: "cursor-pointer", "How the figures are worked out" }
                    for (k, v) in KPI_NOTES {
                        p { key: "{k}", class: "mt-1", b { "{k}: " } "{v}" }
                    }
                }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-center gap-2",
                    p { class: "font-semibold flex-1", "Alerts" }
                    input { class: "field min-w-[14rem]", "data-testid": "al-reason", placeholder: "Reason to snooze", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                    if office {
                        button { class: "btn-secondary", "data-testid": "al-check", onclick: check, "Check now" }
                    }
                }
                match alerts().flatten() {
                    None => rsx! { Spinner {} },
                    Some(list) if list.is_empty() => rsx! { EmptyState { icon: "check", title: "Nothing needs attention", body: "Alerts appear here when something is missed, overdue or unverified." } },
                    Some(list) => rsx! {
                        ul { class: "divide-y divide-line text-sm", "data-testid": "alerts",
                            for a in list {
                                li { key: "{a.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "al-row", "data-rule": "{a.rule:?}",
                                    span { class: if a.priority.as_str() == "P1" { "pill text-xs text-danger" } else { "pill text-xs" }, "{a.priority.as_str()}" }
                                    if a.escalation_level > 0 && a.acknowledged_at.is_none() { span { class: "pill text-xs text-danger", "data-testid": "al-escalated", "Escalated \u{d7}{a.escalation_level}" } }
                                    span { class: "flex-1", "{a.title}" span { class: "block text-xs text-muted", "{a.rule.label()} \u{b7} since " {crate::util::day_time(a.first_seen_at)} } }
                                    if let Some(u) = a.snoozed_until.filter(|u| *u > now) {
                                        span { class: "text-xs text-muted", "Snoozed until " {crate::util::day_time(u)} ": {a.snooze_reason}" }
                                    } else if a.acknowledged_at.is_some() {
                                        span { class: "text-xs text-muted", "Acknowledged" }
                                    } else if a.priority.as_str() != "P1" || app.can(if matches!(a.rule, AlertRule::OpenIncident | AlertRule::VacantDuty) { Permission::ManageIncidents } else { Permission::ManageIssues }) {
                                        button { class: "btn-ghost text-sm", "data-testid": "al-ack", onclick: { let id = a.id; move |_| async move {
                                            match api::post::<_, MaintAlert>(&format!("/maintenance/alerts/{id}/ack"), &serde_json::json!({})).await {
                                                Ok(_) => { app.success("Acknowledged"); reload += 1; }
                                                Err(e) => app.error(e.message()),
                                            }
                                        } }, "Acknowledge" }
                                    } else {
                                        span { class: "text-xs text-muted", "Waiting for an authorized responder" }
                                    }
                                    if a.priority.as_str() != "P1" && a.snoozed_until.is_none_or(|u| u <= now) {
                                        button { class: "btn-ghost text-sm", "data-testid": "al-snooze", onclick: { let id = a.id; move |_| async move {
                                            let body = serde_json::json!({ "until": Utc::now() + Duration::hours(24), "reason": reason() });
                                            match api::post::<_, MaintAlert>(&format!("/maintenance/alerts/{id}/snooze"), &body).await {
                                                Ok(_) => { app.success("Snoozed for a day"); reason.set(String::new()); reload += 1; }
                                                Err(e) => app.error(e.message()),
                                            }
                                        } }, "Snooze a day" }
                                    }
                                    if !a.link.is_empty() {
                                        button { class: "btn-ghost text-sm", "data-testid": "al-open",
                                            onclick: { let (rule, record, link) = (a.rule, a.record_id, a.link.clone()); move |_| {
                                                *super::OPEN_RECORD.write() = record_page(rule, &link).map(|p| (p, record));
                                                nav.push(link.clone());
                                            } },
                                            "Open"
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            if office {
                section { class: "card p-4 space-y-3",
                    p { class: "font-semibold", "Reports" }
                    div { class: "flex flex-wrap items-end gap-2", "data-testid": "snap-form",
                        select { class: "field", "data-testid": "snap-kind", "aria-label": "Report",
                            onchange: move |e| if let Some(k) = SnapshotKind::ALL.into_iter().find(|k| format!("{k:?}") == e.value()) { snap_kind.set(k) },
                            for k in SnapshotKind::ALL { option { key: "{k:?}", value: "{k:?}", selected: snap_kind() == k, "{k.label()}" } }
                        }
                        input { class: "field", r#type: "date", "aria-label": "Day it runs", value: "{snap_day}", oninput: move |e| snap_day.set(e.value()) }
                        input { class: "field flex-1 min-w-[14rem]", "data-testid": "snap-reason", placeholder: "Reason (needed to take a revision of a report already taken)", value: "{snap_reason}", oninput: move |e| snap_reason.set(e.value()) }
                        button { class: "btn-secondary", "data-testid": "snap-take", onclick: take, "Take report" }
                    }
                    p { class: "text-xs text-muted", "Reports are taken automatically on time (or late after a restart). Take one here for a missed day, or as a revision when late data changes a period already reported." }
                    match snapshots() {
                        None => rsx! { Spinner {} },
                        Some(list) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No reports yet." } },
                        Some(list) => rsx! {
                            ul { class: "divide-y divide-line text-sm", "data-testid": "snapshots",
                                for s in list {
                                    li { key: "{s.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "snap-row", "data-kind": "{s.kind:?}",
                                        span { class: "flex-1",
                                            "{s.kind.label()} \u{b7} {s.period_key} \u{b7} rev. {s.revision}"
                                            span { class: "block text-xs text-muted",
                                                "Taken " {crate::util::day_time(s.taken_at)}
                                                if !s.revision_reason.is_empty() { " \u{b7} {s.revision_reason}" }
                                                " \u{b7} " {if s.approved_at.is_some() { "Approved" } else { "Not yet approved" }}
                                            }
                                        }
                                        if s.approved_at.is_none() && s.taken_by != me {
                                            button { class: "btn-ghost text-sm", "data-testid": "snap-approve", onclick: { let id = s.id; move |_| async move {
                                                match api::post::<_, ReportSnapshot>(&format!("/maintenance/snapshots/{id}/approve"), &serde_json::json!({})).await {
                                                    Ok(_) => { app.success("Report approved"); reload += 1; }
                                                    Err(e) => app.error(e.message()),
                                                }
                                            } }, "Approve" }
                                        }
                                        a { class: "btn-ghost text-sm", "data-testid": "snap-csv", href: "/api/maintenance/snapshots/{s.id}/csv", download: "", "CSV" }
                                        button { class: "btn-ghost text-sm", "data-testid": "snap-print", onclick: { let html = snapshot_html(&s); move |_| preview.set(Some(html.clone())) }, "Print" }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
        }
    }
}

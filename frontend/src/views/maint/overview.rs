//! Phase 6: Alerts & reports. Live maintenance counts, alerts (acknowledge or
//! snooze with a reason), and the frozen 06:00/18:00/weekly/monthly snapshots.

use chrono::{Duration, Utc};
use dioxus::prelude::*;
use shared::maint_alerts::*;
use shared::{Permission, UserRole};

use super::{esc, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Spinner};
use crate::state::use_app;

#[component]
pub fn AlertsReportsPage() -> Element {
    rsx! { MaintGate { AlertsReportsView {} } }
}

fn rows(s: &MaintStats) -> Vec<(&'static str, String)> {
    vec![
        ("Open concerns (P1 / P2 / P3 / P4)", format!("{} / {} / {} / {}", s.concerns_open[0], s.concerns_open[1], s.concerns_open[2], s.concerns_open[3])),
        ("Concerns past target date", s.concerns_overdue.to_string()),
        ("Concerns closed in period", s.concerns_closed_in_period.to_string()),
        ("Open work orders", s.work_open.to_string()),
        ("Waiting for verification", s.work_awaiting_verification.to_string()),
        ("Work orders closed in period", s.work_closed_in_period.to_string()),
        ("Inspections due / encoded / missed", format!("{} / {} / {}", s.inspections_due, s.inspections_encoded, s.inspections_missed)),
        ("Preventive tasks due / done / missed", format!("{} / {} / {}", s.pm_due, s.pm_done_in_period, s.pm_missed)),
        ("Incidents open / in period", format!("{} / {}", s.incidents_open, s.incidents_in_period)),
        ("Readings outside limits in period", s.readings_out_of_limit_in_period.to_string()),
        ("Equipment out of service", s.equipment_out_of_service.to_string()),
        ("Live alerts / escalated", format!("{} / {}", s.alerts_live, s.alerts_escalated)),
    ]
}

fn snapshot_html(s: &ReportSnapshot) -> String {
    let body: String = rows(&s.stats).into_iter().map(|(k, v)| format!("<tr><td class=k>{}</td><td>{}</td></tr>", esc(k), esc(&v))).collect();
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>Maintenance report {key}</title><style>{PRINT_CSS}</style></head><body><div class=page>\
         <div class=head><div><div class=code>Maintenance report \u{b7} {kind}</div><h1>{key}</h1></div><div class=serial>from {start}</div></div>\
         <p class=note>Frozen {taken}. Counts are estate-wide and do not change after the snapshot.</p><table class=meta>{body}</table></div></body></html>",
        key = esc(&s.period_key),
        kind = s.kind.label(),
        start = s.period_start,
        taken = crate::util::day_time(s.taken_at),
    )
}

#[component]
fn AlertsReportsView() -> Element {
    let app = use_app();
    let mut reload = use_signal(|| 0u32);
    let mut preview = use_signal(|| None::<String>);
    let mut reason = use_signal(String::new);
    let stats = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<MaintStats>("/maintenance/dashboard").await.ok()
    });
    let alerts = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<MaintAlert>>("/maintenance/alerts").await.ok()
    });
    let office = app.current_user.read().as_ref().is_some_and(|u| u.role != UserRole::SiteMonitor) && app.can(Permission::ViewMaintenance);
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
    let take = move |kind: SnapshotKind| async move {
        match api::post::<_, ReportSnapshot>("/maintenance/snapshots", &serde_json::json!({ "kind": kind })).await {
            Ok(s) => {
                app.success(format!("Snapshot {} saved", s.period_key));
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
                p { class: "text-[15px] text-muted", "What needs attention now, and the counts frozen at 06:00, 18:00, weekly and monthly. Alerts escalate from their original age until acknowledged; emergencies still go through the duty and security chain." }
            }
            section { class: "card p-4 space-y-3",
                p { class: "font-semibold", "Today" }
                match stats().flatten() {
                    None => rsx! { Spinner {} },
                    Some(s) => rsx! {
                        div { class: "grid sm:grid-cols-3 gap-2 text-sm", "data-testid": "mx-stats",
                            for (k, v) in rows(&s) {
                                div { key: "{k}", class: "rounded-md border border-line p-2",
                                    p { class: "text-xs text-muted", "{k}" }
                                    p { class: "font-semibold tabular", "{v}" }
                                }
                            }
                        }
                    },
                }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-center gap-2",
                    p { class: "font-semibold flex-1", "Alerts" }
                    input { class: "field min-w-[14rem]", "data-testid": "al-reason", placeholder: "Reason to snooze", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                    button { class: "btn-secondary", "data-testid": "al-check", onclick: check, "Check now" }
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
                                    } else {
                                        button { class: "btn-ghost text-sm", "data-testid": "al-ack", onclick: { let id = a.id; move |_| async move {
                                            match api::post::<_, MaintAlert>(&format!("/maintenance/alerts/{id}/ack"), &serde_json::json!({})).await {
                                                Ok(_) => { app.success("Acknowledged"); reload += 1; }
                                                Err(e) => app.error(e.message()),
                                            }
                                        } }, "Acknowledge" }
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
                                        Link { class: "btn-ghost text-sm", to: a.link.clone(), "Open" }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            if office {
                section { class: "card p-4 space-y-3",
                    div { class: "flex flex-wrap items-center gap-2",
                        p { class: "font-semibold flex-1", "Report snapshots" }
                        for k in [SnapshotKind::Morning, SnapshotKind::Evening, SnapshotKind::Weekly, SnapshotKind::Monthly] {
                            button { key: "{k:?}", class: "btn-ghost text-sm", "data-testid": "snap-take-{k:?}", onclick: move |_| take(k), "Take {k.label()}" }
                        }
                    }
                    match snapshots() {
                        None => rsx! { Spinner {} },
                        Some(list) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "Snapshots are taken automatically at 06:00 and 18:00, weekly on Mondays and monthly on the 1st." } },
                        Some(list) => rsx! {
                            ul { class: "divide-y divide-line text-sm", "data-testid": "snapshots",
                                for s in list {
                                    li { key: "{s.id}", class: "py-2 flex items-center gap-2", "data-testid": "snap-row",
                                        span { class: "flex-1", "{s.kind.label()} \u{b7} {s.period_key}" span { class: "block text-xs text-muted", "Taken " {crate::util::day_time(s.taken_at)} } }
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


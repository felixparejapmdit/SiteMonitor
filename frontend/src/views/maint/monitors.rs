//! Monitor assignments: who inspects which zone, from when to when. Coverage
//! for any day shows gaps (no primary monitor) and overlaps at a glance.

use chrono::{Local, NaiveDate};
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::*;
use uuid::Uuid;

use super::{worker_name, zone_choices, MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

#[component]
pub fn MonitorsPage() -> Element {
    rsx! { MaintGate { MonitorsView {} } }
}

#[component]
fn MonitorsView() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let mut day = use_signal(|| Local::now().date_naive());
    let mut reload = use_signal(|| 0u32);
    let coverage = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<CoverageRow>>(&format!("/maintenance/coverage?on={}", day())).await.ok()
    });
    let history = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<MonitorAssignment>>("/maintenance/monitors").await.ok()
    });
    let can_assign = app.can(Permission::AssignMonitors);
    let mut adding = use_signal(|| false);
    let mut ending = use_signal(|| None::<MonitorAssignment>);
    let flat = app.flat_areas();
    let label = |id: Uuid| crate::util::area_path_label(&flat, id);
    let rows = coverage().flatten();
    let gaps = rows.as_ref().map(|r| r.iter().filter(|c| c.gap).count()).unwrap_or(0);
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Monitor assignments" }
                p { class: "text-[15px] text-muted", "Who inspects each zone and sub-zone. Monitors work on paper; this is the office record, kept with its dates." }
            }
            section { class: "card p-4 space-y-3",
                div { class: "flex flex-wrap items-end gap-3",
                    div {
                        label { class: "label", r#for: "coverage-day", "Coverage on" }
                        input { id: "coverage-day", r#type: "date", class: "field", "data-testid": "coverage-day", value: "{day()}",
                            oninput: move |e| if let Ok(d) = NaiveDate::parse_from_str(&e.value(), "%Y-%m-%d") { day.set(d) } }
                    }
                    p { class: "text-sm flex-1", "data-testid": "coverage-gaps",
                        if gaps == 0 { "Every zone has a monitor that day." } else { "{gaps} without a primary monitor that day." }
                    }
                    if can_assign {
                        button { class: "btn-primary", "data-testid": "monitor-add", onclick: move |_| adding.set(true), Icon { name: "plus" } "Assign monitor" }
                    }
                }
                match rows {
                    None => rsx! { Spinner {} },
                    Some(list) if list.is_empty() => rsx! { EmptyState { icon: "map", title: "No zones yet", body: "Draw zones in Map Studio first." } },
                    Some(list) => rsx! {
                        div { class: "overflow-x-auto",
                            table { class: "w-full text-sm", "data-testid": "coverage",
                                thead { tr { class: "text-left text-muted",
                                    th { class: "py-2 pr-3", "Zone" } th { class: "py-2 pr-3", "Primary monitor" } th { class: "py-2 pr-3", "Backup" } th { class: "py-2", "Status" }
                                } }
                                tbody { class: "divide-y divide-line",
                                    for c in list {
                                        tr { key: "{c.area_id}", "data-testid": "coverage-row", "data-gap": "{c.gap}",
                                            td { class: "py-2 pr-3", style: "padding-left: {c.depth * 16}px", "{c.area_label}" }
                                            td { class: "py-2 pr-3",
                                                match &c.primary {
                                                    Some(m) => rsx! { span { class: "font-medium", {worker_name(&people, Some(m.worker_id))} } span { class: "text-muted", " \u{b7} {m.role.label()}" } },
                                                    None => rsx! { span { class: "text-muted", "\u{2014}" } },
                                                }
                                            }
                                            td { class: "py-2 pr-3", {c.backups.iter().map(|b| worker_name(&people, Some(b.worker_id))).collect::<Vec<_>>().join(", ")} }
                                            td { class: "py-2",
                                                if c.overlap { span { class: "pill text-xs", "Overlap" } }
                                                else if c.gap { span { class: "pill text-xs text-danger", "Gap" } }
                                                else { span { class: "pill text-xs", "Covered" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            section { class: "card p-4 space-y-3",
                p { class: "font-semibold", "History" }
                match history().flatten() {
                    None => rsx! { Spinner {} },
                    Some(list) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No monitors assigned yet." } },
                    Some(list) => rsx! {
                        div { class: "overflow-x-auto",
                            table { class: "w-full text-sm", "data-testid": "monitor-history",
                                thead { tr { class: "text-left text-muted",
                                    th { class: "py-2 pr-3", "Zone" } th { class: "py-2 pr-3", "Monitor" } th { class: "py-2 pr-3", "Role" }
                                    th { class: "py-2 pr-3", "From" } th { class: "py-2 pr-3", "To" } th { class: "py-2 pr-3", "Coverage" } th { class: "py-2" }
                                } }
                                tbody { class: "divide-y divide-line",
                                    for m in list {
                                        tr { key: "{m.id}", "data-testid": "monitor-row",
                                            td { class: "py-2 pr-3", {label(m.area_id)} }
                                            td { class: "py-2 pr-3", {worker_name(&people, Some(m.worker_id))} }
                                            td { class: "py-2 pr-3", "{m.role.label()}" }
                                            td { class: "py-2 pr-3 tabular", "{m.effective_from}" }
                                            td { class: "py-2 pr-3 tabular",
                                                {m.effective_to.map(|d| d.to_string()).unwrap_or_else(|| "open".into())}
                                                if !m.ended_reason.is_empty() { span { class: "block text-xs text-muted", "{m.ended_reason}" } }
                                            }
                                            td { class: "py-2 pr-3 text-muted", "{m.coverage}" }
                                            td { class: "py-2 text-right",
                                                if can_assign && m.ended_reason.is_empty() {
                                                    button { class: "btn-ghost text-sm", "data-testid": "monitor-end", onclick: { let m = m.clone(); move |_| ending.set(Some(m.clone())) }, "End" }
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
        }
        if adding() {
            AssignModal { on_close: move |saved: bool| { adding.set(false); if saved { reload += 1; } } }
        }
        if let Some(m) = ending() {
            EndModal { assignment: m, on_close: move |saved: bool| { ending.set(None); if saved { reload += 1; } } }
        }
    }
}

#[component]
fn AssignModal(on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let mut people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    people.sort_by(|a, b| a.name.cmp(&b.name));
    let zones = zone_choices(app);
    let mut area = use_signal(|| None::<Uuid>);
    let mut worker = use_signal(|| None::<Uuid>);
    let mut role = use_signal(|| MonitorRole::SubZoneMonitor);
    let mut from = use_signal(|| Local::now().date_naive().to_string());
    let mut to = use_signal(String::new);
    let mut cover = use_signal(String::new);
    let mut notes = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let save = move |_| async move {
        let (Some(a), Some(w)) = (area(), worker()) else {
            app.error("Pick the zone and the monitor.");
            return;
        };
        let Ok(start) = NaiveDate::parse_from_str(&from(), "%Y-%m-%d") else {
            app.error("Pick the start date.");
            return;
        };
        let end = NaiveDate::parse_from_str(&to(), "%Y-%m-%d").ok();
        busy.set(true);
        let body = serde_json::json!({
            "id": Uuid::nil(), "worker_id": w, "area_id": a, "role": role(), "effective_from": start, "effective_to": end,
            "coverage": cover(), "notes": notes()
        });
        match api::post::<_, MonitorAssignment>("/maintenance/monitors", &body).await {
            Ok(_) => {
                app.success("Monitor assigned");
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "Assign a monitor", on_close: move |_| on_close.call(false),
            div { class: "grid sm:grid-cols-2 gap-3", "data-testid": "monitor-form",
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "ma-area", "Zone or sub-zone" }
                    select { id: "ma-area", class: "field", "data-testid": "ma-area", onchange: move |e| area.set(uuid::Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Choose\u{2026}" }
                        for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                    }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "ma-worker", "Monitor (from Personnel)" }
                    select { id: "ma-worker", class: "field", "data-testid": "ma-worker", onchange: move |e| worker.set(uuid::Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Choose\u{2026}" }
                        for w in people { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "ma-role", "Role" }
                    select { id: "ma-role", class: "field", "data-testid": "ma-role",
                        onchange: move |e| role.set(MonitorRole::ALL.into_iter().find(|r| r.as_str() == e.value()).unwrap_or(MonitorRole::SubZoneMonitor)),
                        for r in MonitorRole::ALL { option { key: "{r.as_str()}", value: "{r.as_str()}", selected: role() == r, "{r.label()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "ma-coverage", "Coverage (days and hours)" }
                    input { id: "ma-coverage", class: "field", "data-testid": "ma-coverage", placeholder: "Mon\u{2013}Sat 07:00\u{2013}16:00", value: "{cover}", oninput: move |e| cover.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "ma-from", "From" }
                    input { id: "ma-from", r#type: "date", class: "field", "data-testid": "ma-from", value: "{from}", oninput: move |e| from.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "ma-to", "To (optional)" }
                    input { id: "ma-to", r#type: "date", class: "field", "data-testid": "ma-to", value: "{to}", oninput: move |e| to.set(e.value()) }
                }
                div { class: "sm:col-span-2",
                    label { class: "label", r#for: "ma-notes", "Notes" }
                    input { id: "ma-notes", class: "field", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                }
                div { class: "sm:col-span-2 flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "ma-save", disabled: busy(), onclick: save, "Assign" }
                }
            }
        }
    }
}

#[component]
fn EndModal(assignment: MonitorAssignment, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut date = use_signal(|| Local::now().date_naive().to_string());
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let id = assignment.id;
    let save = move |_| async move {
        busy.set(true);
        let body = serde_json::json!({ "effective_to": date(), "reason": reason() });
        match api::post::<_, MonitorAssignment>(&format!("/maintenance/monitors/{id}/end"), &body).await {
            Ok(_) => {
                app.success("Assignment ended; it stays in the history");
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "End this assignment", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "monitor-end-form",
                div {
                    label { class: "label", r#for: "me-date", "Last day" }
                    input { id: "me-date", r#type: "date", class: "field", "data-testid": "me-date", value: "{date}", oninput: move |e| date.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "me-reason", "Why it ends" }
                    input { id: "me-reason", class: "field", "data-testid": "me-reason", placeholder: "e.g. Reassigned to Zone 3", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "me-save", disabled: busy(), onclick: save, "End assignment" }
                }
            }
        }
    }
}

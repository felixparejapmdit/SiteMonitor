//! Construction → a project's schedule and controls (Phase 30 / B5), at `/construction/projects/:id/schedule`.
//! - Plan: the working calendar and holidays, each activity's duration, earliest start and waiting time, the
//!   links between activities, the critical path, the next three to start, and a bar chart (secondary view).
//!   The plan downloads as a CSV file, which is also the template for importing activities (B6).
//! - Baseline & changes: the Original baseline, variations (someone else approves), revised baselines.
//! - Quality: inspections (someone else decides) and deficiencies (someone else verifies the fix).
//! - Crew & equipment: who works on what, and equipment bookings (no double booking).
//! - Alerts: raised by the scheduler; acknowledged or resolved here.
//! The server decides every permission; the page hides what it would refuse. No design branching: tokens only.

use chrono::NaiveDate;
use dioxus::prelude::*;
use serde::Serialize;
use shared::construction::{ActivityMethod, ActivitySource, ImportPlanReply, ImportPlanRequest, PlanMapping, ProjectPlan, PLAN_FIELDS};
use shared::labels::Tone;
use shared::money::Qty;
use shared::schedule::*;
use shared::Permission;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{current_tab, EmptyState, PageTabs, Pill, ProgressBar, SkeletonPage};
use crate::services::sync::CONSTRUCTION_EPOCH;
use crate::state::{use_app, AppState, ToastTone};
use crate::Route;

pub const PAGE: &str = "construction-schedule";
pub const TABS: [&str; 5] = ["Plan", "Baseline & changes", "Quality", "Crew & equipment", "Alerts"];

fn failed(app: AppState, e: api::ApiFail) {
    if matches!(e, api::ApiFail::Server(409, _)) {
        *CONSTRUCTION_EPOCH.write() += 1;
    }
    app.toast(ToastTone::Error, "That didn't go through".to_string(), Some(e.message()));
}

/// Sends one change (POST, PUT or DELETE) and reloads the page when it lands.
fn send<B: Serialize + 'static>(app: AppState, method: &'static str, path: String, body: Option<B>, done: &'static str) {
    spawn(async move {
        let r = match (method, body) {
            ("PUT", Some(b)) => api::put::<_, serde_json::Value>(&path, &b).await.map(|_| ()),
            (_, Some(b)) => api::post::<_, serde_json::Value>(&path, &b).await.map(|_| ()),
            (m, None) => api::send_raw(m, &path, None).await.map(|_| ()),
        };
        match r {
            Ok(()) => {
                *CONSTRUCTION_EPOCH.write() += 1;
                app.toast(ToastTone::Success, done.to_string(), None);
            }
            Err(e) => failed(app, e),
        }
    });
}

// ------------------------------------------------------------------ plan file (CSV)

/// The plan as CSV: a byte order mark (so spreadsheets read UTF-8), the import's own headers, one line per
/// planned activity, every field formula-guarded (`shared::csv::cell`).
fn plan_csv(p: &ProjectPlan, durations: &[(String, Option<i32>)]) -> String {
    let line = |cells: Vec<String>| format!("{}\r\n", cells.iter().map(|c| shared::csv::cell(c)).collect::<Vec<_>>().join(","));
    let mut out = String::from("\u{feff}");
    out.push_str(&line(PLAN_FIELDS.iter().map(|(f, _)| f.to_string()).collect()));
    for ph in &p.phases {
        for a in ph.activities.iter().filter(|a| a.source == ActivitySource::Plan && !a.archived) {
            let planned = if a.method == ActivityMethod::Quantity { a.planned.format() } else { String::new() };
            let days = durations.iter().find(|d| d.0 == a.code).and_then(|d| d.1).map(|d| d.to_string()).unwrap_or_default();
            out.push_str(&line(vec![ph.phase_name.clone(), a.code.clone(), a.name.clone(), a.unit.clone(), planned, Qty(a.weight_e4).format(), format!("{:?}", a.method), days]));
        }
    }
    out
}

/// The column each field is in, guessed from the file's header (one entry per `PLAN_FIELDS`).
fn guess(header: &[String]) -> Vec<Option<usize>> {
    PLAN_FIELDS.iter().map(|(_, names)| header.iter().position(|h| names.contains(&h.trim().to_lowercase().as_str()))).collect()
}

/// The mapping once every required field (all but Method and Duration) has a column.
fn to_mapping(m: &[Option<usize>]) -> Option<PlanMapping> {
    let at = |i: usize| m.get(i).copied().flatten();
    Some(PlanMapping { phase: at(0)?, code: at(1)?, name: at(2)?, unit: at(3)?, planned: at(4)?, weight: at(5)?, method: at(6), duration: at(7) })
}

/// Download the plan; import activities from a CSV file: map the columns, check the file (nothing is saved),
/// then import every row or, while any row has a problem, none. The import carries one idempotency key per
/// file, so a repeated click or a lost reply saves it once.
#[component]
fn PlanCsvCard(id: Uuid, title: String, durations: Vec<(String, Option<i32>)>, plans: bool) -> Element {
    let app = use_app();
    let mut file = use_signal(|| None::<(String, Vec<String>)>);
    let mut mapping = use_signal(Vec::<Option<usize>>::new);
    let mut checked = use_signal(|| None::<ImportPlanReply>);
    let mut key = use_signal(|| crate::views::construction_daily::event_id().to_string());
    let mut busy = use_signal(|| false);
    let download = move |_| {
        let (title, durations) = (title.clone(), durations.clone());
        spawn(async move {
            match api::get::<ProjectPlan>(&format!("/construction/projects/{id}/activities")).await {
                Ok(p) => {
                    let name: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
                    crate::views::financial_purchases::download_text(&format!("{}-plan.csv", name.trim()), &plan_csv(&p, &durations)).await;
                }
                Err(e) => failed(app, e),
            }
        });
    };
    let pick = move |_| {
        let files = crate::views::financial_receipts::picked("plan-csv-input");
        spawn(async move {
            let Some(f) = files.into_iter().next() else { return };
            let Some(text) = wasm_bindgen_futures::JsFuture::from(f.text()).await.ok().and_then(|v| v.as_string()) else {
                return app.toast(ToastTone::Error, "Couldn't read that file", None);
            };
            match shared::csv::parse(&text) {
                Ok(rows) if rows.len() >= 2 => {
                    mapping.set(guess(&rows[0]));
                    file.set(Some((text, rows[0].clone())));
                    checked.set(None);
                    key.set(crate::views::construction_daily::event_id().to_string());
                }
                Ok(_) => app.toast(ToastTone::Error, "The file has no rows under its header", None),
                Err(e) => app.toast(ToastTone::Error, "Couldn't read that file", Some(e)),
            }
        });
    };
    let mut run = move |commit: bool| {
        let Some((text, _)) = file() else { return };
        let Some(m) = to_mapping(&mapping()) else {
            return app.toast(ToastTone::Error, "Choose a column for every field except Method and Duration", None);
        };
        busy.set(true);
        spawn(async move {
            let body = serde_json::to_value(ImportPlanRequest { csv: text, mapping: m, commit }).unwrap_or_default();
            let k = commit.then(|| key());
            let r = api::send_keyed("POST", &format!("/construction/projects/{id}/import"), Some(&body), k.as_deref()).await;
            busy.set(false);
            match r.and_then(|t| serde_json::from_str::<ImportPlanReply>(&t).map_err(|_| api::ApiFail::Server(0, "The server's answer couldn't be read.".into()))) {
                Ok(reply) if reply.committed => {
                    app.toast(ToastTone::Success, format!("Imported {} activities", reply.added), None);
                    file.set(None);
                    checked.set(None);
                    *CONSTRUCTION_EPOCH.write() += 1;
                }
                Ok(reply) => checked.set(Some(reply)),
                Err(e) => failed(app, e),
            }
        });
    };
    let ready = checked().filter(|r| r.rows.iter().all(|x| x.problem.is_none())).map(|r| r.rows.len());
    rsx! {
        div { class: "card p-4 space-y-3", "data-testid": "plan-csv",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                h2 { class: "font-semibold text-ink", "Plan file (CSV)" }
                div { class: "flex flex-wrap gap-2",
                    button { class: "btn-secondary h-9 px-3", "data-testid": "download-plan", onclick: download, "Download plan" }
                    if plans {
                        label { class: "btn-secondary h-9 px-3 inline-flex items-center cursor-pointer",
                            "Import activities\u{2026}"
                            input { id: "plan-csv-input", r#type: "file", accept: ".csv,text/csv", class: "sr-only", "data-testid": "plan-csv-input", onchange: pick }
                        }
                    }
                }
            }
            p { class: "hint", "The download is also the template: one row per activity, its phase by name, its weight in percent. An import adds new activities; a code already in the project is refused." }
            if let Some((_, header)) = file() {
                fieldset { class: "space-y-2",
                    legend { class: "label", "Which column holds each field" }
                    div { class: "grid gap-2 sm:grid-cols-2",
                        for (i, (field, _)) in PLAN_FIELDS.iter().enumerate() {
                            label { key: "{i}", class: "text-sm text-ink flex items-center gap-2",
                                span { class: "w-48 shrink-0", "{field}" }
                                select { class: "field h-8 flex-1 min-w-0", "data-testid": "map-{i}",
                                    onchange: move |e| {
                                        if let Some(slot) = mapping.write().get_mut(i) {
                                            *slot = e.value().parse().ok();
                                        }
                                        checked.set(None);
                                    },
                                    option { value: "", selected: mapping().get(i).copied().flatten().is_none(), if i >= 6 { "\u{2014} not in the file \u{2014}" } else { "\u{2014} choose a column \u{2014}" } }
                                    for (c, h) in header.iter().enumerate() {
                                        option { key: "{c}", value: "{c}", selected: mapping().get(i).copied().flatten() == Some(c), "{h}" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "flex flex-wrap gap-2",
                    button { class: "btn-secondary h-9 px-3", "data-testid": "check-import", disabled: busy(), onclick: move |_| run(false), "Check the file" }
                    if let Some(n) = ready {
                        button { class: "btn-primary h-9 px-3", "data-testid": "commit-import", disabled: busy(), onclick: move |_| run(true), "Import {n} activities" }
                    }
                    button { class: "btn-ghost h-9 px-3", onclick: move |_| { file.set(None); checked.set(None); }, "Cancel" }
                }
                if let Some(r) = checked() {
                    p { class: "text-sm text-ink", role: "status", "data-testid": "import-summary",
                        match r.rows.iter().filter(|x| x.problem.is_some()).count() {
                            0 => format!("All {} rows are ready to import.", r.rows.len()),
                            n => format!("{n} of {} rows need fixing. Nothing is imported until every row is ready.", r.rows.len()),
                        }
                    }
                    div { class: "overflow-x-auto max-h-80",
                        table { class: "w-full text-sm", "data-testid": "import-rows",
                            thead { tr { class: "text-left text-muted",
                                th { class: "p-2", "Row" }
                                th { class: "p-2", "Code" }
                                th { class: "p-2", "Name" }
                                th { class: "p-2", "Phase" }
                                th { class: "p-2", "Check" }
                            } }
                            tbody {
                                for x in r.rows.iter().take(300) {
                                    tr { key: "{x.row}", class: "border-t border-line",
                                        td { class: "p-2 tabular text-muted", "{x.row}" }
                                        td { class: "p-2 text-ink", "{x.code}" }
                                        td { class: "p-2 text-ink", "{x.name}" }
                                        td { class: "p-2 text-ink", "{x.phase}" }
                                        td { class: "p-2",
                                            match &x.problem {
                                                Some(p) => rsx! { span { class: "text-tag-red-text", "{p}" } },
                                                None => rsx! { span { class: "text-muted", "Ready" } },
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
}

fn day(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

fn health_tone(h: Health) -> Tone {
    match h {
        Health::Good => Tone::Green,
        Health::Watch => Tone::Amber,
        Health::Act => Tone::Red,
    }
}

fn severity_tone(s: AlertSeverity) -> Tone {
    match s {
        AlertSeverity::Info => Tone::Gray,
        AlertSeverity::Warning => Tone::Amber,
        AlertSeverity::Critical => Tone::Red,
    }
}

fn show(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|| "—".into())
}

#[component]
pub fn ScheduleView(id: Uuid) -> Element {
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        api::get::<ProjectSchedule>(&format!("/construction/projects/{id}/schedule")).await.map_err(|e| e.message())
    });
    let tab = current_tab(PAGE, &TABS);
    let read = data.read();
    let s = match &*read {
        None => return rsx! { SkeletonPage {} },
        Some(Err(e)) => return rsx! { EmptyState { icon: "alert", title: "The schedule didn't load", body: e.clone() } },
        Some(Ok(s)) => s.clone(),
    };
    let forecast = match (s.forecast.finish, s.forecast.conditional) {
        (Some(f), true) => format!("{} (indicative: {} verified days so far)", show(Some(f)), s.forecast.verified_days),
        (Some(f), false) => show(Some(f)),
        (None, _) => "—".into(),
    };
    rsx! {
        div { class: "space-y-4",
            nav { "aria-label": "Breadcrumb", class: "text-sm text-muted",
                Link { to: Route::ConstructionProjects {}, class: "hover:text-ink", "Projects" }
                " / {s.title}"
            }
            h1 { class: "text-xl font-semibold text-ink", "Schedule: {s.title}" }
            div { class: "grid gap-3 sm:grid-cols-2 lg:grid-cols-4",
                Fact { label: "Plan start", value: show(s.start) }
                Fact { label: "Plan finish", value: show(s.finish), testid: "plan-finish" }
                Fact { label: "Forecast finish", value: forecast, testid: "forecast-finish" }
                Fact { label: "Baseline finish", value: s.baseline.as_ref().map(|b| show(Some(b.finish))).unwrap_or_else(|| "No baseline yet".into()), testid: "baseline-finish" }
            }
            div { class: "card p-4 space-y-2",
                ProgressBar {
                    value: s.actual_percent,
                    planned: s.planned_percent,
                    label: match s.planned_percent { Some(p) => format!("{}% done, {p}% planned by today", s.actual_percent), None => format!("{}% done", s.actual_percent) },
                }
                div { class: "flex flex-wrap gap-2", "data-testid": "health",
                    for h in s.health.iter() {
                        span { title: "{h.detail}", Pill { tone: health_tone(h.level), text: format!("{}: {}", h.name, h.level.label()), dot: true } }
                    }
                }
            }
            if let Some(p) = &s.problem {
                div { class: "card p-3 text-sm text-ink", role: "alert", "{p}" }
            }
            PageTabs { page: PAGE, tabs: TABS.to_vec() }
            match tab {
                "Baseline & changes" => rsx! { BaselineTab { s: s.clone() } },
                "Quality" => rsx! { QualityTab { s: s.clone() } },
                "Crew & equipment" => rsx! { ResourcesTab { s: s.clone() } },
                "Alerts" => rsx! { AlertsTab { s: s.clone() } },
                _ => rsx! { PlanTab { s: s.clone() } },
            }
        }
    }
}

#[component]
fn Fact(label: &'static str, value: String, #[props(default)] testid: &'static str) -> Element {
    rsx! {
        div { class: "card p-3",
            div { class: "hint", "{label}" }
            div { class: "text-ink font-medium", "data-testid": "{testid}", "{value}" }
        }
    }
}

// ------------------------------------------------------------------ plan

#[component]
fn PlanTab(s: ProjectSchedule) -> Element {
    let app = use_app();
    let plans = app.can(Permission::ManageConstructionSchedule);
    rsx! {
        div { class: "space-y-4",
            CalendarCard { s: s.clone(), plans }
            PlanCsvCard { id: s.work_item_id, title: s.title.clone(), durations: s.activities.iter().map(|a| (a.code.clone(), a.duration_days)).collect::<Vec<_>>(), plans }
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Activities" }
                p { class: "hint", "Durations and waiting times count working days. An activity without a duration isn't scheduled yet." }
                div { class: "overflow-x-auto",
                    table { class: "w-full text-sm", "data-testid": "schedule-table",
                        thead { tr { class: "text-left text-muted",
                            th { class: "p-2", "Activity" }
                            th { class: "p-2", "Days" }
                            th { class: "p-2", "Not before" }
                            th { class: "p-2", "Wait" }
                            th { class: "p-2", "Start" }
                            th { class: "p-2", "Finish" }
                            th { class: "p-2", "Float" }
                            th { class: "p-2", "vs baseline" }
                            if plans { th { class: "p-2", span { class: "sr-only", "Save" } } }
                        } }
                        tbody {
                            for a in s.activities.iter() {
                                ActivityRow { key: "{a.id}-{a.version}", a: a.clone(), plans }
                            }
                        }
                    }
                }
            }
            div { class: "grid gap-4 lg:grid-cols-2",
                div { class: "card p-4 space-y-2",
                    h2 { class: "font-semibold text-ink", "Next to start" }
                    if s.next_three.is_empty() {
                        p { class: "hint", "Nothing is ready to start: schedule activities, or finish the ones they wait for." }
                    }
                    ol { class: "list-decimal pl-5 text-sm text-ink", "data-testid": "next-three",
                        for nid in s.next_three.iter() {
                            if let Some(a) = s.activities.iter().find(|a| a.id == *nid) {
                                li { "{a.code} {a.name}, from {show(a.dates.as_ref().map(|d| d.early_start))}" }
                            }
                        }
                    }
                }
                LinksCard { s: s.clone(), plans }
            }
            Gantt { s: s.clone() }
        }
    }
}

#[component]
fn CalendarCard(s: ProjectSchedule, plans: bool) -> Element {
    let app = use_app();
    let mut days = use_signal(|| s.calendar.weekdays);
    let mut h_day = use_signal(String::new);
    let mut h_name = use_signal(String::new);
    let mut estate = use_signal(|| false);
    let id = s.work_item_id;
    let version = s.calendar.version;
    rsx! {
        div { class: "card p-4 space-y-3",
            h2 { class: "font-semibold text-ink", "Working calendar" }
            if !s.calendar.saved {
                p { class: "hint", "Not saved yet: Monday to Saturday is assumed, and materials order-by dates stay in calendar days." }
            }
            fieldset { class: "flex flex-wrap gap-3", disabled: !plans,
                legend { class: "label", "Working days" }
                for (i, name) in WEEKDAY_NAMES.iter().enumerate() {
                    label { class: "inline-flex items-center gap-1 text-sm text-ink",
                        input {
                            r#type: "checkbox",
                            class: "accent-accent",
                            "data-testid": "weekday-{name}",
                            checked: days() & (1 << i) != 0,
                            onchange: move |e| days.set(if e.checked() { days() | (1 << i) } else { days() & !(1 << i) }),
                        }
                        "{name}"
                    }
                }
            }
            if plans {
                button {
                    class: "btn-secondary h-9 px-3",
                    "data-testid": "save-calendar",
                    onclick: move |_| send(app, "PUT", format!("/construction/projects/{id}/calendar"), Some(SaveCalendarRequest { weekdays: days(), version }), "Calendar saved"),
                    "Save calendar"
                }
            }
            h3 { class: "label", "Holidays" }
            if s.holidays.is_empty() { p { class: "hint", "No holidays." } }
            ul { class: "text-sm text-ink space-y-1",
                for h in s.holidays.iter() {
                    li { class: "flex items-center gap-2",
                        "{show(Some(h.day))}: {h.name}"
                        if h.estate_wide { Pill { tone: Tone::Gray, text: "Estate-wide" } }
                        if plans && !h.estate_wide {
                            {
                                let hid = h.id;
                                rsx! { button { class: "btn-ghost h-7 px-2", "aria-label": "Remove holiday {h.name}", onclick: move |_| send::<()>(app, "DELETE", format!("/construction/holidays/{hid}"), None, "Holiday removed"), "Remove" } }
                            }
                        }
                    }
                }
            }
            if plans {
                div { class: "flex flex-wrap items-end gap-2",
                    div { label { class: "label", r#for: "holiday-day", "Date" } input { id: "holiday-day", r#type: "date", class: "field h-9", value: "{h_day}", oninput: move |e| h_day.set(e.value()) } }
                    div { label { class: "label", r#for: "holiday-name", "Name" } input { id: "holiday-name", class: "field h-9", value: "{h_name}", oninput: move |e| h_name.set(e.value()) } }
                    if app.can(Permission::ManageProjects) {
                        label { class: "inline-flex items-center gap-1 text-sm text-ink h-9",
                            input { r#type: "checkbox", class: "accent-accent", checked: estate(), onchange: move |e| estate.set(e.checked()) }
                            "Estate-wide"
                        }
                    }
                    button {
                        class: "btn-secondary h-9 px-3",
                        onclick: move |_| {
                            let Some(d) = day(&h_day()) else { app.toast(ToastTone::Error, "Choose a date", None); return };
                            send(app, "POST", format!("/construction/projects/{id}/holidays"), Some(AddHolidayRequest { day: d, name: h_name(), estate_wide: estate() }), "Holiday added");
                            h_name.set(String::new());
                        },
                        "Add holiday"
                    }
                }
            }
        }
    }
}

#[component]
fn ActivityRow(a: ScheduledActivity, plans: bool) -> Element {
    let app = use_app();
    let mut dur = use_signal(|| a.duration_days.map(|d| d.to_string()).unwrap_or_default());
    let mut start = use_signal(|| a.planned_start.map(|d| d.to_string()).unwrap_or_default());
    let mut wait = use_signal(|| a.wait_days.to_string());
    let (aid, version, code) = (a.id, a.version, a.code.clone());
    let d = a.dates.clone();
    let variance = match a.variance_days {
        Some(v) if v > 0 => format!("{v} days late"),
        Some(v) if v < 0 => format!("{} days early", -v),
        Some(_) => "On baseline".into(),
        None => "—".into(),
    };
    let float = d.as_ref().map(|d| d.float_days.to_string()).unwrap_or_else(|| "—".into());
    rsx! {
        tr { class: "border-t border-line", "data-testid": "activity-{a.code}",
            td { class: "p-2 text-ink",
                div { class: "font-medium", "{a.code} {a.name}" }
                div { class: "hint", "{a.phase_name} · {a.percent}%" }
                if d.as_ref().is_some_and(|d| d.critical) { Pill { tone: Tone::Red, text: "Critical" } }
                if a.done { " " Pill { tone: Tone::Green, text: "Done" } }
            }
            td { class: "p-2", input { class: "field h-8 w-20", r#type: "number", min: "1", disabled: !plans, "aria-label": "{code} duration in working days", "data-testid": "duration-{code}", value: "{dur}", oninput: move |e| dur.set(e.value()) } }
            td { class: "p-2", input { class: "field h-8", r#type: "date", disabled: !plans, "aria-label": "{code} earliest start", "data-testid": "not-before-{code}", value: "{start}", oninput: move |e| start.set(e.value()) } }
            td { class: "p-2", input { class: "field h-8 w-16", r#type: "number", min: "0", disabled: !plans, "aria-label": "{code} waiting days", value: "{wait}", oninput: move |e| wait.set(e.value()) } }
            td { class: "p-2 text-ink", "data-testid": "start-{code}", "{show(d.as_ref().map(|d| d.early_start))}" }
            td { class: "p-2 text-ink", "data-testid": "finish-{code}", "{show(d.as_ref().map(|d| d.early_finish))}" }
            td { class: "p-2 text-ink", "data-testid": "float-{code}", "{float}" }
            td { class: "p-2 text-ink", "data-testid": "variance-{code}", "{variance}" }
            if plans {
                td { class: "p-2",
                    button {
                        class: "btn-secondary h-8 px-2",
                        "data-testid": "save-dates-{code}",
                        onclick: move |_| {
                            let duration_days = dur().trim().parse::<i32>().ok();
                            let planned_start = day(&start());
                            let wait_days = wait().trim().parse::<i32>().unwrap_or(0);
                            send(app, "PUT", format!("/construction/activities/{aid}/dates"), Some(ActivityDatesRequest { duration_days, planned_start, wait_days, version }), "Dates saved");
                        },
                        "Save"
                    }
                }
            }
        }
    }
}

#[component]
fn LinksCard(s: ProjectSchedule, plans: bool) -> Element {
    let app = use_app();
    let mut pred = use_signal(String::new);
    let mut succ = use_signal(String::new);
    let mut lag = use_signal(|| "0".to_string());
    let id = s.work_item_id;
    rsx! {
        div { class: "card p-4 space-y-2",
            h2 { class: "font-semibold text-ink", "Links" }
            p { class: "hint", "Finish to start: the second activity starts once the first finished, its waiting time passed and the lag." }
            if s.dependencies.is_empty() { p { class: "hint", "No links yet." } }
            ul { class: "text-sm text-ink space-y-1", "data-testid": "links",
                for l in s.dependencies.iter() {
                    li { class: "flex items-center gap-2",
                        "{l.succ_code} waits for {l.pred_code}"
                        if l.lag_days != 0 { " (lag {l.lag_days})" }
                        if plans {
                            {
                                let lid = l.id;
                                rsx! { button { class: "btn-ghost h-7 px-2", "aria-label": "Remove link {l.pred_code} to {l.succ_code}", onclick: move |_| send::<()>(app, "DELETE", format!("/construction/dependencies/{lid}"), None, "Link removed"), "Remove" } }
                            }
                        }
                    }
                }
            }
            if plans {
                div { class: "flex flex-wrap items-end gap-2",
                    div { label { class: "label", r#for: "link-pred", "First" }
                        select { id: "link-pred", class: "field h-9", "data-testid": "link-pred", onchange: move |e| pred.set(e.value()),
                            option { value: "", "Choose" }
                            for a in s.activities.iter() { option { value: "{a.id}", "{a.code}" } }
                        }
                    }
                    div { label { class: "label", r#for: "link-succ", "Then" }
                        select { id: "link-succ", class: "field h-9", "data-testid": "link-succ", onchange: move |e| succ.set(e.value()),
                            option { value: "", "Choose" }
                            for a in s.activities.iter() { option { value: "{a.id}", "{a.code}" } }
                        }
                    }
                    div { label { class: "label", r#for: "link-lag", "Lag" } input { id: "link-lag", class: "field h-9 w-20", r#type: "number", value: "{lag}", oninput: move |e| lag.set(e.value()) } }
                    button {
                        class: "btn-secondary h-9 px-3",
                        "data-testid": "add-link",
                        onclick: move |_| {
                            let (Ok(p), Ok(q)) = (Uuid::parse_str(&pred()), Uuid::parse_str(&succ())) else { app.toast(ToastTone::Error, "Choose both activities", None); return };
                            send(app, "POST", format!("/construction/projects/{id}/dependencies"), Some(AddDependencyRequest { pred_id: p, succ_id: q, lag_days: lag().trim().parse().unwrap_or(0) }), "Link added");
                        },
                        "Add link"
                    }
                }
            }
        }
    }
}

/// A bar per scheduled activity across the plan (secondary to the table, which carries the same dates,
/// so it is hidden from screen readers).
#[component]
fn Gantt(s: ProjectSchedule) -> Element {
    let (Some(start), Some(finish)) = (s.start, s.finish) else { return rsx! {} };
    let span = ((finish - start).num_days() + 1).max(1) as f64;
    let pos = move |d: NaiveDate| (((d - start).num_days() as f64) / span * 100.0).clamp(0.0, 100.0);
    let one = 100.0 / span;
    rsx! {
        div { class: "card p-4 space-y-2", "aria-hidden": "true",
            h2 { class: "font-semibold text-ink", "Bar chart" }
            div { class: "space-y-1",
                for a in s.activities.iter().filter(|a| a.dates.is_some()) {
                    {
                        let d = a.dates.clone().unwrap_or_else(|| unreachable!());
                        let left = pos(d.early_start);
                        let width = (pos(d.early_finish) - left + one).max(0.5);
                        let fill = if d.critical { "bg-accent" } else { "bg-accent-soft" };
                        let base = a.baseline_start.zip(a.baseline_finish).map(|(bs, bf)| (pos(bs), (pos(bf) - pos(bs) + one).max(0.5)));
                        rsx! {
                            div { class: "flex items-center gap-2",
                                div { class: "w-24 shrink-0 text-xs text-muted truncate", "{a.code}" }
                                div { class: "relative h-4 flex-1 bg-hover rounded",
                                    if let Some((bl, bw)) = base {
                                        div { class: "absolute bottom-0 h-1 bg-tag-gray-text rounded", style: "left: {bl}%; width: {bw}%" }
                                    }
                                    div { class: "absolute top-0 h-3 {fill} rounded", style: "left: {left}%; width: {width}%" }
                                }
                            }
                        }
                    }
                }
            }
            p { class: "hint", "Dark bars are on the critical path; the thin line under a bar is its baseline." }
        }
    }
}

// ------------------------------------------------------------------ baseline & changes

#[component]
fn BaselineTab(s: ProjectSchedule) -> Element {
    let app = use_app();
    let plans = app.can(Permission::ManageConstructionSchedule);
    let approves = app.can(Permission::ApproveVariations);
    let me = app.current_user.read().as_ref().map(|u| u.id);
    let id = s.work_item_id;
    let mut title = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut change_act = use_signal(String::new);
    let mut change_days = use_signal(String::new);
    let mut changes = use_signal(Vec::<VariationChange>::new);
    let code_of = |aid: Uuid| s.activities.iter().find(|a| a.id == aid).map(|a| a.code.clone()).unwrap_or_default();
    let listed: Vec<String> = changes.read().iter().map(|c| format!("{}: {} days", code_of(c.activity_id), c.duration_days.unwrap_or(0))).collect();
    rsx! {
        div { class: "space-y-4",
            div { class: "card p-4 space-y-2",
                h2 { class: "font-semibold text-ink", "Baselines" }
                if s.baselines.is_empty() {
                    p { class: "hint", "No baseline yet. Capture one once the plan is agreed; after that, only an approved variation revises it." }
                    if plans {
                        button { class: "btn-primary h-9 px-3", "data-testid": "capture-baseline", onclick: move |_| send::<()>(app, "POST", format!("/construction/projects/{id}/baseline"), None, "Baseline captured"), "Capture baseline" }
                    }
                }
                ul { class: "text-sm text-ink space-y-1", "data-testid": "baselines",
                    for b in s.baselines.iter() {
                        li {
                            Pill { tone: if b.kind == BaselineKind::Original { Tone::Blue } else { Tone::Gray }, text: format!("{:?}", b.kind) }
                            " finishes {show(Some(b.finish))}, by {b.captured_by_name}"
                            if let Some(v) = &b.variation_title { " (variation: {v})" }
                        }
                    }
                }
            }
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Variations" }
                if s.variations.is_empty() { p { class: "hint", "No variations." } }
                for v in s.variations.iter() {
                    VariationCard { key: "{v.id}", v: v.clone(), decide: approves && me != Some(v.requested_by) && v.state == VariationState::Requested }
                }
                if plans && s.baseline.is_some() {
                    div { class: "space-y-2 border-t border-line pt-3",
                        h3 { class: "label", "Request a variation" }
                        input { class: "field h-9 w-full", placeholder: "Title", "aria-label": "Variation title", "data-testid": "variation-title", value: "{title}", oninput: move |e| title.set(e.value()) }
                        textarea { class: "field w-full", placeholder: "Reason", "aria-label": "Variation reason", "data-testid": "variation-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                        div { class: "flex flex-wrap items-end gap-2",
                            select { class: "field h-9", "aria-label": "Activity to change", "data-testid": "variation-activity", onchange: move |e| change_act.set(e.value()),
                                option { value: "", "Activity" }
                                for a in s.activities.iter() { option { value: "{a.id}", "{a.code}" } }
                            }
                            input { class: "field h-9 w-28", r#type: "number", min: "1", placeholder: "New days", "aria-label": "New duration", "data-testid": "variation-days", value: "{change_days}", oninput: move |e| change_days.set(e.value()) }
                            button {
                                class: "btn-secondary h-9 px-3",
                                "data-testid": "variation-add-change",
                                onclick: move |_| {
                                    if let (Ok(a), Ok(d)) = (Uuid::parse_str(&change_act()), change_days().trim().parse::<i32>()) {
                                        changes.write().push(VariationChange { activity_id: a, duration_days: Some(d), planned_start: None });
                                        change_days.set(String::new());
                                    }
                                },
                                "Add change"
                            }
                        }
                        ul { class: "text-sm text-ink",
                            for c in listed.iter() { li { "{c}" } }
                        }
                        button {
                            class: "btn-primary h-9 px-3",
                            "data-testid": "request-variation",
                            onclick: move |_| {
                                send(app, "POST", format!("/construction/projects/{id}/variations"), Some(RequestVariation { title: title(), reason: reason(), changes: changes() }), "Variation requested");
                                title.set(String::new());
                                reason.set(String::new());
                                changes.set(vec![]);
                            },
                            "Request variation"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn VariationCard(v: Variation, decide: bool) -> Element {
    let app = use_app();
    let mut note = use_signal(String::new);
    let vid = v.id;
    let tone = match v.state {
        VariationState::Requested => Tone::Amber,
        VariationState::Approved => Tone::Green,
        VariationState::Rejected => Tone::Gray,
    };
    let who = format!("Requested by {}{}", v.requested_by_name, v.decided_by_name.as_ref().map(|n| format!(", decided by {n}")).unwrap_or_default());
    rsx! {
        div { class: "border border-line rounded p-3 space-y-1", "data-testid": "variation",
            div { class: "flex items-center gap-2",
                span { class: "font-medium text-ink", "{v.title}" }
                Pill { tone, text: format!("{:?}", v.state) }
            }
            p { class: "text-sm text-ink", "{v.reason}" }
            p { class: "hint", "{who}" }
            if !v.decision_note.is_empty() { p { class: "hint", "{v.decision_note}" } }
            if decide {
                div { class: "flex flex-wrap items-center gap-2",
                    input { class: "field h-9", placeholder: "Note (required to reject)", "aria-label": "Decision note", value: "{note}", oninput: move |e| note.set(e.value()) }
                    button { class: "btn-primary h-9 px-3", "data-testid": "approve-variation", onclick: move |_| send(app, "POST", format!("/construction/variations/{vid}/decide"), Some(DecideRequest { approve: true, note: note() }), "Variation approved"), "Approve" }
                    button { class: "btn-danger h-9 px-3", onclick: move |_| send(app, "POST", format!("/construction/variations/{vid}/decide"), Some(DecideRequest { approve: false, note: note() }), "Variation rejected"), "Reject" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ quality

#[component]
fn QualityTab(s: ProjectSchedule) -> Element {
    let app = use_app();
    let records = app.can(Permission::RecordDailyProgress);
    let verifies = app.can(Permission::VerifyAccomplishments);
    let me = app.current_user.read().as_ref().map(|u| u.id);
    let id = s.work_item_id;
    let mut i_title = use_signal(String::new);
    let mut i_act = use_signal(String::new);
    let mut d_text = use_signal(String::new);
    rsx! {
        div { class: "grid gap-4 lg:grid-cols-2",
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Inspections" }
                if s.inspections.is_empty() { p { class: "hint", "No inspections." } }
                for i in s.inspections.iter() {
                    InspectionCard { key: "{i.id}", i: i.clone(), decide: verifies && me != Some(i.requested_by) && i.state == InspectionState::Requested }
                }
                if records {
                    div { class: "flex flex-wrap items-end gap-2 border-t border-line pt-3",
                        input { class: "field h-9", placeholder: "What to inspect", "aria-label": "Inspection title", "data-testid": "inspection-title", value: "{i_title}", oninput: move |e| i_title.set(e.value()) }
                        select { class: "field h-9", "aria-label": "Activity inspected", onchange: move |e| i_act.set(e.value()),
                            option { value: "", "Whole project" }
                            for a in s.activities.iter() { option { value: "{a.id}", "{a.code}" } }
                        }
                        button {
                            class: "btn-secondary h-9 px-3",
                            "data-testid": "request-inspection",
                            onclick: move |_| {
                                send(app, "POST", format!("/construction/projects/{id}/inspections"), Some(RequestInspection { activity_id: Uuid::parse_str(&i_act()).ok(), title: i_title() }), "Inspection requested");
                                i_title.set(String::new());
                            },
                            "Request inspection"
                        }
                    }
                }
            }
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Deficiencies" }
                if s.deficiencies.is_empty() { p { class: "hint", "No deficiencies." } }
                for d in s.deficiencies.iter() {
                    DeficiencyCard { key: "{d.id}-{d.version}", d: d.clone(), records, verifies, me }
                }
                if records || verifies {
                    div { class: "flex flex-wrap items-end gap-2 border-t border-line pt-3",
                        input { class: "field h-9 flex-1", placeholder: "What needs fixing", "aria-label": "Deficiency", value: "{d_text}", oninput: move |e| d_text.set(e.value()) }
                        button {
                            class: "btn-secondary h-9 px-3",
                            onclick: move |_| {
                                send(app, "POST", format!("/construction/projects/{id}/deficiencies"), Some(RaiseDeficiency { activity_id: None, description: d_text() }), "Deficiency raised");
                                d_text.set(String::new());
                            },
                            "Raise deficiency"
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn InspectionCard(i: Inspection, decide: bool) -> Element {
    let app = use_app();
    let mut note = use_signal(String::new);
    let iid = i.id;
    let tone = match i.state {
        InspectionState::Requested => Tone::Amber,
        InspectionState::Passed => Tone::Green,
        InspectionState::Failed => Tone::Red,
    };
    let who = format!("Requested by {}{}", i.requested_by_name, i.decided_by_name.as_ref().map(|n| format!(", decided by {n}")).unwrap_or_default());
    rsx! {
        div { class: "border border-line rounded p-3 space-y-1", "data-testid": "inspection",
            div { class: "flex items-center gap-2",
                span { class: "font-medium text-ink", "{i.title}" }
                if let Some(c) = &i.activity_code { Pill { tone: Tone::Gray, text: c.clone() } }
                Pill { tone, text: format!("{:?}", i.state) }
            }
            p { class: "hint", "{who}" }
            if !i.note.is_empty() { p { class: "text-sm text-ink", "{i.note}" } }
            if decide {
                div { class: "flex flex-wrap items-center gap-2",
                    input { class: "field h-9", placeholder: "What failed (required to fail)", "aria-label": "Inspection note", "data-testid": "inspection-note", value: "{note}", oninput: move |e| note.set(e.value()) }
                    button { class: "btn-primary h-9 px-3", "data-testid": "pass-inspection", onclick: move |_| send(app, "POST", format!("/construction/inspections/{iid}/decide"), Some(DecideRequest { approve: true, note: note() }), "Inspection passed"), "Pass" }
                    button { class: "btn-danger h-9 px-3", "data-testid": "fail-inspection", onclick: move |_| send(app, "POST", format!("/construction/inspections/{iid}/decide"), Some(DecideRequest { approve: false, note: note() }), "Inspection failed"), "Fail" }
                }
            }
        }
    }
}

#[component]
fn DeficiencyCard(d: Deficiency, records: bool, verifies: bool, me: Option<Uuid>) -> Element {
    let app = use_app();
    let note = use_signal(String::new);
    let mut note_w = note;
    let (did, version) = (d.id, d.version);
    let tone = match d.state {
        DeficiencyState::Open => Tone::Red,
        DeficiencyState::Fixed => Tone::Amber,
        DeficiencyState::Verified => Tone::Green,
    };
    let act = move |what: &'static str, done: &'static str| send(app, "POST", format!("/construction/deficiencies/{did}/{what}"), Some(DeficiencyAction { note: note(), version }), done);
    let fixes = records && d.state == DeficiencyState::Open;
    let checks = verifies && d.state != DeficiencyState::Open;
    let who = d.fixed_by_name.as_ref().map(|n| format!("Fixed by {n}{}", d.verified_by_name.as_ref().map(|v| format!(", verified by {v}")).unwrap_or_default()));
    rsx! {
        div { class: "border border-line rounded p-3 space-y-1", "data-testid": "deficiency",
            div { class: "flex items-center gap-2",
                span { class: "text-ink", "{d.description}" }
                Pill { tone, text: format!("{:?}", d.state) }
            }
            if let Some(w) = who { p { class: "hint", "{w}" } }
            if !d.note.is_empty() { p { class: "hint", "{d.note}" } }
            if fixes || checks {
                div { class: "flex flex-wrap items-center gap-2",
                    input { class: "field h-9", placeholder: "Note", "aria-label": "Deficiency note", value: "{note}", oninput: move |e| note_w.set(e.value()) }
                    if fixes {
                        button { class: "btn-secondary h-9 px-3", "data-testid": "fix-deficiency", onclick: move |_| act("fix", "Marked fixed"), "Mark fixed" }
                    }
                    if checks && d.state == DeficiencyState::Fixed && d.fixed_by != me {
                        button { class: "btn-primary h-9 px-3", "data-testid": "verify-deficiency", onclick: move |_| act("verify", "Fix verified"), "Verify fix" }
                    }
                    if checks {
                        button { class: "btn-ghost h-9 px-3", onclick: move |_| act("reopen", "Reopened"), "Reopen" }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ crew & equipment

#[component]
fn ResourcesTab(s: ProjectSchedule) -> Element {
    let app = use_app();
    let plans = app.can(Permission::ManageConstructionSchedule);
    let id = s.work_item_id;
    let res = use_resource(move || async move {
        if !plans {
            return None;
        }
        api::get::<ScheduleResources>(&format!("/construction/projects/{id}/resources")).await.ok()
    });
    let mut c_act = use_signal(String::new);
    let mut c_worker = use_signal(String::new);
    let mut c_day = use_signal(|| s.today.to_string());
    let mut b_asset = use_signal(String::new);
    let mut b_from = use_signal(|| s.today.to_string());
    let mut b_to = use_signal(|| s.today.to_string());
    let r = res.read().clone().flatten();
    rsx! {
        div { class: "grid gap-4 lg:grid-cols-2",
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Crew" }
                if s.assignments.is_empty() { p { class: "hint", "No one is assigned yet." } }
                ul { class: "text-sm text-ink space-y-1", "data-testid": "assignments",
                    for c in s.assignments.iter() {
                        li { class: "flex items-center gap-2",
                            "{show(Some(c.day))}: {c.worker_name} on {c.activity_code}"
                            if plans {
                                {
                                    let cid = c.id;
                                    rsx! { button { class: "btn-ghost h-7 px-2", "aria-label": "Remove {c.worker_name} from {c.activity_code}", onclick: move |_| send::<()>(app, "DELETE", format!("/construction/assignments/{cid}"), None, "Removed"), "Remove" } }
                                }
                            }
                        }
                    }
                }
                if let Some(r) = &r {
                    div { class: "flex flex-wrap items-end gap-2 border-t border-line pt-3",
                        select { class: "field h-9", "aria-label": "Activity", onchange: move |e| c_act.set(e.value()),
                            option { value: "", "Activity" }
                            for a in s.activities.iter() { option { value: "{a.id}", "{a.code}" } }
                        }
                        select { class: "field h-9", "aria-label": "Worker", onchange: move |e| c_worker.set(e.value()),
                            option { value: "", "Worker" }
                            for w in r.workers.iter() { option { value: "{w.id}", "{w.name}" } }
                        }
                        input { class: "field h-9", r#type: "date", "aria-label": "Day", value: "{c_day}", oninput: move |e| c_day.set(e.value()) }
                        button {
                            class: "btn-secondary h-9 px-3",
                            onclick: move |_| {
                                let (Ok(a), Ok(w), Some(d)) = (Uuid::parse_str(&c_act()), Uuid::parse_str(&c_worker()), day(&c_day())) else { app.toast(ToastTone::Error, "Choose the activity, worker and day", None); return };
                                send(app, "POST", format!("/construction/projects/{id}/assignments"), Some(AssignCrewRequest { activity_id: a, worker_id: w, day: d }), "Assigned");
                            },
                            "Assign"
                        }
                    }
                }
            }
            div { class: "card p-4 space-y-3",
                h2 { class: "font-semibold text-ink", "Equipment" }
                if s.bookings.is_empty() { p { class: "hint", "No equipment booked." } }
                ul { class: "text-sm text-ink space-y-1", "data-testid": "bookings",
                    for b in s.bookings.iter() {
                        li { class: "flex items-center gap-2",
                            "{b.asset_name}: {show(Some(b.starts_on))} to {show(Some(b.ends_on))}"
                            if let Some(c) = &b.activity_code { " ({c})" }
                            if plans {
                                {
                                    let bid = b.id;
                                    rsx! { button { class: "btn-ghost h-7 px-2", "aria-label": "Cancel booking of {b.asset_name}", onclick: move |_| send::<()>(app, "DELETE", format!("/construction/bookings/{bid}"), None, "Booking cancelled"), "Cancel" } }
                                }
                            }
                        }
                    }
                }
                if let Some(r) = &r {
                    div { class: "flex flex-wrap items-end gap-2 border-t border-line pt-3",
                        select { class: "field h-9", "aria-label": "Equipment", onchange: move |e| b_asset.set(e.value()),
                            option { value: "", "Equipment" }
                            for a in r.assets.iter() { option { value: "{a.id}", "{a.name}" } }
                        }
                        input { class: "field h-9", r#type: "date", "aria-label": "From", value: "{b_from}", oninput: move |e| b_from.set(e.value()) }
                        input { class: "field h-9", r#type: "date", "aria-label": "To", value: "{b_to}", oninput: move |e| b_to.set(e.value()) }
                        button {
                            class: "btn-secondary h-9 px-3",
                            onclick: move |_| {
                                let (Ok(a), Some(f), Some(t)) = (Uuid::parse_str(&b_asset()), day(&b_from()), day(&b_to())) else { app.toast(ToastTone::Error, "Choose the equipment and dates", None); return };
                                send(app, "POST", format!("/construction/projects/{id}/bookings"), Some(BookEquipmentRequest { activity_id: None, asset_id: a, starts_on: f, ends_on: t }), "Booked");
                            },
                            "Book"
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ alerts

#[component]
fn AlertsTab(s: ProjectSchedule) -> Element {
    rsx! {
        div { class: "card p-4 space-y-3",
            h2 { class: "font-semibold text-ink", "Alerts" }
            p { class: "hint", "Raised automatically for late starts, slips past the baseline, failed inspections and old deficiencies. They close themselves once the cause is gone; one nobody acknowledges by its due day becomes critical." }
            if s.alerts.is_empty() { p { class: "hint", "No alerts." } }
            for l in s.alerts.iter() {
                AlertCard { key: "{l.id}", l: l.clone() }
            }
        }
    }
}

#[component]
fn AlertCard(l: ScheduleAlert) -> Element {
    let app = use_app();
    let mut note = use_signal(String::new);
    let lid = l.id;
    let acks = app.can(Permission::ManageConstructionSchedule) || app.can(Permission::VerifyAccomplishments);
    let resolves = app.can(Permission::ManageConstructionSchedule);
    rsx! {
        div { class: "border border-line rounded p-3 space-y-1", "data-testid": "alert",
            div { class: "flex flex-wrap items-center gap-2",
                Pill { tone: severity_tone(l.severity), text: format!("{:?}", l.severity), dot: true }
                Pill { tone: Tone::Gray, text: format!("{:?}", l.state) }
                if l.escalated { Pill { tone: Tone::Red, text: "Escalated" } }
                span { class: "hint", "Due {show(Some(l.due_on))}" }
            }
            p { class: "text-sm text-ink", "{l.message}" }
            if let Some(n) = &l.acknowledged_by_name { p { class: "hint", "Acknowledged by {n}" } }
            if !l.note.is_empty() { p { class: "hint", "{l.note}" } }
            if l.state != AlertState::Resolved && (acks || resolves) {
                div { class: "flex flex-wrap items-center gap-2",
                    input { class: "field h-9", placeholder: "Note", "aria-label": "Alert note", value: "{note}", oninput: move |e| note.set(e.value()) }
                    if acks && l.state == AlertState::Open {
                        button { class: "btn-secondary h-9 px-3", "data-testid": "ack-alert", onclick: move |_| send(app, "POST", format!("/construction/alerts/{lid}/acknowledge"), Some(AlertActionRequest { note: note() }), "Acknowledged"), "Acknowledge" }
                    }
                    if resolves {
                        button { class: "btn-ghost h-9 px-3", onclick: move |_| send(app, "POST", format!("/construction/alerts/{lid}/resolve"), Some(AlertActionRequest { note: note() }), "Resolved"), "Resolve" }
                    }
                }
            }
        }
    }
}

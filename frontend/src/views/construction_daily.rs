//! Construction → Daily updates and Reports (Phase 28 / B3).
//! - Daily updates: what this person has to write today (and late or returned days) and what waits for them to verify.
//! - A project's day: the day's kind, crew and concerns; quantities per planned activity (a keyboard grid: Enter
//!   records the row and moves down); entries changed by their recorder for 15 minutes, then only taken back with a
//!   reason; photos; send, verify or return.
//! - Reports: the latest published revision of each project for a day, week or month; publish, print one or all,
//!   and a blank paper form for sites without a device.
//! The server decides every permission; the page only hides what it would refuse.

use chrono::{Duration, NaiveDate, Utc};
use dioxus::prelude::*;
use shared::construction::*;
use shared::labels::Tone;
use shared::money::Qty;
use shared::residential::manila_today;
use shared::Permission;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{EmptyState, Icon, Pill, SkeletonPage, Spinner};
use crate::services::sync::CONSTRUCTION_EPOCH;
use crate::state::{use_app, AppState, ToastTone};
use crate::util;
use crate::Route;

fn state_tone(s: ReportState) -> Tone {
    match s {
        ReportState::Draft => Tone::Gray,
        ReportState::Submitted => Tone::Blue,
        ReportState::Verified => Tone::Green,
        ReportState::Returned => Tone::Amber,
    }
}

/// The team role reaches `need` (someone who manages every project reaches all of them).
fn reaches(app: &AppState, role: Option<ProjectRole>, need: ProjectRole) -> bool {
    app.can(Permission::ManageProjects) || role.is_some_and(|r| r >= need)
}

fn failed(app: AppState, what: &str, e: api::ApiFail) {
    if matches!(e, api::ApiFail::Server(409, _)) {
        *CONSTRUCTION_EPOCH.write() += 1;
    }
    app.toast(ToastTone::Error, what.to_string(), Some(e.message()));
}

/// A fresh id for one recorded event: a repeat of the same request is then counted once.
pub(crate) fn event_id() -> Uuid {
    let mut bytes = [0u8; 16];
    for b in bytes.iter_mut() {
        *b = (js_sys::Math::random() * 256.0) as u8;
    }
    uuid::Builder::from_random_bytes(bytes).into_uuid()
}

fn entry_label(s: AccomplishmentState) -> &'static str {
    match s {
        AccomplishmentState::Recorded => "Recorded",
        AccomplishmentState::Verified => "Verified",
        AccomplishmentState::Accepted => "Accepted",
        AccomplishmentState::Rejected => "Rejected",
    }
}

fn focus_row(i: usize) {
    let _ = document::eval(&format!("document.getElementById('qty-{i}')?.focus()"));
}

fn crumbs(here: &'static str) -> Element {
    rsx! {
        nav { "aria-label": "Breadcrumb", class: "text-xs text-muted",
            ol { class: "flex items-center gap-1.5",
                li { Link { to: Route::ConstructionProjects {}, class: "hover:text-ink", "Construction" } }
                li { "aria-hidden": "true", "/" }
                li { "aria-current": "page", class: "text-ink", "{here}" }
            }
        }
    }
}

// ------------------------------------------------------------------ the queue

#[component]
pub fn DailyUpdatesView() -> Element {
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        api::get::<DailyQueue>("/construction/daily").await.map_err(|e| e.message())
    });
    let body = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the daily updates", body: e.clone() } },
        Some(Ok(q)) => rsx! {
            QueueSection { title: "To write", testid: "queue-write", empty: "Nothing to write. Projects counted by activities appear here each day.", lines: q.to_write.clone() }
            QueueSection { title: "To verify", testid: "queue-verify", empty: "Nothing waiting for you to verify.", lines: q.to_verify.clone() }
        },
    };
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                {crumbs("Daily updates")}
                h1 { class: "doc-title", "Daily updates" }
                p { class: "text-[15px] text-muted", "Each project counted by activities sends one update a day. A day without an update is never counted as zero." }
            }
            {body}
        }
    }
}

#[component]
fn QueueSection(title: &'static str, testid: &'static str, empty: &'static str, lines: Vec<QueueItem>) -> Element {
    rsx! {
        section { class: "card p-4 space-y-2", "aria-label": title, "data-testid": testid,
            h2 { class: "label", "{title}" }
            if lines.is_empty() {
                p { class: "text-sm text-muted", "{empty}" }
            }
            ul { class: "divide-y divide-line",
                for l in lines {
                    li { key: "{l.work_item_id}{l.work_date}", class: "flex flex-wrap items-center gap-2 py-2", "data-testid": "queue-line",
                        Link { to: Route::ConstructionDay { id: l.work_item_id, date: l.work_date }, class: "font-medium hover:underline", "{l.title}" }
                        span { class: "text-sm text-muted tabular", "{l.work_date}" }
                        span { class: "ml-auto flex items-center gap-2",
                            if l.late { Pill { tone: Tone::Red, text: "Late" } }
                            Pill { tone: l.state.map(state_tone).unwrap_or(Tone::Gray), text: l.state.map(|s| s.label()).unwrap_or("Not started") }
                            if let Some(due) = l.due_at {
                                span { class: "text-xs text-muted tabular", "Due {util::day_time(due)}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ one project's day

/// The route wrapper keys this by project and date, so a new day starts fresh.
#[component]
pub fn DailyDayView(id: Uuid, date: NaiveDate) -> Element {
    let app = use_app();
    let mut report = use_signal(|| None::<Result<DailyReport, String>>);
    let mut plan = use_signal(|| None::<ProjectPlan>);
    let mut form = use_signal(SaveReportRequest::default);
    let mut hours = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut adding_photos = use_signal(|| false);
    let mut qty = use_signal(std::collections::HashMap::<Uuid, String>::new);
    let mut editing = use_signal(|| None::<(Uuid, String)>);
    let mut reversing = use_signal(|| None::<(Uuid, String)>);
    let mut returning = use_signal(|| None::<String>);

    // The form follows the report only when the saved report changed (typing survives other people's entries).
    // When this page's first quantity or photo just made the report, what is typed stays and only the version is taken.
    let mut take = move |r: DailyReport| {
        let saved = r.id.map(|_| r.version);
        let shown = matches!(*report.peek(), Some(Ok(_)));
        let current = form.peek().version;
        if shown && current.is_none() && saved == Some(1) {
            form.write().version = saved;
        } else if current != saved || r.id.is_none() {
            form.set(SaveReportRequest {
                day_kind: r.day_kind,
                workers: r.workers,
                hours_e4: r.hours_e4,
                blockers: r.blockers.clone(),
                inspection_concern: r.inspection_concern.clone(),
                materials_concern: r.materials_concern.clone(),
                notes: r.notes.clone(),
                version: saved,
            });
            hours.set(if r.hours_e4 == 0 { String::new() } else { Qty(r.hours_e4).to_string() });
        }
        report.set(Some(Ok(r)));
    };

    use_effect(move || {
        let _ = CONSTRUCTION_EPOCH();
        spawn(async move {
            match api::get::<DailyReport>(&format!("/construction/projects/{id}/daily/{date}")).await {
                Ok(r) => take(r),
                Err(e) if !matches!(*report.peek(), Some(Ok(_))) => report.set(Some(Err(e.message()))),
                Err(_) => {}
            }
            if let Ok(p) = api::get::<ProjectPlan>(&format!("/construction/projects/{id}/activities")).await {
                plan.set(Some(p));
            }
        });
    });

    let base = format!("/construction/projects/{id}/daily/{date}");
    let r = match &*report.read() {
        None => return rsx! { SkeletonPage {} },
        Some(Err(e)) => return rsx! { EmptyState { icon: "alert", title: "Couldn't open this day", body: e.clone() } },
        Some(Ok(r)) => r.clone(),
    };
    let me = app.user_id();
    let today = manila_today(Utc::now());
    let counted = r.mode == ProgressMode::Activities;
    let can_write = counted && r.state.open() && app.can(Permission::RecordDailyProgress) && reaches(&app, r.role, ProjectRole::Encoder);
    let mine_inside = r.entries.iter().any(|e| Some(e.recorded_by) == me);
    let can_verify = r.state == ReportState::Submitted
        && app.can(Permission::VerifyAccomplishments)
        && reaches(&app, r.role, ProjectRole::Supervisor)
        && r.submitted_by != me
        && !mine_inside;
    let can_reverse = counted && app.can(Permission::RecordDailyProgress) && reaches(&app, r.role, ProjectRole::Encoder);
    let can_publish = counted && app.can(Permission::PublishProgressReports) && reaches(&app, r.role, ProjectRole::Supervisor);
    let can_switch = app.can(Permission::ManageConstructionSchedule) && reaches(&app, r.role, ProjectRole::Manager);
    let activities: Vec<Activity> = plan()
        .map(|p| p.phases.into_iter().flat_map(|ph| ph.activities).filter(|a| a.source == ActivitySource::Plan && !a.archived).collect())
        .unwrap_or_default();
    let taken_back: Vec<Uuid> = r.entries.iter().filter_map(|e| e.reverses_id).collect();

    // Saves the form; with `then`, runs that action (send) on the saved report right after.
    let save = {
        let base = base.clone();
        move |then: Option<&'static str>| {
            if *busy.peek() {
                return;
            }
            let mut body = form.peek().clone();
            let typed = hours.peek().trim().to_string();
            match Qty::parse_input(&typed) {
                Ok(h) => body.hours_e4 = h.0,
                Err(_) if typed.is_empty() => body.hours_e4 = 0,
                Err(_) => return app.toast(ToastTone::Error, "Check the hours", Some("Type a number of hours, like 64 or 8*8.".into())),
            }
            if let Err(m) = check_report_form(&body) {
                return app.toast(ToastTone::Error, "Check the update", Some(m));
            }
            busy.set(true);
            let base = base.clone();
            spawn(async move {
                match api::put::<_, DailyReport>(&base, &body).await {
                    Ok(saved) => {
                        let version = saved.version;
                        take(saved);
                        if let Some(action) = then {
                            match api::post::<_, DailyReport>(&format!("{base}/{action}"), &ReportActionRequest { version, reason: String::new() }).await {
                                Ok(sent) => {
                                    take(sent);
                                    app.toast(ToastTone::Success, "Update sent", Some("It now waits for a verifier.".into()));
                                }
                                Err(e) => failed(app, "Couldn't send the update", e),
                            }
                        } else {
                            app.toast(ToastTone::Success, "Saved", None);
                        }
                    }
                    Err(e) => failed(app, "Couldn't save the update", e),
                }
                busy.set(false);
            });
        }
    };
    let mut save_only = save.clone();
    let mut save_and_send = save;

    let record = {
        let base = base.clone();
        move |activity: Uuid, row: usize| {
            let text = qty.peek().get(&activity).cloned().unwrap_or_default();
            let amount = match Qty::parse_input(&text) {
                Ok(q) if q.is_positive() => q,
                _ => return app.toast(ToastTone::Error, "Type a quantity above zero", None),
            };
            let body = RecordEntryRequest { activity_id: activity, qty: amount, note: String::new(), workers: 0, hours_e4: 0, client_event_id: event_id() };
            let base = base.clone();
            spawn(async move {
                match api::post::<_, DailyReport>(&format!("{base}/entries"), &body).await {
                    Ok(r) => {
                        qty.write().remove(&activity);
                        take(r);
                        focus_row(row + 1);
                    }
                    Err(e) => failed(app, "Couldn't record the quantity", e),
                }
            });
        }
    };

    let act = {
        let base = base.clone();
        move |action: &'static str, reason: String, done: &'static str| {
            let version = report.peek().as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.version).unwrap_or(0);
            let body = ReportActionRequest { version, reason };
            let base = base.clone();
            busy.set(true);
            spawn(async move {
                match api::post::<_, DailyReport>(&format!("{base}/{action}"), &body).await {
                    Ok(r) => {
                        take(r);
                        returning.set(None);
                        app.toast(ToastTone::Success, done, None);
                    }
                    Err(e) => failed(app, "That didn't go through", e),
                }
                busy.set(false);
            });
        }
    };
    let mut verify = act.clone();
    let mut send_back = act;

    let prev = date - Duration::days(1);
    let next = date + Duration::days(1);
    let f = form();
    let texts = [
        ("What is blocking the work", f.blockers.clone(), 0u8),
        ("Inspection concern", f.inspection_concern.clone(), 1),
        ("Materials concern", f.materials_concern.clone(), 2),
        ("Notes", f.notes.clone(), 3),
    ];
    rsx! {
        div { class: "space-y-5 rise-in", "data-testid": "daily-day",
            header { class: "space-y-1",
                nav { "aria-label": "Breadcrumb", class: "text-xs text-muted",
                    ol { class: "flex items-center gap-1.5",
                        li { Link { to: Route::ConstructionDaily {}, class: "hover:text-ink", "Daily updates" } }
                        li { "aria-hidden": "true", "/" }
                        li { Link { to: Route::Project { id }, class: "hover:text-ink", "{r.title}" } }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    h1 { class: "doc-title", "{r.title}: {date}" }
                    Pill { tone: state_tone(r.state), text: r.state.label() }
                    if r.late { Pill { tone: Tone::Red, text: "Late" } }
                }
                p { class: "text-sm text-muted",
                    if let Some(due) = r.due_at { "Due {util::day_time(due)}. " }
                    if let (Some(by), Some(at)) = (&r.submitted_by_name, r.submitted_at) { "Sent by {by}, {util::day_time(at)}. " }
                    if let (Some(by), Some(at)) = (&r.verified_by_name, r.verified_at) { "Verified by {by}, {util::day_time(at)}." }
                }
                div { class: "flex flex-wrap items-center gap-2 pt-1",
                    Link { to: Route::ConstructionDay { id, date: prev }, class: "btn-ghost h-9 px-2", Icon { name: "chevron-left" } "Day before" }
                    if next <= today {
                        Link { to: Route::ConstructionDay { id, date: next }, class: "btn-ghost h-9 px-2", "Day after" Icon { name: "chevron-right" } }
                    }
                    Link { to: Route::ConstructionPaperForm { id, date }, class: "btn-ghost h-9 px-2 ml-auto", "data-testid": "paper-form", Icon { name: "clipboard" } "Paper form" }
                    if can_publish {
                        button {
                            r#type: "button",
                            class: "btn-secondary h-9 px-3",
                            "data-testid": "publish-day",
                            onclick: move |_| {
                                spawn(async move {
                                    match api::post::<_, Publication>(&format!("/construction/projects/{id}/publications"), &PublishRequest { period: Period::Daily, day: date }).await {
                                        Ok(p) => app.toast(ToastTone::Success, format!("Published, revision {}", p.revision), None),
                                        Err(e) => failed(app, "Couldn't publish", e),
                                    }
                                });
                            },
                            "Publish this day"
                        }
                    }
                }
            }
            if !counted {
                div { class: "card p-4 space-y-3", "data-testid": "counted-by-phases",
                    p { class: "text-sm", "This project counts finished phases. Daily quantities start once it counts planned activities." }
                    if can_switch {
                        if let Some(p) = plan() { ModeSwitch { id, mode: p.mode, version: p.version } }
                    } else {
                        p { class: "hint", "A project manager can switch it." }
                    }
                }
            }
            if r.state == ReportState::Returned && !r.return_reason.is_empty() {
                div { class: "card p-4 text-sm", role: "status", "data-testid": "return-reason",
                    span { class: "font-medium", "Returned: " }
                    "{r.return_reason}"
                }
            }
            section { class: "card p-4 space-y-3", "aria-label": "The day",
                h2 { class: "label", "The day" }
                fieldset { class: "flex flex-wrap gap-x-4 gap-y-2", disabled: !can_write,
                    legend { class: "sr-only", "What kind of day" }
                    for k in DayKind::ALL {
                        label { key: "{k:?}", class: "flex items-center gap-2 text-sm",
                            input { r#type: "radio", name: "day-kind", class: "accent-accent", "data-testid": "day-kind", value: k.label(), checked: f.day_kind == k, onchange: move |_| form.write().day_kind = k }
                            "{k.label()}"
                        }
                    }
                }
                div { class: "grid gap-3 sm:grid-cols-2",
                    label { class: "space-y-1",
                        span { class: "label", "Workers on site" }
                        input { class: "field", r#type: "number", min: "0", max: "10000", disabled: !can_write, "data-testid": "day-workers", value: "{f.workers}", oninput: move |e| form.write().workers = e.value().parse().unwrap_or(0) }
                    }
                    label { class: "space-y-1",
                        span { class: "label", "Hours worked (all workers)" }
                        input { class: "field", inputmode: "decimal", disabled: !can_write, "data-testid": "day-hours", value: "{hours}", oninput: move |e| hours.set(e.value()) }
                    }
                }
                for (label, value, which) in texts {
                    label { key: "{which}", class: "block space-y-1",
                        span { class: "label", "{label}" }
                        textarea {
                            class: "field min-h-[3.5rem]",
                            maxlength: "2000",
                            disabled: !can_write,
                            "data-testid": "day-text-{which}",
                            value: "{value}",
                            oninput: move |e| {
                                let v = e.value();
                                let mut w = form.write();
                                match which {
                                    0 => w.blockers = v,
                                    1 => w.inspection_concern = v,
                                    2 => w.materials_concern = v,
                                    _ => w.notes = v,
                                }
                            },
                        }
                    }
                }
                if can_write {
                    div { class: "flex flex-wrap gap-2",
                        button { r#type: "button", class: "btn-secondary", disabled: busy(), "data-testid": "day-save", onclick: move |_| save_only(None), "Save" }
                        button { r#type: "button", class: "btn-primary", disabled: busy(), "data-testid": "day-send", onclick: move |_| save_and_send(Some("submit")), "Send for verification" }
                    }
                }
            }
            if counted {
                section { class: "card p-4 space-y-3", "aria-label": "Quantities",
                    h2 { class: "label", "Quantities today" }
                    if activities.is_empty() {
                        p { class: "text-sm text-muted", "No planned activities yet. Add them to the project's phases first." }
                    } else {
                        p { class: "hint", "Type the amount done today and press Enter; the cursor moves to the next row. Sums like 12+8 work." }
                        table { class: "w-full text-sm", "data-testid": "entry-grid",
                            thead {
                                tr { class: "text-left text-muted",
                                    th { class: "py-1 font-normal", "Activity" }
                                    th { class: "py-1 font-normal text-right", "Done so far" }
                                    th { class: "py-1 font-normal text-right", "Planned" }
                                    th { class: "py-1 font-normal w-40", span { class: "sr-only", "Today" } }
                                }
                            }
                            tbody {
                                for (i, a) in activities.iter().cloned().enumerate() {
                                    EntryRow { key: "{a.id}", row: i, activity: a.clone(), typed: qty.read().get(&a.id).cloned().unwrap_or_default(), enabled: can_write,
                                        on_type: move |(aid, v): (Uuid, String)| { qty.write().insert(aid, v); },
                                        on_record: {
                                            let record = record.clone();
                                            move |(aid, row): (Uuid, usize)| record(aid, row)
                                        },
                                    }
                                }
                            }
                        }
                    }
                }
            }
            section { class: "card p-4 space-y-2", "aria-label": "Entries",
                h2 { class: "label", "Entries on this update" }
                if r.entries.is_empty() {
                    p { class: "text-sm text-muted", "None yet." }
                }
                ul { class: "divide-y divide-line",
                    for e in r.entries.clone() {
                        {
                            let eid = e.id;
                            let changeable = e.editable_until.is_some_and(|t| t > Utc::now()) && Some(e.recorded_by) == me && r.state.open();
                            let reversible = can_reverse && e.reverses_id.is_none() && e.state != AccomplishmentState::Rejected && !taken_back.contains(&eid);
                            let version = e.version;
                            let unit = e.unit.clone();
                            let amount = if e.qty.0 < 0 { format!("\u{2212}{} {}", Qty(-e.qty.0), e.unit) } else { format!("{} {}", e.qty, e.unit) };
                            let current = e.qty.to_string();
                            rsx! {
                                li { key: "{eid}", class: "py-2 space-y-1", "data-testid": "entry",
                                    div { class: "flex flex-wrap items-baseline gap-2 text-sm",
                                        span { class: "text-muted tabular", "{e.activity_code}" }
                                        span { "{e.activity_name}" }
                                        span { class: "font-medium tabular", "data-testid": "entry-amount", "{amount}" }
                                        Pill { tone: if e.state == AccomplishmentState::Recorded { Tone::Gray } else { Tone::Green }, text: entry_label(e.state) }
                                        span { class: "text-xs text-muted", "{e.recorded_by_name}, {util::day_time(e.recorded_at)}" }
                                        span { class: "ml-auto flex gap-1",
                                            if changeable {
                                                button { r#type: "button", class: "btn-ghost h-7 px-2 text-xs", "data-testid": "entry-change", onclick: move |_| editing.set(Some((eid, current.clone()))), "Change" }
                                            }
                                            if reversible {
                                                button { r#type: "button", class: "btn-ghost h-7 px-2 text-xs", "data-testid": "entry-reverse", onclick: move |_| reversing.set(Some((eid, String::new()))), "Take back" }
                                            }
                                        }
                                    }
                                    if !e.reason.is_empty() {
                                        p { class: "text-xs text-muted", "Reason: {e.reason}" }
                                    }
                                    if let Some((who, text)) = editing().filter(|(w, _)| *w == eid) {
                                        form {
                                            class: "flex items-center gap-2",
                                            onsubmit: move |ev| {
                                                ev.prevent_default();
                                                let typed = editing().map(|(_, t)| t).unwrap_or_default();
                                                let q = match Qty::parse_input(&typed) {
                                                    Ok(q) if q.is_positive() => q,
                                                    _ => return app.toast(ToastTone::Error, "Type a quantity above zero", None),
                                                };
                                                spawn(async move {
                                                    match api::put::<_, DailyReport>(&format!("/construction/entries/{who}"), &EditEntryRequest { qty: q, note: String::new(), workers: 0, hours_e4: 0, version }).await {
                                                        Ok(r) => {
                                                            editing.set(None);
                                                            take(r);
                                                        }
                                                        Err(e) => failed(app, "Couldn't change the entry", e),
                                                    }
                                                });
                                            },
                                            input { class: "field h-8 w-28 text-right tabular", inputmode: "decimal", "aria-label": "New quantity in {unit}", "data-testid": "entry-change-qty", value: "{text}", oninput: move |ev| editing.set(Some((who, ev.value()))) }
                                            button { r#type: "submit", class: "btn-primary h-8 px-3 text-sm", "data-testid": "entry-change-save", "Save" }
                                            button { r#type: "button", class: "btn-ghost h-8 px-2 text-sm", onclick: move |_| editing.set(None), "Cancel" }
                                        }
                                    }
                                    if let Some((who, why)) = reversing().filter(|(w, _)| *w == eid) {
                                        form {
                                            class: "flex flex-wrap items-center gap-2",
                                            onsubmit: move |ev| {
                                                ev.prevent_default();
                                                let reason = reversing().map(|(_, w)| w).unwrap_or_default().trim().to_string();
                                                if reason.is_empty() {
                                                    return app.toast(ToastTone::Error, "Say why it is taken back", None);
                                                }
                                                spawn(async move {
                                                    match api::post::<_, DailyReport>(&format!("/construction/entries/{who}/reverse"), &ReverseEntryRequest { reason, client_event_id: event_id() }).await {
                                                        Ok(r) => {
                                                            reversing.set(None);
                                                            if r.work_date == date {
                                                                take(r);
                                                            } else {
                                                                *CONSTRUCTION_EPOCH.write() += 1;
                                                            }
                                                            app.toast(ToastTone::Success, "Taken back", Some("The reversal is on today's update and is verified like any entry.".into()));
                                                        }
                                                        Err(e) => failed(app, "Couldn't take the entry back", e),
                                                    }
                                                });
                                            },
                                            input { class: "field h-8 flex-1 min-w-[12rem]", maxlength: "2000", "aria-label": "Why it is taken back", "data-testid": "entry-reverse-reason", placeholder: "Why, for example: failed inspection", value: "{why}", oninput: move |ev| reversing.set(Some((who, ev.value()))) }
                                            button { r#type: "submit", class: "btn-danger h-8 px-3 text-sm", "data-testid": "entry-reverse-save", "Take back" }
                                            button { r#type: "button", class: "btn-ghost h-8 px-2 text-sm", onclick: move |_| reversing.set(None), "Cancel" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            section { class: "card p-4 space-y-2", "aria-label": "Photos",
                h2 { class: "label", "Photos" }
                if r.photos.is_empty() {
                    p { class: "text-sm text-muted", "No photos." }
                }
                div { class: "flex flex-wrap gap-2",
                    for p in r.photos.clone() {
                        a { key: "{p.id}", href: "{p.url}", target: "_blank", rel: "noopener",
                            img { src: "{p.url}", alt: if p.caption.is_empty() { "Site photo".to_string() } else { p.caption.clone() }, class: "h-24 w-40 object-cover rounded-md border border-line", "data-testid": "day-photo" }
                        }
                    }
                }
                if can_write {
                    label { class: "btn-secondary h-9 px-3 inline-flex items-center gap-2 cursor-pointer",
                        if adding_photos() { Spinner {} "Adding photos…" } else { Icon { name: "camera" } "Add photos" }
                        input {
                            id: "daily-photo",
                            r#type: "file",
                            accept: "image/*",
                            multiple: true,
                            class: "sr-only",
                            "data-testid": "day-photo-input",
                            disabled: adding_photos(),
                            onchange: {
                                let base = base.clone();
                                move |_| {
                                    let base = base.clone();
                                    spawn(async move {
                                        adding_photos.set(true);
                                        let (photos, problems) = crate::services::media_canvas::crop_all_from_input("daily-photo", crate::services::media_canvas::MAX_PHOTOS).await;
                                        if !problems.is_empty() {
                                            app.toast(ToastTone::Error, "Some photos couldn't be read", Some(problems.join(" ")));
                                        }
                                        // One upload per photo, so one failure doesn't lose the others.
                                        for data_url in photos {
                                            match api::post::<_, DailyReport>(&format!("{base}/photos"), &AddReportPhotoRequest { data_url, caption: String::new() }).await {
                                                Ok(r) => take(r),
                                                Err(e) => failed(app, "Couldn't add a photo", e),
                                            }
                                        }
                                        adding_photos.set(false);
                                    });
                                }
                            },
                        }
                    }
                }
            }
            if can_verify {
                section { class: "card p-4 space-y-3", "aria-label": "Verification", "data-testid": "verify-box",
                    h2 { class: "label", "Verification" }
                    p { class: "text-sm", "Verifying counts every entry on this update toward the project's verified progress." }
                    match returning() {
                        None => rsx! {
                            div { class: "flex flex-wrap gap-2",
                                button { r#type: "button", class: "btn-primary", disabled: busy(), "data-testid": "day-verify", onclick: move |_| verify("verify", String::new(), "Verified"), "Verify" }
                                button { r#type: "button", class: "btn-secondary", disabled: busy(), "data-testid": "day-return", onclick: move |_| returning.set(Some(String::new())), "Return for changes" }
                            }
                        },
                        Some(why) => rsx! {
                            form {
                                class: "space-y-2",
                                onsubmit: move |ev| {
                                    ev.prevent_default();
                                    let reason = returning().unwrap_or_default().trim().to_string();
                                    if reason.is_empty() {
                                        return app.toast(ToastTone::Error, "Say what needs changing", None);
                                    }
                                    send_back("return", reason, "Returned");
                                },
                                textarea { class: "field", maxlength: "2000", "aria-label": "What needs changing", "data-testid": "day-return-reason", value: "{why}", oninput: move |ev| returning.set(Some(ev.value())) }
                                div { class: "flex gap-2",
                                    button { r#type: "submit", class: "btn-primary", disabled: busy(), "data-testid": "day-return-save", "Return" }
                                    button { r#type: "button", class: "btn-ghost", onclick: move |_| returning.set(None), "Cancel" }
                                }
                            }
                        },
                    }
                }
            } else if r.state == ReportState::Submitted && (r.submitted_by == me || mine_inside) {
                p { class: "hint", "data-testid": "verify-someone-else", "Someone else verifies this update: you sent it or recorded some of its entries." }
            }
        }
    }
}

/// One row of the quantity grid: Enter records it, the arrows move between rows.
#[component]
fn EntryRow(row: usize, activity: Activity, typed: String, enabled: bool, on_type: EventHandler<(Uuid, String)>, on_record: EventHandler<(Uuid, usize)>) -> Element {
    let a = activity;
    let aid = a.id;
    rsx! {
        tr { class: "border-t border-line", "data-testid": "entry-row",
            td { class: "py-1.5", span { class: "text-muted tabular mr-2", "{a.code}" } "{a.name}" }
            td { class: "py-1.5 text-right tabular", "{a.physical} {a.unit}" }
            td { class: "py-1.5 text-right tabular", "{a.planned} {a.unit}" }
            td { class: "py-1.5 pl-3",
                div { class: "flex items-center gap-1",
                    input {
                        id: "qty-{row}",
                        class: "field h-8 w-24 text-right tabular",
                        inputmode: "decimal",
                        disabled: !enabled,
                        "aria-label": "Today's quantity of {a.name} in {a.unit}",
                        "data-testid": "entry-qty",
                        value: "{typed}",
                        oninput: move |e| on_type.call((aid, e.value())),
                        onkeydown: move |e| match e.key() {
                            Key::Enter => on_record.call((aid, row)),
                            Key::ArrowDown => focus_row(row + 1),
                            Key::ArrowUp if row > 0 => focus_row(row - 1),
                            _ => {}
                        },
                    }
                    button { r#type: "button", class: "btn-ghost h-8 px-2 text-sm", disabled: !enabled, "data-testid": "entry-record", onclick: move |_| on_record.call((aid, row)), "Add" }
                }
            }
        }
    }
}

/// The explicit switch between counting finished phases and counting planned activities.
#[component]
pub fn ModeSwitch(id: Uuid, mode: ProgressMode, version: i32) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let to = if mode == ProgressMode::Phases { ProgressMode::Activities } else { ProgressMode::Phases };
    let (what, button) = match to {
        ProgressMode::Activities => (
            "Count progress by planned activities. Phases with planned activities stop counting their milestone; the others keep it.",
            "Count by activities",
        ),
        ProgressMode::Phases => ("Count progress by finished phases again. Every phase milestone counts again.", "Count by finished phases"),
    };
    rsx! {
        form {
            class: "space-y-2",
            "data-testid": "mode-switch",
            onsubmit: move |e| {
                e.prevent_default();
                let why = reason().trim().to_string();
                if why.is_empty() {
                    return app.toast(ToastTone::Error, "Say why the project changes how it counts progress", None);
                }
                busy.set(true);
                spawn(async move {
                    match api::post::<_, ModeChange>(&format!("/construction/projects/{id}/mode"), &ModeChangeRequest { mode: to, version, reason: why }).await {
                        Ok(c) => {
                            reason.set(String::new());
                            *CONSTRUCTION_EPOCH.write() += 1;
                            app.toast(ToastTone::Success, "Progress is now counted differently", Some(format!("It was {}%, it is now {}%.", c.before, c.after)));
                        }
                        Err(e) => failed(app, "Couldn't switch", e),
                    }
                    busy.set(false);
                });
            },
            p { class: "text-sm", "{what}" }
            input { class: "field", maxlength: "2000", "aria-label": "Why", placeholder: "Why", "data-testid": "mode-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
            button { r#type: "submit", class: "btn-secondary", disabled: busy(), "data-testid": "mode-switch-go", "{button}" }
        }
    }
}

// ------------------------------------------------------------------ reports

#[component]
pub fn ConstructionReportsView() -> Element {
    let app = use_app();
    let mut period = use_signal(|| Period::Daily);
    let mut day = use_signal(|| manila_today(Utc::now()));
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        let (p, d) = (period(), day());
        let published = api::get::<Vec<Publication>>(&format!("/construction/reports?period={}&day={d}", p.label())).await.map_err(|e| e.message())?;
        let rows = api::get::<Portfolio>("/construction/portfolio").await.map_err(|e| e.message())?.rows;
        Ok::<_, String>((published, rows))
    });
    let (start, end) = period().range(day());
    let body = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the reports", body: e.clone() } },
        Some(Ok((published, rows))) => {
            let waiting: Vec<PortfolioRow> = rows.iter().filter(|r| r.mode == ProgressMode::Activities && !published.iter().any(|p| p.work_item_id == r.id)).cloned().collect();
            rsx! {
                section { class: "card p-4 space-y-2", "aria-label": "Published",
                    div { class: "flex items-center gap-2",
                        h2 { class: "label", "Published" }
                        if !published.is_empty() {
                            Link { to: Route::ConstructionReportsPrint { period: period().label().to_string(), day: day() }, class: "btn-secondary h-8 px-3 ml-auto text-sm", "data-testid": "print-all", Icon { name: "clipboard" } "Print all" }
                        }
                    }
                    if published.is_empty() {
                        p { class: "text-sm text-muted", "Nothing published for this period yet." }
                    }
                    ul { class: "divide-y divide-line",
                        for p in published.clone() {
                            {
                                let by = if p.automatic { "automatic".to_string() } else { format!("by {}", p.published_by_name.clone().unwrap_or_default()) };
                                rsx! {
                                    li { key: "{p.id}", class: "flex flex-wrap items-center gap-2 py-2", "data-testid": "report-line",
                                        span { class: "font-medium", "{p.snapshot.title}" }
                                        span { class: "text-sm tabular", "{p.snapshot.progress}%" }
                                        span { class: "text-xs text-muted", "Revision {p.revision}, {by}, {util::day_time(p.published_at)}" }
                                        Link { to: Route::ConstructionPublicationPrint { id: p.id }, class: "btn-ghost h-8 px-2 ml-auto text-sm", "data-testid": "print-one", "Print" }
                                    }
                                }
                            }
                        }
                    }
                }
                if !waiting.is_empty() {
                    section { class: "card p-4 space-y-2", "aria-label": "Not published",
                        h2 { class: "label", "Not published" }
                        ul { class: "divide-y divide-line",
                            for r in waiting {
                                li { key: "{r.id}", class: "flex flex-wrap items-center gap-2 py-2", "data-testid": "report-waiting",
                                    span { class: "font-medium", "{r.title}" }
                                    if app.can(Permission::PublishProgressReports) && reaches(&app, r.role, ProjectRole::Supervisor) {
                                        button {
                                            r#type: "button",
                                            class: "btn-secondary h-8 px-3 ml-auto text-sm",
                                            "data-testid": "publish-period",
                                            onclick: move |_| {
                                                let body = PublishRequest { period: period(), day: day() };
                                                spawn(async move {
                                                    match api::post::<_, Publication>(&format!("/construction/projects/{}/publications", r.id), &body).await {
                                                        Ok(_) => *CONSTRUCTION_EPOCH.write() += 1,
                                                        Err(e) => failed(app, "Couldn't publish", e),
                                                    }
                                                });
                                            },
                                            "Publish"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    let span_text = if start == end { start.to_string() } else { format!("{start} to {end}") };
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                {crumbs("Reports")}
                h1 { class: "doc-title", "Reports" }
                p { class: "text-[15px] text-muted", "Published progress reports: verified figures only, frozen when published. Publishing again makes a new revision." }
            }
            div { class: "flex flex-wrap items-center gap-2",
                label { class: "sr-only", r#for: "report-period", "Period" }
                select {
                    id: "report-period",
                    class: "field h-10 w-auto",
                    "data-testid": "report-period",
                    onchange: move |e| period.set(Period::ALL.into_iter().find(|p| p.label() == e.value()).unwrap_or_default()),
                    for p in Period::ALL {
                        option { value: p.label(), selected: period() == p, "{p.label()}" }
                    }
                }
                label { class: "sr-only", r#for: "report-day", "Day" }
                input {
                    id: "report-day",
                    class: "field h-10 w-auto",
                    r#type: "date",
                    "data-testid": "report-day",
                    value: "{day}",
                    oninput: move |e| {
                        if let Ok(d) = e.value().parse() {
                            day.set(d);
                        }
                    },
                }
                span { class: "text-sm text-muted tabular", "{span_text}" }
            }
            {body}
        }
    }
}

// ------------------------------------------------------------------ print

#[component]
fn Sheet(kind: &'static str, title: String, back: Route, children: Element) -> Element {
    rsx! {
        div { class: "space-y-4 fin-print", "data-testid": "print-page", "data-kind": "{kind}",
            div { class: "flex flex-wrap items-center gap-2 no-print",
                Link { to: back, class: "btn-ghost -ml-3", Icon { name: "chevron-left" } "Back" }
                button { class: "btn-primary ml-auto", "data-testid": "print-now", onclick: move |_| { let _ = document::eval("window.print()"); }, Icon { name: "clipboard" } "Print or save as PDF" }
            }
            article { class: "card print-sheet p-6 space-y-4",
                header { class: "space-y-1 border-b border-line pb-3",
                    h1 { class: "text-xl font-semibold", "{title}" }
                    p { class: "text-sm text-muted", "Printed {util::day_time(Utc::now())}" }
                }
                {children}
            }
        }
    }
}

#[component]
fn QtyTable(caption: &'static str, rows: Vec<SnapshotQty>, testid: &'static str) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        table { class: "w-full text-sm", "data-testid": testid,
            caption { class: "text-left text-sm font-semibold pb-1", "{caption}" }
            thead {
                tr { class: "text-left text-muted",
                    th { class: "font-normal", "Activity" }
                    th { class: "font-normal text-right", "Quantity" }
                    th { class: "font-normal text-right", "Planned" }
                }
            }
            tbody {
                for q in rows {
                    tr { key: "{q.code}", class: "border-t border-line",
                        td { "{q.code} {q.name}" }
                        td { class: "text-right tabular", "{q.qty} {q.unit}" }
                        td { class: "text-right tabular", "{q.planned} {q.unit}" }
                    }
                }
            }
        }
    }
}

#[component]
fn PublicationBody(p: Publication) -> Element {
    let s = p.snapshot.clone();
    let range = if p.period_start == p.period_end { p.period_start.to_string() } else { format!("{} to {}", p.period_start, p.period_end) };
    let zone = if s.zone.is_empty() { String::new() } else { format!(", {}", s.zone) };
    let replaces = if p.supersedes.is_some() { format!(" (replaces revision {})", p.revision - 1) } else { String::new() };
    let by = if p.automatic { "published automatically".to_string() } else { format!("published by {}", p.published_by_name.clone().unwrap_or_default()) };
    let missing = s.missing_days.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", ");
    let pct = crate::views::construction_projects::pct_e4;
    rsx! {
        section { class: "space-y-3 break-inside-avoid", "data-testid": "publication",
            h2 { class: "text-lg font-semibold", "{s.title}" }
            p { class: "text-sm", "{p.period.label()} report, {range}. {s.category.label()}{zone}. Revision {p.revision}{replaces}, {by} on {util::day_time(p.published_at)}." }
            dl { class: "grid grid-cols-3 gap-x-6 gap-y-1 text-sm",
                div { dt { class: "text-muted", "Shown" } dd { class: "font-medium tabular", "data-testid": "publication-progress", "{s.progress}%" } }
                div { dt { class: "text-muted", "Verified" } dd { class: "font-medium tabular", "{pct(s.verified_e4 as i32)}" } }
                div { dt { class: "text-muted", "Accepted" } dd { class: "font-medium tabular", "{pct(s.accepted_e4 as i32)}" } }
            }
            QtyTable { caption: "Verified work this period", rows: s.done.clone(), testid: "publication-done" }
            QtyTable { caption: "Last completed", rows: s.completed.clone(), testid: "publication-completed" }
            QtyTable { caption: "Ongoing", rows: s.ongoing.clone(), testid: "publication-ongoing" }
            if !s.days.is_empty() {
                table { class: "w-full text-sm",
                    caption { class: "text-left text-sm font-semibold pb-1", "Days" }
                    thead {
                        tr { class: "text-left text-muted",
                            th { class: "font-normal", "Date" }
                            th { class: "font-normal", "Day" }
                            th { class: "font-normal", "Update" }
                            th { class: "font-normal text-right", "Workers" }
                            th { class: "font-normal text-right", "Hours" }
                            th { class: "font-normal", "Blocked by" }
                        }
                    }
                    tbody {
                        for d in s.days.clone() {
                            tr { key: "{d.work_date}", class: "border-t border-line",
                                td { class: "tabular", "{d.work_date}" }
                                td { "{d.day_kind.label()}" }
                                td { "{d.state.label()}" if d.late { " (late)" } }
                                td { class: "text-right tabular", "{d.workers}" }
                                td { class: "text-right tabular", "{Qty(d.hours_e4)}" }
                                td { "{d.blockers}" }
                            }
                        }
                    }
                }
            }
            if !missing.is_empty() {
                p { class: "text-sm", "data-testid": "publication-missing", "No update sent (not counted as zero): {missing}" }
            }
        }
    }
}

/// `back`: where Back goes (Reports by default; the owner's project page for the VIP view, D9).
#[component]
pub fn PublicationPrintView(id: Uuid, #[props(default)] back: Option<Route>) -> Element {
    let back = back.unwrap_or(Route::ConstructionReports {});
    let data = use_resource(move || async move { api::get::<Publication>(&format!("/construction/publications/{id}")).await.map_err(|e| e.message()) });
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the print", body: e.clone() } },
        Some(Ok(p)) => rsx! {
            Sheet { kind: "publication", title: format!("Progress report: {}", p.snapshot.title), back: back.clone(),
                PublicationBody { p: p.clone() }
            }
        },
    };
    out
}

#[component]
pub fn ReportsPrintView(period: String, day: NaiveDate) -> Element {
    let p = Period::ALL.into_iter().find(|p| p.label() == period).unwrap_or_default();
    let data = use_resource(move || async move { api::get::<Vec<Publication>>(&format!("/construction/reports?period={}&day={day}", p.label())).await.map_err(|e| e.message()) });
    let (start, end) = p.range(day);
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the print", body: e.clone() } },
        Some(Ok(list)) => rsx! {
            Sheet { kind: "consolidated", title: format!("{} progress report, {start} to {end}", p.label()), back: Route::ConstructionReports {},
                if list.is_empty() {
                    p { class: "text-sm text-muted", "Nothing published for this period." }
                }
                for one in list.clone() {
                    div { key: "{one.id}", class: "border-t border-line pt-4", PublicationBody { p: one } }
                }
            }
        },
    };
    out
}

/// A blank form for a site without a device: the day's planned activities with empty boxes.
#[component]
pub fn PaperFormView(id: Uuid, date: NaiveDate) -> Element {
    let data = use_resource(move || async move {
        let r = api::get::<DailyReport>(&format!("/construction/projects/{id}/daily/{date}")).await.map_err(|e| e.message())?;
        let p = api::get::<ProjectPlan>(&format!("/construction/projects/{id}/activities")).await.map_err(|e| e.message())?;
        Ok::<_, String>((r, p))
    });
    let blank = "border-b border-line h-7";
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the form", body: e.clone() } },
        Some(Ok((r, plan))) => {
            let acts: Vec<Activity> = plan.phases.iter().flat_map(|ph| ph.activities.iter().cloned()).filter(|a| a.source == ActivitySource::Plan && !a.archived).collect();
            rsx! {
                Sheet { kind: "paper-form", title: format!("Daily update: {}, {date}", r.title), back: Route::ConstructionDay { id, date },
                    p { class: "text-sm", "Tick one:" }
                    div { class: "flex flex-wrap gap-x-6 gap-y-1 text-sm",
                        for k in DayKind::ALL {
                            span { key: "{k:?}", "\u{2610} {k.label()}" }
                        }
                    }
                    div { class: "grid grid-cols-2 gap-6 text-sm",
                        div { "Workers on site" div { class: blank } }
                        div { "Hours worked (all workers)" div { class: blank } }
                    }
                    table { class: "w-full text-sm", "data-testid": "paper-activities",
                        thead {
                            tr { class: "text-left text-muted",
                                th { class: "font-normal", "Activity" }
                                th { class: "font-normal text-right", "Done so far" }
                                th { class: "font-normal text-right", "Planned" }
                                th { class: "font-normal w-32", "Today" }
                            }
                        }
                        tbody {
                            for a in acts {
                                tr { key: "{a.id}", class: "border-t border-line h-8",
                                    td { "{a.code} {a.name}" }
                                    td { class: "text-right tabular", "{a.physical} {a.unit}" }
                                    td { class: "text-right tabular", "{a.planned} {a.unit}" }
                                    td { div { class: blank } }
                                }
                            }
                        }
                    }
                    for what in ["What is blocking the work", "Inspection concern", "Materials concern", "Notes"] {
                        div { key: "{what}", class: "text-sm", "{what}" div { class: blank } div { class: blank } }
                    }
                    div { class: "grid grid-cols-2 gap-6 text-sm pt-4",
                        div { "Recorded by (name, signature)" div { class: blank } }
                        div { "Verified by (name, signature)" div { class: blank } }
                    }
                }
            }
        }
    };
    out
}

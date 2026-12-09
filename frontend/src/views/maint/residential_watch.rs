//! Residential monitoring and reports (Phase 11B). A check's range stays empty until a person enters it, a metric with
//! no data reads "No data" (never 0), and a finding is resolved by one person and verified by another.
//! Room and equipment labels appear only where a zone page already shows them, so these lists name none.

use chrono::{NaiveDate, Utc};
use dioxus::prelude::*;
use shared::residential::manila_today;
use shared::residential_work::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{date, stamp, BASE};
use super::residential_work::{active_people, fail, looked, use_lookups, words, ResidentialNav};
use super::{MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{current_tab, EmptyState, Modal, PageTabs, SkeletonPage, Spinner};
use crate::state::use_app;

fn range_text(d: &DefinitionRow) -> String {
    let unit = d.unit.clone().filter(|u| !u.trim().is_empty()).map(|u| format!(" {u}")).unwrap_or_default();
    match (d.range_min, d.range_max) {
        (None, None) => "No range entered".into(),
        (Some(a), None) => format!("{a} or more{unit}"),
        (None, Some(b)) => format!("up to {b}{unit}"),
        (Some(a), Some(b)) => format!("{a} to {b}{unit}"),
    }
}

fn severity_tone(s: FindingSeverity) -> &'static str {
    match s {
        FindingSeverity::Critical => "bg-tag-red-bg text-tag-red-text",
        FindingSeverity::High => "bg-tag-amber-bg text-tag-amber-text",
        FindingSeverity::Routine => "bg-tag-blue-bg text-tag-blue-text",
    }
}

fn what_is_checked(d: &DefinitionRow) -> &'static str {
    match (d.room_id, d.equipment_id) {
        (Some(_), _) => "A room",
        (None, Some(_)) => "A piece of equipment",
        _ => "The whole zone",
    }
}

// ------------------------------------------------------------------ one check

#[component]
fn DefinitionLine(d: DefinitionRow, can_log: bool, on_log: EventHandler<DefinitionRow>) -> Element {
    let app = use_app();
    let today = manila_today(Utc::now());
    let frequency = d.frequency_days.filter(|n| *n > 0).map(|n| format!("Every {n} day(s)")).unwrap_or_else(|| "No schedule".into());
    let due = d.next_due.map(|n| date(Some(n))).unwrap_or_else(|| "Not scheduled".into());
    let overdue = d.active && d.next_due.is_some_and(|n| n < today);
    let who = d.responsible_user_id.map(|u| app.user_name(u)).unwrap_or_else(|| "Not assigned".into());
    let evidence = d.last_evidence.map(|e| date(Some(e))).unwrap_or_else(|| "No evidence yet".into());
    let row = d.clone();
    rsx! {
        li { class: "px-4 py-2.5 text-sm space-y-0.5", "data-testid": "res-check", "data-key": "{d.check_key}", "data-active": "{d.active}",
            div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-1",
                span { class: "font-medium", "data-testid": "res-check-label", "{d.check_label}" }
                span { class: "text-muted", "{what_is_checked(&d)}" }
                span { class: "text-muted", "{frequency}" }
                span { class: "text-muted", "data-testid": "res-check-due", "Next due: {due}" }
                if overdue { span { class: "pill bg-tag-amber-bg text-tag-amber-text", "Overdue" } }
                if !d.active { span { class: "pill bg-hover text-muted", "Not active" } }
                span { class: "flex-1" }
                if can_log && d.active {
                    button { class: "btn-secondary text-sm no-print", "data-testid": "res-observe", onclick: move |_| on_log.call(row.clone()), "Log observation" }
                }
            }
            p { class: "text-muted", "data-testid": "res-check-range", "{range_text(&d)} \u{b7} Responsible: {who} \u{b7} Last evidence: {evidence}" }
        }
    }
}

// ------------------------------------------------------------------ the monitoring page

#[component]
pub fn MonitoringPage() -> Element {
    rsx! { MaintGate { residential: true, MonitoringView {} } }
}

const FINDING_STATUSES: [&str; 3] = ["Open", "Resolved", "Verified"];

#[component]
fn MonitoringView() -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut zone = use_signal(String::new);
    let mut status = use_signal(|| "Open".to_string());
    let mut logging = use_signal(|| None::<DefinitionRow>);
    let mut reporting = use_signal(|| false);
    let mut creating = use_signal(|| false);
    let mut resolving = use_signal(|| None::<(Uuid, i32)>);
    let mut mine = use_signal(Vec::<Uuid>::new);
    let mut defs = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<DefinitionRow>>(&format!("{BASE}/monitoring/definitions?zone={}", zone())).await.map_err(|e| e.message())
    });
    let mut finds = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<FindingRow>>(&format!("{BASE}/findings?status={}&zone={}", status(), zone())).await.map_err(|e| e.message())
    });
    let l = looked(lookups);
    let (work, verify, manage) = (app.can(Permission::WorkResidential), app.can(Permission::ManageResidentialAlerts), app.can(Permission::ManageResidential));
    // First load only (a restart keeps the last value): one placeholder, so the two lists don't push each other down as they arrive.
    if defs.read().is_none() || finds.read().is_none() {
        return rsx! { SkeletonPage {} };
    }

    let checks = match &*defs.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the checks", body: e.clone() } },
        Some(Ok(list)) if list.is_empty() => rsx! { EmptyState { icon: "clipboard", title: "No monitoring checks yet", body: "A manager adds a check for a zone. Until one is done, the zone's coverage stays unknown." } },
        Some(Ok(list)) => {
            let mut groups: Vec<(Option<Uuid>, String, Vec<DefinitionRow>)> = vec![];
            for d in list {
                match groups.iter_mut().find(|g| g.0 == Some(d.zone_id)) {
                    Some(g) => g.2.push(d.clone()),
                    None => groups.push((Some(d.zone_id), d.zone_name.clone().unwrap_or_else(|| "Zone".into()), vec![d.clone()])),
                }
            }
            rsx! {
                for (zid, name, items) in groups {
                    section { key: "{zid.unwrap_or_default()}", class: "space-y-1", "data-testid": "res-check-zone", "data-zone": "{name}",
                        h3 { class: "font-semibold", "{name}" }
                        ul { class: "card divide-y divide-line",
                            for d in items {
                                DefinitionLine { key: "{d.id}", d: d.clone(), can_log: work, on_log: move |row: DefinitionRow| logging.set(Some(row)) }
                            }
                        }
                    }
                }
            }
        }
    };

    let findings = match &*finds.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the findings", body: e.clone() } },
        Some(Ok(list)) if list.is_empty() => rsx! { EmptyState { icon: "check", title: "No findings here", body: "Nothing matches this status." } },
        Some(Ok(list)) => rsx! {
            ul { class: "card divide-y divide-line", "data-testid": "res-findings",
                for f in list.iter() {
                    {
                        let (id, version) = (f.id, f.version);
                        rsx! {
                            li { key: "{f.id}", class: "px-4 py-2.5 text-sm flex flex-wrap items-baseline gap-x-3 gap-y-1", "data-testid": "res-finding", "data-status": "{f.status.key()}", "data-severity": "{f.severity.key()}",
                                span { class: "pill {severity_tone(f.severity)}", "{f.severity.key()}" }
                                span { class: "font-medium", "{f.zone_name.clone().unwrap_or_else(|| \"Zone\".into())}" }
                                span { class: "pill bg-hover text-muted", "data-testid": "res-finding-status", "{f.status.key()}" }
                                span { class: "text-muted", "Reported {stamp(f.created_at)}" }
                                span { class: "flex-1" }
                                if work && f.status == FindingStatus::Open {
                                    button { class: "btn-secondary text-sm no-print", "data-testid": "res-finding-resolve", onclick: move |_| resolving.set(Some((id, version))), "Resolve" }
                                }
                                if verify && f.status == FindingStatus::Resolved && !mine().contains(&id) {
                                    button { class: "btn-secondary text-sm no-print", "data-testid": "res-finding-verify", onclick: move |_| {
                                        spawn(async move {
                                            match api::post::<_, FindingRow>(&format!("{BASE}/findings/{id}/verify"), &ActionRequest { version, ..Default::default() }).await {
                                                Ok(_) => { app.success("Verified"); finds.restart(); }
                                                Err(e) => app.error(fail(&e)),
                                            }
                                        });
                                    }, "Verify" }
                                }
                            }
                        }
                    }
                }
            }
        },
    };

    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "res-monitoring-page",
            ResidentialNav { current: "monitoring" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Monitoring" }
                p { class: "text-[15px] text-muted", "The checks each zone needs, what was last seen, and the findings they raise. A zone with no evidence is never shown as fine." }
            }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-mon-zone", "Zone" }
                    select { id: "res-mon-zone", class: "field", "data-testid": "res-mon-zone", value: "{zone}", onchange: move |e| zone.set(e.value()),
                        option { value: "", "All zones" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                    }
                }
                span { class: "flex-1" }
                if manage { button { class: "btn-secondary", "data-testid": "res-new-check", onclick: move |_| creating.set(true), "New check" } }
                if work { button { class: "btn-secondary", "data-testid": "res-report-finding", onclick: move |_| reporting.set(true), "Report finding" } }
            }
            section { class: "space-y-3", "data-testid": "res-checks", {checks} }
            section { class: "space-y-2",
                div { class: "flex flex-wrap items-end gap-3",
                    h2 { class: "text-lg font-semibold flex-1", "Findings" }
                    div {
                        label { class: "label", r#for: "res-find-status", "Status" }
                        select { id: "res-find-status", class: "field", "data-testid": "res-find-status", value: "{status}", onchange: move |e| status.set(e.value()),
                            for s in FINDING_STATUSES { option { key: "{s}", value: "{s}", "{s}" } }
                            option { value: "", "All" }
                        }
                    }
                }
                {findings}
            }
            if manage { CatalogEditor {} }
            if let Some(d) = logging() {
                ObserveModal { def: d, on_close: move |changed: bool| { logging.set(None); if changed { defs.restart(); finds.restart(); } } }
            }
            if reporting() {
                FindingModal { on_close: move |changed: bool| { reporting.set(false); if changed { finds.restart(); } } }
            }
            if creating() {
                CheckModal { on_close: move |changed: bool| { creating.set(false); if changed { defs.restart(); } } }
            }
            if let Some((id, version)) = resolving() {
                ResolveFindingModal { id, version, on_close: move |changed: bool| {
                    resolving.set(None);
                    if changed { mine.write().push(id); finds.restart(); }
                } }
            }
        }
    }
}

// ------------------------------------------------------------------ logging an observation

fn parse_number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok()
}

#[component]
fn ObserveModal(def: DefinitionRow, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut kind = use_signal(|| ResultKind::Observation.key().to_string());
    let mut passed = use_signal(String::new);
    let mut value = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut severity = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let k = ResultKind::parse(&kind()).unwrap_or(ResultKind::Observation);
    let entered = parse_number(&value());
    let verdict = match (k, value().trim().is_empty()) {
        (ResultKind::Numeric, false) if entered.is_none() => Err("The value must be a number.".to_string()),
        _ => validate_observation(k, match passed().as_str() { "pass" => Some(true), "fail" => Some(false), _ => None }, entered, &reason()),
    };
    let id = def.id;
    let save = move |_| {
        spawn(async move {
            let k = ResultKind::parse(&kind()).unwrap_or(ResultKind::Observation);
            busy.set(true);
            let body = ObservationNew {
                observed_at: Utc::now(),
                result_kind: k,
                passed: match passed().as_str() { "pass" => Some(true), "fail" => Some(false), _ => None },
                value: if k == ResultKind::Numeric { parse_number(&value()) } else { None },
                reason: Some(reason()).filter(|r| !r.trim().is_empty()),
                note: String::new(),
                reporter: String::new(),
                finding_severity: FindingSeverity::parse(&severity()),
            };
            match api::post::<_, ObservationRow>(&format!("{BASE}/monitoring/definitions/{id}/observations"), &body).await {
                Ok(o) => {
                    app.success(if o.finding_id.is_some() { "Logged. It is out of range or failed, so a finding was opened." } else { "Observation logged" });
                    on_close.call(true);
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: "Log observation: {def.check_label}", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-observe-form",
                p { class: "text-sm text-muted", "{range_text(&def)}" }
                div {
                    label { class: "label", r#for: "res-obs-kind", "Result" }
                    select { id: "res-obs-kind", class: "field", "data-testid": "res-obs-kind", value: "{kind}", onchange: move |e| kind.set(e.value()),
                        for r in ResultKind::ALL { option { key: "{r.key()}", value: "{r.key()}", "{words(r.key())}" } }
                    }
                }
                if k == ResultKind::PassFail {
                    div {
                        label { class: "label", r#for: "res-obs-passed", "Did it pass?" }
                        select { id: "res-obs-passed", class: "field", "data-testid": "res-obs-passed", value: "{passed}", onchange: move |e| passed.set(e.value()),
                            option { value: "", "Choose" }
                            option { value: "pass", "Pass" }
                            option { value: "fail", "Fail" }
                        }
                    }
                }
                if k == ResultKind::Numeric {
                    div {
                        label { class: "label", r#for: "res-obs-value", "Reading" }
                        input { id: "res-obs-value", r#type: "number", step: "any", class: "field tabular", "data-testid": "res-obs-value", value: "{value}", oninput: move |e| value.set(e.value()) }
                    }
                }
                if matches!(k, ResultKind::NotAccessible | ResultKind::NotApplicable) {
                    div {
                        label { class: "label", r#for: "res-obs-reason", "Why" }
                        input { id: "res-obs-reason", class: "field", "data-testid": "res-obs-reason", placeholder: "Required", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                        p { class: "hint", "A check that could not be done does not count as evidence." }
                    }
                }
                if matches!(k, ResultKind::PassFail | ResultKind::Numeric) {
                    div {
                        label { class: "label", r#for: "res-obs-severity", "Finding severity if it fails" }
                        select { id: "res-obs-severity", class: "field", "data-testid": "res-obs-severity", value: "{severity}", onchange: move |e| severity.set(e.value()),
                            option { value: "", "High (default)" }
                            for s in FindingSeverity::ALL { option { key: "{s.key()}", value: "{s.key()}", "{s.key()}" } }
                        }
                    }
                }
                if let Err(m) = &verdict { p { class: "hint", "data-testid": "res-obs-hint", "{m}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-obs-save", disabled: busy() || verdict.is_err(), onclick: save, "Log" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ findings

#[component]
fn FindingModal(on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut zone = use_signal(String::new);
    let mut severity = use_signal(|| FindingSeverity::High.key().to_string());
    let mut what = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let l = looked(lookups);
    let save = move |_| {
        spawn(async move {
            let Ok(zone_id) = zone().parse::<Uuid>() else { return };
            busy.set(true);
            let body = FindingNew {
                zone_id,
                room_id: None,
                equipment_id: None,
                observation_id: None,
                work_order_id: None,
                severity: FindingSeverity::parse(&severity()).unwrap_or(FindingSeverity::High),
                description: what(),
            };
            match api::post::<_, FindingRow>(&format!("{BASE}/findings"), &body).await {
                Ok(_) => {
                    app.success("Finding reported");
                    on_close.call(true);
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: "Report a finding", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-finding-form",
                div {
                    label { class: "label", r#for: "res-finding-zone", "Zone" }
                    select { id: "res-finding-zone", class: "field", "data-testid": "res-finding-zone", value: "{zone}", onchange: move |e| zone.set(e.value()),
                        option { value: "", "Choose a zone" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-finding-severity", "How serious" }
                    select { id: "res-finding-severity", class: "field", "data-testid": "res-finding-severity", value: "{severity}", onchange: move |e| severity.set(e.value()),
                        for s in FindingSeverity::ALL { option { key: "{s.key()}", value: "{s.key()}", "{s.key()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-finding-what", "What was found" }
                    textarea { id: "res-finding-what", class: "field", rows: "3", "data-testid": "res-finding-what", value: "{what}", oninput: move |e| what.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-finding-save", disabled: busy() || zone().parse::<Uuid>().is_err() || what().trim().is_empty(), onclick: save, "Report" }
                }
            }
        }
    }
}

#[component]
fn ResolveFindingModal(id: Uuid, version: i32, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut note = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            match api::post::<_, FindingRow>(&format!("{BASE}/findings/{id}/resolve"), &ActionRequest { version, note: note(), owner_user_id: None }).await {
                Ok(_) => {
                    app.success("Resolved. Someone else has to verify it.");
                    on_close.call(true);
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: "Resolve this finding", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-resolve-finding-form",
                div {
                    label { class: "label", r#for: "res-finding-note", "What was done" }
                    textarea { id: "res-finding-note", class: "field", rows: "3", "data-testid": "res-finding-note", placeholder: "Required: it stays in the history", value: "{note}", oninput: move |e| note.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-finding-resolve-save", disabled: busy() || note().trim().is_empty(), onclick: save, "Resolve" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ managers: new check and the catalogue

#[component]
fn CheckModal(on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let catalog = use_resource(move || async move { api::get::<Vec<CheckEntry>>(&format!("{BASE}/checks/catalog")).await.unwrap_or_default() });
    let mut zone = use_signal(String::new);
    let mut key = use_signal(String::new);
    let mut every = use_signal(String::new);
    let mut method = use_signal(String::new);
    let mut min = use_signal(String::new);
    let mut max = use_signal(String::new);
    let mut unit = use_signal(String::new);
    let mut owner = use_signal(String::new);
    let mut first = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let l = looked(lookups);
    let entries: Vec<CheckEntry> = (*catalog.read()).clone().unwrap_or_default().into_iter().filter(|c| c.active).collect();
    let people = active_people(app);
    let save = move |_| {
        spawn(async move {
            let Ok(zone_id) = zone().parse::<Uuid>() else { return };
            busy.set(true);
            let body = DefinitionNew {
                zone_id,
                room_id: None,
                equipment_id: None,
                check_key: key(),
                frequency_days: every().trim().parse().ok(),
                method: method(),
                range_min: parse_number(&min()),
                range_max: parse_number(&max()),
                unit: Some(unit()).filter(|u| !u.trim().is_empty()),
                responsible_user_id: owner().parse().ok(),
                next_due: first().parse::<NaiveDate>().ok(),
            };
            match api::post::<_, DefinitionRow>(&format!("{BASE}/monitoring/definitions"), &body).await {
                Ok(_) => {
                    app.success("Check added");
                    on_close.call(true);
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: "New monitoring check", on_close: move |_| on_close.call(false), wide: true,
            div { class: "space-y-3", "data-testid": "res-check-form",
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "res-chk-zone", "Zone" }
                        select { id: "res-chk-zone", class: "field", "data-testid": "res-chk-zone", value: "{zone}", onchange: move |e| zone.set(e.value()),
                            option { value: "", "Choose a zone" }
                            for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-key", "Check" }
                        select { id: "res-chk-key", class: "field", "data-testid": "res-chk-key", value: "{key}", onchange: move |e| key.set(e.value()),
                            option { value: "", "Choose a check" }
                            for c in entries { option { key: "{c.key}", value: "{c.key}", "{c.label}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-every", "Repeat every (days)" }
                        input { id: "res-chk-every", r#type: "number", min: "1", class: "field tabular", "data-testid": "res-chk-every", value: "{every}", oninput: move |e| every.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-first", "First due date (optional)" }
                        input { id: "res-chk-first", r#type: "date", class: "field", "data-testid": "res-chk-first", value: "{first}", oninput: move |e| first.set(e.value()) }
                        p { class: "hint", "Without one, the check reads \u{201c}Not scheduled\u{201d}." }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-min", "Lowest acceptable reading" }
                        input { id: "res-chk-min", r#type: "number", step: "any", class: "field tabular", "data-testid": "res-chk-min", value: "{min}", oninput: move |e| min.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-max", "Highest acceptable reading" }
                        input { id: "res-chk-max", r#type: "number", step: "any", class: "field tabular", "data-testid": "res-chk-max", value: "{max}", oninput: move |e| max.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-unit", "Unit" }
                        input { id: "res-chk-unit", class: "field", "data-testid": "res-chk-unit", value: "{unit}", oninput: move |e| unit.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-chk-owner", "Responsible" }
                        select { id: "res-chk-owner", class: "field", "data-testid": "res-chk-owner", value: "{owner}", onchange: move |e| owner.set(e.value()),
                            option { value: "", "Not assigned" }
                            for (uid, name) in people { option { key: "{uid}", value: "{uid}", "{name}" } }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "res-chk-method", "How to check" }
                    input { id: "res-chk-method", class: "field", "data-testid": "res-chk-method", value: "{method}", oninput: move |e| method.set(e.value()) }
                    p { class: "hint", "The range stays empty until you enter it. Nothing is filled in for you." }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-chk-save", disabled: busy() || zone().parse::<Uuid>().is_err() || key().is_empty(), onclick: save, "Add check" }
                }
            }
        }
    }
}

#[component]
fn CatalogEditor() -> Element {
    let mut data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<CheckEntry>>(&format!("{BASE}/checks/catalog")).await.map_err(|e| e.message())
    });
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the catalogue", body: e.clone() } },
        Some(Ok(list)) => rsx! {
            ul { class: "card divide-y divide-line", "data-testid": "res-catalog",
                for c in list.iter() { CatalogLine { key: "{c.key}", entry: c.clone(), on_saved: move |_| data.restart() } }
            }
        },
    };
    rsx! {
        section { class: "space-y-2", "data-testid": "res-catalog-section",
            h2 { class: "text-lg font-semibold", "Check catalogue" }
            p { class: "text-sm text-muted", "The kinds of check a zone can have. A \u{201c}Proposed\u{201d} check is a suggestion until the owner approves it." }
            {body}
        }
    }
}

#[component]
fn CatalogLine(entry: CheckEntry, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let mut label = use_signal(|| entry.label.clone());
    let mut active = use_signal(|| entry.active);
    let mut busy = use_signal(|| false);
    let e = entry.clone();
    let save = move |_| {
        let e = e.clone();
        spawn(async move {
            busy.set(true);
            let body = CheckUpdate { label: label(), description: e.description.clone(), event_trigger: e.event_trigger.clone(), proposed: e.proposed, active: active() };
            match api::put::<_, CheckEntry>(&format!("{BASE}/checks/catalog/{}", e.key), &body).await {
                Ok(_) => {
                    app.success("Saved");
                    on_saved.call(());
                }
                Err(err) => app.error(fail(&err)),
            }
            busy.set(false);
        });
    };
    rsx! {
        li { class: "px-4 py-2 text-sm flex flex-wrap items-center gap-3", "data-testid": "res-catalog-row", "data-key": "{entry.key}",
            input { class: "field w-56", "aria-label": "Label for {entry.key}", "data-testid": "res-catalog-label", value: "{label}", oninput: move |e| label.set(e.value()) }
            label { class: "flex items-center gap-2",
                input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-catalog-active", checked: active(), onchange: move |e| active.set(e.checked()) }
                "Active"
            }
            if entry.proposed { span { class: "pill bg-hover text-muted", "Proposed" } }
            span { class: "flex-1" }
            button { class: "btn-secondary text-sm", "data-testid": "res-catalog-save", disabled: busy() || label().trim().is_empty(), onclick: save, "Save" }
        }
    }
}

// ------------------------------------------------------------------ a zone's monitoring tab

#[component]
pub fn ZoneMonitoring(zone: Uuid) -> Element {
    let defs = use_resource(use_reactive!(|zone| async move {
        let _ = EPOCH();
        api::get::<Vec<DefinitionRow>>(&format!("{BASE}/monitoring/definitions?zone={zone}")).await.map_err(|e| e.message())
    }));
    let obs = use_resource(use_reactive!(|zone| async move {
        let _ = EPOCH();
        api::get::<Vec<ObservationRow>>(&format!("{BASE}/monitoring/observations?zone={zone}&limit=10")).await.map_err(|e| e.message())
    }));
    let finds = use_resource(use_reactive!(|zone| async move {
        let _ = EPOCH();
        api::get::<Vec<FindingRow>>(&format!("{BASE}/findings?zone={zone}")).await.map_err(|e| e.message())
    }));
    let names: Vec<(Uuid, String)> = match &*defs.read() {
        Some(Ok(list)) => list.iter().map(|d| (d.id, d.check_label.clone())).collect(),
        _ => vec![],
    };
    let checks = match &*defs.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { p { class: "text-sm text-muted", "{e}" } },
        Some(Ok(list)) if list.is_empty() => rsx! { EmptyState { icon: "clipboard", title: "No monitoring checks", body: "No check is set up for this zone, so its coverage is unknown." } },
        Some(Ok(list)) => rsx! {
            ul { class: "divide-y divide-line", "data-testid": "res-zone-checks",
                for d in list.iter() { DefinitionLine { key: "{d.id}", d: d.clone(), can_log: false, on_log: |_| {} } }
            }
        },
    };
    let latest = match &*obs.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { p { class: "text-sm text-muted", "{e}" } },
        Some(Ok(list)) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No observation has been logged for this zone." } },
        Some(Ok(list)) => rsx! {
            ul { class: "divide-y divide-line text-sm", "data-testid": "res-zone-observations",
                for o in list.iter() {
                    li { key: "{o.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-zone-observation",
                        span { class: "tabular text-muted", "{stamp(o.observed_at)}" }
                        span { class: "font-medium", "{names.iter().find(|n| n.0 == o.definition_id).map(|n| n.1.clone()).unwrap_or_else(|| \"Check\".into())}" }
                        span { class: "text-muted", "{outcome(o)}" }
                        if o.finding_id.is_some() { span { class: "pill bg-tag-amber-bg text-tag-amber-text", "Finding opened" } }
                    }
                }
            }
        },
    };
    let found = match &*finds.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { p { class: "text-sm text-muted", "{e}" } },
        Some(Ok(list)) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No findings for this zone." } },
        Some(Ok(list)) => rsx! {
            ul { class: "divide-y divide-line text-sm", "data-testid": "res-zone-findings",
                for f in list.iter() {
                    li { key: "{f.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-zone-finding", "data-status": "{f.status.key()}",
                        span { class: "pill {severity_tone(f.severity)}", "{f.severity.key()}" }
                        span { class: "pill bg-hover text-muted", "{f.status.key()}" }
                        span { class: "text-muted", "Reported {stamp(f.created_at)}" }
                    }
                }
            }
        },
    };
    rsx! {
        section { class: "card", "data-testid": "res-zone-monitoring",
            div { class: "px-4 pt-3 flex items-center gap-2",
                p { class: "font-semibold flex-1", "Checks" }
                Link { to: crate::Route::MaintResidentialMonitoring {}, class: "btn-ghost text-sm", "Open Monitoring" }
            }
            {checks}
        }
        section { class: "card p-4 space-y-2", p { class: "font-semibold", "Latest observations" } {latest} }
        section { class: "card p-4 space-y-2", p { class: "font-semibold", "Findings" } {found} }
    }
}

fn outcome(o: &ObservationRow) -> String {
    match o.result_kind {
        ResultKind::PassFail => if o.passed == Some(true) { "Passed".into() } else { "Failed".into() },
        ResultKind::Numeric => o.value.map(|v| format!("Reading {v}")).unwrap_or_else(|| "Reading".into()),
        ResultKind::Observation => "Observed".into(),
        ResultKind::NotAccessible => "Not accessible".into(),
        ResultKind::NotApplicable => "Not applicable".into(),
    }
}

// ------------------------------------------------------------------ reports

#[component]
pub fn ReportsPage() -> Element {
    rsx! { MaintGate { residential: true, ReportsView {} } }
}

const REPORT_TABS: [&str; 3] = ["Daily", "Weekly", "Monthly"];

#[component]
fn ReportsView() -> Element {
    let app = use_app();
    let mut day = use_signal(|| manila_today(Utc::now()).to_string());
    let kind = current_tab("res-report", &REPORT_TABS);
    let when = day();
    let data = use_resource(use_reactive!(|kind, when| async move {
        let _ = EPOCH();
        api::get::<ResidentialReport>(&format!("{BASE}/reports/{}?date={when}", kind.to_lowercase())).await.map_err(|e| e.message())
    }));
    let download = move |_| {
        spawn(async move {
            let (kind, when) = (current_tab("res-report", &REPORT_TABS), day());
            match api::send_raw("GET", &format!("{BASE}/reports/{}?date={when}&format=csv", kind.to_lowercase()), None).await {
                Ok(text) => crate::views::personnel::save_file(&format!("residential-{}-{when}.csv", kind.to_lowercase()), &text),
                Err(e) => app.error(fail(&e)),
            }
        });
    };
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the report", body: e.clone() } },
        Some(Ok(r)) => {
            let snapshot = r.snapshot_exported_at.map(|t| format!("Imported snapshot exported {}", stamp(t))).unwrap_or_else(|| "No imported snapshot".into());
            rsx! {
                p { class: "text-sm text-muted", "data-testid": "res-report-period", "{r.kind.key()} report \u{b7} {date(Some(r.from))} to {date(Some(r.to))} \u{b7} generated {stamp(r.generated_at)} \u{b7} {snapshot}" }
                p { class: "text-xs text-muted", "Confidential: internal. A figure with no data reads \u{201c}No data\u{201d}, never 0." }
                for s in r.sections.iter() {
                    section { key: "{s.title}", class: "card p-4 space-y-2", "data-testid": "res-report-section",
                        p { class: "font-semibold", "{s.title}" }
                        ul { class: "divide-y divide-line text-sm",
                            for m in s.metrics.iter() {
                                li { key: "{m.key}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-metric", "data-key": "{m.key}", "data-value": "{m.display()}",
                                    span { class: "flex-1", "{m.label}" }
                                    span { class: if m.value.is_none() { "text-muted font-medium" } else { "font-semibold tabular" }, "data-testid": "res-metric-value", "{m.display()}" }
                                    if !m.note.is_empty() { span { class: "text-xs text-muted w-full", "{m.note}" } }
                                }
                            }
                            for b in s.breakdown.iter() {
                                li { key: "{b.label}", class: "py-1.5 flex justify-between", "data-testid": "res-breakdown", span { "{b.label}" } span { class: "tabular", "{b.count}" } }
                            }
                        }
                        if s.metrics.is_empty() && s.breakdown.is_empty() { p { class: "text-sm text-muted", "Nothing to report in this section." } }
                    }
                }
                if r.sections.is_empty() { EmptyState { icon: "clipboard", title: "Nothing to report", body: "This report has no sections for the chosen date." } }
            }
        }
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-reports-page",
            ResidentialNav { current: "reports" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Reports" }
                p { class: "text-[15px] text-muted", "Daily, weekly and monthly figures for the zones you can see." }
            }
            PageTabs { page: "res-report", tabs: REPORT_TABS.to_vec() }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-report-date", "Date" }
                    input { id: "res-report-date", r#type: "date", class: "field w-auto", "data-testid": "res-report-date", value: "{day}", oninput: move |e| if !e.value().is_empty() { day.set(e.value()) } }
                }
                span { class: "flex-1" }
                button { class: "btn-secondary", "data-testid": "res-report-csv", onclick: download, "Download CSV" }
            }
            {body}
        }
    }
}

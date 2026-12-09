//! Residential Maintenance (Phase 10): the overview, the records behind each count, one zone, and the
//! import review. The server counts and decides who sees what; these pages only arrange it.
//! Imported work is history: it is always labelled "Imported, not verified", never shown as closed.

use chrono::{DateTime, Local, NaiveDate, Utc};
use dioxus::prelude::*;
use shared::residential::*;
use shared::residential_work::AlertRow;
use shared::Permission;
use uuid::Uuid;

use super::residential_work::{rule_label, ResidentialNav};
use super::{zone_choices, MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{current_tab, EmptyState, Icon, Modal, PageTabs, Spinner};
use crate::state::{use_app, AppState};
use crate::Route;

pub(super) const BASE: &str = "/maintenance/residential";
const NONE_YET: &str = "No Residential data has been imported yet.";
const BUCKET: &str = "unmapped";

pub(super) fn date(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|| "\u{2014}".into())
}

pub(super) fn stamp(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%b %-d, %Y %H:%M").to_string()
}

fn status_tone(s: ZoneStatus) -> &'static str {
    match s {
        ZoneStatus::Critical => "bg-tag-red-bg text-tag-red-text",
        ZoneStatus::Attention => "bg-tag-amber-bg text-tag-amber-text",
        ZoneStatus::Watch => "bg-tag-blue-bg text-tag-blue-text",
        ZoneStatus::Unknown => "bg-hover text-muted",
        ZoneStatus::VerifiedNormal => "bg-tag-green-bg text-tag-green-text",
    }
}

fn import_label(status: &str) -> &'static str {
    if status == "historical_completed" { "Imported, not verified" } else { "Imported, open" }
}

fn imported_label(o: &OrderRow) -> &'static str {
    if o.verified { "Imported, confirmed" } else { import_label(&o.import_status) }
}

fn zone_param(id: Option<Uuid>) -> String {
    id.map(|i| i.to_string()).unwrap_or_else(|| BUCKET.into())
}

fn items_route(kpi: &str, zone: String, window: Window) -> Route {
    Route::MaintResidentialItems { kpi: kpi.into(), zone, window: window.key().into() }
}

// shortcut: per device, not per account; move to the server when settings sync
fn pref_key(app: AppState, what: &str) -> String {
    format!("residential.{what}.{}", app.user_id().map(|u| u.to_string()).unwrap_or_default())
}

#[component]
fn StatusPill(status: ZoneStatus, coverage_unknown: bool) -> Element {
    let title = if coverage_unknown { "Coverage unknown: monitoring checks are not tracked yet (Phase 11)." } else { "" };
    rsx! { span { class: "pill {status_tone(status)}", title: "{title}", "data-testid": "res-status", "{status.label()}" } }
}

/// The back-to-overview link at the top of the sub pages.
#[component]
fn BackToOverview() -> Element {
    let nav = use_navigator();
    rsx! { button { class: "btn-ghost text-sm no-print", "data-testid": "res-back", onclick: move |_| { nav.push(Route::MaintResidential {}); }, Icon { name: "chevron-left", size: 14 } "Residential overview" } }
}

// ------------------------------------------------------------------ overview

#[component]
pub fn OverviewPage() -> Element {
    rsx! { MaintGate { residential: true, OverviewView {} } }
}

const COLUMNS: [Kpi; 6] = [Kpi::Due, Kpi::PastDatePlans, Kpi::Blocked, Kpi::Unverified, Kpi::AssetExceptions, Kpi::DataQuality];

fn short(k: Kpi) -> &'static str {
    match k {
        Kpi::Due => "Due",
        Kpi::PastDatePlans => "Past-date",
        Kpi::Blocked => "Blocked",
        Kpi::Unverified => "Unverified",
        Kpi::AssetExceptions => "Assets",
        Kpi::DataQuality => "Data quality",
        Kpi::Critical => "Critical",
        Kpi::MonitoringDue => "Monitoring",
    }
}

/// The matrix in the chosen order; the bucket row always stays last. Unsorted keeps the server's order (exceptions first).
fn ordered(zones: &[ZoneRow], key: &str, desc: bool) -> Vec<ZoneRow> {
    let (mut rows, bucket): (Vec<ZoneRow>, Vec<ZoneRow>) = zones.iter().cloned().partition(|z| z.id.is_some());
    match key {
        "" => {}
        "name" => rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        "status" => rows.sort_by_key(|z| z.status),
        k => {
            if let Some(k) = Kpi::parse(k) {
                rows.sort_by_key(|z| z.counts.get(k).unwrap_or(0));
            }
        }
    }
    if desc && !key.is_empty() {
        rows.reverse();
    }
    rows.extend(bucket);
    rows
}

#[component]
fn OverviewView() -> Element {
    let app = use_app();
    let nav = use_navigator();
    let mut window = use_signal(|| crate::util::storage_get(&pref_key(app, "window")).and_then(|s| Window::parse(&s)).unwrap_or_default());
    let mut sort = use_signal(|| {
        let saved = crate::util::storage_get(&pref_key(app, "sort")).unwrap_or_default();
        let (key, dir) = saved.split_once(':').unwrap_or(("", "asc"));
        (key.to_string(), dir == "desc")
    });
    let data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Overview>(&format!("{BASE}/overview?window={}", window().key())).await.map_err(|e| e.message())
    });
    let mut set_window = move |w: Window| {
        crate::util::storage_set(&pref_key(app, "window"), w.key());
        window.set(w);
    };
    let mut sort_by = move |key: String| {
        let (cur, desc) = sort();
        let next = if cur == key { (key, !desc) } else { (key, false) };
        crate::util::storage_set(&pref_key(app, "sort"), &format!("{}:{}", next.0, if next.1 { "desc" } else { "asc" }));
        sort.set(next);
    };

    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load Residential Maintenance", body: e.clone() } },
        Some(Ok(o)) if o.freshness.is_none() => {
            rsx! { EmptyState { icon: "archive", title: NONE_YET, body: "An administrator imports an export with the backend's import-residential command." } }
        }
        Some(Ok(o)) => {
            let w = o.window;
            let fresh = match &o.freshness {
                Some(f) => {
                    let exported = f.exported_at.map(stamp).unwrap_or_else(|| "unknown".into());
                    let approved = if f.approved_override { " \u{b7} approved override" } else { "" };
                    format!("Snapshot exported {exported} \u{b7} imported {} \u{b7} source {}{approved}", stamp(f.imported_at), f.source_hash)
                }
                None => "No import recorded".into(),
            };
            let (key, desc) = sort();
            let rows = ordered(&o.zones, &key, desc);
            let arrow = move |k: &str| if sort().0 == k { if sort().1 { " \u{25be}" } else { " \u{25b4}" } } else { "" };
            let cols: Vec<(String, &'static str)> = std::iter::once(("status".to_string(), "Status")).chain(COLUMNS.iter().map(|k| (k.key().to_string(), short(*k)))).collect();
            rsx! {
                p { class: "text-sm text-muted", "data-testid": "res-freshness", "{fresh}" }
                p { class: "text-xs text-muted", "Imported history only: nothing here was verified in SiteMonitor." }
                div { class: "grid grid-cols-2 lg:grid-cols-4 gap-3", "data-testid": "res-kpis",
                    for k in o.kpis.clone() {
                        {
                            let key = k.key.clone();
                            match k.count {
                                Some(n) => rsx! {
                                    button { key: "{k.key}", class: "card px-4 py-3 text-left", "data-testid": "res-kpi", "data-kpi": "{k.key}", "data-count": "{n}",
                                        onclick: move |_| { nav.push(items_route(&key, String::new(), w)); },
                                        p { class: "text-xs font-medium uppercase tracking-wide text-muted", "{k.label}" }
                                        p { class: "mt-1 text-3xl font-bold tabular", "{n}" }
                                        p { class: "text-xs text-muted", "{k.note}" }
                                    }
                                },
                                None => rsx! {
                                    div { key: "{k.key}", class: "card px-4 py-3", "data-testid": "res-kpi", "data-kpi": "{k.key}", "data-count": "none",
                                        p { class: "text-xs font-medium uppercase tracking-wide text-muted", "{k.label}" }
                                        p { class: "mt-1 text-base font-semibold text-muted", "Not tracked yet" }
                                        p { class: "text-xs text-muted", "{k.note}" }
                                    }
                                },
                            }
                        }
                    }
                }
                section { class: "card p-4 space-y-2 min-w-0", "data-testid": "res-matrix",
                    div { class: "flex flex-wrap items-center gap-2",
                        p { class: "font-semibold flex-1", "Zones" }
                        p { class: "text-xs text-muted", "Coverage is unknown for every zone: monitoring checks arrive in Phase 11." }
                    }
                    if rows.is_empty() {
                        EmptyState { icon: "map", title: "No Residential zones in your reach", body: "Zones appear here once they are linked to a map zone you work in." }
                    } else {
                        div { class: "overflow-x-auto",
                            table { class: "w-full text-sm",
                                thead {
                                    tr { class: "text-left text-xs text-muted",
                                        th { class: "py-1.5 pr-3",
                                            button { class: "font-medium", "data-testid": "res-sort-name", onclick: move |_| sort_by("name".into()), "Zone{arrow(\"name\")}" }
                                        }
                                        for (k, label) in cols.clone() {
                                            th { key: "{k}", class: "py-1.5 px-2 whitespace-nowrap",
                                                button { class: "font-medium", "data-testid": "res-sort-{k}", onclick: { let k = k.clone(); move |_| sort_by(k.clone()) }, "{label}{arrow(&k)}" }
                                            }
                                        }
                                        th { class: "py-1.5 pl-2 text-right", "Rooms" }
                                    }
                                }
                                tbody { class: "divide-y divide-line",
                                    for z in rows {
                                        {
                                            let zid = z.id;
                                            let name = z.name.clone();
                                            rsx! {
                                                tr { key: "{name}", "data-testid": "res-zone-row", "data-zone": "{name}",
                                                    td { class: "py-2 pr-3",
                                                        button { class: "font-medium text-left hover:underline", "data-testid": "res-zone-open",
                                                            onclick: move |_| {
                                                                match zid {
                                                                    Some(id) => { nav.push(Route::MaintResidentialZone { id }); }
                                                                    None => { nav.push(items_route(Kpi::Unverified.key(), BUCKET.into(), w)); }
                                                                }
                                                            },
                                                            "{z.name}"
                                                        }
                                                        if z.id.is_some() && !z.linked {
                                                            span { class: "ml-2 text-xs text-muted", "Not linked to the map" }
                                                        }
                                                    }
                                                    td { class: "py-2 px-2", StatusPill { status: z.status, coverage_unknown: z.coverage_unknown } }
                                                    for k in COLUMNS {
                                                        td { key: "{k.key()}", class: "py-2 px-2 tabular",
                                                            button { class: "hover:underline", "data-testid": "res-cell", "data-kpi": "{k.key()}", "data-count": "{z.counts.get(k).unwrap_or(0)}",
                                                                onclick: move |_| { nav.push(items_route(k.key(), zone_param(zid), w)); },
                                                                "{z.counts.get(k).unwrap_or(0)}"
                                                            }
                                                        }
                                                    }
                                                    td { class: "py-2 pl-2 text-right tabular", "{z.rooms}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                ActionCenterPanel {}
                div { class: "grid gap-4 md:grid-cols-2",
                    section { class: "card p-4 space-y-2", "data-testid": "res-schedule",
                        p { class: "font-semibold", "Scheduled {w.label().to_lowercase()}" }
                        if o.panels.schedule.is_empty() {
                            p { class: "text-sm text-muted", "No plans are scheduled in this window." }
                        } else {
                            ul { class: "divide-y divide-line text-sm",
                                for (i, p) in o.panels.schedule.iter().enumerate() {
                                    li { key: "{i}", class: "py-1.5 flex flex-wrap gap-x-3", "data-testid": "res-plan-line",
                                        span { class: "tabular text-muted", "{date(p.date)}" }
                                        span { class: "font-medium", "{p.activity}" }
                                        span { class: "text-muted", "{p.zone}" }
                                    }
                                }
                            }
                        }
                    }
                    section { class: "card p-4 space-y-2", "data-testid": "res-quality",
                        div { class: "flex items-center gap-2",
                            p { class: "font-semibold flex-1", "Data quality" }
                            button { class: "btn-ghost text-sm no-print", "data-testid": "res-open-review", onclick: move |_| { nav.push(Route::MaintResidentialReview {}); }, "Open the review" }
                        }
                        if o.panels.review_by_rule.is_empty() {
                            p { class: "text-sm text-muted", "No open review items." }
                        } else {
                            ul { class: "divide-y divide-line text-sm",
                                for r in o.panels.review_by_rule.iter() {
                                    li { key: "{r.rule}", class: "py-1.5 flex justify-between", span { "{r.rule}" } span { class: "tabular", "{r.count}" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "res-overview",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Residential Maintenance" }
                p { class: "text-[15px] text-muted", "The imported Residential history by zone: what is scheduled, blocked or needs a look." }
            }
            ResidentialNav { current: "overview" }
            div { class: "flex flex-wrap items-center gap-2 no-print", "data-testid": "res-scope",
                div { class: "flex gap-1", role: "group", "aria-label": "Window",
                    for w in Window::ALL {
                        button {
                            key: "{w.key()}",
                            class: if window() == w { "chip-on rounded-md px-3 py-1.5 text-sm font-medium" } else { "rounded-md px-3 py-1.5 text-sm border border-line hover:bg-hover" },
                            "aria-pressed": window() == w,
                            "data-testid": "res-window-{w.key()}",
                            onclick: move |_| set_window(w),
                            "{w.label()}"
                        }
                    }
                }
                span { class: "flex-1" }
                button { class: "btn-secondary text-sm", "data-testid": "res-print", onclick: move |_| { let _ = document::eval("window.print()"); }, Icon { name: "clipboard", size: 14 } "Print briefing" }
            }
            {body}
        }
    }
}

/// The five open alerts that need someone first (the server's order: severity, deadline, age).
#[component]
fn ActionCenterPanel() -> Element {
    let nav = use_navigator();
    let data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<AlertRow>>(&format!("{BASE}/alerts?lifecycle=open")).await.map_err(|e| e.message())
    });
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { p { class: "text-sm text-muted", "{e}" } },
        Some(Ok(list)) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No open alerts." } },
        Some(Ok(list)) => rsx! {
            ul { class: "divide-y divide-line text-sm",
                for a in list.iter().take(5) {
                    li { key: "{a.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-panel-alert", "data-severity": "{a.severity.key()}",
                        span { class: "font-medium", "{rule_label(a.rule)}" }
                        span { class: "text-muted", "{a.zone_name.clone().unwrap_or_else(|| \"No zone\".into())}" }
                        span { class: "text-muted", "{a.next_action}" }
                    }
                }
            }
        },
    };
    rsx! {
        section { class: "card p-4 space-y-2", "data-testid": "res-action-panel",
            div { class: "flex items-center gap-2",
                p { class: "font-semibold flex-1", "Action Center" }
                button { class: "btn-ghost text-sm no-print", "data-testid": "res-open-actions", onclick: move |_| { nav.push(Route::MaintResidentialAlerts {}); }, "Open the Action Center" }
            }
            {body}
        }
    }
}

// ------------------------------------------------------------------ the records behind a count

#[component]
pub fn RecordsPage(kpi: String, zone: String, window: String) -> Element {
    rsx! { MaintGate { residential: true, ItemsView { kpi, zone, window } } }
}

const PAGE: i64 = 50;

#[component]
fn ItemsView(kpi: String, zone: String, window: String) -> Element {
    let mut offset = use_signal(|| 0_i64);
    let q = format!("kpi={kpi}&zone={zone}&window={window}");
    let data = use_resource(use_reactive!(|q| async move {
        let _ = EPOCH();
        api::get::<ItemsPage>(&format!("{BASE}/items?{q}&limit={PAGE}&offset={}", offset())).await.map_err(|e| e.message())
    }));
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load these records", body: e.clone() } },
        Some(Ok(p)) => {
            let (total, from) = (p.total, offset());
            let to = (from + PAGE).min(total);
            rsx! {
                h1 { class: "text-2xl font-semibold tracking-tight", "data-testid": "res-items-title", "{p.label}" }
                p { class: "text-sm text-muted", "data-testid": "res-items-total", "data-total": "{total}", "{total} records" }
                if p.items.is_empty() {
                    EmptyState { icon: "check", title: "Nothing here", body: "No records match this count." }
                } else {
                    ul { class: "card divide-y divide-line", "data-testid": "res-items",
                        for it in p.items.iter() {
                            li { key: "{it.id}", class: "px-4 py-2.5 text-sm flex flex-wrap items-baseline gap-x-3", "data-testid": "res-item",
                                span { class: "font-medium", "{it.title}" }
                                span { class: "pill bg-hover text-muted", "{it.status}" }
                                if !it.detail.is_empty() { span { class: "text-muted", "{it.detail}" } }
                                span { class: "tabular text-muted", "{date(it.date)}" }
                                span { class: "text-muted", "{it.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                            }
                        }
                    }
                    if total > PAGE {
                        div { class: "flex items-center gap-2 no-print",
                            button { class: "btn-secondary", disabled: from == 0, onclick: move |_| offset.set((from - PAGE).max(0)), "Previous" }
                            span { class: "text-sm text-muted tabular", "{from + 1}\u{2013}{to} of {total}" }
                            button { class: "btn-secondary", disabled: to >= total, onclick: move |_| offset.set(from + PAGE), "Next" }
                        }
                    }
                }
            }
        }
    };
    rsx! { div { class: "space-y-3 rise-in", "data-testid": "res-items-page", ResidentialNav { current: "overview" } BackToOverview {} {body} } }
}

// ------------------------------------------------------------------ one zone

#[component]
pub fn ZonePage(id: Uuid) -> Element {
    rsx! { MaintGate { residential: true, ZoneView { id } } }
}

const ZONE_TABS: [&str; 7] = ["Overview", "Rooms", "Work", "Monitoring", "Equipment", "Permissions", "History"];

#[component]
fn ZoneView(id: Uuid) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let mut linking = use_signal(|| false);
    let mut creating = use_signal(|| false);
    let mut data = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<ZoneDetail>(&format!("{BASE}/zones/{id}")).await.map_err(|e| e.message())
    }));
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't open this zone", body: e.clone() } },
        Some(Ok(d)) => {
            let z = &d.zone;
            let open = current_tab("res-zone", &ZONE_TABS);
            let window = Window::default();
            let area = z.area_label.clone().unwrap_or_else(|| "Not linked to a map zone".into());
            let thresholds = match (z.warning_threshold_days, z.overdue_threshold_days) {
                (None, None) => "No thresholds in the export".to_string(),
                (w, o) => format!("Warning after {} days \u{b7} overdue after {} days", w.map_or("\u{2014}".into(), |d| d.to_string()), o.map_or("\u{2014}".into(), |d| d.to_string())),
            };
            let tab = match open {
                "Rooms" => rsx! {
                    if d.rooms.is_empty() {
                        EmptyState { icon: "home", title: "No rooms", body: "The export lists no rooms for this zone." }
                    } else {
                        ul { class: "card divide-y divide-line", "data-testid": "res-rooms",
                            for r in d.rooms.iter() { li { key: "{r.id}", class: "px-4 py-2 text-sm", "data-testid": "res-room", "{r.label}" } }
                        }
                    }
                },
                "Monitoring" => rsx! { super::residential_watch::ZoneMonitoring { zone: id } },
                "Equipment" => rsx! { super::residential_assets::EquipmentList { zone: Some(id), can_add: !z.historical } },
                "Permissions" => rsx! { super::residential_access::AccessList { zone: Some(id), order: String::new(), can_ask: !z.historical } },
                "Work" => rsx! {
                    section { class: "card p-4 space-y-2", "data-testid": "res-orders",
                        div { class: "flex items-center gap-2",
                            p { class: "font-semibold flex-1", "Work orders, newest first" }
                            if app.can(Permission::WorkResidential) && !z.historical {
                                button { class: "btn-primary text-sm no-print", "data-testid": "res-new-order", onclick: move |_| creating.set(true), "New work order" }
                            }
                        }
                        if d.orders.is_empty() { p { class: "text-sm text-muted", "No work orders for this zone yet." } }
                        ul { class: "divide-y divide-line text-sm",
                            for o in d.orders.iter() {
                                li { key: "{o.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-order", "data-origin": "{o.origin}",
                                    span { class: "tabular text-muted", "{date(o.scheduled_date)}" }
                                    span { class: "font-medium", "{o.activity}" }
                                    if o.origin == "native" {
                                        span { class: "pill bg-hover text-muted", "data-testid": "res-order-lifecycle", "{o.lifecycle.clone().unwrap_or_default()}" }
                                    } else {
                                        span { class: "pill bg-hover text-muted", "{imported_label(o)}" }
                                    }
                                    span { class: "text-muted", "{o.tasks} tasks" }
                                    if o.origin == "native" {
                                        Link { to: Route::MaintResidentialOrder { id: o.id }, class: "btn-ghost text-sm", "data-testid": "res-order-open", "Open" }
                                    }
                                }
                            }
                        }
                    }
                    section { class: "card p-4 space-y-2", "data-testid": "res-plans",
                        p { class: "font-semibold", "Plans" }
                        if d.plans.is_empty() { p { class: "text-sm text-muted", "No plans are scheduled for this zone." } }
                        ul { class: "divide-y divide-line text-sm",
                            for p in d.plans.iter() {
                                li { key: "{p.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-plan",
                                    span { class: "tabular text-muted", "{date(p.scheduled_date)}" }
                                    span { class: "font-medium", "{p.activity}" }
                                    span { class: "pill bg-hover text-muted", "{p.status}" }
                                    if p.zone_wide { span { class: "text-muted", "Zone-wide" } }
                                }
                            }
                        }
                    }
                },
                "History" => rsx! {
                    if d.timeline.is_empty() {
                        EmptyState { icon: "archive", title: "No history", body: "Nothing was imported for this zone." }
                    } else {
                        ul { class: "card divide-y divide-line", "data-testid": "res-timeline",
                            for (i, t) in d.timeline.iter().enumerate() {
                                li { key: "{i}", class: "px-4 py-2.5 text-sm space-y-0.5", "data-testid": "res-event", "data-kind": "{t.kind}",
                                    div { class: "flex flex-wrap items-baseline gap-x-3",
                                        span { class: "tabular text-muted", "{t.at.map(stamp).unwrap_or_else(|| \"\u{2014}\".into())}" }
                                        span { class: "font-medium", "{t.title}" }
                                        span { class: "pill bg-hover text-muted", "{t.status}" }
                                        span { class: "text-muted", "{t.actor}" }
                                    }
                                    if !t.note.is_empty() { p { class: "text-muted", "{t.note}" } }
                                }
                            }
                        }
                    }
                },
                _ => rsx! {
                    div { class: "grid grid-cols-2 lg:grid-cols-3 gap-3", "data-testid": "res-zone-counts",
                        for k in COLUMNS {
                            button { key: "{k.key()}", class: "card px-4 py-3 text-left", "data-testid": "res-zone-kpi", "data-kpi": "{k.key()}", "data-count": "{z.counts.get(k).unwrap_or(0)}",
                                onclick: move |_| { nav.push(items_route(k.key(), id.to_string(), window)); },
                                p { class: "text-xs font-medium uppercase tracking-wide text-muted", "{k.label()}" }
                                p { class: "mt-1 text-2xl font-bold tabular", "{z.counts.get(k).unwrap_or(0)}" }
                            }
                        }
                    }
                    section { class: "card p-4 space-y-2",
                        p { class: "font-semibold", "Next plans" }
                        if d.plans.is_empty() { p { class: "text-sm text-muted", "No plans are scheduled for this zone." } }
                        ul { class: "divide-y divide-line text-sm",
                            for p in d.plans.iter().take(5) {
                                li { key: "{p.id}", class: "py-1.5 flex flex-wrap gap-x-3", span { class: "tabular text-muted", "{date(p.scheduled_date)}" } span { class: "font-medium", "{p.activity}" } }
                            }
                        }
                    }
                    section { class: "card p-4 space-y-2", "data-testid": "res-zone-review",
                        p { class: "font-semibold", "Open review items" }
                        if d.review.is_empty() { p { class: "text-sm text-muted", "None for this zone." } }
                        ul { class: "divide-y divide-line text-sm",
                            for r in d.review.iter() {
                                li { key: "{r.id}", class: "py-1.5", span { class: "font-medium", "{r.rule}" } span { class: "text-muted", " \u{b7} {r.detail}" } }
                            }
                        }
                    }
                },
            };
            rsx! {
                div { class: "flex flex-wrap items-center gap-3",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "data-testid": "res-zone-name", "{z.name}" }
                    StatusPill { status: z.status, coverage_unknown: z.coverage_unknown }
                    span { class: "flex-1" }
                    if app.can(Permission::ManageResidential) && !z.historical {
                        button { class: "btn-secondary text-sm no-print", "data-testid": "res-link", onclick: move |_| linking.set(true), Icon { name: "map", size: 14 } "Link to map zone" }
                    }
                }
                p { class: "text-sm text-muted", "data-testid": "res-zone-area", "{area} \u{b7} {thresholds}" }
                PageTabs { page: "res-zone", tabs: ZONE_TABS.to_vec() }
                {tab}
                if creating() {
                    super::residential_work::NewOrderModal { zone: Some(id), on_close: move |_| { creating.set(false); data.restart(); } }
                }
                if linking() {
                    LinkModal { zone: id, current: z.spatial_area_id, on_close: move |changed: bool| { linking.set(false); if changed { data.restart(); } } }
                }
            }
        }
    };
    rsx! { div { class: "space-y-3 rise-in", "data-testid": "res-zone-page", ResidentialNav { current: "overview" } BackToOverview {} {body} } }
}

#[component]
fn LinkModal(zone: Uuid, current: Option<Uuid>, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut area = use_signal(|| current.map(|a| a.to_string()).unwrap_or_default());
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let choices = zone_choices(app);
    let save = move |_| async move {
        busy.set(true);
        let chosen = Some(area()).filter(|a| !a.is_empty()).and_then(|a| a.parse::<Uuid>().ok());
        let body = LinkAreaRequest { spatial_area_id: chosen, reason: reason() };
        match api::put::<_, serde_json::Value>(&format!("{BASE}/zones/{zone}/area"), &body).await {
            Ok(_) => {
                app.success(if chosen.is_some() { "Zone linked to the map" } else { "Zone unlinked from the map" });
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "Link to map zone", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-link-form",
                p { class: "text-sm text-muted", "People working in the chosen map zone will see this Residential zone." }
                div {
                    label { class: "label", r#for: "res-area", "Map zone" }
                    select { id: "res-area", class: "field", "data-testid": "res-area", value: "{area}", onchange: move |e| area.set(e.value()),
                        option { value: "", "Not linked" }
                        for (id, label, _) in choices { option { key: "{id}", value: "{id}", selected: area() == id.to_string(), "{label}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-reason", "Why" }
                    input { id: "res-reason", class: "field", "data-testid": "res-reason", placeholder: "Required: it stays in the history", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-link-save", disabled: busy() || reason().trim().is_empty(), onclick: save, "Save" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the import review

#[component]
pub fn ReviewPage() -> Element {
    rsx! { MaintGate { residential: true, ReviewView {} } }
}

const RULES: [&str; 14] = [
    "UnmappedZone", "UnmappedRoom", "UnresolvedAsset", "UnresolvedActivity", "OrphanTask", "IncompleteTaskUnderCompleted", "NameMatch", "MissingSupervisor",
    "StaleReminder", "DefectNote", "UnknownKey", "UnknownCollection", "BadTimestamp", "Duplicate",
];

#[component]
fn ReviewView() -> Element {
    let app = use_app();
    let mut status = use_signal(|| "Open".to_string());
    let mut rule = use_signal(String::new);
    let mut resolving = use_signal(|| None::<Uuid>);
    let mut data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<ReviewRow>>(&format!("{BASE}/review?status={}&rule={}", status(), rule())).await.map_err(|e| e.message())
    });
    let manage = app.can(Permission::ManageResidential);
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the review", body: e.clone() } },
        Some(Ok(list)) if list.is_empty() => rsx! { EmptyState { icon: "check", title: "Nothing to review", body: "No items match these filters." } },
        Some(Ok(list)) => rsx! {
            ul { class: "card divide-y divide-line", "data-testid": "res-review",
                for r in list.iter() {
                    {
                        let id = r.id;
                        rsx! {
                            li { key: "{r.id}", class: "px-4 py-2.5 text-sm space-y-0.5", "data-testid": "res-review-item", "data-status": "{r.status}",
                                div { class: "flex flex-wrap items-baseline gap-x-3",
                                    span { class: "font-medium", "{r.rule}" }
                                    span { class: "pill bg-hover text-muted", "{r.status}" }
                                    span { class: "text-muted", "{r.collection} \u{b7} {r.source_key}" }
                                    span { class: "text-muted", "{r.zone_name.clone().unwrap_or_else(|| \"No zone\".into())}" }
                                    span { class: "flex-1" }
                                    if manage && r.status == "Open" {
                                        button { class: "btn-secondary text-sm", "data-testid": "res-resolve", onclick: move |_| resolving.set(Some(id)), "Resolve" }
                                    }
                                }
                                p { class: "text-muted", "{r.detail}" }
                                if let Some(res) = r.resolution.as_ref() { p { class: "text-muted", "Resolved: {res}" } }
                            }
                        }
                    }
                }
            }
        },
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-review-page",
            ResidentialNav { current: "review" }
            BackToOverview {}
            h1 { class: "text-2xl font-semibold tracking-tight", "Import review" }
            p { class: "text-sm text-muted", "Things the importer could not settle by itself. Nothing is changed in the imported history." }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-status-filter", "Status" }
                    select { id: "res-status-filter", class: "field", "data-testid": "res-filter-status", value: "{status}", onchange: move |e| status.set(e.value()),
                        option { value: "Open", "Open" }
                        option { value: "Resolved", "Resolved" }
                        option { value: "", "Both" }
                    }
                }
                div {
                    label { class: "label", r#for: "res-rule-filter", "Rule" }
                    select { id: "res-rule-filter", class: "field", "data-testid": "res-filter-rule", value: "{rule}", onchange: move |e| rule.set(e.value()),
                        option { value: "", "All rules" }
                        for r in RULES { option { key: "{r}", value: "{r}", "{r}" } }
                    }
                }
            }
            {body}
            if let Some(id) = resolving() {
                ResolveModal { id, on_close: move |changed: bool| { resolving.set(None); if changed { data.restart(); } } }
            }
        }
    }
}

#[component]
fn ResolveModal(id: Uuid, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut resolution = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let save = move |_| async move {
        busy.set(true);
        match api::post::<_, ReviewRow>(&format!("{BASE}/review/{id}/resolve"), &ResolveRequest { resolution: resolution() }).await {
            Ok(_) => {
                app.success("Review item resolved");
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "Resolve this item", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-resolve-form",
                div {
                    label { class: "label", r#for: "res-resolution", "How it was resolved" }
                    input { id: "res-resolution", class: "field", "data-testid": "res-resolution", placeholder: "Required: it stays in the history", value: "{resolution}", oninput: move |e| resolution.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-resolve-save", disabled: busy() || resolution().trim().is_empty(), onclick: save, "Resolve" }
                }
            }
        }
    }
}

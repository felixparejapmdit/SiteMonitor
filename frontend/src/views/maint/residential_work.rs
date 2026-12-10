//! Residential work (Phase 11B): the sub-navigation, the Action Center, work orders and plans.
//! The server counts and decides who may do what; these pages only arrange it and show its answer plainly.
//! Acknowledging an alert never reads as resolving it, and imported work always reads "Imported, not verified".

use chrono::NaiveDate;
use dioxus::prelude::*;
use serde::Deserialize;
use shared::residential::*;
use shared::residential_assets::NO_PERMISSION;
use shared::residential_work::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{date, stamp, BASE};
use super::{MaintGate, EPOCH};
use crate::api::{self, ApiFail};
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::{use_app, AppState};
use crate::Route;

const STALE: &str = "Someone else changed this; reload to see their change";
const PAGE: i64 = 50;

/// What the server said, plainly. A version conflict (the server's "Someone else changed this ...") reads as the
/// stale message; every other 409 (no access permission, already answered, ...) shows the server's own words.
pub(super) fn fail(e: &ApiFail) -> String {
    match e {
        ApiFail::Server(409, m) if m.starts_with("Someone else changed") => STALE.into(),
        other => other.message(),
    }
}

/// The alert rule as words (the four Phase 12 rules have names of their own).
pub(super) fn rule_label(r: AlertRule) -> String {
    match r {
        AlertRule::AssetRepair => "Equipment repair".into(),
        AlertRule::Eol => "End of life".into(),
        AlertRule::PermissionBlocked => "Work waiting for access permission".into(),
        AlertRule::Replacement => "Replacement request".into(),
        other => words(other.key()),
    }
}

/// "PastScheduledDate" as "Past scheduled date".
pub(super) fn words(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn severity_tone(s: AlertSeverity) -> &'static str {
    match s {
        AlertSeverity::Critical => "bg-tag-red-bg text-tag-red-text",
        AlertSeverity::High => "bg-tag-amber-bg text-tag-amber-text",
        AlertSeverity::Routine => "bg-tag-blue-bg text-tag-blue-text",
    }
}

// ------------------------------------------------------------------ sub-navigation

const NAV: [(&str, &str); 10] = [
    ("overview", "Overview"),
    ("alerts", "Action Center"),
    ("work", "Work"),
    ("plans", "Plans"),
    ("monitoring", "Monitoring"),
    ("equipment", "Equipment"),
    ("access", "Access"),
    ("replacements", "Replacements"),
    ("reports", "Reports"),
    ("review", "Review"),
];

fn nav_route(key: &str) -> Route {
    match key {
        "alerts" => Route::MaintResidentialAlerts {},
        "work" => Route::MaintResidentialWork {},
        "plans" => Route::MaintResidentialPlans {},
        "monitoring" => Route::MaintResidentialMonitoring {},
        "equipment" => Route::MaintResidentialEquipment {},
        "access" => Route::MaintResidentialAccess { zone: String::new(), order: String::new() },
        "replacements" => Route::MaintResidentialReplacements {},
        "reports" => Route::MaintResidentialReports {},
        "review" => Route::MaintResidentialReview {},
        _ => Route::MaintResidential {},
    }
}

/// The Residential sections for the sidebar, for people who can open them.
pub fn sections(app: AppState) -> Vec<(&'static str, Route)> {
    if !app.can(Permission::ViewResidential) {
        return vec![];
    }
    NAV.iter().map(|(key, label)| (*label, nav_route(key))).collect()
}

/// The links at the top of every Residential page. Every page here needs "See Residential Maintenance",
/// so a link appears only for people who can open it.
#[component]
pub fn ResidentialNav(current: &'static str) -> Element {
    let app = use_app();
    if !app.can(Permission::ViewResidential) {
        return rsx! {};
    }
    rsx! {
        nav { class: "flex flex-wrap gap-1 no-print", "aria-label": "Residential sections", "data-testid": "res-nav",
            for (key, label) in NAV {
                Link {
                    key: "{key}",
                    to: nav_route(key),
                    class: if key == current { "chip-on rounded-md px-3 py-1.5 text-sm font-medium" } else { "rounded-md px-3 py-1.5 text-sm border border-line hover:bg-hover" },
                    "data-testid": "res-nav-{key}",
                    "aria-current": if key == current { "page" } else { "false" },
                    "{label}"
                }
            }
        }
    }
}

// ------------------------------------------------------------------ lookups

#[derive(Clone, PartialEq, Deserialize)]
pub(super) struct Activity {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Lookups {
    pub zones: Vec<ZoneRow>,
    pub activities: Vec<Activity>,
}

impl Lookups {
    pub fn zone(&self, id: Option<Uuid>) -> String {
        id.and_then(|id| self.zones.iter().find(|z| z.id == Some(id)).map(|z| z.name.clone())).unwrap_or_else(|| "Unmapped / historical".into())
    }

    pub fn activity(&self, id: Option<Uuid>) -> String {
        id.and_then(|id| self.activities.iter().find(|a| a.id == id).map(|a| a.name.clone())).unwrap_or_else(|| "Activity not in the catalogue".into())
    }

    /// Live zones a new record can go into.
    pub fn live_zones(&self) -> Vec<(Uuid, String)> {
        self.zones.iter().filter(|z| !z.historical).filter_map(|z| z.id.map(|id| (id, z.name.clone()))).collect()
    }
}

pub(super) fn use_lookups() -> Resource<Lookups> {
    use_resource(move || async move {
        let zones = api::get::<Overview>(&format!("{BASE}/overview")).await.map(|o| o.zones).unwrap_or_default();
        let activities = api::get::<Vec<Activity>>(&format!("{BASE}/activities")).await.unwrap_or_default();
        Lookups { zones, activities }
    })
}

pub(super) fn looked(r: Resource<Lookups>) -> Lookups {
    (*r.read()).clone().unwrap_or_default()
}

/// Active staff accounts, for "who owns this".
pub(super) fn active_people(app: AppState) -> Vec<(Uuid, String)> {
    app.users.read().iter().filter(|u| u.is_active && u.role.is_staff()).map(|u| (u.id, u.name.clone())).collect()
}

// ------------------------------------------------------------------ the Action Center

#[component]
pub fn AlertsPage() -> Element {
    rsx! { MaintGate { residential: true, AlertsView {} } }
}

const LIFECYCLES: [&str; 5] = ["Open", "Acknowledged", "Assigned", "Resolved", "Verified"];

fn lifecycle_label(l: AlertLifecycle) -> &'static str {
    match l {
        AlertLifecycle::Open => "Open",
        AlertLifecycle::Acknowledged => "Acknowledged, still open",
        AlertLifecycle::Assigned => "Assigned, still open",
        AlertLifecycle::Resolved => "Resolved, not yet verified",
        AlertLifecycle::Verified => "Verified",
    }
}

async fn alert_call(app: AppState, id: Uuid, verb: &str, req: ActionRequest) -> bool {
    match api::post::<_, AlertRow>(&format!("{BASE}/alerts/{id}/{verb}"), &req).await {
        Ok(_) => true,
        Err(e) => {
            app.error(fail(&e));
            false
        }
    }
}

#[component]
fn AlertsView() -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut lifecycle = use_signal(|| "open".to_string());
    let mut severity = use_signal(String::new);
    let mut zone = use_signal(String::new);
    let mut sweep = use_signal(|| None::<SweepSummary>);
    let mut busy = use_signal(|| false);
    let mut acting = use_signal(|| None::<(Uuid, i32, &'static str)>);
    // Whoever resolves an alert here can't verify it (the server enforces it; this only hides the button).
    let mut mine = use_signal(Vec::<Uuid>::new);
    let mut data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<AlertRow>>(&format!("{BASE}/alerts?lifecycle={}&zone={}", lifecycle(), zone())).await.map_err(|e| e.message())
    });
    let manage = app.can(Permission::ManageResidentialAlerts);
    let l = looked(lookups);

    let run_sweep = move |_| {
        spawn(async move {
            busy.set(true);
            match api::post::<_, SweepSummary>(&format!("{BASE}/alerts/sweep"), &()).await {
                Ok(s) => {
                    sweep.set(Some(s));
                    data.restart();
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };

    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the alerts", body: e.clone() } },
        Some(Ok(all)) => {
            let sev = severity();
            let list: Vec<&AlertRow> = all.iter().filter(|a| sev.is_empty() || a.severity.key() == sev).collect();
            let open_critical = all.iter().filter(|a| a.severity == AlertSeverity::Critical && a.lifecycle.is_open()).count();
            let shown = list.len();
            if list.is_empty() {
                rsx! { EmptyState { icon: "check", title: "No alerts here", body: "Nothing matches these filters. Run a sweep to check the conditions again." } }
            } else {
                rsx! {
                    p { class: "text-sm text-muted", "data-testid": "res-alert-count", "data-total": "{shown}", "data-open-critical": "{open_critical}", "{shown} alerts" }
                    ul { class: "card divide-y divide-line", "data-testid": "res-alerts",
                        for a in list {
                            {
                                let (id, version) = (a.id, a.version);
                                let owner = a.owner_user_id.map(|u| app.user_name(u));
                                let open = a.lifecycle.is_open();
                                rsx! {
                                    li { key: "{a.id}", class: "px-4 py-3 text-sm space-y-1", "data-testid": "res-alert", "data-severity": "{a.severity.key()}", "data-lifecycle": "{a.lifecycle.key()}", "data-rule": "{a.rule.key()}",
                                        div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-1",
                                            span { class: "font-medium", "data-testid": "res-alert-rule", "{rule_label(a.rule)}" }
                                            span { class: "pill {severity_tone(a.severity)}", "data-testid": "res-alert-severity", "{a.severity.key()}" }
                                            span { class: "text-muted", "{a.zone_name.clone().unwrap_or_else(|| \"No zone\".into())}" }
                                            span { class: "pill bg-hover text-muted", "data-testid": "res-alert-lifecycle", "{lifecycle_label(a.lifecycle)}" }
                                            if a.reopened_count > 0 { span { class: "text-muted", "data-testid": "res-alert-reopened", "Reopened {a.reopened_count} time(s)" } }
                                        }
                                        p { "data-testid": "res-alert-next", "{a.next_action}" }
                                        p { class: "text-xs text-muted", "data-testid": "res-alert-escalation", "Escalation due at {stamp(a.escalation_due_at)}" }
                                        if a.quiet { p { class: "text-xs text-muted", "Quiet hours: the notification is held back, the alert is still listed." } }
                                        if let Some(o) = owner { p { class: "text-xs text-muted", "Owner: {o}" } }
                                        if manage {
                                            div { class: "flex flex-wrap gap-2 pt-1 no-print",
                                                if a.lifecycle == AlertLifecycle::Open {
                                                    button { class: "btn-secondary text-sm", "data-testid": "res-alert-ack", onclick: move |_| {
                                                        spawn(async move {
                                                            if alert_call(app, id, "ack", ActionRequest { version, ..Default::default() }).await {
                                                                app.success("Acknowledged. The alert stays open until someone resolves it.");
                                                                data.restart();
                                                            }
                                                        });
                                                    }, "Acknowledge" }
                                                }
                                                if open {
                                                    button { class: "btn-secondary text-sm", "data-testid": "res-alert-assign", onclick: move |_| acting.set(Some((id, version, "assign"))), "Assign" }
                                                    button { class: "btn-secondary text-sm", "data-testid": "res-alert-resolve", onclick: move |_| acting.set(Some((id, version, "resolve"))), "Resolve" }
                                                }
                                                if a.lifecycle == AlertLifecycle::Resolved && !mine().contains(&id) {
                                                    button { class: "btn-secondary text-sm", "data-testid": "res-alert-verify", onclick: move |_| {
                                                        spawn(async move {
                                                            if alert_call(app, id, "verify", ActionRequest { version, ..Default::default() }).await {
                                                                app.success("Verified");
                                                                data.restart();
                                                            }
                                                        });
                                                    }, "Verify" }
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
    };

    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-alerts-page",
            ResidentialNav { current: "alerts" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Action Center" }
                p { class: "text-[15px] text-muted", "Open Residential alerts: the most severe and the most overdue first. Acknowledging an alert does not resolve it." }
            }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-alert-filter-lifecycle", "Status" }
                    select { id: "res-alert-filter-lifecycle", class: "field", "data-testid": "res-alert-filter-lifecycle", value: "{lifecycle}", onchange: move |e| lifecycle.set(e.value()),
                        option { value: "open", "Needs action (open)" }
                        option { value: "", "All" }
                        for s in LIFECYCLES { option { key: "{s}", value: "{s}", "{s}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-alert-filter-severity", "Severity" }
                    select { id: "res-alert-filter-severity", class: "field", "data-testid": "res-alert-filter-severity", value: "{severity}", onchange: move |e| severity.set(e.value()),
                        option { value: "", "All severities" }
                        for s in AlertSeverity::ALL { option { key: "{s.key()}", value: "{s.key()}", "{s.key()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-alert-filter-zone", "Zone" }
                    select { id: "res-alert-filter-zone", class: "field", "data-testid": "res-alert-filter-zone", value: "{zone}", onchange: move |e| zone.set(e.value()),
                        option { value: "", "All zones" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                    }
                }
                span { class: "flex-1" }
                if manage {
                    button { class: "btn-secondary", "data-testid": "res-sweep", disabled: busy(), onclick: run_sweep, Icon { name: "refresh", size: 14 } "Run sweep" }
                }
            }
            if let Some(s) = sweep() {
                p { class: "card px-4 py-2 text-sm", "data-testid": "res-sweep-summary", "data-created": "{s.created}", "data-reopened": "{s.reopened}", "data-kept": "{s.kept}",
                    "Sweep done: {s.created} new, {s.reopened} reopened, {s.kept} already open." }
            }
            {body}
            if let Some((id, version, kind)) = acting() {
                AlertModal { id, version, kind, on_close: move |changed: bool| {
                    acting.set(None);
                    if changed {
                        if kind == "resolve" { mine.write().push(id); }
                        data.restart();
                    }
                } }
            }
        }
    }
}

#[component]
fn AlertModal(id: Uuid, version: i32, kind: &'static str, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let people = active_people(app);
    let mut note = use_signal(String::new);
    let mut owner = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let resolving = kind == "resolve";
    let ready = if resolving { !note().trim().is_empty() } else { owner().parse::<Uuid>().is_ok() };
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            let req = ActionRequest { version, note: note(), owner_user_id: owner().parse().ok() };
            if alert_call(app, id, kind, req).await {
                app.success(if resolving { "Resolved. Someone else has to verify it." } else { "Assigned" });
                on_close.call(true);
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: if resolving { "Resolve this alert" } else { "Assign this alert" }, on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-alert-form",
                if resolving {
                    div {
                        label { class: "label", r#for: "res-alert-note", "What was done" }
                        textarea { id: "res-alert-note", class: "field", rows: "3", "data-testid": "res-alert-note", placeholder: "Required: it stays in the history", value: "{note}", oninput: move |e| note.set(e.value()) }
                    }
                } else {
                    div {
                        label { class: "label", r#for: "res-alert-owner", "Who owns it" }
                        select { id: "res-alert-owner", class: "field", "data-testid": "res-alert-owner", value: "{owner}", onchange: move |e| owner.set(e.value()),
                            option { value: "", "Choose a person" }
                            for (uid, name) in people { option { key: "{uid}", value: "{uid}", "{name}" } }
                        }
                    }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-alert-save", disabled: busy() || !ready, onclick: save, if resolving { "Resolve" } else { "Assign" } }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the work orders list

#[derive(Clone, PartialEq, Deserialize)]
struct OrdersPage {
    items: Vec<WorkOrderView>,
    total: i64,
}

/// Native work shows its lifecycle; imported work is history and is never shown as closed.
fn order_status(o: &WorkOrderView) -> String {
    match (&o.lifecycle, o.verified) {
        (Some(l), _) => l.clone(),
        (None, true) => "Imported, confirmed".into(),
        (None, false) => "Imported, not verified".into(),
    }
}

#[component]
pub fn WorkPage() -> Element {
    rsx! { MaintGate { residential: true, WorkView {} } }
}

#[component]
fn WorkView() -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut zone = use_signal(String::new);
    let mut lifecycle = use_signal(String::new);
    let mut origin = use_signal(String::new);
    let mut offset = use_signal(|| 0_i64);
    let mut creating = use_signal(|| false);
    let data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<OrdersPage>(&format!("{BASE}/work-orders?zone={}&lifecycle={}&origin={}&limit={PAGE}&offset={}", zone(), lifecycle(), origin(), offset())).await.map_err(|e| e.message())
    });
    let l = looked(lookups);
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the work orders", body: e.clone() } },
        Some(Ok(p)) if p.items.is_empty() => rsx! { EmptyState { icon: "wrench", title: "No work orders", body: "Nothing matches these filters. Convert a plan or start a new work order." } },
        Some(Ok(p)) => {
            let (total, from) = (p.total, offset());
            let to = (from + PAGE).min(total);
            rsx! {
                p { class: "text-sm text-muted", "data-testid": "res-work-total", "data-total": "{total}", "{total} work orders" }
                ul { class: "card divide-y divide-line", "data-testid": "res-work-list",
                    for o in p.items.iter() {
                        li { key: "{o.id}", class: "px-4 py-2.5 text-sm flex flex-wrap items-baseline gap-x-3", "data-testid": "res-work-row", "data-origin": "{o.origin}", "data-lifecycle": "{o.lifecycle.clone().unwrap_or_default()}",
                            span { class: "tabular text-muted", "{date(o.scheduled_date)}" }
                            span { class: "font-medium", "{l.activity(o.activity_type_id)}" }
                            span { class: "text-muted", "{l.zone(o.zone_id)}" }
                            span { class: "pill bg-hover text-muted", "data-testid": "res-work-status", "{order_status(o)}" }
                            if o.origin == "native" && !o.tasks.is_empty() {
                                span { class: "text-muted tabular", "{o.tasks.iter().filter(|t| t.done).count()} of {o.tasks.len()} tasks" }
                            }
                            span { class: "flex-1" }
                            Link { to: Route::MaintResidentialOrder { id: o.id }, class: "btn-ghost text-sm", "data-testid": "res-work-open", "Open" }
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
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-work-page",
            ResidentialNav { current: "work" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Residential work" }
                p { class: "text-[15px] text-muted", "Work entered in SiteMonitor and the imported history. Imported work is read-only: it can only be confirmed." }
            }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-work-filter-zone", "Zone" }
                    select { id: "res-work-filter-zone", class: "field", "data-testid": "res-work-filter-zone", value: "{zone}", onchange: move |e| { zone.set(e.value()); offset.set(0); },
                        option { value: "", "All zones" }
                        option { value: "unmapped", "Unmapped / historical" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-work-filter-lifecycle", "Status" }
                    select { id: "res-work-filter-lifecycle", class: "field", "data-testid": "res-work-filter-lifecycle", value: "{lifecycle}", onchange: move |e| { lifecycle.set(e.value()); offset.set(0); },
                        option { value: "", "All" }
                        option { value: "open", "Open work" }
                        for s in WorkLifecycle::ALL { option { key: "{s.key()}", value: "{s.key()}", "{s.key()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-work-filter-origin", "Where from" }
                    select { id: "res-work-filter-origin", class: "field", "data-testid": "res-work-filter-origin", value: "{origin}", onchange: move |e| { origin.set(e.value()); offset.set(0); },
                        option { value: "", "Both" }
                        option { value: "native", "Entered in SiteMonitor" }
                        option { value: "import", "Imported history" }
                    }
                }
                span { class: "flex-1" }
                if app.can(Permission::WorkResidential) {
                    button { class: "btn-primary", "data-testid": "res-new-order", onclick: move |_| creating.set(true), "New work order" }
                }
            }
            {body}
            if creating() {
                NewOrderModal { zone: None, on_close: move |_| creating.set(false) }
            }
        }
    }
}

/// A new work order for a zone (pre-filled from a zone page). It opens the new order when saved.
#[component]
pub fn NewOrderModal(zone: Option<Uuid>, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let lookups = use_lookups();
    let mut zone_sel = use_signal(|| zone.map(|z| z.to_string()).unwrap_or_default());
    let mut activity = use_signal(String::new);
    let mut rooms = use_signal(Vec::<Uuid>::new);
    let mut when = use_signal(String::new);
    let mut minutes = use_signal(String::new);
    let mut labels = use_signal(String::new);
    let mut whole = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let detail = use_resource(move || async move {
        match zone_sel().parse::<Uuid>() {
            Ok(z) => api::get::<ZoneDetail>(&format!("{BASE}/zones/{z}")).await.ok().map(|d| d.rooms),
            Err(_) => None,
        }
    });
    let l = looked(lookups);
    let room_list = (*detail.read()).clone().flatten().unwrap_or_default();
    let chosen_zone = zone_sel().parse::<Uuid>().ok();
    let save = move |_| {
        spawn(async move {
            let Some(zone_id) = zone_sel().parse::<Uuid>().ok() else { return };
            busy.set(true);
            let body = WorkOrderNew {
                zone_id,
                activity_type_id: activity().parse().ok(),
                scheduled_date: when().parse::<NaiveDate>().ok(),
                estimated_minutes: minutes().trim().parse().ok(),
                zone_wide: whole(),
                room_ids: rooms(),
                task_labels: labels().lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                assignee_ids: vec![],
                notes: String::new(),
                reporter: String::new(),
            };
            match api::post::<_, WorkOrderView>(&format!("{BASE}/work-orders"), &body).await {
                Ok(o) => {
                    app.success("Work order created");
                    on_close.call(true);
                    nav.push(Route::MaintResidentialOrder { id: o.id });
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: "New work order", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-order-form",
                div {
                    label { class: "label", r#for: "res-new-zone", "Zone" }
                    select { id: "res-new-zone", class: "field", "data-testid": "res-new-zone", value: "{zone_sel}", onchange: move |e| { zone_sel.set(e.value()); rooms.set(vec![]); },
                        option { value: "", "Choose a zone" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", selected: chosen_zone == Some(id), "{name}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-new-activity", "Activity" }
                    select { id: "res-new-activity", class: "field", "data-testid": "res-new-activity", value: "{activity}", onchange: move |e| activity.set(e.value()),
                        option { value: "", "No activity (custom tasks)" }
                        for a in l.activities.iter() { option { key: "{a.id}", value: "{a.id}", "{a.name}" } }
                    }
                }
                if !room_list.is_empty() {
                    fieldset { class: "space-y-1", "data-testid": "res-new-rooms",
                        legend { class: "label", "Rooms in this zone" }
                        for r in room_list {
                            label { key: "{r.id}", class: "flex items-center gap-2 text-sm",
                                input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-new-room", checked: rooms().contains(&r.id), onchange: move |e| {
                                    let id = r.id;
                                    if e.checked() { rooms.write().push(id); } else { rooms.write().retain(|x| *x != id); }
                                } }
                                "{r.label}"
                            }
                        }
                    }
                }
                label { class: "flex items-center gap-2 text-sm",
                    input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-new-wide", checked: whole(), onchange: move |e| whole.set(e.checked()) }
                    "Whole zone (this does not mean every room was inspected)"
                }
                div { class: "grid grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "res-new-date", "Scheduled date" }
                        input { id: "res-new-date", r#type: "date", class: "field", "data-testid": "res-new-date", value: "{when}", oninput: move |e| when.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-new-minutes", "Estimate (minutes)" }
                        input { id: "res-new-minutes", r#type: "number", min: "0", class: "field tabular", "data-testid": "res-new-minutes", value: "{minutes}", oninput: move |e| minutes.set(e.value()) }
                    }
                }
                div {
                    label { class: "label", r#for: "res-new-tasks", "Tasks" }
                    textarea { id: "res-new-tasks", class: "field", rows: "3", "data-testid": "res-new-tasks", placeholder: "One per line. Leave empty to use the activity's preset tasks.", value: "{labels}", oninput: move |e| labels.set(e.value()) }
                    p { class: "hint", "Without a date the order stays a draft." }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-new-save", disabled: busy() || chosen_zone.is_none(), onclick: save, "Create" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ one work order

#[component]
pub fn OrderPage(id: Uuid) -> Element {
    rsx! { MaintGate { residential: true, OrderView { id } } }
}

#[derive(Clone, PartialEq, Deserialize)]
struct Detail {
    #[serde(flatten)]
    order: WorkOrderView,
    submitted_by: Option<Uuid>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub(super) struct Person {
    pub id: Uuid,
    pub label: String,
    /// "Guard" or "Technician".
    #[serde(default)]
    pub kind: String,
}

fn step_label(from: WorkLifecycle, to: WorkLifecycle) -> &'static str {
    use WorkLifecycle::*;
    match (from, to) {
        (Draft, Planned) => "Plan it",
        (Planned, Assigned) => "Assign",
        (Assigned, InProgress) => "Start work",
        (InProgress, Submitted) => "Submit for checking",
        (Submitted, Verified) => "Verify",
        (Submitted, InProgress) => "Send back (QA)",
        (Verified, Closed) => "Close",
        (_, Blocked) => "Block",
        (_, Deferred) => "Defer",
        (Blocked | Deferred, Planned) => "Re-plan",
        _ => "Next",
    }
}

#[component]
fn OrderView(id: Uuid) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut reason = use_signal(String::new);
    let mut error = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut picked = use_signal(|| None::<Vec<Uuid>>);
    let mut data = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<Detail>(&format!("{BASE}/work-orders/{id}")).await.map_err(|e| fail(&e))
    }));
    let roster = use_resource(move || async move {
        if app.can(Permission::WorkResidential) { api::get::<Vec<Person>>(&format!("{BASE}/roster")).await.unwrap_or_default() } else { vec![] }
    });
    let l = looked(lookups);
    let me = app.user_id().unwrap_or_default();
    let (work, verify) = (app.can(Permission::WorkResidential), app.can(Permission::ManageResidentialAlerts));

    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't open this work order", body: e.clone() } },
        Some(Ok(d)) => {
            let o = d.order.clone();
            let native = o.origin == "native";
            let from = o.lifecycle.as_deref().and_then(WorkLifecycle::parse);
            let version = o.version;
            // The next steps are exactly what the shared rule allows this person to do.
            let steps: Vec<(WorkLifecycle, bool)> = match (native, from) {
                (true, Some(f)) => WorkLifecycle::ALL
                    .iter()
                    .copied()
                    .filter(|to| *to != f && (*to == WorkLifecycle::Verified || work))
                    .filter(|to| check_transition(f, *to, "x", me, d.submitted_by, verify).is_ok())
                    .map(|to| (to, check_transition(f, to, "", me, d.submitted_by, verify).is_err()))
                    .collect(),
                _ => vec![],
            };
            let confirm = !native && !o.verified && check_historical_transition(WorkLifecycle::Verified, verify).is_ok();
            let needs_reason = steps.iter().any(|(_, r)| *r);
            let editable_people = native && work && matches!(from, Some(WorkLifecycle::Draft | WorkLifecycle::Planned | WorkLifecycle::Assigned));
            let in_progress = from == Some(WorkLifecycle::InProgress) && work;
            let chosen = picked().unwrap_or_else(|| o.assignee_ids.clone());
            let people = (*roster.read()).clone().unwrap_or_default();
            let mv = move |to: WorkLifecycle, why: Option<String>| {
                spawn(async move {
                    busy.set(true);
                    error.set(String::new());
                    let req = TransitionRequest { to, reason: why, version };
                    match api::post::<_, WorkOrderView>(&format!("{BASE}/work-orders/{id}/transition"), &req).await {
                        Ok(_) => {
                            reason.set(String::new());
                            picked.set(None);
                            data.restart();
                        }
                        Err(e) => {
                            let m = fail(&e);
                            error.set(m.clone());
                            app.error(m);
                        }
                    }
                    busy.set(false);
                });
            };
            rsx! {
                div { class: "flex flex-wrap items-center gap-3",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "data-testid": "res-order-title", "{l.activity(o.activity_type_id)}" }
                    span { class: "pill bg-hover text-muted", "data-testid": "res-order-status", "data-lifecycle": "{o.lifecycle.clone().unwrap_or_default()}", "{order_status(&o)}" }
                }
                p { class: "text-sm text-muted", "data-testid": "res-order-facts",
                    "{l.zone(o.zone_id)} \u{b7} {date(o.scheduled_date)} \u{b7} {o.room_ids.len()} room(s)"
                    if o.zone_wide { " \u{b7} Whole zone" }
                    if let Some(m) = o.estimated_minutes { " \u{b7} about {m} min" }
                }
                if !native {
                    p { class: "card px-4 py-2 text-sm", "data-testid": "res-order-imported", "Imported history, not verified in SiteMonitor. It can't be edited; a person can only confirm it." }
                }
                if !error().is_empty() {
                    p { class: "card px-4 py-2 text-sm text-ink", role: "alert", "data-testid": "res-order-error",
                        "{error}"
                        if error() == NO_PERMISSION {
                            " "
                            Link { to: Route::MaintResidentialAccess { zone: String::new(), order: id.to_string() }, class: "underline", "data-testid": "res-order-access-link", "Ask for access for this order" }
                        }
                    }
                }
                section { class: "card p-4 space-y-2", "data-testid": "res-order-tasks",
                    p { class: "font-semibold", "Checklist" }
                    if o.tasks.is_empty() { p { class: "text-sm text-muted", "This order has no tasks." } }
                    ul { class: "divide-y divide-line text-sm",
                        for t in o.tasks.iter() {
                            {
                                let tid = t.id;
                                rsx! {
                                    li { key: "{t.id}", class: "py-1.5",
                                        label { class: "flex items-center gap-2",
                                            input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-task", checked: t.done, disabled: !in_progress || t.done || busy(),
                                                onchange: move |_| {
                                                    spawn(async move {
                                                        busy.set(true);
                                                        match api::post::<_, WorkOrderView>(&format!("{BASE}/work-orders/{id}/tasks/{tid}/done"), &()).await {
                                                            Ok(_) => data.restart(),
                                                            Err(e) => app.error(fail(&e)),
                                                        }
                                                        busy.set(false);
                                                    });
                                                } }
                                            "{t.label}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if native && !in_progress { p { class: "hint", "Tasks can be ticked while the work is in progress." } }
                }
                if editable_people {
                    section { class: "card p-4 space-y-2", "data-testid": "res-order-people",
                        p { class: "font-semibold", "Who does the work" }
                        if people.is_empty() { p { class: "text-sm text-muted", "No people are on the Residential roster." } }
                        for p in people {
                            label { key: "{p.id}", class: "flex items-center gap-2 text-sm",
                                input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-assignee", checked: chosen.contains(&p.id), onchange: {
                                    let base = chosen.clone();
                                    move |e| {
                                        let mut next = base.clone();
                                        next.retain(|x| *x != p.id);
                                        if e.checked() { next.push(p.id); }
                                        picked.set(Some(next));
                                    }
                                } }
                                "{p.label}"
                            }
                        }
                        button { class: "btn-secondary text-sm", "data-testid": "res-assignees-save", disabled: busy() || picked().is_none(), onclick: move |_| {
                            spawn(async move {
                                busy.set(true);
                                let req = WorkOrderPatch { version, assignee_ids: picked(), ..Default::default() };
                                match api::patch::<_, WorkOrderView>(&format!("{BASE}/work-orders/{id}"), &req).await {
                                    Ok(_) => { picked.set(None); app.success("Saved"); data.restart(); }
                                    Err(e) => { let m = fail(&e); error.set(m.clone()); app.error(m); }
                                }
                                busy.set(false);
                            });
                        }, "Save people" }
                    }
                } else if native {
                    p { class: "text-sm text-muted", "{o.assignee_ids.len()} person(s) assigned." }
                }
                if !steps.is_empty() || confirm {
                    section { class: "card p-4 space-y-2 no-print", "data-testid": "res-order-steps",
                        p { class: "font-semibold", "Next steps" }
                        if needs_reason {
                            div {
                                label { class: "label", r#for: "res-step-reason", "Reason (needed for Block, Defer and Send back)" }
                                input { id: "res-step-reason", class: "field", "data-testid": "res-step-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                            }
                        }
                        div { class: "flex flex-wrap gap-2",
                            for (to, needs) in steps.clone() {
                                button { key: "{to.key()}", class: "btn-secondary", "data-testid": "res-step-{to.key()}", "data-step": "{to.key()}",
                                    disabled: busy() || (needs && reason().trim().is_empty()),
                                    onclick: move |_| mv(to, Some(reason()).filter(|r| !r.trim().is_empty())),
                                    "{step_label(from.unwrap_or(WorkLifecycle::Draft), to)}"
                                }
                            }
                            if confirm {
                                button { class: "btn-secondary", "data-testid": "res-step-Verified", disabled: busy(), onclick: move |_| mv(WorkLifecycle::Verified, None), "Confirm as verified" }
                            }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-order-page",
            ResidentialNav { current: "work" }
            Link { to: Route::MaintResidentialWork {}, class: "btn-ghost text-sm no-print", "data-testid": "res-order-back", Icon { name: "chevron-left", size: 14 } "All work orders" }
            {body}
        }
    }
}

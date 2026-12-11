//! Construction → Materials (Phase 29 / B4).
//! - Lookahead: what each visible project needs in the next 3, 7, 14 or 30 days, and long-lead orders that must go
//!   out within the window; Ready only when held at the project's site.
//! - Requirements: a project's needs, their procurement plans (send for approval → approve → order → receive),
//!   and the stock held for it (issue or release).
//! - Stock: every item at every location, and the movement form (receive, inspect, issue, use, return, move, count).
//! - Catalogue: items and locations.
//! No prices anywhere: costs stay in Financial. The server decides every permission; the page hides what it would refuse.

use chrono::NaiveDate;
use dioxus::prelude::*;
use serde::Serialize;
use shared::construction::{Portfolio, PortfolioRow, ProjectPlan};
use shared::labels::Tone;
use shared::materials::*;
use shared::materials::Location;
use shared::money::Qty;
use shared::Permission;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{current_tab, EmptyState, PageTabs, Pill, SkeletonPage};
use crate::services::sync::CONSTRUCTION_EPOCH;
use crate::state::{use_app, AppState, ToastTone};

pub const PAGE: &str = "construction-materials";
pub const TABS: [&str; 4] = ["Lookahead", "Requirements", "Stock", "Catalogue"];

fn failed(app: AppState, what: &str, e: api::ApiFail) {
    if matches!(e, api::ApiFail::Server(409, _)) {
        *CONSTRUCTION_EPOCH.write() += 1;
    }
    app.toast(ToastTone::Error, what.to_string(), Some(e.message()));
}

/// Sends one change and reloads the page's data when it lands.
fn send<B: Serialize + 'static>(app: AppState, put: bool, path: String, body: B, done: &'static str) {
    spawn(async move {
        let r = if put { api::put::<_, serde_json::Value>(&path, &body).await } else { api::post::<_, serde_json::Value>(&path, &body).await };
        match r {
            Ok(_) => {
                *CONSTRUCTION_EPOCH.write() += 1;
                app.toast(ToastTone::Success, done.to_string(), None);
            }
            Err(e) => failed(app, "That didn't go through", e),
        }
    });
}

fn event_id() -> Uuid {
    let mut bytes = [0u8; 16];
    for b in bytes.iter_mut() {
        *b = (js_sys::Math::random() * 256.0) as u8;
    }
    uuid::Builder::from_random_bytes(bytes).into_uuid()
}

fn qty(app: AppState, text: &str) -> Option<Qty> {
    match Qty::parse_input(text.trim()) {
        Ok(q) if q.is_positive() => Some(q),
        _ => {
            app.toast(ToastTone::Error, "Check the quantity", Some("Type a number above zero, like 40 or 2.5.".into()));
            None
        }
    }
}

fn date(app: AppState, text: &str) -> Option<NaiveDate> {
    let d = NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok();
    if d.is_none() {
        app.toast(ToastTone::Error, "Choose a date", None);
    }
    d
}

fn days(text: &str) -> i32 {
    text.trim().parse().unwrap_or(0)
}

fn uuid_of(text: &str) -> Option<Uuid> {
    Uuid::parse_str(text).ok()
}

fn readiness_tone(r: Readiness) -> Tone {
    match r {
        Readiness::Ready => Tone::Green,
        Readiness::Incoming => Tone::Blue,
        Readiness::AtRisk => Tone::Amber,
        Readiness::Short => Tone::Red,
    }
}

fn plan_tone(s: PlanState) -> Tone {
    match s {
        PlanState::Planned => Tone::Gray,
        PlanState::Requested => Tone::Amber,
        PlanState::Approved | PlanState::Ordered => Tone::Blue,
        PlanState::Cancelled => Tone::Gray,
    }
}

#[component]
pub fn MaterialsView() -> Element {
    let tab = current_tab(PAGE, &TABS);
    rsx! {
        div { class: "space-y-4",
            h1 { class: "text-xl font-semibold text-ink", "Materials" }
            PageTabs { page: PAGE, tabs: TABS.to_vec() }
            match tab {
                "Requirements" => rsx! { RequirementsTab {} },
                "Stock" => rsx! { StockTab {} },
                "Catalogue" => rsx! { CatalogueTab {} },
                _ => rsx! { LookaheadTab {} },
            }
        }
    }
}

// ------------------------------------------------------------------ lookahead

#[component]
fn LookaheadTab() -> Element {
    let mut window = use_signal(|| 14i64);
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        api::get::<Vec<LookaheadRow>>(&format!("/construction/materials/lookahead?days={}", window())).await.map_err(|e| e.message())
    });
    rsx! {
        div { class: "flex flex-wrap items-center gap-2",
            label { class: "label", r#for: "lookahead-days", "Look ahead" }
            select {
                id: "lookahead-days",
                class: "field h-9 w-auto",
                "data-testid": "lookahead-days",
                onchange: move |e| window.set(e.value().parse().unwrap_or(14)),
                for d in LOOKAHEAD_DAYS {
                    option { value: "{d}", selected: window() == d, "{d} days" }
                }
            }
            span { class: "hint", "Order-by dates count working days on projects with a saved calendar (Schedule); otherwise calendar days." }
        }
        match &*data.read() {
            None => rsx! { SkeletonPage {} },
            Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the lookahead", body: e.clone() } },
            Some(Ok(rows)) if rows.is_empty() => rsx! { EmptyState { icon: "check", title: "Nothing due in this window", body: "Needs and long-lead orders show here as their dates come close." } },
            Some(Ok(rows)) => rsx! {
                div { class: "card overflow-x-auto",
                    table { class: "w-full text-sm",
                        thead { class: "text-left text-muted",
                            tr {
                                th { class: "p-2", "Project" }
                                th { class: "p-2", "Item" }
                                th { class: "p-2", "Needed by" }
                                th { class: "p-2 text-right", "Needed" }
                                th { class: "p-2 text-right", "Held at site" }
                                th { class: "p-2 text-right", "Ordered in time" }
                                th { class: "p-2 text-right", "Short" }
                                th { class: "p-2", "Status" }
                                th { class: "p-2", "Order by" }
                            }
                        }
                        tbody { class: "divide-y divide-line",
                            for r in rows.clone() {
                                tr { key: "{r.requirement_id}", "data-testid": "lookahead-row",
                                    td { class: "p-2", "{r.project_title}" }
                                    td { class: "p-2", span { class: "font-medium", "{r.item_code}" } " {r.item_name}" }
                                    td { class: "p-2 tabular", "{r.required_on}" }
                                    td { class: "p-2 text-right tabular", "{r.qty} {r.unit}" }
                                    td { class: "p-2 text-right tabular", "{r.reserved}" }
                                    td { class: "p-2 text-right tabular", "{r.incoming}" }
                                    td { class: "p-2 text-right tabular", "{r.shortfall}" }
                                    td { class: "p-2", Pill { tone: readiness_tone(r.readiness), text: r.readiness.label() } }
                                    td { class: "p-2 tabular",
                                        if let Some(d) = r.order_by { "{d}" } else { span { class: "text-muted", "No plan" } }
                                        if r.long_lead { " " Pill { tone: Tone::Amber, text: "Long lead" } }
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

// ------------------------------------------------------------------ requirements

#[component]
fn RequirementsTab() -> Element {
    let mut project = use_signal(|| None::<Uuid>);
    let rows = use_resource(move || async move { api::get::<Portfolio>("/construction/portfolio").await.map(|p| p.rows).map_err(|e| e.message()) });
    let list: Vec<PortfolioRow> = rows.read().as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
    rsx! {
        div { class: "flex flex-wrap items-center gap-2",
            label { class: "label", r#for: "materials-project", "Project" }
            select {
                id: "materials-project",
                class: "field h-9 w-auto min-w-[16rem]",
                "data-testid": "materials-project",
                onchange: move |e| project.set(uuid_of(&e.value())),
                option { value: "", "Choose a project" }
                for r in list {
                    option { key: "{r.id}", value: "{r.id}", selected: project() == Some(r.id), "{r.title}" }
                }
            }
        }
        if let Some(id) = project() {
            ProjectMaterialsPanel { key: "{id}", id }
        } else {
            EmptyState { icon: "truck", title: "Choose a project", body: "Its material needs, orders and held stock show here." }
        }
    }
}

struct PanelData {
    m: ProjectMaterials,
    items: Vec<Item>,
    locations: Vec<Location>,
    activities: Vec<(Uuid, String)>,
    boq: Vec<FinancialOption>,
    purchases: Vec<FinancialOption>,
    deliveries: Vec<FinancialOption>,
}

async fn financial(id: Uuid, linked: bool, kind: &str) -> Vec<FinancialOption> {
    if !linked {
        return vec![];
    }
    api::get::<Vec<FinancialOption>>(&format!("/construction/projects/{id}/materials/financial/{kind}")).await.unwrap_or_default()
}

#[component]
fn ProjectMaterialsPanel(id: Uuid) -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        let m = api::get::<ProjectMaterials>(&format!("/construction/projects/{id}/materials")).await.map_err(|e| e.message())?;
        let items = api::get::<Vec<Item>>("/construction/materials/items").await.map_err(|e| e.message())?;
        let locations = api::get::<Vec<Location>>("/construction/materials/locations").await.map_err(|e| e.message())?;
        let plan = api::get::<ProjectPlan>(&format!("/construction/projects/{id}/activities")).await.ok();
        let activities = plan
            .map(|p| p.phases.into_iter().flat_map(|ph| ph.activities).map(|a| (a.id, format!("{} {}", a.code, a.name))).collect())
            .unwrap_or_default();
        let boq = financial(id, m.financial, "boq").await;
        let purchases = financial(id, m.financial, "purchases").await;
        let deliveries = financial(id, m.financial, "deliveries").await;
        Ok::<_, String>(PanelData { m, items, locations, activities, boq, purchases, deliveries })
    });
    let mut item = use_signal(String::new);
    let mut amount = use_signal(String::new);
    let mut by = use_signal(String::new);
    let mut activity = use_signal(String::new);
    let mut boq = use_signal(String::new);
    let mut notes = use_signal(String::new);
    let read = data.read();
    let d = match &*read {
        None => return rsx! { SkeletonPage {} },
        Some(Err(e)) => return rsx! { EmptyState { icon: "alert", title: "Couldn't load this project's materials", body: e.clone() } },
        Some(Ok(d)) => d,
    };
    let plans = app.can(Permission::ManageMaterials);
    let active_items: Vec<Item> = d.items.iter().filter(|i| i.active).cloned().collect();
    let add = move |_| {
        let Some(item_id) = uuid_of(&item.peek()) else { return app.toast(ToastTone::Error, "Choose an item", None) };
        let Some(q) = qty(app, &amount.peek()) else { return };
        let Some(required_on) = date(app, &by.peek()) else { return };
        let body = RequirementInput {
            activity_id: uuid_of(&activity.peek()),
            item_id,
            qty: q,
            required_on,
            bmp_boq_item_id: uuid_of(&boq.peek()),
            notes: notes.peek().clone(),
            version: None,
        };
        amount.set(String::new());
        notes.set(String::new());
        send(app, false, format!("/construction/projects/{id}/requirements"), body, "Requirement added");
    };
    rsx! {
        if let Some(site) = &d.m.site {
            p { class: "text-sm text-muted", "Site store: " span { class: "text-ink", "{site.name}" } }
        } else {
            p { class: "hint", "This project has no site store yet. Add one in Catalogue: only stock held there counts as ready." }
        }
        if plans {
            section { class: "card p-4 space-y-2", "aria-label": "Add a requirement",
                h2 { class: "label", "Add a requirement" }
                div { class: "flex flex-wrap items-end gap-2",
                    select { class: "field h-9 w-auto", "aria-label": "Item", "data-testid": "req-item", onchange: move |e| item.set(e.value()),
                        option { value: "", "Item" }
                        for i in active_items.clone() { option { key: "{i.id}", value: "{i.id}", "{i.code} {i.name} ({i.unit})" } }
                    }
                    input { class: "field h-9 w-28", "aria-label": "Quantity", placeholder: "Quantity", "data-testid": "req-qty", value: "{amount}", oninput: move |e| amount.set(e.value()) }
                    input { class: "field h-9 w-auto", r#type: "date", "aria-label": "Needed by", "data-testid": "req-date", value: "{by}", oninput: move |e| by.set(e.value()) }
                    select { class: "field h-9 w-auto", "aria-label": "Activity", onchange: move |e| activity.set(e.value()),
                        option { value: "", "No activity" }
                        for (aid, label) in d.activities.clone() { option { key: "{aid}", value: "{aid}", "{label}" } }
                    }
                    if d.m.financial {
                        select { class: "field h-9 w-auto", "aria-label": "BOQ item", onchange: move |e| boq.set(e.value()),
                            option { value: "", "No BOQ item" }
                            for o in d.boq.clone() { option { key: "{o.id}", value: "{o.id}", "{o.label}" } }
                        }
                    }
                    input { class: "field h-9 flex-1 min-w-[10rem]", "aria-label": "Notes", placeholder: "Notes", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                    button { r#type: "button", class: "btn-primary h-9 px-3", "data-testid": "add-requirement", onclick: add, "Add" }
                }
            }
        }
        if d.m.requirements.is_empty() {
            EmptyState { icon: "truck", title: "No requirements yet", body: "Add what this project needs and by when." }
        }
        for r in d.m.requirements.clone() {
            RequirementCard {
                key: "{r.id}-{r.version}",
                project: id,
                r,
                locations: d.locations.clone(),
                site: d.m.site.as_ref().map(|s| s.id),
                purchases: d.purchases.clone(),
                deliveries: d.deliveries.clone(),
                financial: d.m.financial,
            }
        }
        if !d.m.reservations.is_empty() {
            section { class: "card p-4 space-y-2", "aria-label": "Held stock",
                h2 { class: "label", "Held for this project" }
                ul { class: "divide-y divide-line",
                    for v in d.m.reservations.clone() {
                        ReservationLine { key: "{v.id}-{v.version}", project: id, v }
                    }
                }
            }
        }
    }
}

#[component]
fn RequirementCard(
    project: Uuid,
    r: Requirement,
    locations: Vec<Location>,
    site: Option<Uuid>,
    purchases: Vec<FinancialOption>,
    deliveries: Vec<FinancialOption>,
    financial: bool,
) -> Element {
    let app = use_app();
    let mut amount = use_signal(String::new);
    let mut lead = use_signal(String::new);
    let mut inspection = use_signal(String::new);
    let mut buffer = use_signal(String::new);
    let mut hold = use_signal(String::new);
    let mut at = use_signal(move || site.map(|s| s.to_string()).unwrap_or_default());
    let plans = app.can(Permission::ManageMaterials);
    let holds = plans || app.can(Permission::ManageStock);
    let (rid, version, item_id) = (r.id, r.version, r.item_id);
    let boq_name = r.boq_name.clone().unwrap_or_else(|| "no longer in Financial".into());
    let open: Vec<Location> = locations.iter().filter(|l| l.active).cloned().collect();
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "requirement",
            div { class: "flex flex-wrap items-center gap-2",
                span { class: "font-medium", "{r.item_code} {r.item_name}" }
                span { class: "tabular", "{r.qty} {r.unit} by {r.required_on}" }
                span { class: "text-sm text-muted", "data-testid": "requirement-held", "Held at site: {r.reserved}" }
                if let Some(code) = &r.activity_code { Pill { tone: Tone::Gray, text: code.clone() } }
                if r.bmp_boq_item_id.is_some() { span { class: "text-xs text-muted", "BOQ: {boq_name}" } }
                if plans {
                    button {
                        r#type: "button",
                        class: "btn-ghost h-8 px-2 ml-auto text-sm",
                        "data-testid": "remove-requirement",
                        onclick: move |_| send(app, false, format!("/construction/requirements/{rid}/archive"), PlanStep { version, reason: String::new() }, "Requirement removed"),
                        "Remove"
                    }
                }
            }
            if !r.notes.is_empty() { p { class: "text-sm text-muted", "{r.notes}" } }
            if !r.plans.is_empty() {
                ul { class: "divide-y divide-line",
                    for p in r.plans.clone() {
                        PlanLine {
                            key: "{p.id}-{p.version}",
                            p,
                            item_id,
                            unit: r.unit.clone(),
                            locations: open.clone(),
                            site,
                            purchases: purchases.clone(),
                            deliveries: deliveries.clone(),
                            financial,
                        }
                    }
                }
            }
            if plans {
                div { class: "flex flex-wrap items-end gap-2",
                    input { class: "field h-8 w-24", "aria-label": "Quantity to buy", placeholder: "Buy", "data-testid": "plan-qty", value: "{amount}", oninput: move |e| amount.set(e.value()) }
                    input { class: "field h-8 w-24", r#type: "number", min: "0", "aria-label": "Lead time in days", placeholder: "Lead days", "data-testid": "plan-lead", value: "{lead}", oninput: move |e| lead.set(e.value()) }
                    input { class: "field h-8 w-24", r#type: "number", min: "0", "aria-label": "Inspection days", placeholder: "Inspect", value: "{inspection}", oninput: move |e| inspection.set(e.value()) }
                    input { class: "field h-8 w-24", r#type: "number", min: "0", "aria-label": "Buffer days", placeholder: "Buffer", value: "{buffer}", oninput: move |e| buffer.set(e.value()) }
                    button {
                        r#type: "button",
                        class: "btn-secondary h-8 px-3 text-sm",
                        "data-testid": "add-plan",
                        onclick: move |_| {
                            let Some(q) = qty(app, &amount.peek()) else { return };
                            let body = PlanInput { qty: q, lead_time_days: days(&lead.peek()), inspection_days: days(&inspection.peek()), buffer_days: days(&buffer.peek()), version: None };
                            send(app, false, format!("/construction/requirements/{rid}/plans"), body, "Plan added");
                        },
                        "Plan a purchase"
                    }
                }
            }
            if holds {
                div { class: "flex flex-wrap items-end gap-2",
                    select { class: "field h-8 w-auto", "aria-label": "Hold at", "data-testid": "reserve-location", onchange: move |e| at.set(e.value()),
                        option { value: "", "Hold at" }
                        for l in open.clone() {
                            option { key: "{l.id}", value: "{l.id}", selected: at() == l.id.to_string(), "{l.name}" }
                        }
                    }
                    input { class: "field h-8 w-24", "aria-label": "Quantity to hold", placeholder: "Hold", "data-testid": "reserve-qty", value: "{hold}", oninput: move |e| hold.set(e.value()) }
                    button {
                        r#type: "button",
                        class: "btn-secondary h-8 px-3 text-sm",
                        "data-testid": "reserve",
                        onclick: move |_| {
                            let Some(location_id) = uuid_of(&at.peek()) else { return app.toast(ToastTone::Error, "Choose where to hold it", None) };
                            let Some(q) = qty(app, &hold.peek()) else { return };
                            hold.set(String::new());
                            send(app, false, format!("/construction/projects/{project}/reservations"), ReservationInput { item_id, location_id, requirement_id: Some(rid), qty: q }, "Stock held");
                        },
                        "Hold stock"
                    }
                }
            }
        }
    }
}

#[component]
fn PlanLine(
    p: Plan,
    item_id: Uuid,
    unit: String,
    locations: Vec<Location>,
    site: Option<Uuid>,
    purchases: Vec<FinancialOption>,
    deliveries: Vec<FinancialOption>,
    financial: bool,
) -> Element {
    let app = use_app();
    let mut expected = use_signal(String::new);
    let mut purchase = use_signal(String::new);
    let mut why = use_signal(String::new);
    let mut got = use_signal(String::new);
    let mut into = use_signal(move || site.map(|s| s.to_string()).unwrap_or_default());
    let mut delivery = use_signal(String::new);
    let (pid, version, state) = (p.id, p.version, p.state);
    let plans = app.can(Permission::ManageMaterials);
    let mine = p.requested_by.is_some() && p.requested_by == app.user_id();
    let step = move |what: &'static str, done: &'static str| send(app, false, format!("/construction/plans/{pid}/{what}"), PlanStep { version, reason: String::new() }, done);
    let purchase_label = p.purchase_label.clone().unwrap_or_else(|| "no longer in Financial".into());
    rsx! {
        li { class: "py-2 space-y-2", "data-testid": "plan",
            div { class: "flex flex-wrap items-center gap-2 text-sm",
                Pill { tone: plan_tone(state), text: state.label() }
                span { class: "tabular", "Buy {p.qty} {unit}" }
                span { class: "text-muted", "Order by {p.order_by}" }
                if p.conditional { span { class: "hint", "(calendar days)" } }
                if let Some(d) = p.expected_on { span { class: "text-muted", "Expected {d}" } }
                if p.delivered.is_positive() { span { class: "text-muted", "data-testid": "plan-delivered", "Received {p.delivered}" } }
                if p.bmp_purchase_id.is_some() { span { class: "text-xs text-muted", "Purchase: {purchase_label}" } }
                if let Some(n) = &p.requested_by_name { span { class: "text-xs text-muted", "Asked by {n}" } }
                if let Some(n) = &p.approved_by_name { span { class: "text-xs text-muted", "Approved by {n}" } }
                if state == PlanState::Cancelled && !p.reason.is_empty() { span { class: "text-xs text-muted", "{p.reason}" } }
            }
            div { class: "flex flex-wrap items-end gap-2",
                if state == PlanState::Planned && plans {
                    button { r#type: "button", class: "btn-secondary h-8 px-3 text-sm", "data-testid": "plan-request", onclick: move |_| step("request", "Sent for approval"), "Send for approval" }
                }
                if state == PlanState::Requested && app.can(Permission::ApproveFinancial) {
                    if mine {
                        span { class: "hint", "Someone else approves what you asked for." }
                    } else {
                        button { r#type: "button", class: "btn-primary h-8 px-3 text-sm", "data-testid": "plan-approve", onclick: move |_| step("approve", "Approved"), "Approve" }
                    }
                }
                if state == PlanState::Approved && plans {
                    input { class: "field h-8 w-auto", r#type: "date", "aria-label": "Expected delivery", "data-testid": "plan-expected", value: "{expected}", oninput: move |e| expected.set(e.value()) }
                    if financial && app.can(Permission::EditFinancial) {
                        select { class: "field h-8 w-auto", "aria-label": "Financial purchase", onchange: move |e| purchase.set(e.value()),
                            option { value: "", "No purchase link" }
                            for o in purchases.clone() { option { key: "{o.id}", value: "{o.id}", "{o.label}" } }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary h-8 px-3 text-sm",
                        "data-testid": "plan-order",
                        onclick: move |_| {
                            let Some(expected_on) = date(app, &expected.peek()) else { return };
                            send(app, false, format!("/construction/plans/{pid}/order"), OrderInput { version, expected_on, bmp_purchase_id: uuid_of(&purchase.peek()) }, "Marked as ordered");
                        },
                        "Mark ordered"
                    }
                }
                if state == PlanState::Ordered && app.can(Permission::ManageStock) {
                    select { class: "field h-8 w-auto", "aria-label": "Receive into", "data-testid": "plan-into", onchange: move |e| into.set(e.value()),
                        option { value: "", "Receive into" }
                        for l in locations.clone() {
                            option { key: "{l.id}", value: "{l.id}", selected: into() == l.id.to_string(), "{l.name}" }
                        }
                    }
                    if financial && p.bmp_purchase_id.is_some() {
                        select { class: "field h-8 w-auto", "aria-label": "Financial delivery", onchange: move |e| delivery.set(e.value()),
                            option { value: "", "No delivery link" }
                            for o in deliveries.clone() {
                                option { key: "{o.id}", value: "{o.id}", "{o.label} {o.qty.map(|q| q.to_string()).unwrap_or_default()}" }
                            }
                        }
                    }
                    input { class: "field h-8 w-24", "aria-label": "Quantity received", placeholder: "Received", "data-testid": "plan-received", value: "{got}", oninput: move |e| got.set(e.value()) }
                    button {
                        r#type: "button",
                        class: "btn-secondary h-8 px-3 text-sm",
                        "data-testid": "plan-receive",
                        onclick: move |_| {
                            let Some(location_id) = uuid_of(&into.peek()) else { return app.toast(ToastTone::Error, "Choose where it arrived", None) };
                            let Some(q) = qty(app, &got.peek()) else { return };
                            let body = MovementInput {
                                client_event_id: event_id(),
                                kind: MovementKind::Receipt,
                                item_id,
                                location_id,
                                to_location_id: None,
                                work_item_id: None,
                                activity_id: None,
                                plan_id: Some(pid),
                                reservation_id: None,
                                bmp_batch_id: uuid_of(&delivery.peek()),
                                qty: q,
                                reason: String::new(),
                            };
                            got.set(String::new());
                            send(app, false, "/construction/materials/movements".into(), body, "Received; it waits for inspection");
                        },
                        "Receive"
                    }
                }
                if state != PlanState::Cancelled && plans {
                    input { class: "field h-8 w-40", "aria-label": "Reason for cancelling", placeholder: "Reason to cancel", value: "{why}", oninput: move |e| why.set(e.value()) }
                    button {
                        r#type: "button",
                        class: "btn-ghost h-8 px-2 text-sm",
                        "data-testid": "plan-cancel",
                        onclick: move |_| send(app, false, format!("/construction/plans/{pid}/cancel"), PlanStep { version, reason: why.peek().clone() }, "Plan cancelled"),
                        "Cancel plan"
                    }
                }
            }
        }
    }
}

#[component]
fn ReservationLine(project: Uuid, v: Reservation) -> Element {
    let app = use_app();
    let mut give = use_signal(String::new);
    let (rid, version, item_id, location_id) = (v.id, v.version, v.item_id, v.location_id);
    let left = Qty(v.qty.0 - v.issued.0);
    rsx! {
        li { class: "flex flex-wrap items-center gap-2 py-2 text-sm", "data-testid": "reservation",
            span { class: "font-medium", "{v.item_code}" }
            span { class: "tabular", "{left} {v.unit} held at {v.location_name}" }
            if v.issued.is_positive() { span { class: "text-muted", "({v.issued} issued)" } }
            if app.can(Permission::ManageStock) {
                input { class: "field h-8 w-24 ml-auto", "aria-label": "Quantity to issue", placeholder: "Issue", "data-testid": "issue-qty", value: "{give}", oninput: move |e| give.set(e.value()) }
                button {
                    r#type: "button",
                    class: "btn-secondary h-8 px-3",
                    "data-testid": "issue-held",
                    onclick: move |_| {
                        let Some(q) = qty(app, &give.peek()) else { return };
                        let body = MovementInput {
                            client_event_id: event_id(),
                            kind: MovementKind::Issue,
                            item_id,
                            location_id,
                            to_location_id: None,
                            work_item_id: Some(project),
                            activity_id: None,
                            plan_id: None,
                            reservation_id: Some(rid),
                            bmp_batch_id: None,
                            qty: q,
                            reason: String::new(),
                        };
                        give.set(String::new());
                        send(app, false, "/construction/materials/movements".into(), body, "Issued");
                    },
                    "Issue"
                }
            }
            if app.can(Permission::ManageStock) || app.can(Permission::ManageMaterials) {
                button {
                    r#type: "button",
                    class: "btn-ghost h-8 px-2",
                    "data-testid": "release",
                    onclick: move |_| send(app, false, format!("/construction/reservations/{rid}/release"), PlanStep { version, reason: String::new() }, "Released"),
                    "Release"
                }
            }
        }
    }
}

// ------------------------------------------------------------------ stock

#[component]
fn StockTab() -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        let stock = api::get::<Vec<StockRow>>("/construction/materials/stock").await.map_err(|e| e.message())?;
        let moves = api::get::<Vec<Movement>>("/construction/materials/movements").await.map_err(|e| e.message())?;
        let items = api::get::<Vec<Item>>("/construction/materials/items").await.map_err(|e| e.message())?;
        let locations = api::get::<Vec<Location>>("/construction/materials/locations").await.map_err(|e| e.message())?;
        let projects = api::get::<Portfolio>("/construction/portfolio").await.map(|p| p.rows).unwrap_or_default();
        Ok::<_, String>((stock, moves, items, locations, projects))
    });
    let read = data.read();
    let (stock, moves, items, locations, projects) = match &*read {
        None => return rsx! { SkeletonPage {} },
        Some(Err(e)) => return rsx! { EmptyState { icon: "alert", title: "Couldn't load the stock", body: e.clone() } },
        Some(Ok(d)) => d,
    };
    rsx! {
        if app.can(Permission::ManageStock) {
            MovementForm { items: items.clone(), locations: locations.clone(), projects: projects.clone() }
        }
        if stock.is_empty() {
            EmptyState { icon: "archive", title: "No stock yet", body: "Receive or count stock to start the ledger." }
        } else {
            div { class: "card overflow-x-auto",
                table { class: "w-full text-sm",
                    thead { class: "text-left text-muted",
                        tr {
                            th { class: "p-2", "Item" }
                            th { class: "p-2", "Location" }
                            th { class: "p-2 text-right", "Awaiting inspection" }
                            th { class: "p-2 text-right", "On hand" }
                            th { class: "p-2 text-right", "Held" }
                            th { class: "p-2 text-right", "Free" }
                            th { class: "p-2 text-right", "Incoming" }
                            th { class: "p-2 text-right", "Issued" }
                            th { class: "p-2 text-right", "Used" }
                            th { class: "p-2 text-right", "Rejected" }
                        }
                    }
                    tbody { class: "divide-y divide-line",
                        for s in stock.clone() {
                            tr { key: "{s.item_id}-{s.location_id}", "data-testid": "stock-row",
                                td { class: "p-2", span { class: "font-medium", "{s.item_code}" } " {s.item_name} ({s.unit})" }
                                td { class: "p-2", "{s.location_name}" }
                                td { class: "p-2 text-right tabular", "{s.quarantine}" }
                                td { class: "p-2 text-right tabular", "data-testid": "stock-on-hand", "{s.on_hand}" }
                                td { class: "p-2 text-right tabular", "{s.reserved}" }
                                td { class: "p-2 text-right tabular", "data-testid": "stock-free", "{s.free}" }
                                td { class: "p-2 text-right tabular", "data-testid": "stock-incoming", "{s.incoming}" }
                                td { class: "p-2 text-right tabular", "{s.issued}" }
                                td { class: "p-2 text-right tabular", "{s.consumed}" }
                                td { class: "p-2 text-right tabular", "{s.rejected}" }
                            }
                        }
                    }
                }
            }
        }
        if !moves.is_empty() {
            section { class: "card p-4 space-y-2", "aria-label": "Recent movements",
                h2 { class: "label", "Recent movements" }
                ul { class: "divide-y divide-line text-sm",
                    for m in moves.clone() {
                        li { key: "{m.id}", class: "flex flex-wrap gap-2 py-1.5", "data-testid": "movement-row",
                            span { class: "font-medium", "{m.kind.label()}" }
                            span { class: "tabular", "{m.qty} {m.unit} {m.item_code}" }
                            span { class: "text-muted", "{m.location_name}" }
                            if let Some(t) = &m.to_location_name { span { class: "text-muted", "to {t}" } }
                            if !m.reason.is_empty() { span { class: "text-muted", "\u{201c}{m.reason}\u{201d}" } }
                            span { class: "text-xs text-muted ml-auto", "{m.actor_name}, {crate::util::day_time(m.at)}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MovementForm(items: Vec<Item>, locations: Vec<Location>, projects: Vec<PortfolioRow>) -> Element {
    let app = use_app();
    let mut kind = use_signal(|| MovementKind::Receipt);
    let mut item = use_signal(String::new);
    let mut from = use_signal(String::new);
    let mut to = use_signal(String::new);
    let mut project = use_signal(String::new);
    let mut amount = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let k = kind();
    let open: Vec<Location> = locations.iter().filter(|l| l.active).cloned().collect();
    let usable: Vec<Item> = items.iter().filter(|i| i.active).cloned().collect();
    let record = move |_| {
        let k = kind();
        let Some(item_id) = uuid_of(&item.peek()) else { return app.toast(ToastTone::Error, "Choose an item", None) };
        let Some(location_id) = uuid_of(&from.peek()) else { return app.toast(ToastTone::Error, "Choose a location", None) };
        let Some(q) = qty(app, &amount.peek()) else { return };
        let body = MovementInput {
            client_event_id: event_id(),
            kind: k,
            item_id,
            location_id,
            to_location_id: if k == MovementKind::Transfer { uuid_of(&to.peek()) } else { None },
            work_item_id: if k.needs_project() { uuid_of(&project.peek()) } else { None },
            activity_id: None,
            plan_id: None,
            reservation_id: None,
            bmp_batch_id: None,
            qty: q,
            reason: reason.peek().clone(),
        };
        amount.set(String::new());
        reason.set(String::new());
        send(app, false, "/construction/materials/movements".into(), body, "Recorded");
    };
    let why = if k.needs_reason() { "Reason (required)" } else { "Reason" };
    rsx! {
        section { class: "card p-4 space-y-2", "aria-label": "Record a movement",
            h2 { class: "label", "Record a movement" }
            div { class: "flex flex-wrap items-end gap-2",
                select {
                    class: "field h-9 w-auto",
                    "aria-label": "Movement",
                    "data-testid": "move-kind",
                    onchange: move |e| {
                        if let Some(k) = MovementKind::ALL.into_iter().find(|k| format!("{k:?}") == e.value()) {
                            kind.set(k);
                        }
                    },
                    for m in MovementKind::ALL {
                        option { value: "{m:?}", selected: k == m, "{m.label()}" }
                    }
                }
                select { class: "field h-9 w-auto", "aria-label": "Item", "data-testid": "move-item", onchange: move |e| item.set(e.value()),
                    option { value: "", "Item" }
                    for i in usable { option { key: "{i.id}", value: "{i.id}", "{i.code} {i.name} ({i.unit})" } }
                }
                select { class: "field h-9 w-auto", "aria-label": "Location", "data-testid": "move-location", onchange: move |e| from.set(e.value()),
                    option { value: "", "Location" }
                    for l in open.clone() { option { key: "{l.id}", value: "{l.id}", "{l.name}" } }
                }
                if k == MovementKind::Transfer {
                    select { class: "field h-9 w-auto", "aria-label": "Move to", "data-testid": "move-to", onchange: move |e| to.set(e.value()),
                        option { value: "", "Move to" }
                        for l in open.clone() { option { key: "{l.id}", value: "{l.id}", "{l.name}" } }
                    }
                }
                if k.needs_project() {
                    select { class: "field h-9 w-auto", "aria-label": "Project", "data-testid": "move-project", onchange: move |e| project.set(e.value()),
                        option { value: "", "Project" }
                        for p in projects { option { key: "{p.id}", value: "{p.id}", "{p.title}" } }
                    }
                }
                input { class: "field h-9 w-28", "aria-label": "Quantity", placeholder: "Quantity", "data-testid": "move-qty", value: "{amount}", oninput: move |e| amount.set(e.value()) }
                input { class: "field h-9 flex-1 min-w-[10rem]", "aria-label": why, placeholder: why, "data-testid": "move-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                button { r#type: "button", class: "btn-primary h-9 px-3", "data-testid": "record-movement", onclick: record, "Record" }
            }
            p { class: "hint", "Received stock waits for inspection; only accepted stock can be held or issued. Held stock stays with its project." }
        }
    }
}

// ------------------------------------------------------------------ catalogue

#[component]
fn CatalogueTab() -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = CONSTRUCTION_EPOCH();
        let items = api::get::<Vec<Item>>("/construction/materials/items").await.map_err(|e| e.message())?;
        let locations = api::get::<Vec<Location>>("/construction/materials/locations").await.map_err(|e| e.message())?;
        let projects = api::get::<Portfolio>("/construction/portfolio").await.map(|p| p.rows).unwrap_or_default();
        Ok::<_, String>((items, locations, projects))
    });
    let mut editing = use_signal(|| None::<Item>);
    let mut code = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut unit = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut place = use_signal(String::new);
    let mut site_of = use_signal(String::new);
    let read = data.read();
    let (items, locations, projects) = match &*read {
        None => return rsx! { SkeletonPage {} },
        Some(Err(e)) => return rsx! { EmptyState { icon: "alert", title: "Couldn't load the catalogue", body: e.clone() } },
        Some(Ok(d)) => d,
    };
    let keeper = app.can(Permission::ManageStock);
    let save_item = move |_| {
        let was = editing.peek().clone();
        let body = ItemInput {
            code: code.peek().clone(),
            name: name.peek().clone(),
            unit: unit.peek().clone(),
            category: category.peek().clone(),
            active: was.as_ref().is_none_or(|i| i.active),
            version: was.as_ref().map(|i| i.version),
        };
        match was {
            Some(i) => send(app, true, format!("/construction/materials/items/{}", i.id), body, "Item saved"),
            None => send(app, false, "/construction/materials/items".into(), body, "Item added"),
        }
        for mut s in [code, name, unit, category] {
            s.set(String::new());
        }
        editing.set(None);
    };
    rsx! {
        section { class: "card p-4 space-y-2", "aria-label": "Items",
            h2 { class: "label", "Items" }
            if keeper {
                div { class: "flex flex-wrap items-end gap-2",
                    input { class: "field h-9 w-32", "aria-label": "Code", placeholder: "Code", "data-testid": "item-code", value: "{code}", oninput: move |e| code.set(e.value()) }
                    input { class: "field h-9 flex-1 min-w-[10rem]", "aria-label": "Name", placeholder: "Name", "data-testid": "item-name", value: "{name}", oninput: move |e| name.set(e.value()) }
                    input { class: "field h-9 w-24", "aria-label": "Unit", placeholder: "Unit", "data-testid": "item-unit", value: "{unit}", oninput: move |e| unit.set(e.value()) }
                    input { class: "field h-9 w-40", "aria-label": "Category", placeholder: "Category", value: "{category}", oninput: move |e| category.set(e.value()) }
                    button { r#type: "button", class: "btn-primary h-9 px-3", "data-testid": "save-item", onclick: save_item, if editing().is_some() { "Save item" } else { "Add item" } }
                    if editing().is_some() {
                        button { r#type: "button", class: "btn-ghost h-9 px-2", onclick: move |_| editing.set(None), "Cancel" }
                    }
                }
            }
            if items.is_empty() {
                p { class: "text-sm text-muted", "No items yet." }
            }
            ul { class: "divide-y divide-line text-sm",
                for i in items.clone() {
                    ItemLine { key: "{i.id}-{i.version}", i, keeper, editing, code, name, unit, category }
                }
            }
        }
        section { class: "card p-4 space-y-2", "aria-label": "Locations",
            h2 { class: "label", "Locations" }
            if keeper {
                div { class: "flex flex-wrap items-end gap-2",
                    input { class: "field h-9 flex-1 min-w-[10rem]", "aria-label": "Location name", placeholder: "Location name", "data-testid": "location-name", value: "{place}", oninput: move |e| place.set(e.value()) }
                    select { class: "field h-9 w-auto", "aria-label": "Site store of", "data-testid": "location-project", onchange: move |e| site_of.set(e.value()),
                        option { value: "", "Shared store" }
                        for p in projects.clone() { option { key: "{p.id}", value: "{p.id}", "Site store of {p.title}" } }
                    }
                    button {
                        r#type: "button",
                        class: "btn-primary h-9 px-3",
                        "data-testid": "add-location",
                        onclick: move |_| {
                            let project = uuid_of(&site_of.peek());
                            let kind = if project.is_some() { LocationKind::Site } else { LocationKind::Store };
                            let body = LocationInput { name: place.peek().clone(), kind, work_item_id: project, active: true, version: None };
                            place.set(String::new());
                            send(app, false, "/construction/materials/locations".into(), body, "Location added");
                        },
                        "Add location"
                    }
                }
            }
            ul { class: "divide-y divide-line text-sm",
                for l in locations.clone() {
                    LocationLine { key: "{l.id}-{l.version}", l, keeper }
                }
            }
        }
    }
}

#[component]
fn ItemLine(i: Item, keeper: bool, editing: Signal<Option<Item>>, code: Signal<String>, name: Signal<String>, unit: Signal<String>, category: Signal<String>) -> Element {
    let app = use_app();
    let (edit, flip) = (i.clone(), i.clone());
    rsx! {
        li { class: "flex flex-wrap items-center gap-2 py-1.5", "data-testid": "item-row",
            span { class: "font-medium", "{i.code}" }
            span { "{i.name}" }
            span { class: "text-muted", "{i.unit}" }
            if !i.category.is_empty() { span { class: "text-xs text-muted", "{i.category}" } }
            if !i.active { Pill { tone: Tone::Gray, text: "Not in use" } }
            if keeper {
                button {
                    r#type: "button",
                    class: "btn-ghost h-8 px-2 ml-auto",
                    onclick: move |_| {
                        code.set(edit.code.clone());
                        name.set(edit.name.clone());
                        unit.set(edit.unit.clone());
                        category.set(edit.category.clone());
                        editing.set(Some(edit.clone()));
                    },
                    "Change"
                }
                button {
                    r#type: "button",
                    class: "btn-ghost h-8 px-2",
                    onclick: move |_| {
                        let body = ItemInput { code: flip.code.clone(), name: flip.name.clone(), unit: flip.unit.clone(), category: flip.category.clone(), active: !flip.active, version: Some(flip.version) };
                        send(app, true, format!("/construction/materials/items/{}", flip.id), body, if flip.active { "Item taken out of use" } else { "Item back in use" });
                    },
                    if i.active { "Take out of use" } else { "Put back in use" }
                }
            }
        }
    }
}

#[component]
fn LocationLine(l: Location, keeper: bool) -> Element {
    let app = use_app();
    let flip = l.clone();
    let what = if l.kind == LocationKind::Site { format!("Site store of {}", l.project_title.clone().unwrap_or_default()) } else { "Shared store".to_string() };
    rsx! {
        li { class: "flex flex-wrap items-center gap-2 py-1.5", "data-testid": "location-row",
            span { class: "font-medium", "{l.name}" }
            span { class: "text-muted", "{what}" }
            if !l.active { Pill { tone: Tone::Gray, text: "Closed" } }
            if keeper {
                button {
                    r#type: "button",
                    class: "btn-ghost h-8 px-2 ml-auto",
                    onclick: move |_| {
                        let body = LocationInput { name: flip.name.clone(), kind: flip.kind, work_item_id: flip.work_item_id, active: !flip.active, version: Some(flip.version) };
                        send(app, true, format!("/construction/materials/locations/{}", flip.id), body, if flip.active { "Location closed" } else { "Location reopened" });
                    },
                    if l.active { "Close" } else { "Reopen" }
                }
            }
        }
    }
}

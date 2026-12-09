//! Residential access permissions (Phase 12B): who may enter for which work, and what a guard said.
//! An approval is permission to enter, not proof that anyone entered. Native work starts only under a current
//! approval; the server decides that, these pages record and show it. Imported rows are read-only history.

use dioxus::prelude::*;
use shared::residential_assets::*;
use shared::residential_work::WorkOrderView;
use shared::Permission;
use uuid::Uuid;

use super::residential::{date, BASE};
use super::residential_assets::{from_local, local_now, moment, opt, qs, tone, Pager, PAGE};
use super::residential_work::{fail, looked, use_lookups, Person, ResidentialNav};
use super::{MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner};
use crate::state::use_app;
use crate::Route;

const NOT_RECORDED: &str = "Not recorded";

fn state_label(s: AccessState) -> &'static str {
    match s {
        AccessState::Imported => "Imported",
        AccessState::Pending => "Pending",
        AccessState::Denied => "Denied",
        AccessState::Revoked => "Revoked",
        AccessState::Expired => "Expired",
        AccessState::Scheduled => "Scheduled",
        AccessState::Current => "Current",
    }
}

fn state_tone(s: AccessState) -> &'static str {
    tone(match s {
        AccessState::Current => "green",
        AccessState::Scheduled | AccessState::Pending => "blue",
        AccessState::Denied | AccessState::Revoked => "red",
        AccessState::Expired => "amber",
        AccessState::Imported => "",
    })
}

/// The people on the roster who are guards (the only ones who can answer a request).
fn use_guards() -> Resource<Vec<Person>> {
    let app = use_app();
    use_resource(move || async move {
        if app.can(Permission::WorkResidential) {
            api::get::<Vec<Person>>(&format!("{BASE}/roster")).await.unwrap_or_default().into_iter().filter(|p| p.kind == "Guard").collect()
        } else {
            vec![]
        }
    })
}

#[component]
pub fn AccessPage(zone: String, order: String) -> Element {
    rsx! {
        MaintGate { residential: true,
            div { class: "space-y-3 rise-in", "data-testid": "res-access-page",
                ResidentialNav { current: "access" }
                header { class: "space-y-1",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Access permissions" }
                    p { class: "text-[15px] text-muted", "data-testid": "res-access-line", "An approval is permission to enter, not proof that anyone entered." }
                    p { class: "text-sm text-muted", "Native work can start only under a current approval for the order or for its whole zone. Imported requests are history." }
                }
                AccessList { zone: None, prefill_zone: zone.clone(), order: order.clone(), can_ask: true }
            }
        }
    }
}

/// The access requests, for every zone or pinned to one (the zone page).
#[component]
pub fn AccessList(zone: Option<Uuid>, #[props(default)] prefill_zone: String, #[props(default)] order: String, can_ask: bool) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut state = use_signal(String::new);
    let mut zone_f = use_signal(String::new);
    let offset = use_signal(|| 0_i64);
    let mut asking = use_signal(|| !order.is_empty() || !prefill_zone.is_empty());
    let mut answering = use_signal(|| None::<(Uuid, i32)>);
    let mut revoking = use_signal(|| None::<(Uuid, i32)>);
    let mut data = use_resource(use_reactive!(|zone| async move {
        let _ = EPOCH();
        let z = zone.map(|z| z.to_string()).unwrap_or_else(|| zone_f());
        let args = qs(&[("zone", z), ("state", state()), ("limit", PAGE.to_string()), ("offset", offset().to_string())]);
        api::get::<Paged<AccessRow>>(&format!("{BASE}/access-requests{args}")).await.map_err(|e| e.message())
    }));
    let l = looked(lookups);
    let (work, manage) = (app.can(Permission::WorkResidential), app.can(Permission::ManageResidential));
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the access requests", body: e.clone() } },
        Some(Ok(p)) if p.items.is_empty() => rsx! { EmptyState { icon: "key", title: "No access requests", body: "Nothing matches these filters. Ask for access before work is due to start." } },
        Some(Ok(p)) => rsx! {
            p { class: "text-sm text-muted", "data-testid": "res-access-count", "data-total": "{p.total}", "Showing {p.items.len()} of {p.total}" }
            ul { class: "card divide-y divide-line", "data-testid": "res-access-list",
                for r in p.items.iter() {
                    {
                        let (id, version) = (r.id, r.version);
                        let imported = r.origin == "import";
                        let revoked = r.revoked_at.map(|t| format!(" \u{b7} Revoked {}", moment(Some(t)))).unwrap_or_default();
                        rsx! {
                            li { key: "{r.id}", class: "px-4 py-3 text-sm space-y-1", "data-testid": "res-access-row", "data-id": "{r.id}", "data-state": "{r.state.key()}", "data-origin": "{r.origin}",
                                div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-1",
                                    span { class: "pill {state_tone(r.state)}", "data-testid": "res-access-state", "{state_label(r.state)}" }
                                    span { class: "font-medium", "{scope_label(r.scope)}" }
                                    span { class: "text-muted", "{r.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                                    if let Some(o) = r.work_order_id { Link { to: Route::MaintResidentialOrder { id: o }, class: "underline", "data-testid": "res-access-order", "Work order" } }
                                    span { class: "text-muted", "data-testid": "res-access-guard", "Guard: {r.guard}" }
                                }
                                p { class: "text-muted", "data-testid": "res-access-window", "Window: {window_words(r)} \u{b7} Expires: {moment(r.expires_at)}" }
                                p { class: "text-muted", "Asked {moment(r.requested_at)} \u{b7} Answered {moment(r.responded_at)}{revoked}" }
                                if imported {
                                    p { class: "text-muted", "data-testid": "res-access-imported", "Imported history, read-only. The export recorded it as {imported_words(r.imported_approved)}." }
                                }
                                if !r.notes.trim().is_empty() { p { "{r.notes}" } }
                                if !imported {
                                    div { class: "flex flex-wrap gap-2 pt-1 no-print",
                                        if work && r.state == AccessState::Pending {
                                            button { class: "btn-secondary text-sm", "data-testid": "res-access-answer", onclick: move |_| answering.set(Some((id, version))), "Record answer" }
                                        }
                                        if manage && matches!(r.state, AccessState::Current | AccessState::Scheduled) {
                                            button { class: "btn-danger text-sm", "data-testid": "res-access-revoke", onclick: move |_| revoking.set(Some((id, version))), "Revoke" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Pager { offset, total: p.total }
        },
    };
    rsx! {
        div { class: "space-y-3", "data-testid": "res-access-register",
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-access-filter-state", "State" }
                    select { id: "res-access-filter-state", class: "field", "data-testid": "res-access-filter-state", value: "{state}", onchange: move |e| { state.set(e.value()); },
                        option { value: "", "All" }
                        for s in AccessState::ALL { option { key: "{s.key()}", value: "{s.key()}", "{state_label(*s)}" } }
                    }
                }
                if zone.is_none() {
                    div {
                        label { class: "label", r#for: "res-access-filter-zone", "Zone" }
                        select { id: "res-access-filter-zone", class: "field", "data-testid": "res-access-filter-zone", value: "{zone_f}", onchange: move |e| { zone_f.set(e.value()); },
                            option { value: "", "All zones" }
                            option { value: "unmapped", "Unmapped / historical" }
                            for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                        }
                    }
                }
                span { class: "flex-1" }
                if can_ask && work {
                    button { class: "btn-primary", "data-testid": "res-access-ask", onclick: move |_| asking.set(true), "Ask for access" }
                }
            }
            p { class: "text-sm text-muted", "Scheduled means approved, but the window has not opened yet." }
            {body}
            if asking() {
                AskModal { zone: zone.map(|z| z.to_string()).unwrap_or_else(|| prefill_zone.clone()), order: order.clone(), pinned: zone.is_some(), on_close: move |changed: bool| { asking.set(false); if changed { data.restart(); } } }
            }
            if let Some((id, version)) = answering() {
                RespondModal { id, version, on_close: move |changed: bool| { answering.set(None); if changed { data.restart(); } } }
            }
            if let Some((id, version)) = revoking() {
                RevokeModal { id, version, on_close: move |changed: bool| { revoking.set(None); if changed { data.restart(); } } }
            }
        }
    }
}

fn scope_label(s: Option<AccessScope>) -> &'static str {
    match s {
        Some(AccessScope::WorkOrder) => "Work order",
        Some(AccessScope::Zone) => "Whole zone",
        None => "Scope not recorded",
    }
}

fn window_words(r: &AccessRow) -> String {
    match (r.window_start, r.window_end) {
        (None, None) => "No window set".into(),
        (s, e) => format!("{} to {}", s.map(|s| moment(Some(s))).unwrap_or_else(|| "no start".into()), e.map(|e| moment(Some(e))).unwrap_or_else(|| "no end".into())),
    }
}

fn imported_words(approved: Option<bool>) -> &'static str {
    match approved {
        Some(true) => "approved",
        Some(false) => "not approved",
        None => NOT_RECORDED,
    }
}

// ------------------------------------------------------------------ ask

#[derive(Clone, PartialEq, serde::Deserialize)]
struct Orders {
    items: Vec<WorkOrderView>,
}

#[component]
fn AskModal(zone: String, order: String, pinned: bool, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let guards = use_guards();
    let mut scope = use_signal(|| if order.is_empty() { AccessScope::Zone.key() } else { AccessScope::WorkOrder.key() });
    let mut zone_sel = use_signal(|| zone.clone());
    let mut order_sel = use_signal(|| order.clone());
    let mut guard = use_signal(String::new);
    let mut start = use_signal(String::new);
    let mut end = use_signal(String::new);
    let mut expiry = use_signal(String::new);
    let mut notes = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let orders = use_resource(move || async move { api::get::<Orders>(&format!("{BASE}/work-orders?origin=native&lifecycle=open&limit=100")).await.map(|o| o.items).unwrap_or_default() });
    let l = looked(lookups);
    let list = (*orders.read()).clone().unwrap_or_default();
    let people = (*guards.read()).clone().unwrap_or_default();
    let for_order = scope() == AccessScope::WorkOrder.key();
    let ready = if for_order { order_sel().parse::<Uuid>().is_ok() } else { zone_sel().parse::<Uuid>().is_ok() };
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            let for_order = scope() == AccessScope::WorkOrder.key();
            let req = AccessNew {
                scope: if for_order { AccessScope::WorkOrder } else { AccessScope::Zone },
                work_order_id: if for_order { order_sel().parse().ok() } else { None },
                zone_id: if for_order { None } else { zone_sel().parse().ok() },
                guard_id: guard().parse().ok(),
                window_start: from_local(&start()),
                window_end: from_local(&end()),
                expires_at: from_local(&expiry()),
                notes: notes(),
            };
            match api::post::<_, AccessRow>(&format!("{BASE}/access-requests"), &req).await {
                Ok(_) => {
                    app.success("Access requested. It stays pending until a guard's answer is recorded.");
                    on_close.call(true);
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
        Modal { title: "Ask for access", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-ask-form",
                div {
                    label { class: "label", r#for: "res-ask-scope", "What it covers" }
                    select { id: "res-ask-scope", class: "field", "data-testid": "res-ask-scope", value: "{scope}", onchange: move |e| scope.set(if e.value() == AccessScope::WorkOrder.key() { AccessScope::WorkOrder.key() } else { AccessScope::Zone.key() }),
                        option { value: "{AccessScope::Zone.key()}", "A whole zone" }
                        option { value: "{AccessScope::WorkOrder.key()}", "One work order" }
                    }
                }
                if for_order {
                    div {
                        label { class: "label", r#for: "res-ask-order", "Work order" }
                        select { id: "res-ask-order", class: "field", "data-testid": "res-ask-order", value: "{order_sel}", onchange: move |e| order_sel.set(e.value()),
                            option { value: "", "Choose a work order" }
                            if !order_sel().is_empty() && !list.iter().any(|o| o.id.to_string() == order_sel()) { option { value: "{order_sel}", "The work order you came from" } }
                            for o in list { option { key: "{o.id}", value: "{o.id}", "{date(o.scheduled_date)} \u{b7} {l.activity(o.activity_type_id)} \u{b7} {l.zone(o.zone_id)}" } }
                        }
                    }
                } else {
                    div {
                        label { class: "label", r#for: "res-ask-zone", "Zone" }
                        select { id: "res-ask-zone", class: "field", "data-testid": "res-ask-zone", disabled: pinned, value: "{zone_sel}", onchange: move |e| zone_sel.set(e.value()),
                            option { value: "", "Choose a zone" }
                            for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", selected: zone_sel() == id.to_string(), "{name}" } }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "res-ask-guard", "Guard (optional now)" }
                    select { id: "res-ask-guard", class: "field", "data-testid": "res-ask-guard", value: "{guard}", onchange: move |e| guard.set(e.value()),
                        option { value: "", "Not chosen yet" }
                        for g in people { option { key: "{g.id}", value: "{g.id}", "{g.label}" } }
                    }
                }
                div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "res-ask-start", "Window opens" }
                        input { id: "res-ask-start", r#type: "datetime-local", class: "field", "data-testid": "res-ask-start", value: "{start}", oninput: move |e| start.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-ask-end", "Window closes" }
                        input { id: "res-ask-end", r#type: "datetime-local", class: "field", "data-testid": "res-ask-end", value: "{end}", oninput: move |e| end.set(e.value()) }
                    }
                }
                div {
                    label { class: "label", r#for: "res-ask-expiry", "Expires" }
                    input { id: "res-ask-expiry", r#type: "datetime-local", class: "field", "data-testid": "res-ask-expiry", value: "{expiry}", oninput: move |e| expiry.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "res-ask-notes", "Notes" }
                    textarea { id: "res-ask-notes", class: "field", rows: "2", "data-testid": "res-ask-notes", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                    p { class: "hint", "Asking is not approval. A person records the guard's answer afterwards." }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-ask-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-ask-save", disabled: busy() || !ready, onclick: save, "Ask" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ answer and revoke

#[component]
fn RespondModal(id: Uuid, version: i32, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let guards = use_guards();
    let mut decision = use_signal(|| AccessDecision::Approved.key());
    let mut guard = use_signal(String::new);
    let mut when = use_signal(local_now);
    let mut notes = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let people = (*guards.read()).clone().unwrap_or_default();
    let at = from_local(&when());
    let future = at.is_some_and(|t| t > chrono::Utc::now() + chrono::Duration::minutes(1));
    let ready = guard().parse::<Uuid>().is_ok() && at.is_some() && !future;
    let save = move |_| {
        spawn(async move {
            let (Ok(guard_id), Some(responded_at)) = (guard().parse::<Uuid>(), from_local(&when())) else { return };
            busy.set(true);
            error.set(String::new());
            let req = AccessRespond {
                decision: if decision() == AccessDecision::Denied.key() { AccessDecision::Denied } else { AccessDecision::Approved },
                guard_id: Some(guard_id),
                responded_at,
                notes: notes(),
                version,
            };
            match api::post::<_, AccessRow>(&format!("{BASE}/access-requests/{id}/respond"), &req).await {
                Ok(_) => {
                    app.success("Answer recorded");
                    on_close.call(true);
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
        Modal { title: "Record the guard's answer", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-respond-form",
                p { class: "text-sm text-muted", "This records what the guard said. An approval is permission to enter, not proof that anyone entered." }
                div {
                    label { class: "label", r#for: "res-respond-decision", "Answer" }
                    select { id: "res-respond-decision", class: "field", "data-testid": "res-respond-decision", value: "{decision}", onchange: move |e| decision.set(if e.value() == AccessDecision::Denied.key() { AccessDecision::Denied.key() } else { AccessDecision::Approved.key() }),
                        option { value: "{AccessDecision::Approved.key()}", "Approved" }
                        option { value: "{AccessDecision::Denied.key()}", "Denied" }
                    }
                }
                div {
                    label { class: "label", r#for: "res-respond-guard", "Guard who answered" }
                    select { id: "res-respond-guard", class: "field", "data-testid": "res-respond-guard", value: "{guard}", onchange: move |e| guard.set(e.value()),
                        option { value: "", "Choose the guard (required)" }
                        for g in people { option { key: "{g.id}", value: "{g.id}", "{g.label}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-respond-when", "When they answered" }
                    input { id: "res-respond-when", r#type: "datetime-local", class: "field", "data-testid": "res-respond-when", value: "{when}", oninput: move |e| when.set(e.value()) }
                    if future { p { class: "hint", "data-testid": "res-respond-future", "The answer can't be in the future." } }
                }
                div {
                    label { class: "label", r#for: "res-respond-notes", "Notes" }
                    textarea { id: "res-respond-notes", class: "field", rows: "2", "data-testid": "res-respond-notes", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-respond-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-respond-save", disabled: busy() || !ready, onclick: save, "Record" }
                }
            }
        }
    }
}

#[component]
fn RevokeModal(id: Uuid, version: i32, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            let req = AccessRevoke { version, reason: opt(&reason()).unwrap_or_default() };
            match api::post::<_, AccessRow>(&format!("{BASE}/access-requests/{id}/revoke"), &req).await {
                Ok(_) => {
                    app.success("Revoked. Work can't start under it any more.");
                    on_close.call(true);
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
        Modal { title: "Revoke this permission", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-revoke-form",
                div {
                    label { class: "label", r#for: "res-revoke-reason", "Why is it revoked" }
                    textarea { id: "res-revoke-reason", class: "field", rows: "3", "data-testid": "res-revoke-reason", placeholder: "Required", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-revoke-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-danger", "data-testid": "res-revoke-save", disabled: busy() || reason().trim().is_empty(), onclick: save, "Revoke" }
                }
            }
        }
    }
}

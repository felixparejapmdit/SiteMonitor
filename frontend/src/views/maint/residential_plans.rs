//! Residential plans and reconciliation (Phase 11B). Converting a plan twice opens the same order; matching proposes
//! candidates for a person to decide, and nothing is linked until one is confirmed with a reason.

use chrono::NaiveDate;
use dioxus::prelude::*;
use serde::Deserialize;
use shared::residential_work::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::{date, BASE};
use super::residential_work::{fail, ResidentialNav};
use super::{MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner};
use crate::state::use_app;
use crate::Route;

// ------------------------------------------------------------------ plans and reconciliation

#[component]
pub fn PlansPage() -> Element {
    rsx! { MaintGate { residential: true, PlansView {} } }
}

#[derive(Clone, PartialEq, Deserialize)]
struct PlanLine {
    id: Uuid,
    activity: String,
    zone_name: Option<String>,
    scheduled_date: Option<NaiveDate>,
    status: String,
    zone_wide: bool,
    past: bool,
    order_id: Option<Uuid>,
}

#[derive(Clone, PartialEq, Deserialize)]
struct PlansList {
    items: Vec<PlanLine>,
    total: i64,
}

#[component]
fn PlansView() -> Element {
    let app = use_app();
    let nav = use_navigator();
    let work = app.can(Permission::WorkResidential);
    let mut busy = use_signal(|| false);
    let mut note = use_signal(String::new);
    let mut deciding = use_signal(|| None::<(Uuid, bool)>);
    let plans = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<PlansList>(&format!("{BASE}/plans?limit=200")).await.map_err(|e| e.message())
    });
    let mut matches = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<PlanMatchRow>>(&format!("{BASE}/plans/matches?status=Candidate")).await.map_err(|e| e.message())
    });
    let find = move |_| {
        spawn(async move {
            busy.set(true);
            match api::post::<_, ReconcileResult>(&format!("{BASE}/plans/reconcile"), &()).await {
                Ok(r) => {
                    note.set(format!("{} candidate(s) wait for a person to decide; {} new in this run. Nothing is linked until someone confirms it.", r.candidates, r.added));
                    matches.restart();
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    let list = match &*plans.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the plans", body: e.clone() } },
        Some(Ok(p)) if p.items.is_empty() => rsx! { EmptyState { icon: "calendar", title: "No plans to show", body: "No Residential plans are in your zones." } },
        Some(Ok(p)) => rsx! {
            p { class: "text-sm text-muted", "data-testid": "res-plans-total", "data-total": "{p.total}", "{p.total} plans" }
            ul { class: "card divide-y divide-line", "data-testid": "res-plans-list",
                for l in p.items.iter() {
                    {
                        let (pid, order) = (l.id, l.order_id);
                        rsx! {
                            li { key: "{l.id}", class: "px-4 py-2.5 text-sm flex flex-wrap items-baseline gap-x-3", "data-testid": "res-plan-row", "data-past": "{l.past}", "data-plan": "{l.id}", "data-converted": "{order.is_some()}",
                                span { class: "tabular text-muted", "{date(l.scheduled_date)}" }
                                span { class: "font-medium", "{l.activity}" }
                                span { class: "text-muted", "{l.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                                if l.past { span { class: "pill bg-tag-amber-bg text-tag-amber-text", "data-testid": "res-plan-past", "Past date: review" } }
                                if l.zone_wide { span { class: "text-muted", "Zone-wide" } }
                                span { class: "pill bg-hover text-muted", "{l.status}" }
                                span { class: "flex-1" }
                                if let Some(oid) = order {
                                    Link { to: Route::MaintResidentialOrder { id: oid }, class: "btn-secondary text-sm", "data-testid": "res-plan-open", "Open work order" }
                                } else if work {
                                    button { class: "btn-secondary text-sm", "data-testid": "res-plan-convert", disabled: busy(), onclick: move |_| {
                                        spawn(async move {
                                            busy.set(true);
                                            match api::post::<_, WorkOrderView>(&format!("{BASE}/plans/{pid}/convert"), &()).await {
                                                Ok(o) => { nav.push(Route::MaintResidentialOrder { id: o.id }); }
                                                Err(e) => app.error(fail(&e)),
                                            }
                                            busy.set(false);
                                        });
                                    }, "Convert to work order" }
                                }
                            }
                        }
                    }
                }
            }
        },
    };
    let queue = match &*matches.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the candidates", body: e.clone() } },
        Some(Ok(m)) if m.is_empty() => rsx! { EmptyState { icon: "link", title: "No candidates waiting", body: "Find matches pairs completed orders with plans for a person to decide. Nothing is linked automatically." } },
        Some(Ok(m)) => rsx! {
            ul { class: "card divide-y divide-line", "data-testid": "res-matches",
                for c in m.iter() {
                    {
                        let mid = c.id;
                        rsx! {
                            li { key: "{c.id}", class: "px-4 py-2.5 text-sm space-y-1", "data-testid": "res-match", "data-score": "{c.score}",
                                div { class: "flex flex-wrap items-baseline gap-x-3",
                                    span { class: "pill bg-hover text-muted", "data-testid": "res-match-score", "Score {c.score}" }
                                    span { class: "font-medium", "{c.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                                    span { class: "text-muted", "Plan {date(c.plan_date)} \u{b7} done {date(c.order_date)}" }
                                    span { class: "flex-1" }
                                    if work {
                                        button { class: "btn-secondary text-sm", "data-testid": "res-match-confirm", onclick: move |_| deciding.set(Some((mid, true))), "Confirm" }
                                        button { class: "btn-secondary text-sm", "data-testid": "res-match-reject", onclick: move |_| deciding.set(Some((mid, false))), "Reject" }
                                    }
                                }
                                p { class: "text-muted", "data-testid": "res-match-reasons", "{c.reasons.join(\" \u{b7} \")}" }
                            }
                        }
                    }
                }
            }
        },
    };
    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "res-plans-page",
            ResidentialNav { current: "plans" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Plans" }
                p { class: "text-[15px] text-muted", "Plans past their date come first. Converting a plan makes a work order; converting it again opens the same one. Nothing is linked to a plan until a person decides." }
            }
            {list}
            section { class: "space-y-2",
                div { class: "flex flex-wrap items-center gap-2",
                    h2 { class: "text-lg font-semibold flex-1", "Plan and work matches" }
                    if work {
                        button { class: "btn-secondary", "data-testid": "res-find-matches", disabled: busy(), onclick: find, "Find matches" }
                    }
                }
                if !note().is_empty() { p { class: "card px-4 py-2 text-sm", "data-testid": "res-reconcile-note", "{note}" } }
                {queue}
            }
            if let Some((id, confirm)) = deciding() {
                DecideModal { id, confirm, on_close: move |changed: bool| { deciding.set(None); if changed { matches.restart(); } } }
            }
        }
    }
}

#[component]
fn DecideModal(id: Uuid, confirm: bool, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            match api::post::<_, serde_json::Value>(&format!("{BASE}/plans/matches/{id}/decide"), &DecideRequest { confirm, reason: reason() }).await {
                Ok(_) => {
                    app.success(if confirm { "Confirmed: the plan and the work are linked" } else { "Rejected: they stay apart" });
                    on_close.call(true);
                }
                Err(e) => app.error(fail(&e)),
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title: if confirm { "Confirm this match" } else { "Reject this match" }, on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-decide-form",
                div {
                    label { class: "label", r#for: "res-decide-reason", "Why" }
                    input { id: "res-decide-reason", class: "field", "data-testid": "res-decide-reason", placeholder: "Required: it stays in the history", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-decide-save", disabled: busy() || reason().trim().is_empty(), onclick: save, if confirm { "Confirm" } else { "Reject" } }
                }
            }
        }
    }
}

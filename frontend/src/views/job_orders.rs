//! Job orders at hand: the sidebar's Job Orders button (and J anywhere), the
//! approvers' banner with one-click Approve / Reject, and "Ask to print" in the
//! print view for people who print without approving (backend: routes/job_orders.rs).

use dioxus::prelude::*;
use shared::job_orders::{JobOrderBatch, JobOrderBoard, JobOrderRequest, JobOrderStatus};
use shared::Permission;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{Icon, PAGE_TABS};
use crate::state::{use_app, AppState, ToastTone};
use crate::util;
use crate::Route;

/// What this person may see; None until first loaded (nothing to announce yet).
pub static BOARD: GlobalSignal<Option<JobOrderBoard>> = Signal::global(|| None);
/// Bumped when the server says job order requests changed.
pub static EPOCH: GlobalSignal<u32> = Signal::global(|| 0);

/// Reaches a job order print button: the Print tab, the encoder or assignments.
pub fn prints(app: AppState) -> bool {
    app.is_staff() && (app.can(Permission::PrintWorkforce) || app.can(Permission::ManageWorkforce))
}

pub fn approves(app: AppState) -> bool {
    app.is_staff() && app.can(Permission::ApproveJobOrders)
}

/// Where the button and J go: the encoder (encode, then print from its slip), or
/// the job order print view for people who only print.
pub fn page(app: AppState) -> Route {
    PAGE_TABS.write().insert("operations", if app.can(Permission::ManageWorkforce) { "Encoder" } else { "Print" });
    Route::Operations {}
}

/// Asks to print this batch (asking again for one waiting or approved returns it).
pub async fn ask(app: AppState, batch: &JobOrderBatch) {
    match api::post::<_, JobOrderRequest>("/job-orders/requests", batch).await {
        Ok(_) => {
            *EPOCH.write() += 1;
            app.toast(ToastTone::Success, "Sent for approval", Some("An approver has been told. You can print once they approve.".into()));
        }
        Err(e) => app.error(e.message()),
    }
}

/// "12 job orders for Sun, Dec 6", "everyone's job orders for …".
pub fn describe(b: &JobOrderBatch) -> String {
    let day = chrono::NaiveDate::parse_from_str(&b.date, "%Y-%m-%d").map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_else(|_| b.date.clone());
    let who = if b.ids.is_empty() { "everyone's job orders".to_string() } else { util::plural(b.ids.len(), "job order") };
    format!("{who} for {day}")
}

fn scope(b: &JobOrderBatch) -> String {
    let by = match b.mode.as_str() {
        "by-project-group" => "By project group",
        "by-signatory" => "By signatory",
        _ => "All workers",
    };
    if b.sig.is_empty() { by.to_string() } else { format!("{by} \u{b7} signed by {}", b.sig) }
}

/// This person's latest request for exactly this batch.
pub fn latest_for(app: AppState, batch: &JobOrderBatch) -> Option<JobOrderRequest> {
    let me = app.user_id()?;
    BOARD.read().as_ref()?.requests.iter().filter(|r| r.requested_by == me && &r.batch == batch).max_by_key(|r| r.requested_at).cloned()
}

/// Approvers hear about each new request; whoever asked hears the answer.
fn tell(app: AppState, old: &[JobOrderRequest], new: &[JobOrderRequest]) {
    let me = app.user_id();
    for r in new {
        let mine = Some(r.requested_by) == me;
        let what = describe(&r.batch);
        let by = r.decided_by_name.clone().unwrap_or_default();
        match (old.iter().find(|o| o.id == r.id).map(|o| o.status), r.status) {
            (None, JobOrderStatus::Pending) if !mine && approves(app) => {
                app.toast(ToastTone::Info, "Job orders to approve", Some(format!("{} asks to print {what}.", r.requested_by_name)))
            }
            (Some(JobOrderStatus::Pending), JobOrderStatus::Approved) if mine => {
                app.toast(ToastTone::Success, "Your job orders were approved", Some(format!("{by} approved {what}. You can print them now.")))
            }
            (Some(JobOrderStatus::Pending), JobOrderStatus::Rejected) if mine => {
                app.toast(ToastTone::Warning, "Your job orders weren't approved", Some(format!("{by} didn't approve {what}.")))
            }
            _ => {}
        }
    }
}

fn decide(app: AppState, mut busy: Signal<Option<Uuid>>, id: Uuid, verb: &'static str) {
    spawn(async move {
        busy.set(Some(id));
        match api::post::<_, JobOrderRequest>(&format!("/job-orders/requests/{id}/{verb}"), &serde_json::json!({})).await {
            Ok(_) => *EPOCH.write() += 1,
            Err(e) => app.error(e.message()),
        }
        busy.set(None);
    });
}

/// The sidebar's Job Orders button, right under the header while there are job
/// orders to print or requests waiting. J opens the same page even when it's hidden.
#[component]
pub fn QuickButton(fold: bool) -> Element {
    let app = use_app();
    let nav = navigator();
    let board = BOARD.read().clone().unwrap_or_default();
    let waiting = board.waiting();
    if !prints(app) || (board.available == 0 && waiting == 0) {
        return rsx! {};
    }
    let title = match waiting {
        0 => "Job orders (J)".to_string(),
        n => format!("Job orders (J): {} waiting for approval", n),
    };
    rsx! {
        div { class: if fold { "px-2 pt-1 pb-2 flex justify-center" } else { "px-2 pt-1 pb-2" },
            button {
                class: if fold { "btn-primary relative h-10 w-10 p-0 justify-center" } else { "btn-primary w-full h-10 justify-start gap-2.5 px-3" },
                "data-testid": "jo-quick",
                title: "{title}",
                "aria-label": "{title}",
                "aria-keyshortcuts": "J",
                onclick: move |_| { nav.push(page(app)); },
                Icon { name: "clipboard" }
                if !fold {
                    span { class: "flex-1 text-left font-semibold", "Job Orders" }
                    if waiting > 0 {
                        span { class: "rounded-full bg-surface text-ink text-xs font-semibold px-1.5 min-w-[1.25rem] text-center", "data-testid": "jo-quick-count", "{waiting}" }
                    }
                    kbd { class: "text-[11px] leading-none font-semibold border border-current rounded px-1.5 py-0.5 opacity-90", "J" }
                } else if waiting > 0 {
                    span { class: "absolute -top-1 -right-1 rounded-full bg-surface text-ink text-[10px] font-semibold px-1 min-w-[1.1rem] text-center border border-line", "data-testid": "jo-quick-count", "{waiting}" }
                }
            }
        }
    }
}

/// Keeps job orders current for this person; for approvers, shows every request
/// waiting with Approve and Reject.
#[component]
pub fn ApprovalsBanner() -> Element {
    let app = use_app();
    let _load = use_resource(move || async move {
        // Requests changed, or people (who gets job orders) did.
        let _ = (EPOCH(), crate::views::workforce_ops::RECORDS());
        if !(prints(app) || approves(app)) {
            return;
        }
        let Ok(new) = api::get::<JobOrderBoard>("/job-orders").await else { return };
        let old = BOARD.peek().clone();
        if old.as_ref() != Some(&new) {
            if let Some(old) = &old {
                tell(app, &old.requests, &new.requests);
            }
            *BOARD.write() = Some(new);
        }
    });
    let busy = use_signal(|| None::<Uuid>);
    let pending: Vec<JobOrderRequest> =
        BOARD.read().as_ref().map(|b| b.requests.iter().filter(|r| r.status == JobOrderStatus::Pending).cloned().collect()).unwrap_or_default();
    if !approves(app) || pending.is_empty() {
        return rsx! {};
    }
    let n = pending.len();
    let rows: Vec<(Uuid, String, String)> = pending
        .iter()
        .map(|r| {
            let asked = r.requested_at.with_timezone(&chrono::Local).format("%b %-d, %-I:%M %p");
            (r.id, format!("{} asks to print {}", r.requested_by_name, describe(&r.batch)), format!("{} \u{b7} asked {asked}", scope(&r.batch)))
        })
        .collect();
    rsx! {
        section { class: "no-print mx-4 sm:mx-6 lg:mx-10 mt-4 card p-4 space-y-2 border-tag-amber-text/40", role: "region", "aria-label": "Job orders waiting for approval", "data-testid": "jo-approvals",
            div { class: "flex items-center gap-2",
                Icon { name: "clipboard", class: "text-tag-amber-text".to_string() }
                p { class: "font-semibold flex-1", "Job orders waiting for approval" }
                span { class: "pill text-xs", "data-testid": "jo-approvals-count", "{n}" }
            }
            ul { class: "divide-y divide-line max-h-64 overflow-y-auto",
                for (id, what, detail) in rows {
                    li { key: "{id}", class: "flex flex-wrap items-center gap-x-3 gap-y-2 py-2", "data-testid": "jo-pending",
                        div { class: "flex-1 min-w-[12rem]",
                            p { class: "text-sm font-medium", "{what}" }
                            p { class: "text-xs text-muted", "{detail}" }
                        }
                        button { class: "btn-primary h-9", "data-testid": "jo-approve", disabled: busy() == Some(id),
                            onclick: move |_| decide(app, busy, id, "approve"),
                            Icon { name: "check" } "Approve"
                        }
                        button { class: "btn-secondary h-9", "data-testid": "jo-reject", disabled: busy() == Some(id),
                            onclick: move |_| decide(app, busy, id, "reject"),
                            "Reject"
                        }
                    }
                }
            }
        }
    }
}

/// In the print view, for people who print without approving: ask for this
/// exact batch, wait, then print it once approved.
#[component]
pub fn AskToPrint(batch: JobOrderBatch, latest: Option<JobOrderRequest>) -> Element {
    let app = use_app();
    let mut sending = use_signal(|| false);
    let send = move |_| {
        let b = batch.clone();
        spawn(async move {
            sending.set(true);
            ask(app, &b).await;
            sending.set(false);
        });
    };
    let by = latest.as_ref().and_then(|r| r.decided_by_name.clone()).unwrap_or_default();
    rsx! {
        div { class: "card p-3 flex flex-wrap items-center gap-3 no-print", "data-testid": "jo-approval",
            match latest.map(|r| r.status) {
                Some(JobOrderStatus::Approved) => rsx! {
                    span { class: "pill text-xs text-tag-green-text", "data-testid": "jo-status", "Approved" }
                    p { class: "text-sm flex-1", "{by} approved these job orders. Print them below." }
                },
                Some(JobOrderStatus::Pending) => rsx! {
                    span { class: "pill text-xs text-tag-amber-text", "data-testid": "jo-status", "Waiting for approval" }
                    p { class: "text-sm text-muted flex-1", "An approver has been told. You can print once they approve." }
                },
                rejected => rsx! {
                    if rejected.is_some() {
                        span { class: "pill text-xs text-tag-red-text", "data-testid": "jo-status", "Not approved" }
                    }
                    p { class: "text-sm flex-1",
                        if rejected.is_some() { "{by} didn't approve these job orders. Change them or ask again." } else { "Job orders need an approver's OK before they're printed, and again after any change." }
                    }
                    button { class: "btn-primary", "data-testid": "jo-ask", disabled: sending(), onclick: send, Icon { name: "clipboard" } "Ask to print" }
                },
            }
        }
    }
}

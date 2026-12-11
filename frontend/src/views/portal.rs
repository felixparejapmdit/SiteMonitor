//! A Maytungkulin's own portal (Phase 06): their job orders, their profile and
//! the changes they ask the office for, their own notices and their appearance.
//! No sidebar, workspace switcher or directory: the server refuses every other
//! route for this role, and only notices are loaded into the cache.
//! Writes go straight to the server (never the offline queue, C-22).

use std::collections::HashMap;

use chrono::{Duration, Utc};
use dioxus::prelude::*;
use shared::job_orders::{JobOrderRequest, JobOrderStatus};
use shared::portal::*;
use shared::*;

use crate::api::{self, ApiFail};
use crate::components::ui::{current_tab, EmptyState, Icon, PageTabs, Spinner};
use crate::services::sync;
use crate::state::use_app;
use crate::util;
use crate::views::auth::AccountActions;
use shared::ws::DataScope;

const TABS: [&str; 4] = ["My Job Orders", "My Profile", "Notices", "Appearance"];

#[component]
pub fn PortalApp() -> Element {
    let app = use_app();
    let me = app.current_user.read().clone();
    let name = me.as_ref().map(|u| u.name.clone()).unwrap_or_default();
    // Refetched when the office answers (job orders, profile changes), a notice arrives,
    // or the worker's record changes (a Workforce signal bumps REFRESH).
    let mut portal = use_resource(move || async move {
        let _ = (crate::views::job_orders::EPOCH)() + (crate::views::personnel::REFRESH)();
        let _ = app.notifications.read().len();
        api::get::<Portal>("/portal").await.map_err(|e| e.message())
    });
    let tabs = TABS.to_vec();
    let tab = current_tab("portal", &tabs);
    let unread = app.notifications.read().iter().filter(|n| !n.dismissed).count();
    rsx! {
        div { class: "min-h-screen bg-page", "data-testid": "portal",
            header { class: "border-b border-line bg-surface",
                div { class: "max-w-3xl mx-auto px-4 py-3 flex items-center gap-3",
                    span { class: "w-9 h-9 rounded-xl bg-accent-soft text-accent-ink flex items-center justify-center shrink-0", Icon { name: "hard-hat", size: 18 } }
                    div { class: "min-w-0 flex-1",
                        p { class: "font-semibold text-ink truncate", "{name}" }
                        p { class: "text-xs text-muted", "My page · Service 5 Management" }
                    }
                    AccountActions {}
                }
            }
            main { class: "max-w-3xl mx-auto px-4 py-6 space-y-5 rise-in",
                crate::components::guide::GuideOffer {}
                PageTabs { page: "portal", tabs: tabs.clone() }
                if tab == "Notices" {
                    Notices {}
                } else if tab == "Appearance" {
                    crate::views::appearance::AppearanceSettings {}
                } else {
                    match portal.read().clone() {
                        None => rsx! { div { class: "flex justify-center py-10", Spinner { size: 20 } } },
                        Some(Err(e)) => rsx! { p { class: "rounded-md bg-tag-red-bg text-tag-red-text text-sm px-3 py-2", role: "alert", "{e}" } },
                        Some(Ok(p)) if p.worker.is_none() => rsx! {
                            div { class: "card", "data-testid": "portal-unlinked",
                                EmptyState { icon: "users", title: "Your account isn't linked to your worker record yet",
                                    body: "Ask the office to link it. Your job orders and profile will show here once they do." }
                            }
                        },
                        Some(Ok(p)) => rsx! {
                            if tab == "My Profile" {
                                MyProfile { portal: p, on_sent: move |_| portal.restart() }
                            } else {
                                MyJobOrders { portal: p, on_sent: move |_| portal.restart() }
                            }
                        },
                    }
                }
                if unread > 0 && tab != "Notices" {
                    p { class: "hint", "You have {unread} notice(s) under Notices." }
                }
            }
            crate::components::guide::Guide {}
        }
    }
}

#[component]
fn MyJobOrders(portal: Portal, on_sent: EventHandler<()>) -> Element {
    let app = use_app();
    let today = estate_today(Utc::now());
    let (first, last) = AskMyJobOrder::window(today);
    let mut date = use_signal(move || (today + Duration::days(1)).format("%Y-%m-%d").to_string());
    let mut busy = use_signal(|| false);
    let problem = AskMyJobOrder { date: date() }.problem(today);
    let ask = move |_| async move {
        busy.set(true);
        match api::post::<_, JobOrderRequest>("/portal/job-orders/requests", &AskMyJobOrder { date: date() }).await {
            Ok(_) => {
                app.success("Sent to the office. You'll get a notice when they answer.");
                on_sent.call(());
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        div { class: "grid sm:grid-cols-2 gap-4",
            Day { title: "Today", day: portal.today.clone(), testid: "portal-today" }
            Day { title: "Tomorrow", day: portal.tomorrow.clone(), testid: "portal-tomorrow" }
        }
        section { class: "card p-4 space-y-3",
            h2 { class: "font-semibold", "Ask for a printed job order" }
            if portal.issues_job_orders {
                div { class: "flex flex-wrap items-end gap-2",
                    div {
                        label { class: "label", r#for: "portal-jo-date", "Date on the job order" }
                        input { id: "portal-jo-date", class: "field", r#type: "date", "data-testid": "portal-jo-date", value: "{date}",
                            min: "{first}", max: "{last}", oninput: move |e| date.set(e.value()) }
                    }
                    button { class: "btn-primary h-10", "data-testid": "portal-jo-ask", disabled: busy() || problem.is_some(), onclick: ask,
                        if busy() { Spinner {} }
                        "Ask the office"
                    }
                }
                if let Some(p) = &problem {
                    p { class: "hint text-tag-red-text", "{p}" }
                } else {
                    p { class: "hint", "The office approves it and prints it for you." }
                }
            } else {
                p { class: "hint", "You don't get job orders. Ask the office if you think you should." }
            }
            if portal.job_order_requests.is_empty() {
                p { class: "text-sm text-muted", "You haven't asked for any yet." }
            } else {
                ul { class: "divide-y divide-line border-y border-line", "data-testid": "portal-jo-requests",
                    for r in portal.job_order_requests.iter() {
                        li { key: "{r.id}", class: "flex items-center gap-3 py-2 text-sm",
                            span { class: "flex-1", "For {r.batch.date}" }
                            span { class: "text-xs text-muted", "{util::day(r.requested_at)}" }
                            JoStatus { status: r.status }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Day(title: &'static str, day: MyDay, testid: &'static str) -> Element {
    let rows = [("Status", day.status), ("Area", day.area), ("Project", day.project), ("Task", day.task), ("Reason", day.reason)];
    rsx! {
        section { class: "card p-4", "data-testid": testid,
            p { class: "eyebrow mb-2", "{title}" }
            dl { class: "space-y-1.5 text-sm",
                for (k, v) in rows.into_iter().filter(|(k, v)| !v.is_empty() || *k == "Status") {
                    div { key: "{k}", class: "flex gap-3",
                        dt { class: "w-20 shrink-0 text-muted", "{k}" }
                        dd { class: "text-ink", if v.is_empty() { "Not set yet" } else { "{v}" } }
                    }
                }
            }
        }
    }
}

#[component]
fn JoStatus(status: JobOrderStatus) -> Element {
    let (class, text) = match status {
        JobOrderStatus::Pending => ("pill bg-tag-amber-bg text-tag-amber-text", "Waiting for the office"),
        JobOrderStatus::Approved => ("pill bg-tag-green-bg text-tag-green-text", "Approved"),
        JobOrderStatus::Rejected => ("pill bg-tag-red-bg text-tag-red-text", "Not approved"),
    };
    rsx! { span { class, "{text}" } }
}

#[component]
fn MyProfile(portal: Portal, on_sent: EventHandler<()>) -> Element {
    let app = use_app();
    // Only what the worker typed, by field. Every other input shows the server's
    // value now, so a refresh never brings back a value the office has since changed.
    let mut typed = use_signal(HashMap::<String, String>::new);
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let Some(w) = portal.worker.clone() else { return rsx! {} };
    let waiting = portal.profile_requests.iter().any(|r| r.status == ProfileRequestStatus::Pending);
    let changes: Vec<FieldChange> = w
        .details
        .iter()
        .filter_map(|(field, old)| {
            let new = typed.read().get(field)?.trim().to_string();
            (new != old.trim()).then(|| FieldChange { field: field.clone(), old: old.clone(), new })
        })
        .collect();
    let ask = AskProfileChange { changes, reason: reason().trim().to_string() };
    let problem = if ask.changes.is_empty() { None } else { ask.problem() };
    let ready = !waiting && !ask.changes.is_empty() && problem.is_none() && !busy();
    let send = move |_| {
        let ask = ask.clone();
        async move {
            busy.set(true);
            match api::post::<_, ProfileRequest>("/portal/profile-requests", &ask).await {
                Ok(_) => {
                    app.success("Sent to the office. Nothing changes until they approve it.");
                    typed.write().clear();
                    reason.set(String::new());
                    on_sent.call(());
                }
                Err(e) => {
                    // Changed meanwhile: reload the details, keeping what the worker typed.
                    if matches!(e, ApiFail::Server(409, _)) {
                        on_sent.call(());
                    }
                    app.error(e.message());
                }
            }
            busy.set(false);
        }
    };
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "portal-details",
            div { class: "flex items-center gap-3",
                div { class: "min-w-0 flex-1",
                    h2 { class: "font-semibold", "{w.name}" }
                    p { class: "text-sm text-muted", "{w.a_number} · {w.trade}" }
                }
                if !w.status.is_empty() { span { class: "pill bg-tag-gray-bg text-tag-gray-text", "{w.status}" } }
            }
            dl { class: "grid sm:grid-cols-2 gap-x-4 gap-y-1.5 text-sm",
                for (k, v) in [("Department", w.department.clone()), ("Project group", w.project_group.clone())] {
                    div { key: "{k}", class: "flex gap-3",
                        dt { class: "w-28 shrink-0 text-muted", "{k}" }
                        dd { if v.is_empty() { "—" } else { "{v}" } }
                    }
                }
            }
            p { class: "hint", "Your name, A number, trade, assignment and pay are kept by the office." }
        }
        section { class: "card p-4 space-y-3",
            h2 { class: "font-semibold", "Ask for a change" }
            if waiting {
                p { class: "rounded-md bg-tag-amber-bg text-tag-amber-text text-sm px-3 py-2", "data-testid": "portal-waiting",
                    "Your last request is waiting for the office. You can ask again once they answer." }
            }
            div { class: "grid sm:grid-cols-2 gap-3",
                for (field, now) in w.details.clone() {
                    div { key: "{field}",
                        label { class: "label", r#for: "portal-field-{field}", {requestable_label(&field).unwrap_or("Detail")} }
                        input { id: "portal-field-{field}", class: "field", "data-testid": "portal-field-{field}",
                            value: "{typed.read().get(&field).unwrap_or(&now)}",
                            disabled: waiting, maxlength: "{MAX_VALUE}",
                            oninput: {
                                let (field, now) = (field.clone(), now.clone());
                                // Typed back to the server's value: untouched again, so it follows the server.
                                move |e: FormEvent| {
                                    if e.value() == now {
                                        typed.write().remove(&field);
                                    } else {
                                        typed.write().insert(field.clone(), e.value());
                                    }
                                }
                            } }
                    }
                }
            }
            div {
                label { class: "label", r#for: "portal-reason", "Why (optional)" }
                textarea { id: "portal-reason", class: "field min-h-[4.5rem]", "data-testid": "portal-reason", value: "{reason}", disabled: waiting,
                    oninput: move |e| reason.set(e.value()) }
            }
            if let Some(p) = problem { p { class: "hint text-tag-red-text", "{p}" } }
            button { class: "btn-primary h-10", "data-testid": "portal-profile-send", disabled: !ready, onclick: send,
                if busy() { Spinner {} }
                "Send to the office"
            }
        }
        section { class: "card p-4 space-y-2",
            h2 { class: "font-semibold", "My requests" }
            if portal.profile_requests.is_empty() {
                p { class: "text-sm text-muted", "None yet." }
            } else {
                ul { class: "divide-y divide-line border-y border-line", "data-testid": "portal-profile-requests",
                    for r in portal.profile_requests.iter() {
                        li { key: "{r.id}", class: "py-2 text-sm space-y-1",
                            div { class: "flex items-center gap-3",
                                span { class: "flex-1 text-muted", "{util::day(r.requested_at)}" }
                                ProfileStatus { status: r.status }
                            }
                            for c in r.changes.iter() {
                                p { key: "{c.field}",
                                    span { class: "text-muted", {requestable_label(&c.field).unwrap_or("Detail")} ": " }
                                    "{c.new}"
                                }
                            }
                            if !r.decision_note.is_empty() { p { class: "hint", "The office says: {r.decision_note}" } }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ProfileStatus(status: ProfileRequestStatus) -> Element {
    let class = match status {
        ProfileRequestStatus::Pending => "pill bg-tag-amber-bg text-tag-amber-text",
        ProfileRequestStatus::Approved => "pill bg-tag-green-bg text-tag-green-text",
        ProfileRequestStatus::Rejected => "pill bg-tag-red-bg text-tag-red-text",
    };
    rsx! { span { class, "{status.label()}" } }
}

/// Only this person's notices reach the portal (the server filters them).
#[component]
fn Notices() -> Element {
    let app = use_app();
    let notices: Vec<Notification> = app.notifications.read().iter().filter(|n| !n.dismissed).cloned().collect();
    rsx! {
        section { class: "card", "data-testid": "portal-notices",
            if notices.is_empty() {
                EmptyState { icon: "bell", title: "No notices", body: "The office's answers to your requests show here." }
            } else {
                ul { class: "divide-y divide-line",
                    for n in notices {
                        li { key: "{n.id}", class: "flex items-start gap-3 px-4 py-3",
                            div { class: "flex-1 min-w-0",
                                p { class: "font-medium text-ink", "{n.title}" }
                                p { class: "text-sm text-muted mt-0.5", "{n.body}" }
                                p { class: "text-xs text-muted mt-1", "{util::day(n.created_at)}" }
                            }
                            button { class: "btn-icon btn-ghost h-8", "aria-label": "Dismiss notice",
                                onclick: move |_| async move {
                                    if api::post::<_, Notification>(&format!("/notifications/{}/dismiss", n.id), &serde_json::json!({})).await.is_ok() {
                                        sync::load_many(app, &[DataScope::Notifications]).await;
                                    }
                                },
                                Icon { name: "x", size: 14 }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Workforce → Profile Requests: the office approves or turns down the changes
/// workers asked for. Approving writes them to the worker record; nobody can
/// decide their own (the server checks).
#[component]
pub fn ProfileReview() -> Element {
    let app = use_app();
    let mut list = use_resource(move || async move {
        let _ = (crate::views::personnel::REFRESH)();
        api::get::<Vec<ProfileRequest>>("/profile-requests").await.map_err(|e| e.message())
    });
    let mut notes = use_signal(std::collections::HashMap::<uuid::Uuid, String>::new);
    let mut busy = use_signal(|| None::<uuid::Uuid>);
    let decide = move |id: uuid::Uuid, approve: bool| {
        spawn(async move {
            busy.set(Some(id));
            let note = ProfileDecision { note: notes.peek().get(&id).cloned().unwrap_or_default().trim().to_string() };
            let path = format!("/profile-requests/{id}/{}", if approve { "approve" } else { "reject" });
            match api::post::<_, ProfileRequest>(&path, &note).await {
                Ok(_) => {
                    app.success(if approve { "Approved. The worker record is updated." } else { "Turned down. The worker was told." });
                    list.restart();
                }
                Err(e) => app.error(e.message()),
            }
            busy.set(None);
        });
    };
    let rows = match list.read().clone() {
        None => return rsx! { div { class: "flex justify-center py-10", Spinner { size: 20 } } },
        Some(Err(e)) => return rsx! { p { class: "rounded-md bg-tag-red-bg text-tag-red-text text-sm px-3 py-2", role: "alert", "{e}" } },
        Some(Ok(v)) => v,
    };
    rsx! {
        div { class: "space-y-3", "data-testid": "profile-review",
            p { class: "hint", "Changes workers asked for from their own portal. Nothing changes on their record until you approve." }
            if rows.is_empty() {
                div { class: "card", EmptyState { icon: "check", title: "No requests", body: "Workers' change requests show here." } }
            }
            for r in rows {
                section { key: "{r.id}", class: "card p-4 space-y-2", "data-testid": "profile-request",
                    div { class: "flex flex-wrap items-center gap-2",
                        p { class: "font-semibold flex-1 min-w-0 truncate", "{r.worker_name}" }
                        span { class: "text-xs text-muted", "{r.requested_by_name} · {util::day(r.requested_at)}" }
                        ProfileStatus { status: r.status }
                    }
                    ul { class: "text-sm space-y-1",
                        for c in r.changes.iter() {
                            li { key: "{c.field}", class: "grid grid-cols-[minmax(7rem,12rem)_1fr] gap-2",
                                span { class: "text-muted", {requestable_label(&c.field).unwrap_or("Detail")} }
                                span {
                                    span { class: "line-through text-muted", if c.old.is_empty() { "(empty)" } else { "{c.old}" } }
                                    " → "
                                    span { class: "text-ink", "{c.new}" }
                                }
                            }
                        }
                    }
                    if !r.reason.is_empty() { p { class: "text-sm", span { class: "text-muted", "Reason: " } "{r.reason}" } }
                    if r.status == ProfileRequestStatus::Pending {
                        div { class: "flex flex-wrap items-center gap-2 pt-1",
                            input { class: "field flex-1 min-w-[12rem]", placeholder: "Note to the worker (optional)", "aria-label": "Note to the worker",
                                "data-testid": "profile-note", maxlength: "300",
                                value: "{notes.read().get(&r.id).cloned().unwrap_or_default()}",
                                oninput: move |e| { notes.write().insert(r.id, e.value()); } }
                            button { class: "btn-secondary h-10", "data-testid": "profile-reject", disabled: busy().is_some(), onclick: move |_| decide(r.id, false), "Turn down" }
                            button { class: "btn-primary h-10", "data-testid": "profile-approve", disabled: busy().is_some(), onclick: move |_| decide(r.id, true),
                                if busy() == Some(r.id) { Spinner {} }
                                "Approve"
                            }
                        }
                    } else {
                        p { class: "hint",
                            "{r.reviewer_name.clone().unwrap_or_default()}"
                            if let Some(t) = r.decided_at { " · {util::day(t)}" }
                            if !r.decision_note.is_empty() { " · {r.decision_note}" }
                        }
                    }
                }
            }
        }
    }
}

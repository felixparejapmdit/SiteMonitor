//! Construction and Maintenance workspaces: the switcher under the brand, the
//! workspace chip on phones, the admin review queue and the module switch.
//! Switching changes what the lists show; it never grants anything (the server
//! checks every record against the person's workspace permissions).

use std::collections::HashMap;

use dioxus::prelude::*;
use shared::api::DomainReview;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::api;
use crate::components::ui::Icon;
use crate::services::sync;
use crate::state::{use_app, AppState};
use crate::Route;

fn icon(d: Domain) -> &'static str {
    match d {
        Domain::Construction => "hard-hat",
        Domain::Maintenance => "wrench",
        Domain::Financial => "landmark",
    }
}

/// The lists that differ per workspace.
const SCOPED: [DataScope; 5] = [DataScope::Map, DataScope::WorkItems, DataScope::Decisions, DataScope::Agenda, DataScope::Photos];

/// Opens a workspace and remembers it for this account (`use_workspace_reload`
/// then reloads the lists for it).
pub fn switch_workspace(app: AppState, d: Domain) {
    let mut ws = app.workspace;
    ws.set(Some(d));
    spawn(async move {
        let _ = api::send_raw("PUT", "/auth/workspace", Some(&serde_json::json!({ "domain": d }))).await;
    });
}

/// Workforce records, Operations and the workforce dashboard belong to Construction (D-43):
/// opening one switches to it, and leaving Construction leaves the page. Someone without
/// Construction keeps them where they are, under their own grants.
pub fn use_construction_entry(app: AppState) {
    let nav = use_navigator();
    let mut arrived = use_signal(|| false);
    use_effect(move || {
        let current = app.current_workspace();
        if !app.workspaces_on() || !app.can(Permission::AccessConstruction) {
            return;
        }
        if !*arrived.peek() {
            arrived.set(true);
            if current != Some(Domain::Construction) {
                switch_workspace(app, Domain::Construction);
            }
        } else if current.is_some() && current != Some(Domain::Construction) {
            nav.replace(Route::Home {});
        }
    });
}

/// Reloads the workspace's lists whenever the open workspace really changes:
/// a switch, the module switched on or off, or the settings arriving after the
/// first (unscoped) load at sign-in.
pub fn use_workspace_reload() {
    let app = use_app();
    let mut seen = use_signal(|| None::<Domain>);
    use_effect(move || {
        let now = app.current_workspace();
        if now != *seen.peek() {
            seen.set(now);
            spawn(async move { sync::load_many(app, &SCOPED).await });
        }
    });
}

/// The workspace switcher under the brand: a card naming the open workspace, and the list to switch
/// (open by default; the chevron folds it). A folded sidebar shows icons only. One workspace shows its name only.
#[component]
pub fn WorkspaceSwitcher(fold: bool) -> Element {
    let app = use_app();
    let route: Route = use_route();
    let nav = navigator();
    let mut open = use_signal(|| true);
    if !app.workspaces_on() {
        return rsx! {};
    }
    let allowed = app.current_user.read().as_ref().map(|u| u.workspaces()).unwrap_or_default();
    let current = app.current_workspace();
    // A project page, the Financial page and Construction's workforce pages belong to one workspace:
    // switching away goes to the new workspace's overview. Shared pages stay, with any unsaved input.
    let on_record = matches!(
        route,
        Route::Project { .. }
            | Route::Handover { .. }
            | Route::Zone { .. }
            | Route::Financial {}
            | Route::FinancialProject { .. }
            | Route::FinancialReview { .. }
            | Route::FinancialImport {}
            | Route::FinancialOpen { .. }
            | Route::Workforce {}
            | Route::WorkforceDashboard {}
            | Route::Operations {}
    );
    rsx! {
        div { class: if fold { "px-2 pt-2 pb-1" } else { "px-3 pt-2 pb-1" }, "data-testid": "workspace-switcher",
            if !fold {
                p { class: "eyebrow px-1 pb-1", id: "workspace-heading", "Workspace" }
            }
            if allowed.len() > 1 && !fold {
                if let Some(d) = current {
                    button {
                        r#type: "button",
                        class: "flex w-full items-center gap-3 rounded-xl border border-line bg-surface p-2.5 text-left hover:bg-hover",
                        "data-testid": "workspace-card",
                        "aria-expanded": open(),
                        "aria-controls": "workspace-list",
                        title: if open() { "Hide the workspaces" } else { "Show the workspaces" },
                        onclick: move |_| open.toggle(),
                        span { class: "chip-on grid h-10 w-10 shrink-0 place-items-center rounded-lg", Icon { name: icon(d), size: 20 } }
                        span { class: "min-w-0 flex-1",
                            span { class: "block truncate text-base font-semibold text-ink", "{d.label()}" }
                            span { class: "pill bg-accent-soft text-accent-ink mt-0.5", "Active" }
                        }
                        Icon { name: "chevron-down", size: 16, class: if open() { "text-muted rotate-180 transition-transform".to_string() } else { "text-muted transition-transform".to_string() } }
                    }
                }
                if open() || current.is_none() {
                    div { id: "workspace-list", class: "mt-1.5 flex flex-col gap-0.5", role: "radiogroup", "aria-label": "Workspace",
                        for d in allowed.clone() {
                            button {
                                key: "{d.as_str()}",
                                r#type: "button",
                                role: "radio",
                                "aria-checked": current == Some(d),
                                "data-testid": "workspace-{d.as_str()}",
                                title: "{d.label()} workspace",
                                class: if current == Some(d) {
                                    "flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-sm font-semibold bg-accent-soft text-accent-ink"
                                } else {
                                    "flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-sm font-medium text-ink hover:bg-hover"
                                },
                                onclick: move |_| {
                                    if current == Some(d) {
                                        return;
                                    }
                                    if d == Domain::Financial {
                                        nav.push(Route::Financial {});
                                    } else if on_record {
                                        nav.push(Route::Home {});
                                    }
                                    switch_workspace(app, d);
                                },
                                Icon { name: icon(d), size: 18 }
                                span { class: "flex-1 text-left", "{d.label()}" }
                                if current == Some(d) {
                                    span { class: "h-2 w-2 rounded-full bg-accent", "aria-hidden": "true" }
                                }
                            }
                        }
                    }
                }
            } else if allowed.len() > 1 {
                div {
                    class: "flex flex-col gap-1",
                    role: "radiogroup",
                    "aria-label": "Workspace",
                    for d in allowed {
                        button {
                            key: "{d.as_str()}",
                            role: "radio",
                            "aria-checked": current == Some(d),
                            "data-testid": "workspace-{d.as_str()}",
                            title: "{d.label()} workspace",
                            class: if current == Some(d) {
                                "chip-on flex items-center justify-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-semibold"
                            } else {
                                "flex items-center justify-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-medium text-muted hover:bg-hover hover:text-ink"
                            },
                            onclick: move |_| {
                                if current == Some(d) {
                                    return;
                                }
                                if d == Domain::Financial {
                                    nav.push(Route::Financial {});
                                } else if on_record {
                                    nav.push(Route::Home {});
                                }
                                switch_workspace(app, d);
                            },
                            Icon { name: icon(d), size: 14 }
                            if !fold { "{d.label()}" }
                        }
                    }
                }
            } else if let Some(d) = current {
                p { class: "flex items-center gap-1.5 px-1 text-sm font-semibold", "data-testid": "workspace-label", title: "{d.label()} workspace",
                    Icon { name: icon(d), size: 14 }
                    if !fold { "{d.label()}" }
                }
            }
        }
    }
}

/// The open workspace on the phone top bar.
#[component]
pub fn WorkspaceChip() -> Element {
    let app = use_app();
    let Some(d) = app.current_workspace() else { return rsx! {} };
    rsx! {
        span { class: "pill text-xs flex items-center gap-1", "data-testid": "workspace-chip", title: "{d.label()} workspace",
            Icon { name: icon(d), size: 12 }
            "{d.label()}"
        }
    }
}

fn kind_label(table: &str) -> &'static str {
    if table == "work_items" {
        "Project"
    } else {
        "Schedule item"
    }
}

/// Settings → Workspaces: records waiting for a decision, each with its reason.
#[component]
pub fn WorkspaceReview() -> Element {
    let app = use_app();
    let mut epoch = use_signal(|| 0u32);
    let mut reasons = use_signal(HashMap::<Uuid, String>::new);
    let mut busy = use_signal(|| false);
    let list = use_resource(move || async move {
        let _ = epoch();
        api::get::<Vec<DomainReview>>("/workspaces/reviews").await.ok()
    });
    let decide = move |r: DomainReview, d: Domain| async move {
        let why = reasons.peek().get(&r.record_id).cloned().unwrap_or_default();
        if why.trim().is_empty() {
            app.error("Write the reason first. It is kept with the decision.");
            return;
        }
        busy.set(true);
        let body = serde_json::json!({ "table_name": r.table_name, "record_id": r.record_id, "domain": d, "reason": why.trim() });
        match api::send_raw("POST", "/workspaces/classify", Some(&body)).await {
            Ok(_) => {
                app.success(format!("\u{201c}{}\u{201d} is now in {}", r.title, d.label()));
                epoch += 1;
                *crate::views::maint::EPOCH.write() += 1;
                sync::load_many(app, &SCOPED).await;
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    let Some(loaded) = list() else { return rsx! { crate::components::ui::Spinner {} } };
    let Some(rows) = loaded else {
        return rsx! { p { class: "text-sm text-muted", "The review list couldn't be loaded." } };
    };
    let pending: Vec<DomainReview> = rows.iter().filter(|r| r.status == "Pending").cloned().collect();
    let decided: Vec<DomainReview> = rows.iter().filter(|r| r.status != "Pending").cloned().collect();
    rsx! {
        div { class: "space-y-4", "data-testid": "workspace-review",
            if pending.is_empty() {
                p { class: "text-sm text-muted", "data-testid": "workspace-review-empty", "Nothing is waiting: every project and schedule item has a workspace." }
            }
            for (i, r) in pending.into_iter().enumerate() {
                div { key: "{r.record_id}", class: "rounded-lg border border-line p-3 space-y-2", "data-testid": "workspace-review-row",
                    div { class: "flex flex-wrap items-baseline gap-2",
                        span { class: "pill text-xs", "{kind_label(&r.table_name)}" }
                        p { class: "font-medium flex-1 min-w-0", "{r.title}" }
                    }
                    p { class: "text-sm text-muted", "{r.reason}" }
                    div { class: "flex flex-wrap items-end gap-2",
                        div { class: "flex-1 min-w-[14rem]",
                            label { class: "label", r#for: "review-reason-{i}", "Reason" }
                            input {
                                id: "review-reason-{i}",
                                class: "field",
                                "data-testid": "review-reason",
                                placeholder: "e.g. Pump repair under the maintenance contract",
                                value: "{reasons.read().get(&r.record_id).cloned().unwrap_or_default()}",
                                oninput: { let id = r.record_id; move |e: FormEvent| { reasons.write().insert(id, e.value()); } },
                            }
                        }
                        for d in Domain::OPERATIONAL {
                            button {
                                key: "{d.as_str()}",
                                class: "btn-secondary",
                                "data-testid": "classify-{d.as_str()}",
                                disabled: busy(),
                                onclick: { let r = r.clone(); move |_| decide(r.clone(), d) },
                                Icon { name: icon(d) }
                                "{d.label()}"
                            }
                        }
                    }
                }
            }
            if !decided.is_empty() {
                details { class: "text-sm",
                    summary { class: "cursor-pointer text-muted", "Decided ({decided.len()})" }
                    ul { class: "divide-y divide-line mt-2",
                        for r in decided {
                            li { key: "{r.record_id}", class: "py-2 flex flex-wrap gap-2",
                                span { class: "flex-1 min-w-0", "{r.title}" }
                                span { class: "text-muted", {r.decided_domain.map(|d| d.label()).unwrap_or("")} }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Ambiguous legacy repairs remain visible until an administrator records their category.
#[component]
pub fn MaintenanceCategoryReview() -> Element {
    let app = use_app();
    let mut epoch = use_signal(|| 0u32);
    let mut reasons = use_signal(HashMap::<Uuid, String>::new);
    let mut busy = use_signal(|| false);
    // The review lives behind the Maintenance gate, which is closed while workspaces are off.
    let shown = move || app.workspaces_on() && app.is_admin() && app.can(Permission::AccessMaintenance);
    let rows = use_resource(move || async move {
        let _ = (epoch(), crate::views::maint::EPOCH());
        if shown() {
            api::get::<Vec<shared::maintenance::MaintenanceCategoryReview>>("/maintenance/category-reviews").await.ok()
        } else {
            Some(vec![])
        }
    });
    if !shown() {
        return rsx! {};
    }
    rsx! {
        section { class: "space-y-3", "data-testid": "maintenance-category-review",
            h3 { class: "font-semibold", "General Maintenance classification" }
            p { class: "text-sm text-muted", "Routine work and internal maintenance forms are General Maintenance. Confirm the category of these legacy repairs with a reason." }
            match rows() {
                None => rsx! { crate::components::ui::Spinner {} },
                Some(None) => rsx! { p { role: "alert", class: "text-sm text-muted", "The maintenance category review could not be loaded." } },
                Some(Some(list)) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "No maintenance repairs are waiting for category review." } },
                Some(Some(list)) => rsx! {
                    for row in list {
                        div { key: "{row.record_id}", class: "rounded-lg border border-line p-3 space-y-2", "data-testid": "maintenance-category-review-row",
                            p { class: "font-medium", "{row.title}" }
                            p { class: "text-sm text-muted", "{row.reason}" }
                            input { class: "field", "aria-label": "Reason for classifying {row.title}", placeholder: "Reason for this category", value: reasons().get(&row.record_id).cloned().unwrap_or_default(),
                                oninput: { let id = row.record_id; move |e| { reasons.write().insert(id, e.value()); } }
                            }
                            button { class: "btn-secondary text-sm", disabled: busy(), onclick: move |_| {
                                let row = row.clone();
                                async move {
                                    let reason = reasons.peek().get(&row.record_id).cloned().unwrap_or_default();
                                    if reason.trim().is_empty() {
                                        app.error("Write a reason for this category first.");
                                        return;
                                    }
                                    busy.set(true);
                                    let path = format!("/maintenance/category-reviews/{}/{}", row.table_name, row.record_id);
                                    let body = serde_json::json!({"category": "General", "reason": reason.trim()});
                                    match api::send_raw("POST", &path, Some(&body)).await {
                                        Ok(_) => { app.success("Classified as General Maintenance"); epoch += 1; }
                                        Err(e) => app.error(e.message()),
                                    }
                                    busy.set(false);
                                }
                            }, "Confirm General Maintenance" }
                        }
                    }
                },
            }
        }
    }
}

/// Access → Modules: the workspace split, off until switched on.
#[component]
pub fn WorkspacesModule() -> Element {
    let app = use_app();
    let mut busy = use_signal(|| false);
    let on = app.settings.read().workspaces_enabled;
    let can = app.can(Permission::ManageSettings);
    let toggle = move |_| async move {
        busy.set(true);
        let mut s = app.settings.peek().clone();
        s.workspaces_enabled = !s.workspaces_enabled;
        match api::put::<_, EstateSettings>("/settings", &s).await {
            Ok(v) => {
                let mut settings = app.settings;
                settings.set(v.clone());
                app.success(if v.workspaces_enabled { "Workspaces switched on" } else { "Workspaces switched off" });
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        div { class: "flex flex-wrap items-center gap-3 border-t border-line pt-3",
            div { class: "flex-1 min-w-[16rem]",
                p { class: "font-medium", "Construction, Maintenance and Financial workspaces" }
                p { class: "text-sm text-muted",
                    if on { "On: each person sees the workspaces the access matrix gives them. Workforce and administration stay shared." } else { "Off: operational pages show all authorized work. Records are still classified, and the review list is in Settings → Workspaces." }
                }
            }
            button {
                class: if on { "btn-secondary" } else { "btn-primary" },
                role: "switch",
                "aria-checked": on,
                "data-testid": "module-workspaces",
                disabled: !can || busy(),
                title: if can { "Switch the workspaces" } else { "Needs the Change estate settings permission" },
                onclick: toggle,
                if on { "Switch off" } else { "Switch on" }
            }
        }
    }
}

//! Financial pages: the project list, a project's dashboard and BOQ (Phase 14B), the review queue and the V3.3
//! import. Figures are the server's `Amount` (`text` for the eye, `data-cents` for tests) and nothing is formatted
//! here except the BOQ grand total, which uses the engine's own formatter. Each write sends the version the person
//! saw; the server decides every refusal and its words are shown as they are.

use chrono::{NaiveDate, Utc};
use dioxus::prelude::*;
use serde_json::Value;
use shared::financial::{
    BulkDeleteRequest, VersionedId, field_words, review_kind_words, validate_boq, validate_project, Amount, BoqInput, BoqRow, BoqUpdate, DeleteRequest, FieldErrors, MoveRequest,
    ProjectInput, ProjectLinks, ProjectList, ProjectRow, ProjectUpdate, ResolveRequest, ReviewList, ReviewRow, TotalsReply, BOQ_CATEGORIES, DEFAULT_UNIT, REVIEW_KINDS,
};
use shared::money::{BoqStatus, Cents, Severity};
use shared::residential::manila_today;
use shared::{api::FinancialWorkspace, Domain, Permission, Tone};
use uuid::Uuid;

use crate::components::ui::{current_tab, EmptyState, Modal, PageTabs, Pill, SkeletonPage, Spinner, PAGE_TABS};
use crate::services::media_canvas;
use crate::state::{use_app, AppState};
use crate::util::{storage_get, storage_set};
use super::financial_closeout::{is_closed, status_look, CloseoutCard, CloseoutModal, ReopenDialog};
use super::financial_onboarding::{FirstVisitBanner, HintBar};
use super::financial_ledger::LedgerTab;
use super::financial_purchases::PurchasesTab;
use super::financial_guard::{use_guard, use_snapshot};
use super::financial_keys::{move_hot, scroll_to, send, use_cmd, use_rows, FinKeys, CMD, FOCUS, HOT, PROJECT};
use super::financial_menu::{copy, open_menu, use_menu, Item, MenuHost};
use crate::shortcuts::{tab_of, Cmd, NewKind, Row, Rows};
use super::financial_undo::{self, UndoKeys};
use crate::{api, Route};


pub static EPOCH: GlobalSignal<u64> = Signal::global(|| 0);

/// The Workspaces switch is on and this person holds the Financial entry grant.
fn open(app: AppState) -> bool {
    app.settings.read().workspaces_enabled && app.can(Permission::AccessFinancial)
}

/// Someone who may link operational work to Financial records (Phase 17).
pub(crate) fn can_link(app: AppState) -> bool {
    open(app) && app.can(Permission::EditFinancial)
}

pub(crate) fn can_view(app: AppState) -> bool {
    open(app) && app.can(Permission::ViewFinancial)
}

/// Opening any Financial page switches to the Financial workspace (staff only: the owner reads it from
/// the Showcase, D-46), and leaving that workspace leaves the page.
pub(crate) fn use_entry(app: AppState) {
    let nav = use_navigator();
    let mut arrived = use_signal(|| false);
    use_effect(move || {
        let current = app.current_workspace();
        if !app.workspaces_on() || !app.can(Permission::AccessFinancial) {
            return;
        }
        if !*arrived.peek() {
            arrived.set(true);
            if current != Some(Domain::Financial) {
                super::workspaces::switch_workspace(app, Domain::Financial);
            }
        } else if current != Some(Domain::Financial) {
            nav.replace(Route::Home {});
        }
    });
}

pub(crate) fn date(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|| "\u{2014}".into())
}

fn kind_words(kind: &str) -> String {
    review_kind_words(kind).map(str::to_string).unwrap_or_else(|| kind.to_string())
}

pub(crate) fn denied(testid: &'static str, title: &'static str, body: &'static str) -> Element {
    rsx! { div { class: "card p-6", "data-testid": testid, EmptyState { icon: "layers", title, body } } }
}

// ------------------------------------------------------------------ sub-navigation

/// Overview, Review and Audit for people who may see Financial records; Encode and Import only for those who may record.
/// The page's own links and the sidebar both use this list.
pub(crate) fn sections(app: AppState) -> Vec<(&'static str, Route)> {
    if !can_view(app) {
        return vec![];
    }
    let open = |s: &str| Route::FinancialOpen { section: s.to_string() };
    let mut v = vec![
        ("Overview", Route::Financial {}),
        ("Ledger", open("Ledger")),
        ("BOQ", open("BOQ")),
        ("Purchases", open("Purchases")),
        ("Costing", open("Costing")),
        ("Review", Route::FinancialReview { kind: String::new() }),
        ("Audit", Route::FinancialAudit { project: String::new() }),
    ];
    if app.can(Permission::EditFinancial) {
        v.push(("Encode receipts", Route::FinancialEncode { project: String::new() }));
        v.push(("Import", Route::FinancialImport {}));
    }
    v
}

/// The sidebar's Ledger, BOQ, Purchases and Costing. One active project opens straight at that page; several ask
/// which (the last-opened first); with none it says so in place and offers New project and Import a backup.
#[component]
pub fn OpenSection(section: String) -> Element {
    let app = use_app();
    let nav = use_navigator();
    use_entry(app);
    let projects = use_resource(move || async move {
        let _ = EPOCH();
        if can_view(app) {
            Some(api::get::<ProjectList>("/financial/projects?status=active").await.map_err(|e| e.message()))
        } else {
            None
        }
    });
    let known = matches!(section.as_str(), "Ledger" | "BOQ" | "Purchases" | "Costing");
    let mut new_open = use_signal(|| false);
    use_effect(use_reactive!(|section| {
        match &*projects.read() {
            _ if !matches!(section.as_str(), "Ledger" | "BOQ" | "Purchases" | "Costing") => { nav.replace(Route::Financial {}); }
            Some(None) => { nav.replace(Route::Financial {}); }
            Some(Some(Ok(list))) if list.items.len() == 1 => open_section(nav, &section, list.items[0].id, true),
            _ => {}
        }
    }));
    let last = storage_get(LAST_PROJECT).and_then(|s| Uuid::parse_str(&s).ok());
    let what = if section == "Costing" { "costing".to_string() } else { section.clone() };
    rsx! {
        div { class: "space-y-4", "data-testid": "fin-open",
            h1 { class: "text-2xl font-semibold tracking-tight", "{section}" }
            match &*projects.read() {
                Some(Some(Err(e))) => rsx! { div { class: "card p-5", role: "alert", "{e}" } },
                Some(Some(Ok(list))) if known && list.items.len() > 1 => {
                    let mut items = list.items.clone();
                    items.sort_by_key(|p| Some(p.id) != last);
                    rsx! {
                        p { class: "text-muted", "Choose a project to open its {what}." }
                        ul { class: "card divide-y divide-line", "data-testid": "fin-open-list",
                            for p in items {
                                li { key: "{p.id}",
                                    button {
                                        class: "w-full text-left px-4 py-3 hover:bg-hover",
                                        "data-testid": "fin-open-pick",
                                        onclick: {
                                            let (section, id) = (section.clone(), p.id);
                                            move |_| open_section(nav, &section, id, false)
                                        },
                                        span { class: "font-medium text-ink", "{p.name}" }
                                        if !p.client.is_empty() {
                                            span { class: "text-sm text-muted", " \u{b7} {p.client}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Some(Some(Ok(list))) if known && list.items.is_empty() => rsx! {
                    div { class: "card p-6", "data-testid": "fin-open-empty",
                        EmptyState { icon: "layers", title: "No projects yet", body: format!("The {what} belongs to a project. Projects arrive with an import of a BMP V3.3 backup, or you can start one here.") }
                        if app.can(Permission::EditFinancial) {
                            div { class: "flex flex-wrap justify-center gap-2",
                                button { class: "btn-primary", "data-testid": "fin-empty-new-project", onclick: move |_| new_open.set(true), "New project" }
                                Link { to: Route::FinancialImport {}, class: "btn-secondary", "data-testid": "fin-empty-import", "Import a backup" }
                            }
                        }
                    }
                },
                _ => rsx! { SkeletonPage {} },
            }
            if new_open() {
                ProjectForm { existing: None, on_close: move |_| new_open.set(false) }
            }
        }
    }
}

/// Opens a project at a sidebar section: Costing is its own page; the other three are tabs, chosen through the
/// project's remembered tab, which the project page reads as it opens.
fn open_section(nav: dioxus::router::Navigator, section: &str, id: Uuid, replace: bool) {
    let to = if section == "Costing" {
        Route::FinancialCosting { id }
    } else {
        storage_set(&tab_key(id), tab_for(Some(section)));
        Route::FinancialProject { id }
    };
    if replace {
        nav.replace(to);
    } else {
        nav.push(to);
    }
}

/// Overview and Review for people who may see Financial records; Import only for those who may record.
#[component]
pub(crate) fn FinNav(current: &'static str) -> Element {
    let app = use_app();
    if !can_view(app) {
        return rsx! {};
    }
    let on = "chip-on rounded-md px-3 py-1.5 text-sm font-medium";
    let off = "rounded-md px-3 py-1.5 text-sm border border-line hover:bg-hover";
    rsx! {
        nav { class: "flex flex-wrap gap-1 no-print", "aria-label": "Financial sections", "data-testid": "fin-nav",
            Link { to: Route::Financial {}, class: if current == "overview" { on } else { off }, "data-testid": "fin-nav-overview", "aria-current": if current == "overview" { "page" } else { "false" }, "Overview" }
            Link { to: Route::FinancialReview { kind: String::new() }, class: if current == "review" { on } else { off }, "data-testid": "fin-nav-review", "aria-current": if current == "review" { "page" } else { "false" }, "Review" }
            Link { to: Route::FinancialAudit { project: String::new() }, class: if current == "audit" { on } else { off }, "data-testid": "fin-nav-audit", "aria-current": if current == "audit" { "page" } else { "false" }, "Audit" }
            if app.can(Permission::EditFinancial) {
                Link { to: Route::FinancialEncode { project: String::new() }, class: if current == "encode" { on } else { off }, "data-testid": "fin-nav-encode", "aria-current": if current == "encode" { "page" } else { "false" }, "Encode receipts" }
                Link { to: Route::FinancialImport {}, class: if current == "import" { on } else { off }, "data-testid": "fin-nav-import", "aria-current": if current == "import" { "page" } else { "false" }, "Import" }
            }
            UndoKeys {}
            FinKeys {}
            MenuHost {}
        }
    }
}

// ------------------------------------------------------------------ overview

/// The project list's last-opened project (set by a project page), remembered across visits.
pub(crate) const LAST_PROJECT: &str = "fin-last-project";

#[component]
pub fn FinancialView() -> Element {
    let app = use_app();
    use_entry(app);
    let nav = use_navigator();
    let mut project_status = use_signal(|| "active".to_string());
    let mut new_open = use_signal(|| false);
    let mut act = use_signal(|| None::<ListAct>);
    let workspace = use_resource(move || async move {
        let _ = EPOCH();
        if open(app) {
            Some(api::get::<FinancialWorkspace>("/financial").await)
        } else {
            None
        }
    });
    let projects = use_resource(move || async move {
        let _ = EPOCH();
        let which = project_status();
        if can_view(app) {
            Some(api::get::<ProjectList>(&format!("/financial/projects?status={which}")).await.map_err(|e| e.message()))
        } else {
            None
        }
    });
    use_cmd(|c| matches!(c, Cmd::NewProject), move |_| new_open.set(true));
    // Right-click, long press and middle-click on a project in the list.
    use_menu("project", move |req| {
        let Some(Some(Ok(list))) = projects.read().clone() else { return };
        let Some(p) = list.items.into_iter().find(|p| p.id.to_string() == req.id) else { return };
        let (edit, approve) = (app.can(Permission::EditFinancial), app.can(Permission::ApproveFinancial));
        let id = p.id;
        if req.middle {
            nav.push(Route::FinancialProject { id });
            return;
        }
        let mut items = vec![Item::new("Open", move || { nav.push(Route::FinancialProject { id }); })];
        let mut a = act;
        if edit || approve {
            let row = p.clone();
            items.push(Item::new("Edit", move || a.set(Some(ListAct::Edit(row.clone())))));
        }
        let closed = is_closed(p.status.as_deref());
        if approve && !closed {
            let row = p.clone();
            items.push(Item::new("Audit & closeout", move || {
                let row = row.clone();
                spawn(async move {
                    match api::get::<TotalsReply>(&format!("/financial/projects/{}/totals", row.id)).await {
                        Ok(t) => a.set(Some(ListAct::Close(row, Cents(t.income.cents), Cents(t.paid.cents)))),
                        Err(e) => app.error(e.message()),
                    }
                });
            }));
        }
        if approve && closed {
            let row = p.clone();
            items.push(Item::new("Reopen", move || a.set(Some(ListAct::Reopen(row.clone())))));
        }
        items.push(Item::new("Costing", move || { nav.push(Route::FinancialCosting { id }); }));
        if approve {
            let row = p.clone();
            items.push(Item::danger("Delete", move || a.set(Some(ListAct::Delete(row.clone())))));
        }
        open_menu(&req, items);
    });
    if !app.can(Permission::AccessFinancial) {
        return rsx! { EmptyState { icon: "layers", title: "The Financial workspace isn't open to you", body: "Ask the Office Admin to open the Financial workspace to you in Access." } };
    }
    if !open(app) {
        return rsx! { EmptyState { icon: "layers", title: "Workspaces are switched off", body: "An admin can switch them on in Access \u{2192} Modules." } };
    }
    let view = app.can(Permission::ViewFinancial);
    let edit = app.can(Permission::EditFinancial);
    // First load only: one placeholder, so the list doesn't push the heading around as it arrives.
    if workspace.read().is_none() || (view && projects.read().is_none()) {
        return rsx! { SkeletonPage {} };
    }
    let continue_link = storage_get(LAST_PROJECT).and_then(|s| Uuid::parse_str(&s).ok()).and_then(|id| match &*projects.read() {
        Some(Some(Ok(list))) => list.items.iter().find(|p| p.id == id).map(|p| (p.id, format!("Continue with {}", p.name))),
        _ => None,
    });
    let body = if !view {
        rsx! { div { class: "card p-6", "data-testid": "financial-empty",
            EmptyState { icon: "layers", title: "Financial records aren't open to you", body: "Ask the Office Admin for \u{201c}See Financial records\u{201d} in Access." }
        } }
    } else if let Some(Some(Err(e))) = &*workspace.read() {
        rsx! { div { class: "card p-5", role: "alert", "{e.message()}" } }
    } else {
        match &*projects.read() {
            Some(Some(Err(e))) => rsx! { div { class: "card p-5", role: "alert", "{e}" } },
            Some(Some(Ok(list))) if list.items.is_empty() => rsx! {
                div { class: "card p-6", "data-testid": "fin-projects-empty",
                    EmptyState { icon: "layers", title: empty_title(&project_status()), body: "Projects arrive with an import of a BMP V3.3 backup, or you can start one here." }
                    div { class: "flex flex-wrap justify-center gap-2",
                        if edit {
                            button { class: "btn-primary", "data-testid": "fin-empty-new-project", onclick: move |_| new_open.set(true), "New project" }
                        }
                        if app.can(Permission::EditFinancial) {
                            Link { to: Route::FinancialImport {}, class: "btn-secondary", "data-testid": "fin-empty-import", "Import a backup" }
                        }
                    }
                }
            },
            Some(Some(Ok(list))) => rsx! {
                ul { class: "card divide-y divide-line", "data-testid": "fin-projects", "data-total": "{list.total}",
                    for p in list.items.iter() {
                        ProjectItem { key: "{p.id}", p: p.clone() }
                    }
                }
            },
            _ => rsx! {},
        }
    };
    rsx! {
        div { class: "space-y-5", "data-testid": "financial-workspace",
            header {
                p { class: "eyebrow", "Financial" }
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Budget monitoring & procurement" }
            }
            FinNav { current: "overview" }
            if view {
                FirstVisitBanner {}
                div { class: "flex flex-wrap items-end justify-between gap-3 no-print",
                    div {
                        label { class: "label", r#for: "fin-project-status-filter", "Show" }
                        // `selected` on each option: a `value` on the select is set before the options exist.
                        select { id: "fin-project-status-filter", class: "field", "data-testid": "fin-filter-project-status", onchange: move |e| project_status.set(e.value()),
                            option { value: "active", selected: project_status() == "active", "Active" }
                            option { value: "closed", selected: project_status() == "closed", "Closed" }
                            option { value: "all", selected: project_status() == "all", "All" }
                        }
                    }
                    if edit {
                        button { class: "btn-primary", "data-testid": "fin-new-project", onclick: move |_| new_open.set(true), "New project" }
                    }
                }
            }
            if let Some((id, label)) = continue_link {
                Link { to: Route::FinancialProject { id }, class: "text-sm text-accent hover:underline", "data-testid": "fin-continue", "{label}" }
            }
            {body}
            if new_open() {
                ProjectForm { existing: None, on_close: move |_| new_open.set(false) }
            }
            match act() {
                Some(ListAct::Edit(p)) => rsx! { ProjectForm { existing: Some(p), on_close: move |_| act.set(None) } },
                Some(ListAct::Close(p, income, paid)) => rsx! { CloseoutModal { project: p, income: income, paid: paid, on_close: move |_| act.set(None) } },
                Some(ListAct::Reopen(p)) => rsx! { ReopenDialog { project: p, on_done: move |_| act.set(None) } },
                Some(ListAct::Delete(p)) => rsx! {
                    DeleteDialog {
                        title: format!("Delete \u{201c}{}\u{201d}?", p.name),
                        path: format!("/financial/projects/{}/delete", p.id),
                        version: p.version,
                        on_done: move |gone: bool| {
                            act.set(None);
                            if gone {
                                refresh();
                            }
                        },
                    }
                },
                None => rsx! {},
            }
        }
    }
}

/// What a project's menu in the overview list opened.
#[derive(Clone, PartialEq)]
enum ListAct {
    Edit(ProjectRow),
    Close(ProjectRow, Cents, Cents),
    Reopen(ProjectRow),
    Delete(ProjectRow),
}

/// The empty list's title follows the filter: "Closed" with none closed is not "no projects".
fn empty_title(filter: &str) -> &'static str {
    match filter {
        "active" => "No active projects",
        "closed" => "No closed projects",
        _ => "No Financial projects yet",
    }
}

#[component]
fn ProjectItem(p: ProjectRow) -> Element {
    rsx! {
        li { class: "px-4 py-3 flex flex-wrap items-baseline gap-x-4 gap-y-1 text-sm", "data-testid": "fin-project", "data-project": "{p.id}", "data-menu": "project", "data-id": "{p.id}",
            Link { to: Route::FinancialProject { id: p.id }, class: "font-medium text-accent hover:underline", "data-testid": "fin-project-name", "{p.name}" }
            if let Some(s) = p.status.as_ref() {
                span { class: "pill bg-hover text-muted", "data-testid": "fin-project-status", "{s}" }
            }
            if p.origin == "import" {
                span { class: "pill bg-tag-blue-bg text-tag-blue-text", "data-testid": "fin-imported", "Imported" }
            }
            span { class: "text-muted", "Started {date(p.start_date)}" }
            span { class: "flex-1" }
            span { class: "text-muted", "data-testid": "fin-project-counts", "{p.boq_items} BOQ items \u{b7} {p.purchases} purchases \u{b7} {p.incomes} incomes" }
            Link { to: Route::FinancialReview { kind: String::new() }, class: "text-accent hover:underline", "data-testid": "fin-project-open-reviews", "data-count": "{p.open_review_items}", "{p.open_review_items} open review items" }
        }
    }
}

// ------------------------------------------------------------------ one project's totals

#[component]
pub(crate) fn Fig(id: &'static str, label: &'static str, amount: Amount, #[props(default)] big: bool) -> Element {
    rsx! {
        div { class: "card p-4",
            p { class: "eyebrow", "{label}" }
            p { class: if big { "text-2xl font-semibold tabular-nums" } else { "text-lg font-semibold tabular-nums" }, "data-testid": "fin-total-{id}", "data-cents": "{amount.cents}", "{amount.text}" }
        }
    }
}

// ------------------------------------------------------------------ one project

const PAGE: &str = "financial-project";
const PROJECT_TABS: [&str; 4] = ["Dashboard", "Ledger", "BOQ", "Purchases"];

/// Every Financial page refetches on this counter. A write here bumps it, because the live feed skips a tab's own writes.
pub(crate) fn refresh() {
    *EPOCH.write() += 1;
}

/// Storage key of a project's last open tab (BMP-189-03).
fn tab_key(id: Uuid) -> String {
    format!("fin-tab-{id}")
}

/// The tab a stored choice names; the dashboard when nothing (or an unknown name) is stored.
fn tab_for(stored: Option<&str>) -> &'static str {
    PROJECT_TABS.iter().copied().find(|t| Some(*t) == stored).unwrap_or(PROJECT_TABS[0])
}

/// Search by name or category, and "Remaining only" (everything not yet purchased) (BMP-232-07/08).
fn boq_visible(r: &BoqRow, query: &str, remaining_only: bool) -> bool {
    let q = query.trim().to_lowercase();
    let category = r.category.as_deref().unwrap_or_default().to_lowercase();
    let hit = q.is_empty() || r.name.to_lowercase().contains(&q) || category.contains(&q);
    hit && !(remaining_only && r.status == BoqStatus::Purchased)
}

/// The form's values for a stored item: the text the engine reads back unchanged (an imported gap stays empty).
fn boq_form(r: &BoqRow) -> BoqInput {
    BoqInput {
        item_name: r.name.clone(),
        category: r.category.clone(),
        quantity: r.quantity.clone().unwrap_or_default(),
        unit: r.unit.clone(),
        unit_price: r.unit_price.as_ref().map(|a| a.text.clone()).unwrap_or_default(),
    }
}

/// The place one step up or down from `index`, or `None` at either end.
fn step(index: usize, len: usize, up: bool) -> Option<usize> {
    if up {
        index.checked_sub(1)
    } else {
        (index + 1 < len).then_some(index + 1)
    }
}

/// Completion as a whole percentage; an empty BOQ is 0.
fn percent(done: i64, total: i64) -> u8 {
    if total <= 0 {
        0
    } else {
        (done.saturating_mul(100) / total).clamp(0, 100) as u8
    }
}

pub(crate) fn parse_day(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

fn dash() -> String {
    "\u{2014}".into()
}

pub(crate) fn word_for(errs: Signal<FieldErrors>, field: &str) -> Option<String> {
    errs.read().get(field).cloned()
}

/// Copies one field's words from a full check into the shown errors, or clears them.
pub(crate) fn settle(shown: &mut FieldErrors, full: &FieldErrors, field: &str) {
    match full.get(field) {
        Some(w) => {
            shown.insert(field.to_string(), w.clone());
        }
        None => {
            shown.remove(field);
        }
    }
}

/// On blur: the field's own words, and the computed total (or its words), checked by the one BOQ rule.
fn check_field(form: &BoqInput, field: &str, mut errs: Signal<FieldErrors>, mut total: Signal<Option<String>>) {
    let (preview, all) = match validate_boq(form) {
        Ok(v) => (Some(v.total.format()), FieldErrors::new()),
        Err(e) => (None, e),
    };
    let mut shown = errs();
    settle(&mut shown, &all, field);
    settle(&mut shown, &all, "total");
    errs.set(shown);
    total.set(preview);
}

#[component]
fn StatusPill(status: BoqStatus) -> Element {
    let (class, text) = match status {
        BoqStatus::Pending => ("pill bg-hover text-muted", "Pending"),
        BoqStatus::InProgress => ("pill bg-tag-amber-bg text-tag-amber-text", "In progress"),
        BoqStatus::Purchased => ("pill bg-tag-green-bg text-tag-green-text", "Purchased"),
    };
    rsx! { span { class: class, "{text}" } }
}

#[component]
pub fn ProjectPage(id: Uuid) -> Element {
    let app = use_app();
    use_entry(app);
    let nav = use_navigator();
    let mut loaded = use_signal(|| None::<Uuid>);
    let mut editing = use_signal(|| false);
    let mut closing = use_signal(|| false);
    let project = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        if can_view(app) {
            Some(api::get::<ProjectRow>(&format!("/financial/projects/{id}")).await)
        } else {
            None
        }
    }));
    let totals = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        if can_view(app) {
            Some(api::get::<TotalsReply>(&format!("/financial/projects/{id}/totals")).await)
        } else {
            None
        }
    }));
    // The project's tab and the last project are remembered (BMP-189-03, 589-01, 589-05). Saving the tab waits
    // until this project's stored tab is loaded, so a switch never writes the old project's tab under the new id.
    use_effect(use_reactive!(|id| {
        storage_set(LAST_PROJECT, &id.to_string());
        PAGE_TABS.write().insert(PAGE, tab_for(storage_get(&tab_key(id)).as_deref()));
        loaded.set(Some(id));
    }));
    use_effect(use_reactive!(|id| {
        let tab = current_tab(PAGE, &PROJECT_TABS);
        if loaded() == Some(id) {
            storage_set(&tab_key(id), tab);
        }
    }));
    // The keys and the menu know which project is open. A quick-search focus names the tab to open.
    use_effect(use_reactive!(|id| {
        *PROJECT.write() = Some(id);
        if FOCUS.peek().is_none() {
            *HOT.write() = None;
        }
    }));
    use_drop(|| {
        *PROJECT.write() = None;
        *HOT.write() = None;
    });
    use_effect(use_reactive!(|id| {
        if let Some(f) = FOCUS.read().as_ref().filter(|f| f.project == id && !f.tab.is_empty()) {
            PAGE_TABS.write().insert(PAGE, f.tab);
        }
    }));
    // G then a letter switches tab; "new ..." moves to the tab that owns the form, which takes the command.
    use_cmd(|c| matches!(c, Cmd::Tab { .. }), move |c| {
        if let Cmd::Tab { tab, table } = c {
            PAGE_TABS.write().insert(PAGE, tab);
            if table {
                send(Cmd::PurchasesTable);
            }
        }
    });
    use_effect(move || {
        if let Some(Cmd::New(kind)) = *CMD.read() {
            if *PAGE_TABS.peek().get(PAGE).unwrap_or(&"") != tab_of(kind) {
                PAGE_TABS.write().insert(PAGE, tab_of(kind));
            }
        }
    });
    // The empty part of a tab: the things to start.
    use_menu("area", move |req| {
        let edit = app.can(Permission::EditFinancial);
        if !edit {
            return;
        }
        let mut items = vec![];
        for (label, kind) in [("New purchase", NewKind::Purchase), ("New income", NewKind::Income), ("New BOQ item", NewKind::Boq)] {
            items.push(Item::new(label, move || send(Cmd::New(kind))));
        }
        items.push(Item::new("Encode receipts", move || { nav.push(Route::FinancialEncode { project: id.to_string() }); }));
        open_menu(&req, items);
    });
    if !can_view(app) {
        return denied("fin-denied", "Financial records aren't open to you", "Ask the Office Admin for \u{201c}See Financial records\u{201d} in Access.");
    }
    if project.read().is_none() || totals.read().is_none() {
        return rsx! { SkeletonPage {} };
    }
    let edit = app.can(Permission::EditFinancial);
    let approve = app.can(Permission::ApproveFinancial);
    let open_tab = current_tab(PAGE, &PROJECT_TABS);
    let missing = matches!(&*project.read(), Some(Some(Err(api::ApiFail::Server(404, _)))))
        || matches!(&*totals.read(), Some(Some(Err(api::ApiFail::Server(404, _)))));
    let row = match &*project.read() {
        Some(Some(Ok(p))) => Some(p.clone()),
        _ => None,
    };
    let body = if missing {
        rsx! { div { class: "card p-6", "data-testid": "fin-missing", EmptyState { icon: "alert", title: "This project doesn't exist or isn't open to you." } } }
    } else if open_tab == "Ledger" {
        rsx! { LedgerTab { key: "{id}", project: id, edit: edit, approve: approve } }
    } else if open_tab == "BOQ" {
        rsx! { BoqTab { project: id, edit: edit, approve: approve } }
    } else if open_tab == "Purchases" {
        rsx! { PurchasesTab { key: "{id}", project: id, project_name: row.as_ref().map(|p| p.name.clone()).unwrap_or_default(), edit: edit, approve: approve } }
    } else {
        match &*totals.read() {
            Some(Some(Err(e))) => rsx! { div { class: "card p-5", role: "alert", "{e.message()}" } },
            Some(Some(Ok(t))) => rsx! { Dashboard { t: t.clone(), project: row.clone(), approve: approve } },
            _ => rsx! {},
        }
    };
    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "fin-project-page",
            FinNav { current: "overview" }
            // On paper only the open tab prints, titled with the project and the tab (BMP-325-03).
            div { class: "print-only", "data-testid": "fin-print-title",
                h1 { class: "text-lg font-semibold", {format!("{} \u{2014} {}", row.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Project".into()), open_tab)} }
                p { class: "text-sm", "Printed {date(Some(manila_today(Utc::now())))}" }
            }
            Link { to: Route::Financial {}, class: "text-sm text-accent hover:underline no-print", "\u{2190} All projects" }
            header { class: "space-y-1 no-print",
                div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-2",
                    h1 { class: "text-2xl font-semibold tracking-tight", "data-testid": "fin-project-title", {row.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "Project".into())} }
                    if let Some(s) = row.as_ref().and_then(|p| p.status.clone()) {
                        {
                            let (tone, words) = status_look(&s);
                            rsx! { span { "data-testid": "fin-header-status", "data-status": "{s}", Pill { tone: tone, text: words } } }
                        }
                    }
                    if row.as_ref().is_some_and(|p| p.origin == "import") { span { class: "pill bg-tag-blue-bg text-tag-blue-text", "Imported" } }
                    if (edit || approve) && row.is_some() {
                        button { class: "btn-secondary text-sm", "data-testid": "fin-edit-project", onclick: move |_| editing.set(true), "Edit project" }
                    }
                    if approve && row.is_some() {
                        button { class: "btn-secondary text-sm", "data-testid": "fin-co-open", onclick: move |_| closing.set(true), "Audit & closeout" }
                    }
                    Link { to: Route::FinancialAudit { project: id.to_string() }, class: "text-sm text-accent hover:underline", "data-testid": "fin-audit-link", "Audit trail" }
                    Link { to: Route::FinancialCosting { id: id }, class: "text-sm text-accent hover:underline", "data-testid": "fin-costing-link", "Costing" }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-print", onclick: move |_| { let _ = document::eval("window.print()"); }, "Print this tab" }
                }
                if let Some(p) = row.as_ref() {
                    div { class: "flex flex-wrap gap-x-3 text-sm text-muted",
                        if !p.client.is_empty() { span { "data-testid": "fin-project-client", "{p.client}" } }
                        span { "data-testid": "fin-project-start", "Started {date(p.start_date)}" }
                    }
                }
            }
            HintBar {}
            PageTabs { page: PAGE, tabs: PROJECT_TABS.to_vec() }
            div { class: "fin-print", "data-menu": "area", {body} }
            if editing() {
                if let Some(p) = row.clone() {
                    ProjectForm { existing: Some(p), on_close: move |_| editing.set(false) }
                }
            }
            if closing() {
                if let (Some(p), Some(Some(Ok(t)))) = (row.clone(), totals.read().clone()) {
                    CloseoutModal { project: p, income: Cents(t.income.cents), paid: Cents(t.paid.cents), on_close: move |_| closing.set(false) }
                }
            }
        }
    }
}

#[component]
fn StageFig(id: &'static str, label: &'static str, n: i64) -> Element {
    rsx! {
        div { class: "border border-line rounded-md p-3", "data-testid": "fin-stage-{id}", "data-count": "{n}",
            p { class: "eyebrow", "{label}" }
            p { class: "text-lg font-semibold tabular-nums", "{n}" }
        }
    }
}

/// Construction projects linked to this Financial project (Phase 17). Nothing at all when there are none.
#[component]
fn LinkedWork(id: Uuid) -> Element {
    let links = use_resource(use_reactive!(|id| async move { api::get::<ProjectLinks>(&format!("/financial/projects/{id}/links")).await.ok() }));
    let Some(Some(l)) = links.read().clone().filter(|l| l.as_ref().is_some_and(|l| !l.work.is_empty())) else { return rsx! {} };
    rsx! {
        section { class: "card p-4 space-y-2", "data-testid": "fin-linked-work",
            h2 { class: "text-sm font-semibold", "Linked work" }
            ul { class: "divide-y divide-line",
                for w in l.work.iter() {
                    li { key: "{w.id}", class: "py-2 flex flex-wrap items-baseline gap-x-3 text-sm", "data-testid": "fin-linked-work-item",
                        Link { to: Route::Project { id: w.id }, class: "font-medium underline", "{w.title}" }
                        span { class: "text-muted", "{w.status.staff_label()}" }
                    }
                }
            }
        }
    }
}

/// The dashboard tab (BMP 855-963): stages, completion, what is still to buy, the badge, then the totals.
#[component]
fn Dashboard(t: TotalsReply, project: Option<ProjectRow>, approve: bool) -> Element {
    let tone = if t.sanity.discrepancies.is_empty() {
        Tone::Green
    } else if t.sanity.discrepancies.iter().any(|d| d.severity == Severity::Error) {
        Tone::Red
    } else {
        Tone::Amber
    };
    let pct = percent(t.boq_done, t.boq_total);
    rsx! {
        div { class: "space-y-4", "data-testid": "fin-dashboard",
            section { class: "card p-4 space-y-3", "data-testid": "fin-stages",
                h2 { class: "text-sm font-semibold", "Stages" }
                div { class: "grid grid-cols-2 sm:grid-cols-4 gap-3",
                    StageFig { id: "quote", label: "Quote", n: t.stage_counts.quote }
                    StageFig { id: "deposit", label: "Deposit", n: t.stage_counts.deposit }
                    StageFig { id: "delivered", label: "Delivered", n: t.stage_counts.delivered }
                    StageFig { id: "paid", label: "Paid", n: t.stage_counts.paid }
                    if t.stage_counts.unknown > 0 {
                        StageFig { id: "unknown", label: "Unknown stage", n: t.stage_counts.unknown }
                    }
                }
            }
            section { class: "card p-4 space-y-2", "data-testid": "fin-completion-card",
                p { class: "text-sm", "data-testid": "fin-completion", "data-done": "{t.boq_done}", "data-total": "{t.boq_total}", "{t.boq_done} of {t.boq_total} BOQ items purchased" }
                div { class: "h-2 rounded-full bg-hover overflow-hidden", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": "{pct}", "aria-label": "BOQ items purchased",
                    div { class: "h-full rounded-full bg-accent", style: "width: {pct}%" }
                }
            }
            section { class: "card p-4 space-y-2", "data-testid": "fin-top",
                div { class: "flex flex-wrap items-center justify-between gap-2",
                    h2 { class: "text-sm font-semibold", "Still to buy" }
                    button { class: "btn-ghost text-sm", "data-testid": "fin-see-boq", onclick: move |_| { PAGE_TABS.write().insert(PAGE, "BOQ"); }, "See the BOQ" }
                }
                if t.top_remaining.is_empty() {
                    p { class: "text-sm text-muted", "data-testid": "fin-top-empty", "Every BOQ item is purchased." }
                }
                ul { class: "divide-y divide-line",
                    for r in t.top_remaining.iter() {
                        li { key: "{r.id}", class: "py-2 flex flex-wrap items-baseline gap-x-3 text-sm", "data-testid": "fin-top-item",
                            span { class: "font-medium", "{r.name}" }
                            span { class: "flex-1" }
                            span { class: "tabular-nums", "data-cents": "{r.total.cents}", "{r.total.text}" }
                            StatusPill { status: r.status }
                        }
                    }
                }
            }
            LinkedWork { id: t.project_id }
            span { "data-testid": "fin-badge",
                Pill { tone: tone, text: t.badge.clone() }
            }
            if let Some(p) = project.filter(|p| is_closed(p.status.as_deref())) {
                CloseoutCard { project: p, approve: approve }
            }
            Totals { t: t.clone() }
        }
    }
}

// ------------------------------------------------------------------ BOQ

#[derive(Clone, PartialEq)]
enum BoqDialog {
    New { at: Option<usize> },
    Edit(BoqRow),
    Delete(BoqRow),
}

#[component]
fn BoqTab(project: Uuid, edit: bool, approve: bool) -> Element {
    let rows = use_resource(use_reactive!(|project| async move {
        let _ = EPOCH();
        api::get::<Vec<BoqRow>>(&format!("/financial/projects/{project}/boq")).await.map_err(|e| e.message())
    }));
    let names = use_resource(use_reactive!(|edit| async move {
        if edit {
            api::get::<Vec<String>>("/financial/boq-names").await.unwrap_or_default()
        } else {
            Vec::new()
        }
    }));
    let app = use_app();
    let mut query = use_signal(String::new);
    let mut remaining = use_signal(|| false);
    let mut dialog = use_signal(|| None::<BoqDialog>);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    use_rows(Rows::Boq);
    // Quick search names a BOQ item: highlight it once the rows are here, then forget the request.
    use_effect(move || {
        let Some(Ok(all)) = rows.read().clone() else { return };
        let want = FOCUS.read().as_ref().filter(|f| f.tab == "BOQ" && f.project == project).map(|f| f.row);
        if let Some(row) = want {
            if let Some(id) = row.filter(|id| all.iter().any(|r| r.id == *id)) {
                *HOT.write() = Some(id);
                scroll_to(id);
            }
            *FOCUS.write() = None;
        }
    });
    // Keys: the highlighted row moves, opens, duplicates or deletes; "new" opens the empty form.
    use_cmd(|c| matches!(c, Cmd::Row(_) | Cmd::New(NewKind::Boq)), move |c| {
        // "New" needs no rows: the command is already taken, so it must not wait for them to load.
        if let Cmd::New(_) = c {
            if edit {
                dialog.set(Some(BoqDialog::New { at: None }));
            }
            return;
        }
        let Some(Ok(all)) = rows.read().clone() else { return };
        let shown: Vec<BoqRow> = all.into_iter().filter(|r| boq_visible(r, &query.peek(), *remaining.peek())).collect();
        let ids: Vec<Uuid> = shown.iter().map(|r| r.id).collect();
        let hot = (*HOT.peek()).and_then(|h| shown.iter().find(|r| r.id == h).cloned());
        match c {
            Cmd::Row(Row::Edit) => {
                if let Some(r) = hot {
                    dialog.set(Some(BoqDialog::Edit(r)));
                }
            }
            Cmd::Row(Row::Duplicate) if edit => {
                if let Some(r) = hot {
                    duplicate_boq(r.id, busy, problem);
                }
            }
            Cmd::Row(Row::Delete) if approve => {
                if let Some(r) = hot.filter(|r| r.origin != "import") {
                    dialog.set(Some(BoqDialog::Delete(r)));
                }
            }
            Cmd::Row(m @ (Row::Up | Row::Down | Row::Home | Row::End | Row::PageUp | Row::PageDown)) => {
                move_hot(&ids, m);
            }
            _ => {}
        }
    });
    // Right-click, long press and middle-click on a row.
    use_menu("boq", move |req| {
        let Some(Ok(all)) = rows.read().clone() else { return };
        let Some((index, r)) = all.iter().cloned().enumerate().find(|(_, r)| r.id.to_string() == req.id) else { return };
        if req.middle {
            if edit {
                dialog.set(Some(BoqDialog::Edit(r)));
            }
            return;
        }
        *HOT.write() = Some(r.id);
        let mut items = vec![];
        if edit {
            let mut d = dialog;
            let row = r.clone();
            items.push(Item::new("Edit", move || d.set(Some(BoqDialog::Edit(row.clone())))));
            items.push(Item::new("Insert above", move || d.set(Some(BoqDialog::New { at: Some(index) }))));
            items.push(Item::new("Insert below", move || d.set(Some(BoqDialog::New { at: Some(index + 1) }))));
            let id = r.id;
            items.push(Item::new("Duplicate", move || duplicate_boq(id, busy, problem)));
        }
        let name = r.name.clone();
        items.push(Item::new("Copy name", move || copy(app, name.clone())));
        if approve && r.origin != "import" {
            let mut d = dialog;
            let row = r.clone();
            items.push(Item::danger("Delete", move || d.set(Some(BoqDialog::Delete(row.clone())))));
        }
        open_menu(&req, items);
    });
    // The rows arrive after every write, so the row actions wait for them: a second move would send a stale version.
    use_effect(move || {
        let _ = rows.read();
        busy.set(false);
    });
    let loaded = rows.read().clone();
    let Some(loaded) = loaded else {
        return rsx! { div { class: "card h-40 flex items-center justify-center", Spinner {} } };
    };
    let all = match loaded {
        Ok(v) => v,
        Err(e) => return rsx! { div { class: "card p-5", role: "alert", "{e}" } },
    };
    let total_n = all.len();
    let grand: i64 = all.iter().filter_map(|r| r.total.as_ref().map(|a| a.cents)).sum();
    let grand_text = Cents(grand).format();
    let q = query();
    let rem = remaining();
    let visible: Vec<(usize, BoqRow)> = all.iter().cloned().enumerate().filter(|(_, r)| boq_visible(r, &q, rem)).collect();
    let names_now = names.read().clone().unwrap_or_default();
    let current = dialog();
    rsx! {
        div { class: "space-y-3", "data-testid": "fin-boq",
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "fin-boq-search-input", "Search items" }
                    input { id: "fin-boq-search-input", r#type: "search", class: "field", "data-testid": "fin-boq-search", "data-fin-search": "1", placeholder: "Name or category", value: "{q}", oninput: move |e| query.set(e.value()) }
                }
                label { class: "flex items-center gap-2 text-sm pb-2",
                    input { r#type: "checkbox", "data-testid": "fin-boq-remaining", checked: rem, onchange: move |e| remaining.set(e.checked()) }
                    "Remaining only"
                }
                span { class: "text-sm text-muted sm:ml-auto", "data-testid": "fin-boq-count", "data-shown": "{visible.len()}", "data-total": "{total_n}", "Showing {visible.len()} of {total_n}" }
                if edit {
                    button { class: "btn-primary", "data-testid": "fin-boq-add", disabled: busy(), onclick: move |_| dialog.set(Some(BoqDialog::New { at: None })), "Add item" }
                }
            }
            if let Some(p) = problem() {
                p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-boq-error", "{p}" }
            }
            if all.is_empty() {
                div { class: "card p-6", "data-testid": "fin-boq-empty",
                    EmptyState { icon: "layers", title: "No BOQ items yet", body: "The bill of quantities lists what this project buys." }
                    if edit {
                        div { class: "flex justify-center",
                            button { class: "btn-secondary", "data-testid": "fin-boq-empty-add", onclick: move |_| dialog.set(Some(BoqDialog::New { at: None })), "Add item" }
                        }
                    }
                }
            } else {
                div { class: "card overflow-x-auto",
                    table { class: "w-full text-sm text-left", "data-testid": "fin-boq-table",
                        thead {
                            tr { class: "text-muted",
                                th { class: "py-2 px-3 font-medium", "Item" }
                                th { class: "py-2 px-3 font-medium", "Category" }
                                th { class: "py-2 px-3 font-medium", "Quantity" }
                                th { class: "py-2 px-3 font-medium", "Unit" }
                                th { class: "py-2 px-3 font-medium", "Unit price" }
                                th { class: "py-2 px-3 font-medium", "Total" }
                                th { class: "py-2 px-3 font-medium", "Status" }
                                if edit {
                                    th { class: "py-2 px-3 font-medium", "Actions" }
                                }
                            }
                        }
                        tbody {
                            if visible.is_empty() {
                                tr { td { colspan: "8", class: "py-4 px-3 text-muted", "No items match these filters." } }
                            }
                            for (i, r) in visible.iter() {
                                BoqLine { key: "{r.id}", row: r.clone(), index: *i, len: total_n, edit: edit, approve: approve, dialog: dialog, busy: busy, problem: problem }
                            }
                        }
                        tfoot {
                            tr { class: "border-t border-line font-semibold", "data-testid": "fin-boq-grand-total", "data-cents": "{grand}",
                                td { colspan: "5", class: "py-2 px-3", "Grand total" }
                                td { class: "py-2 px-3 tabular-nums", "{grand_text}" }
                                td {}
                                if edit {
                                    td {}
                                }
                            }
                        }
                    }
                }
            }
            match current {
                Some(BoqDialog::New { at }) => rsx! { BoqModal { project: project, item: None, at: at, names: names_now, on_close: move |_| dialog.set(None) } },
                Some(BoqDialog::Edit(r)) => rsx! { BoqModal { project: project, item: Some(r), at: None, names: names_now, on_close: move |_| dialog.set(None) } },
                Some(BoqDialog::Delete(r)) => rsx! {
                    DeleteDialog {
                        title: format!("Delete \u{201c}{}\u{201d}?", r.name),
                        path: format!("/financial/boq/{}/delete", r.id),
                        version: r.version,
                        undo_label: r.name.clone(),
                        record: r.id,
                        on_done: move |gone: bool| {
                            dialog.set(None);
                            if gone {
                                refresh();
                            }
                        },
                    }
                },
                None => rsx! {},
            }
        }
    }
}

/// Adds a copy of a BOQ item below it (the row's button, the key and the menu).
fn duplicate_boq(id: Uuid, mut busy: Signal<bool>, mut problem: Signal<Option<String>>) {
    spawn(async move {
        busy.set(true);
        problem.set(None);
        if let Err(e) = api::send_raw("POST", &format!("/financial/boq/{id}/duplicate"), None).await {
            problem.set(Some(e.message()));
        }
        refresh();
    });
}

#[component]
fn BoqLine(row: BoqRow, index: usize, len: usize, edit: bool, approve: bool, dialog: Signal<Option<BoqDialog>>, busy: Signal<bool>, problem: Signal<Option<String>>) -> Element {
    let mut dialog = dialog;
    let mut busy = busy;
    let mut problem = problem;
    let imported = row.origin == "import";
    let id = row.id;
    let version = row.version;
    // An imported item with a missing or zero value keeps the engine's words until it is fixed (D-78).
    let words = validate_boq(&boq_form(&row)).err().map(|e| field_words(&e));
    let category = row.category.clone().unwrap_or_else(dash);
    let quantity = row.quantity.clone().unwrap_or_else(dash);
    let unit = row.unit.clone().unwrap_or_else(dash);
    let price = row.unit_price.as_ref().map(|a| a.text.clone()).unwrap_or_else(dash);
    let (cents, total) = match &row.total {
        Some(a) => (a.cents, a.text.clone()),
        None => (0, dash()),
    };
    let up = step(index, len, true);
    let down = step(index, len, false);
    let for_edit = row.clone();
    let for_delete = row.clone();
    let reorder = move |to: Option<usize>| {
        if let Some(to) = to {
            spawn(async move {
                busy.set(true);
                problem.set(None);
                if let Err(e) = api::post::<MoveRequest, Vec<BoqRow>>(&format!("/financial/boq/{id}/move"), &MoveRequest { to, version }).await {
                    problem.set(Some(e.message()));
                }
                refresh();
            });
        }
    };
    let duplicate = move |_| duplicate_boq(id, busy, problem);
    let hot = HOT() == Some(id);
    rsx! {
        tr { class: if hot { "align-top border-t border-line bg-accent-soft" } else { "align-top border-t border-line" }, "data-testid": "fin-boq-row", "data-id": "{id}", "data-origin": "{row.origin}", "data-index": "{index}",
            "data-menu": "boq", "aria-selected": "{hot}",
            td { class: "py-2 px-3",
                div { class: "flex flex-wrap items-center gap-2",
                    span { class: "font-medium", "data-testid": "fin-boq-name", "{row.name}" }
                    if imported {
                        span { class: "pill bg-tag-blue-bg text-tag-blue-text", "data-testid": "fin-boq-imported", "Imported" }
                    }
                }
                if let Some(w) = words.clone() {
                    p { class: "hint text-tag-red-text", "data-testid": "fin-boq-row-problem", "{w}" }
                }
            }
            td { class: "py-2 px-3", "{category}" }
            td { class: "py-2 px-3 tabular-nums", "{quantity}" }
            td { class: "py-2 px-3", "{unit}" }
            td { class: "py-2 px-3 tabular-nums", "{price}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-boq-total", "data-cents": "{cents}", "{total}" }
            td { class: "py-2 px-3", StatusPill { status: row.status } }
            if edit {
                td { class: "py-2 px-3",
                    div { class: "flex flex-wrap justify-end gap-1",
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-insert-above", disabled: busy(), onclick: move |_| dialog.set(Some(BoqDialog::New { at: Some(index) })), "Insert above" }
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-insert-below", disabled: busy(), onclick: move |_| dialog.set(Some(BoqDialog::New { at: Some(index + 1) })), "Insert below" }
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-duplicate", disabled: busy(), onclick: duplicate, "Duplicate" }
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-move-up", disabled: busy() || up.is_none(), onclick: move |_| reorder(up), "Move up" }
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-move-down", disabled: busy() || down.is_none(), onclick: move |_| reorder(down), "Move down" }
                        button { class: "btn-ghost text-xs", "data-testid": "fin-boq-edit", disabled: busy(), onclick: move |_| dialog.set(Some(BoqDialog::Edit(for_edit.clone()))), "Edit" }
                        if approve && !imported {
                            button { class: "btn-danger text-xs", "data-testid": "fin-boq-delete", disabled: busy(), onclick: move |_| dialog.set(Some(BoqDialog::Delete(for_delete.clone()))), "Delete" }
                        }
                        if approve && imported {
                            span { class: "hint", "data-testid": "fin-boq-no-delete", title: "Imported items come from the backup, so they can't be deleted here.", "Imported: no delete" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn BoqModal(project: Uuid, item: Option<BoqRow>, at: Option<usize>, names: Vec<String>, on_close: EventHandler<()>) -> Element {
    let start = match &item {
        Some(r) => boq_form(r),
        None => BoqInput { item_name: String::new(), category: Some(BOQ_CATEGORIES[0].into()), quantity: String::new(), unit: Some(DEFAULT_UNIT.into()), unit_price: String::new() },
    };
    let target = use_hook(|| item.as_ref().map(|r| (r.id, r.version)));
    let title = if item.is_some() { "Edit item" } else { "Add item" };
    let mut name = use_signal(|| start.item_name.clone());
    let mut category = use_signal(|| start.category.clone().unwrap_or_default());
    let mut quantity = use_signal(|| start.quantity.clone());
    let mut unit = use_signal(|| start.unit.clone().unwrap_or_default());
    let mut unit_price = use_signal(|| start.unit_price.clone());
    let total = use_signal(|| None::<String>);
    let mut errs = use_signal(FieldErrors::new);
    let mut form_error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    // One key per opened form: a retry after a refusal gets a new one, since the server keeps the refusal's reply.
    let mut key = use_signal(api::new_request_key);
    let input = move || BoqInput { item_name: name(), category: Some(category()), quantity: quantity(), unit: Some(unit()), unit_price: unit_price() };
    let save = move |_| async move {
        let form = input();
        if let Err(e) = validate_boq(&form) {
            errs.set(e);
            form_error.set(None);
            return;
        }
        errs.set(FieldErrors::new());
        form_error.set(None);
        busy.set(true);
        let result = match target {
            Some((id, version)) => api::put::<BoqUpdate, BoqRow>(&format!("/financial/boq/{id}"), &BoqUpdate { version, item: form }).await.map(|_| ()),
            None => {
                let path = match at {
                    Some(n) => format!("/financial/projects/{project}/boq?at={n}"),
                    None => format!("/financial/projects/{project}/boq"),
                };
                let body = serde_json::to_value(&form).unwrap_or(Value::Null);
                api::send_keyed("POST", &path, Some(&body), Some(&key())).await.map(|_| ())
            }
        };
        busy.set(false);
        match result {
            Ok(()) => {
                refresh();
                on_close.call(());
            }
            Err(e) => {
                if matches!(e, api::ApiFail::Server(..)) {
                    key.set(api::new_request_key());
                }
                form_error.set(Some(e.message()));
            }
        }
    };
    let mut cats: Vec<String> = BOQ_CATEGORIES.iter().map(|c| c.to_string()).collect();
    if !category().is_empty() && !cats.contains(&category()) {
        cats.push(category());
    }
    let guard = use_guard(use_snapshot(boq_snapshot(&input())), on_close);
    rsx! {
        Modal { title: title, on_close: move |_| guard.request.call(()),
            div { class: "space-y-4", "data-testid": "fin-boq-form",
                div {
                    label { class: "label", r#for: "fin-boq-name-input", "Item" }
                    input { id: "fin-boq-name-input", class: "field w-full", "data-testid": "fin-boq-name-input", list: "fin-boq-names", autocomplete: "off", value: "{name}",
                        oninput: move |e| name.set(e.value()),
                        onblur: move |_| check_field(&input(), "item_name", errs, total),
                    }
                    datalist { id: "fin-boq-names",
                        for n in names.iter() {
                            option { key: "{n}", value: "{n}" }
                        }
                    }
                    if let Some(w) = word_for(errs, "item_name") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-name", "{w}" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-boq-category-input", "Category" }
                    select { id: "fin-boq-category-input", class: "field w-full", "data-testid": "fin-boq-category-input", onchange: move |e| category.set(e.value()),
                        for c in cats.iter() {
                            option { key: "{c}", value: "{c}", selected: category() == *c, "{c}" }
                        }
                    }
                    if let Some(w) = word_for(errs, "category") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-category", "{w}" }
                    }
                }
                div { class: "grid grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "fin-boq-quantity-input", "Quantity" }
                        input { id: "fin-boq-quantity-input", class: "field w-full", "data-testid": "fin-boq-quantity-input", inputmode: "decimal", value: "{quantity}",
                            oninput: move |e| quantity.set(e.value()),
                            onblur: move |_| check_field(&input(), "quantity", errs, total),
                        }
                        if let Some(w) = word_for(errs, "quantity") {
                            p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-quantity", "{w}" }
                        }
                    }
                    div {
                        label { class: "label", r#for: "fin-boq-unit-input", "Unit" }
                        input { id: "fin-boq-unit-input", class: "field w-full", "data-testid": "fin-boq-unit-input", value: "{unit}",
                            oninput: move |e| unit.set(e.value()),
                            onblur: move |_| check_field(&input(), "unit", errs, total),
                        }
                        if let Some(w) = word_for(errs, "unit") {
                            p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-unit", "{w}" }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-boq-unit-price-input", "Unit price" }
                    input { id: "fin-boq-unit-price-input", class: "field w-full", "data-testid": "fin-boq-unit-price-input", inputmode: "decimal", value: "{unit_price}",
                        oninput: move |e| unit_price.set(e.value()),
                        onblur: move |_| check_field(&input(), "unit_price", errs, total),
                    }
                    if let Some(w) = word_for(errs, "unit_price") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-unit-price", "{w}" }
                    }
                }
                div { class: "text-sm",
                    if let Some(t) = total() {
                        p { "data-testid": "fin-boq-total-preview", "Total " span { class: "tabular-nums font-medium", "{t}" } }
                    }
                    if let Some(w) = word_for(errs, "total") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-boq-error-total", "{w}" }
                    }
                }
                if let Some(p) = form_error() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-boq-form-error", "{p}" }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| guard.request.call(()), "Cancel" }
                    button { class: "btn-primary", "data-testid": "fin-boq-save", disabled: busy(), onclick: save, "Save" }
                }
            }
        }
        {guard.dialog()}
    }
}

/// What a BOQ form holds, compared with what it opened with (unsaved changes, D-92).
fn boq_snapshot(i: &BoqInput) -> (String, String, String, String, String) {
    (i.item_name.clone(), i.category.clone().unwrap_or_default(), i.quantity.clone(), i.unit.clone().unwrap_or_default(), i.unit_price.clone())
}

/// A delete that asks for a reason first (D-77). `on_done(true)` when the server removed it.
#[component]
pub(crate) fn DeleteDialog(
    #[props(into)] title: String,
    path: String,
    version: i32,
    #[props(default)] items: Vec<VersionedId>,
    /// What to call the record in the "Deleted ..." toast. Setting it makes the delete undoable (D-89).
    #[props(default, into)]
    undo_label: Option<String>,
    /// The record a single delete removes, for its undo step (a bulk delete names its records in `items`).
    #[props(default, into)]
    record: Option<Uuid>,
    on_done: EventHandler<bool>,
) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let confirm = move |_| {
        let path = path.clone();
        let (reason, items) = (reason(), items.clone());
        let undo_label = undo_label.clone();
        async move {
            busy.set(true);
            problem.set(None);
            // Purchases are deleted by id list (one or many); BOQ items and projects by their own version.
            let body = if items.is_empty() {
                serde_json::to_value(&DeleteRequest { reason: reason.clone(), version })
            } else {
                serde_json::to_value(&BulkDeleteRequest { items: items.clone(), reason: reason.clone() })
            }
            .unwrap_or(Value::Null);
            match api::send_raw("POST", &path, Some(&body)).await {
                Ok(_) => {
                    busy.set(false);
                    if let Some(label) = undo_label {
                        let bulk = !items.is_empty();
                        let items = if bulk { items } else { record.map(|id| vec![VersionedId { id, version }]).unwrap_or_default() };
                        if !items.is_empty() {
                            financial_undo::record(app, financial_undo::Step { label, path, bulk, reason, items });
                        }
                    }
                    on_done.call(true);
                }
                Err(e) => {
                    problem.set(Some(e.message()));
                    busy.set(false);
                }
            }
        }
    };
    rsx! {
        Modal { title: title, on_close: move |_| on_done.call(false),
            div { class: "space-y-3", "data-testid": "fin-delete-dialog", "data-fin-confirm": "1",
                div {
                    label { class: "label", r#for: "fin-delete-reason-input", "Why is it being deleted?" }
                    textarea { id: "fin-delete-reason-input", class: "field", rows: "3", "data-testid": "fin-delete-reason", placeholder: "Required: the reason stays in the history", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                if let Some(p) = problem() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-delete-error", "{p}" }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_done.call(false), "Cancel" }
                    button { class: "btn-danger", "data-testid": "fin-delete-confirm", disabled: busy() || reason().trim().is_empty(), onclick: confirm, "Delete" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ project form

/// New project (from the list) or edit (from a project page). Saves through the server and closes itself
/// on success; a create opens the new project, a delete goes back to the list.
#[component]
fn ProjectForm(existing: Option<ProjectRow>, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let edit = app.can(Permission::EditFinancial);
    let approve = app.can(Permission::ApproveFinancial);
    let target = use_hook(|| existing.as_ref().map(|p| (p.id, p.version)));
    let start = match &existing {
        Some(p) => ProjectInput { name: p.name.clone(), client: Some(p.client.clone()), scope: Some(p.scope.clone()), start_date: p.start_date },
        None => ProjectInput { name: String::new(), client: None, scope: None, start_date: Some(manila_today(Utc::now())) },
    };
    let mut name = use_signal(|| start.name.clone());
    let mut client = use_signal(|| start.client.clone().unwrap_or_default());
    let mut scope = use_signal(|| start.scope.clone().unwrap_or_default());
    let mut start_text = use_signal(|| start.start_date.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default());
    let mut errs = use_signal(FieldErrors::new);
    let mut problem = use_signal(|| None::<String>);
    let mut conflict = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut deleting = use_signal(|| false);
    let mut key = use_signal(api::new_request_key);
    let title = if existing.is_some() { "Edit project" } else { "New project" };
    let delete_path = target.map(|(id, _)| format!("/financial/projects/{id}/delete"));
    let version = target.map(|t| t.1).unwrap_or_default();
    let save = move |_| async move {
        let text = start_text();
        let start_date = parse_day(&text);
        let input = ProjectInput { name: name(), client: Some(client()), scope: Some(scope()), start_date };
        let mut bad = validate_project(&input).err().unwrap_or_default();
        if !text.trim().is_empty() && start_date.is_none() {
            bad.insert("start_date".into(), "Pick a real date.".into());
        }
        if !bad.is_empty() {
            errs.set(bad);
            problem.set(None);
            return;
        }
        errs.set(FieldErrors::new());
        problem.set(None);
        conflict.set(false);
        busy.set(true);
        let result = match target {
            Some((id, version)) => api::put::<ProjectUpdate, ProjectRow>(&format!("/financial/projects/{id}"), &ProjectUpdate { version, project: input }).await,
            None => {
                let body = serde_json::to_value(&input).unwrap_or(Value::Null);
                api::send_keyed("POST", "/financial/projects", Some(&body), Some(&key())).await.and_then(|t| {
                    serde_json::from_str::<ProjectRow>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into()))
                })
            }
        };
        busy.set(false);
        match result {
            Ok(row) => {
                refresh();
                if target.is_none() {
                    storage_set(LAST_PROJECT, &row.id.to_string());
                }
                on_close.call(());
                if target.is_none() {
                    nav.push(Route::FinancialProject { id: row.id });
                }
            }
            Err(e) => {
                if target.is_none() && matches!(e, api::ApiFail::Server(..)) {
                    key.set(api::new_request_key());
                }
                conflict.set(matches!(e, api::ApiFail::Server(409, _)));
                problem.set(Some(e.message()));
            }
        }
    };
    // Deleted: the project is gone, so leave its page for the list.
    let deleted = move |gone: bool| {
        deleting.set(false);
        if gone {
            refresh();
            on_close.call(());
            nav.push(Route::Financial {});
        }
    };
    let guard = use_guard(use_snapshot((name(), client(), scope(), start_text())), on_close);
    rsx! {
        Modal { title: title, on_close: move |_| guard.request.call(()),
            div { class: "space-y-4", "data-testid": "fin-project-form",
                div {
                    label { class: "label", r#for: "fin-project-name-input", "Name (required)" }
                    input { id: "fin-project-name-input", class: "field w-full", "data-testid": "fin-project-name-input", required: true, disabled: !edit, value: "{name}", oninput: move |e| name.set(e.value()) }
                    if let Some(w) = word_for(errs, "name") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-project-error-name", "{w}" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-project-client-input", "Client" }
                    input { id: "fin-project-client-input", class: "field w-full", "data-testid": "fin-project-client-input", disabled: !edit, value: "{client}", oninput: move |e| client.set(e.value()) }
                    if let Some(w) = word_for(errs, "client") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-project-error-client", "{w}" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-project-scope-input", "Scope" }
                    textarea { id: "fin-project-scope-input", class: "field w-full", "data-testid": "fin-project-scope-input", rows: "3", disabled: !edit, value: "{scope}", oninput: move |e| scope.set(e.value()) }
                    if let Some(w) = word_for(errs, "scope") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-project-error-scope", "{w}" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-project-start-input", "Start date" }
                    input { id: "fin-project-start-input", r#type: "date", class: "field", "data-testid": "fin-project-start-input", disabled: !edit, value: "{start_text}", oninput: move |e| start_text.set(e.value()) }
                    if let Some(w) = word_for(errs, "start_date") {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-project-error-start", "{w}" }
                    }
                }
                if let Some(p) = problem() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-project-error", "{p}" }
                }
                div { class: "flex flex-wrap items-center justify-between gap-2",
                    if approve && target.is_some() {
                        button { class: "btn-danger", "data-testid": "fin-delete-project", onclick: move |_| deleting.set(true), "Delete project" }
                    }
                    div { class: "flex flex-wrap justify-end gap-2 ml-auto",
                        if conflict() {
                            button { class: "btn-secondary", "data-testid": "fin-project-reload", onclick: move |_| { refresh(); on_close.call(()); }, "Reload" }
                        }
                        button { class: "btn-secondary", onclick: move |_| guard.request.call(()), "Cancel" }
                        if edit {
                            button { class: "btn-primary", "data-testid": "fin-project-save", disabled: busy(), onclick: save, "Save" }
                        }
                    }
                }
            }
        }
        {guard.dialog()}
        if deleting() {
            if let Some(path) = delete_path.clone() {
                DeleteDialog { title: "Delete this project?", path: path, version: version, on_done: deleted }
            }
        }
    }
}


#[component]
fn Totals(t: TotalsReply) -> Element {
    let ok = t.sanity.discrepancies.is_empty();
    rsx! {
        div { class: "space-y-4",
            div { class: "grid grid-cols-2 lg:grid-cols-3 gap-3", "data-testid": "fin-totals",
                Fig { id: "budget", label: "Budget", amount: t.budget.clone(), big: true }
                Fig { id: "committed", label: "Committed", amount: t.committed.clone(), big: true }
                Fig { id: "paid", label: "Paid", amount: t.paid.clone(), big: true }
                Fig { id: "pending", label: "Pending", amount: t.pending.clone(), big: true }
                Fig { id: "income", label: "Income", amount: t.income.clone(), big: true }
                Fig { id: "cash", label: "Cash", amount: t.cash.clone(), big: true }
            }
            div { class: "grid grid-cols-2 lg:grid-cols-3 gap-3",
                Fig { id: "variance", label: "Variance", amount: t.variance.clone() }
                Fig { id: "pending-by-purchase", label: "Pending by purchase", amount: t.pending_by_purchase.clone() }
                Fig { id: "overpaid", label: "Overpaid", amount: t.overpaid.clone() }
                Fig { id: "committed-balance", label: "Committed balance (income \u{2212} committed)", amount: t.committed_balance.clone() }
            }
            match t.used_permille {
                Some(p) => rsx! { p { class: "text-sm", "data-testid": "fin-used", "data-permille": "{p}", "{p / 10}.{p % 10}% of the budget committed" } },
                None => rsx! { p { class: "text-sm text-muted", "data-testid": "fin-used", "No budget yet" } },
            }
            p { class: "text-sm text-muted", "data-testid": "fin-pending-note",
                "Pending is committed minus paid over the whole project, as in BMP V3.3. Pending by purchase adds up what each purchase still owes, so one overpaid purchase can't hide another's balance."
            }
            section { class: "card p-4 space-y-2", "data-testid": "fin-sanity",
                h2 { class: "text-sm font-semibold", "Checks" }
                if ok {
                    Pill { tone: Tone::Green, text: "All checks pass" }
                } else {
                    ul { class: "space-y-1.5",
                        for (i, d) in t.sanity.discrepancies.iter().enumerate() {
                            li { key: "{i}", class: "flex flex-wrap items-baseline gap-x-2 text-sm", "data-testid": "fin-sanity-item",
                                Pill { tone: if d.severity == Severity::Error { Tone::Red } else { Tone::Amber }, text: if d.severity == Severity::Error { "Needs fixing" } else { "Check this" } }
                                span { "{d.message}" }
                            }
                        }
                    }
                }
            }
            if t.ambiguous_purchases > 0 {
                section { class: "card p-4 space-y-1 text-sm", "data-testid": "fin-ambiguous", "data-count": "{t.ambiguous_purchases}",
                    p { "{t.ambiguous_purchases} purchases don't record whether their full payment included the charges. Their paid amount follows V3.3's rule." }
                    Link { to: Route::FinancialReview { kind: "AmbiguousFullPayment".into() }, class: "text-accent hover:underline", "data-testid": "fin-ambiguous-link", "See them in the review queue" }
                }
            }
            if t.open_review_items > 0 {
                p { class: "text-sm text-muted",
                    "{t.open_review_items} open review items touch this project. "
                    Link { to: Route::FinancialReview { kind: String::new() }, class: "text-accent hover:underline", "Open the review queue" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ review queue

#[component]
pub fn ReviewPage(kind: String) -> Element {
    let app = use_app();
    use_entry(app);
    let mut status = use_signal(|| "Open".to_string());
    let mut kind_filter = use_signal(|| kind.clone());
    // The page stays mounted when a link changes only `?kind=`: follow it.
    use_effect(use_reactive!(|kind| if *kind_filter.peek() != kind {
        kind_filter.set(kind);
    }));
    let mut resolving = use_signal(|| None::<Uuid>);
    let mut data = use_resource(move || async move {
        let _ = EPOCH();
        if !can_view(app) {
            return None;
        }
        let k = if kind_filter().is_empty() { String::new() } else { format!("&kind={}", kind_filter()) };
        let which: &[&str] = match status().as_str() {
            "All" => &["Open", "Resolved"],
            "Resolved" => &["Resolved"],
            _ => &["Open"],
        };
        let mut all = ReviewList { items: vec![], total: 0 };
        for s in which {
            match api::get::<ReviewList>(&format!("/financial/review?status={s}{k}")).await {
                Ok(l) => {
                    all.total += l.total;
                    all.items.extend(l.items);
                }
                Err(e) => return Some(Err(e.message())),
            }
        }
        Some(Ok(all))
    });
    if !can_view(app) {
        return denied("fin-denied", "Financial records aren't open to you", "Ask the Office Admin for \u{201c}See Financial records\u{201d} in Access.");
    }
    if data.read().is_none() {
        return rsx! { SkeletonPage {} };
    }
    let approve = app.can(Permission::ApproveFinancial);
    let body = match &*data.read() {
        Some(Some(Err(e))) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the review queue", body: e.clone() } },
        Some(Some(Ok(l))) => rsx! {
            p { class: "text-sm text-muted", "data-testid": "fin-review-count", "data-total": "{l.total}", "Showing {l.items.len()} of {l.total}" }
            if l.items.is_empty() {
                div { class: "card p-6", EmptyState { icon: "check", title: "Nothing to review", body: "No items match these filters." } }
            } else {
                ul { class: "card divide-y divide-line", "data-testid": "fin-review",
                    for r in l.items.iter() {
                        {
                            let rid = r.id;
                            rsx! {
                                li { key: "{r.id}", class: "px-4 py-2.5 text-sm space-y-0.5", "data-testid": "fin-review-row", "data-id": "{r.id}", "data-kind": "{r.kind}", "data-status": "{r.status}",
                                    div { class: "flex flex-wrap items-baseline gap-x-3",
                                        span { class: "font-medium", "data-testid": "fin-review-kind", "{kind_words(&r.kind)}" }
                                        span { class: "pill bg-hover text-muted", "{r.status}" }
                                        span { class: "text-muted", "{r.collection} \u{b7} {r.source_key}" }
                                        span { class: "flex-1" }
                                        if approve && r.status == "Open" {
                                            button { class: "btn-secondary text-sm", "data-testid": "fin-resolve", onclick: move |_| resolving.set(Some(rid)), "Resolve" }
                                        }
                                    }
                                    p { class: "text-muted", "{r.detail}" }
                                    if let Some(why) = r.reason.as_ref() {
                                        p { class: "text-muted", "data-testid": "fin-review-reason",
                                            "Resolved: {why}"
                                            if let Some(at) = r.resolved_at { " \u{b7} {crate::util::day_time(at)}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
        _ => rsx! {},
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "fin-review-page",
            FinNav { current: "review" }
            h1 { class: "text-2xl font-semibold tracking-tight", "Review" }
            p { class: "text-sm text-muted", "Things the importer could not settle by itself. Resolving one records why; it changes no record." }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "fin-status-filter", "Status" }
                    select { id: "fin-status-filter", class: "field", "data-testid": "fin-filter-status", value: "{status}", onchange: move |e| status.set(e.value()),
                        option { value: "Open", "Open" }
                        option { value: "Resolved", "Resolved" }
                        option { value: "All", "All" }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-kind-filter", "Kind" }
                    // `selected` on each option: a `value` on the select is set before the looped options exist.
                    select { id: "fin-kind-filter", class: "field", "data-testid": "fin-filter-kind", onchange: move |e| kind_filter.set(e.value()),
                        option { value: "", selected: kind_filter().is_empty(), "All kinds" }
                        for k in REVIEW_KINDS { option { key: "{k}", value: "{k}", selected: kind_filter() == *k, "{kind_words(k)}" } }
                    }
                }
            }
            {body}
            if let Some(rid) = resolving() {
                ResolveModal { id: rid, on_close: move |changed: bool| { resolving.set(None); if changed { data.restart(); } } }
            }
        }
    }
}

#[component]
fn ResolveModal(id: Uuid, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let save = move |_| async move {
        busy.set(true);
        problem.set(None);
        match api::post::<_, ReviewRow>(&format!("/financial/review/{id}/resolve"), &ResolveRequest { reason: reason() }).await {
            Ok(_) => {
                app.success("Review item resolved");
                on_close.call(true);
            }
            // A 409 means somebody settled it first: the server's own words say so.
            Err(e) => problem.set(Some(e.message())),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "Resolve this item", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "fin-resolve-form",
                div {
                    label { class: "label", r#for: "fin-reason", "Why is it settled?" }
                    textarea { id: "fin-reason", class: "field", rows: "3", "data-testid": "fin-resolve-reason", placeholder: "Required: it stays in the history", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                if let Some(p) = problem() { p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-resolve-error", "{p}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "fin-resolve-save", disabled: busy() || reason().trim().is_empty(), onclick: save, "Save" }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ import

const MAX_IMPORT: f64 = 256.0 * 1_048_576.0;

fn collection_words(key: &str) -> String {
    match key {
        "projects" => "Projects".into(),
        "boq_items" => "BOQ items".into(),
        "purchases" => "Purchases".into(),
        "incomes" => "Incomes".into(),
        "audit_logs" => "Audit rows".into(),
        other => other.replace('_', " "),
    }
}

fn count(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Records the file would add (or did): the typed rows only, not the sealed archive copy.
fn added(report: &Value) -> u64 {
    report["counts"].as_object().map(|m| m.values().map(|c| count(c, "typed_inserted")).sum()).unwrap_or(0)
}

fn sha_of(report: &Value) -> String {
    report["source"]["sha256"].as_str().unwrap_or_default().to_string()
}

#[component]
pub fn ImportPage() -> Element {
    let app = use_app();
    use_entry(app);
    let mut file = use_signal(|| None::<web_sys::File>);
    let mut name = use_signal(String::new);
    let mut report = use_signal(|| None::<Value>);
    let mut problem = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut asking = use_signal(|| false);
    let mut committed = use_signal(|| false);
    let mut reached = use_signal(Vec::<(Uuid, String)>::new);
    if !open(app) || !app.can(Permission::EditFinancial) {
        return denied("fin-import-denied", "Import isn't open to you", "Ask the Office Admin for \u{201c}Record Financial work\u{201d} in Access.");
    }
    let pick = move |_| match media_canvas::backup_file("fin-file", MAX_IMPORT) {
        Ok(Some(f)) => {
            name.set(f.name());
            file.set(Some(f));
            report.set(None);
            problem.set(None);
            committed.set(false);
        }
        Ok(None) => {}
        Err(e) => problem.set(Some(e)),
    };
    let check = move |_| async move {
        let Some(f) = file() else { return };
        busy.set(true);
        problem.set(None);
        let path = format!("/financial/import?name={}", js_sys::encode_uri_component(&name()));
        match api::upload(&path, &f, &[]).await.and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into()))) {
            Ok(v) => report.set(Some(v)),
            Err(e) => {
                report.set(None);
                problem.set(Some(e.message()));
            }
        }
        busy.set(false);
    };
    let commit = move |_| async move {
        let (Some(f), Some(r)) = (file(), report()) else { return };
        busy.set(true);
        problem.set(None);
        let path = format!("/financial/import?commit=true&approved_sha256={}&name={}", sha_of(&r), js_sys::encode_uri_component(&name()));
        match api::upload(&path, &f, &[]).await.and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into()))) {
            Ok(v) => {
                let sources: Vec<String> = v["projects"].as_array().map(|a| a.iter().filter_map(|p| p["source_id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
                if let Ok(list) = api::get::<ProjectList>("/financial/projects").await {
                    reached.set(list.items.into_iter().filter(|p| p.source_id.as_ref().is_some_and(|s| sources.contains(s))).map(|p| (p.id, p.name)).collect());
                }
                report.set(Some(v));
                committed.set(true);
                app.success("Import added");
            }
            Err(e) => problem.set(Some(e.message())),
        }
        asking.set(false);
        busy.set(false);
    };
    let approve = app.can(Permission::ApproveFinancial);
    let shown = report();
    let body = shown.as_ref().map(|r| {
        let n = added(r);
        let sha = sha_of(r);
        let counts: Vec<(String, Value)> = r["counts"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
        let reviews: Vec<(String, u64, u64)> = r["review_items"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), count(v, "new"), count(v, "raised"))).collect()).unwrap_or_default();
        let new_reviews: u64 = reviews.iter().map(|x| x.1).sum();
        rsx! {
            section { class: "card p-4 space-y-3 text-sm", "data-testid": "fin-imp-report", "data-committed": "{committed()}",
                p { class: "font-medium", if committed() { "Imported. Nothing existing was changed or deleted." } else { "Checked only. Nothing was written." } }
                p { class: "text-muted", "BMP V3.3 backup \u{b7} SHA-256 " span { class: "break-all", "data-testid": "fin-imp-sha", "{sha}" } }
                div { class: "overflow-x-auto",
                    table { class: "w-full text-left",
                        thead { tr { class: "text-muted",
                            th { class: "py-1 pr-4 font-medium", "Collection" }
                            th { class: "py-1 pr-4 font-medium", "In the file" }
                            th { class: "py-1 pr-4 font-medium", if committed() { "Added" } else { "Would be added" } }
                            th { class: "py-1 pr-4 font-medium", "Already there" }
                            th { class: "py-1 font-medium", "Same id, different details (kept as they were)" }
                        } }
                        tbody {
                            for (k, c) in counts.iter() {
                                tr { key: "{k}", "data-testid": "fin-imp-row", "data-collection": "{k}", "data-added": "{count(c, \"typed_inserted\")}",
                                    td { class: "py-1 pr-4", "{collection_words(k)}" }
                                    td { class: "py-1 pr-4", "{count(c, \"source\")}" }
                                    td { class: "py-1 pr-4", "{count(c, \"typed_inserted\")}" }
                                    td { class: "py-1 pr-4", "{count(c, \"typed_unchanged\")}" }
                                    td { class: "py-1", "{count(c, \"different_record_kept\")}" }
                                }
                            }
                        }
                    }
                }
                p { "data-testid": "fin-imp-added", "data-added": "{n}",
                    if n == 0 { "Nothing new: everything in this file is already here." } else { "{n} records are new." }
                }
                div { "data-testid": "fin-imp-reviews", "data-new": "{new_reviews}",
                    p { class: "font-medium", "Review items" }
                    if new_reviews == 0 {
                        p { class: "text-muted", "No new review items." }
                    } else {
                        ul { class: "list-disc pl-5",
                            for (k, new, _raised) in reviews.iter().filter(|x| x.1 > 0) {
                                li { key: "{k}", "data-kind": "{k}", "{kind_words(k)}: {new}" }
                            }
                        }
                    }
                }
                if committed() && !reached().is_empty() {
                    div { class: "flex flex-wrap gap-3", "data-testid": "fin-imp-links",
                        for (id, pname) in reached() {
                            Link { key: "{id}", to: Route::FinancialProject { id }, class: "text-accent hover:underline", "{pname}" }
                        }
                    }
                }
                if approve && !committed() {
                    div { class: "flex justify-end",
                        button { class: "btn-primary", "data-testid": "fin-import-commit", disabled: busy() || n == 0, onclick: move |_| asking.set(true), "Import" }
                    }
                }
            }
            if asking() {
                Modal { title: "Import these records", on_close: move |_| asking.set(false),
                    div { class: "space-y-3",
                        p { class: "text-sm", "data-testid": "fin-import-ask", "This adds {n} records. Nothing existing is changed or deleted." }
                        div { class: "flex justify-end gap-2",
                            button { class: "btn-secondary", onclick: move |_| asking.set(false), "Cancel" }
                            button { class: "btn-primary", "data-testid": "fin-import-confirm", disabled: busy(), onclick: commit, "Import" }
                        }
                    }
                }
            }
        }
    });
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "fin-import-page",
            FinNav { current: "import" }
            h1 { class: "text-2xl font-semibold tracking-tight", "Import" }
            p { class: "text-sm text-muted", "Choose a BMP V3.3 backup (.json) and check it first. Checking writes nothing. An import only adds records; nothing existing is changed or deleted." }
            div { class: "flex flex-wrap items-end gap-3",
                div {
                    label { class: "label", r#for: "fin-file", "Backup file" }
                    input { id: "fin-file", r#type: "file", class: "text-sm", accept: ".json,application/json", "data-testid": "fin-file", onchange: pick }
                }
                button { class: "btn-secondary", "data-testid": "fin-check", disabled: busy() || file().is_none(), onclick: check,
                    if busy() && !asking() { Spinner {} }
                    "Check file"
                }
            }
            if let Some(p) = problem() { div { class: "card p-4 text-sm", role: "alert", "data-testid": "fin-import-error", "{p}" } }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::money::{Cents, Qty};

    fn item(name: &str, category: Option<&str>, status: BoqStatus) -> BoqRow {
        BoqRow {
            id: Uuid::nil(),
            version: 1,
            origin: "native".into(),
            name: name.into(),
            category: category.map(str::to_string),
            quantity: None,
            unit: None,
            unit_price: None,
            total: None,
            status,
            sort_order: None,
        }
    }

    #[test]
    fn the_last_tab_is_remembered_and_the_dashboard_is_the_default() {
        assert_eq!(tab_for(None), "Dashboard");
        assert_eq!(tab_for(Some("BOQ")), "BOQ");
        assert_eq!(tab_for(Some("Nope")), "Dashboard");
        assert_eq!(tab_key(Uuid::nil()), "fin-tab-00000000-0000-0000-0000-000000000000");
    }

    #[test]
    fn search_matches_name_or_category_and_remaining_hides_the_purchased() {
        let cement = item("Cement", Some("Common Construction Materials"), BoqStatus::Purchased);
        let rebar = item("Rebar 10mm", Some("Special Materials"), BoqStatus::Pending);
        assert!(boq_visible(&cement, "  cement ", false), "name, any case, trimmed");
        assert!(boq_visible(&rebar, "SPECIAL", false), "category");
        assert!(!boq_visible(&cement, "rebar", false));
        assert!(boq_visible(&cement, "", false) && !boq_visible(&cement, "", true), "Remaining only hides the purchased");
        assert!(boq_visible(&rebar, "", true));
    }

    #[test]
    fn a_move_stops_at_the_ends_and_completion_is_safe_when_empty() {
        assert_eq!((step(0, 3, true), step(2, 3, false), step(1, 3, false), step(1, 3, true)), (None, None, Some(2), Some(0)));
        assert_eq!((percent(0, 0), percent(1, 3), percent(3, 3)), (0, 33, 100));
    }

    #[test]
    fn a_stored_item_reads_back_through_the_one_rule_unchanged() {
        let mut stored = item("Cement", None, BoqStatus::Pending);
        stored.quantity = Some(Qty(15_000_000).format());
        stored.unit_price = Some(Cents(150_000).into());
        let form = boq_form(&stored);
        let ok = validate_boq(&form).expect("the stored text is accepted as it is");
        assert_eq!(ok.total, Cents(225_000_000), "1,500 x 1,500 from the stored text");
        assert_eq!(ok.category, "Common Construction Materials", "no category falls back to the first");
        let missing = BoqRow { origin: "import".into(), ..item("Gap", None, BoqStatus::Pending) };
        assert!(validate_boq(&boq_form(&missing)).unwrap_err().contains_key("quantity"), "an imported gap keeps its words");
    }
}

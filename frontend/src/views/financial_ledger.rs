//! The Ledger tab of a Financial project and the income form (Phase 16B; D-84, D-87; BMP-249, 289, 716).
//! The server builds the ledger (`shared::financial_ledger::ledger`), so every balance and the summary are its
//! figures; this page only filters which groups are shown, and a filter never changes a balance (BMP-249-03).

use chrono::Utc;
use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared::financial::{validate_income, AttachmentRow, BoqRow, FieldErrors, IncomeInput, IncomeRow, IncomeUpdate, PurchaseRow, VersionedId};
use shared::financial_ledger::{Ledger, LedgerChild, LedgerGroup, LedgerGroupKind};
use shared::money::Cents;
use shared::residential::manila_today;
use shared::Tone;
use uuid::Uuid;

use super::financial::{date, parse_day, refresh, settle, word_for, DeleteDialog, EPOCH};
use super::financial_guard::{use_guard, use_snapshot};
use super::financial_keys::{move_hot, use_cmd, use_rows, FOCUS, HOT};
use super::financial_menu::{copy, open_menu, use_menu, Item, MenuReq};
use super::financial_purchases::{bound, PurchaseModal};
use crate::shortcuts::{Cmd, NewKind, Row, Rows};
use crate::state::use_app;
use super::financial_receipts::{use_receipts, Gallery, ReceiptsOverlays, ReceiptsSection};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Pill, Spinner};
use crate::util::{storage_get, storage_set};

// ------------------------------------------------------------------ pure rules (unit-tested below)

/// The filters over the ledger (BMP-249-04), remembered per project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Filters {
    from: String,
    to: String,
    min: String,
    max: String,
    text: String,
}

fn filters_key(project: Uuid) -> String {
    format!("fin-ledger-{project}")
}

fn load_filters(project: Uuid) -> Filters {
    storage_get(&filters_key(project)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// The last source and category used for an income in a project (BMP-589-07).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct IncomeDefaults {
    source: String,
    category: String,
}

fn income_defaults_key(project: Uuid) -> String {
    format!("fin-income-defaults-{project}")
}

fn load_income_defaults(project: Uuid) -> IncomeDefaults {
    storage_get(&income_defaults_key(project)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Whether a group is shown: the date range and amount range on the group, and the text over its description,
/// counterparty and category. An undated group has no date to compare, so a date limit hides it.
fn led_visible(g: &LedgerGroup, f: &Filters) -> bool {
    let (from, to) = (parse_day(&f.from), parse_day(&f.to));
    let dated = match g.date {
        Some(d) => from.is_none_or(|x| d >= x) && to.is_none_or(|x| d <= x),
        None => from.is_none() && to.is_none(),
    };
    let q = f.text.trim().to_lowercase();
    let has = |t: &str| t.to_lowercase().contains(&q);
    let text = q.is_empty() || has(&g.description) || g.counterparty.as_deref().is_some_and(has) || g.category.as_deref().is_some_and(has);
    dated && text && bound(&f.min).is_none_or(|m| g.amount >= m) && bound(&f.max).is_none_or(|m| g.amount <= m)
}

/// One purchase is open at a time (BMP-249-02): choosing the open one closes it, another replaces it.
fn toggle_open(open: Option<Uuid>, id: Uuid) -> Option<Uuid> {
    if open == Some(id) {
        None
    } else {
        Some(id)
    }
}

/// The form's values for a stored income: the amount as the text the engine reads back unchanged.
fn income_form(r: &IncomeRow) -> IncomeInput {
    IncomeInput {
        date: r.date,
        amount: r.amount.as_ref().map(|a| a.text.clone()).unwrap_or_default(),
        source: r.source.clone().unwrap_or_default(),
        category: r.category.clone().unwrap_or_default(),
        notes: r.notes.clone().unwrap_or_default(),
        duplicate_ok: false,
    }
}

fn day_text(d: Option<chrono::NaiveDate>) -> String {
    d.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

// ------------------------------------------------------------------ the tab

#[derive(Clone, PartialEq)]
enum Dlg {
    NewIncome,
    Income(IncomeRow),
    Purchase { row: PurchaseRow, boq: Vec<BoqRow> },
    DeleteIncome(IncomeRow),
    DeletePurchase(PurchaseRow),
    Files(Vec<AttachmentRow>),
}

#[component]
pub(crate) fn LedgerTab(project: Uuid, edit: bool, approve: bool) -> Element {
    let ledger = use_resource(use_reactive!(|project| async move {
        let _ = EPOCH();
        api::get::<Ledger>(&format!("/financial/projects/{project}/ledger")).await.map_err(|e| e.message())
    }));
    let start = use_hook(|| load_filters(project));
    let mut typed = use_signal(|| start.clone());
    let mut applied = use_signal(|| start.clone());
    let mut ticket = use_signal(|| 0u32);
    let mut open = use_signal(|| None::<Uuid>);
    let mut dialog = use_signal(|| None::<Dlg>);
    let mut problem = use_signal(|| None::<String>);
    let app = use_app();
    // N then I opens the empty income form.
    use_cmd(|c| matches!(c, Cmd::New(NewKind::Income)), move |_| {
        if edit {
            dialog.set(Some(Dlg::NewIncome));
        }
    });
    // Typing waits 150 ms for a pause before the table is filtered and the choice is remembered (BMP-249-04).
    use_effect(move || {
        let now = typed();
        let n = *ticket.peek() + 1;
        ticket.set(n);
        spawn(async move {
            TimeoutFuture::new(150).await;
            if *ticket.peek() == n {
                applied.set(now);
            }
        });
    });
    use_effect(move || storage_set(&filters_key(project), &serde_json::to_string(&applied()).unwrap_or_default()));
    let Some(loaded) = ledger.read().clone() else {
        return rsx! { div { class: "card h-40 flex items-center justify-center", Spinner {} } };
    };
    let data = match loaded {
        Ok(l) => l,
        Err(e) => return rsx! { div { class: "card p-5", role: "alert", "{e}" } },
    };
    let f = applied();
    let shown: Vec<LedgerGroup> = data.groups.iter().filter(|g| led_visible(g, &f)).cloned().collect();
    let incomes = |pick: fn(&LedgerGroup) -> Option<&String>| {
        let mut v: Vec<String> = data.groups.iter().filter(|g| g.kind == LedgerGroupKind::Income).filter_map(|g| pick(g).cloned()).collect();
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    };
    let (sources, categories) = (incomes(|g| g.counterparty.as_ref()), incomes(|g| g.category.as_ref()));
    let mut suppliers: Vec<String> = data.groups.iter().filter(|g| g.kind == LedgerGroupKind::Purchase).filter_map(|g| g.counterparty.clone()).collect();
    suppliers.sort_by_key(|s| s.to_lowercase());
    suppliers.dedup();
    let s = data.summary;
    // A row's action first reads the record, so the form and the delete carry its current version.
    let edit_group = use_callback(move |g: LedgerGroup| {
        spawn(async move {
            problem.set(None);
            let next = match g.kind {
                LedgerGroupKind::Income => api::get::<IncomeRow>(&format!("/financial/incomes/{}", g.id)).await.map(Dlg::Income),
                LedgerGroupKind::Purchase => {
                    let row = api::get::<PurchaseRow>(&format!("/financial/purchases/{}", g.id)).await;
                    let boq = api::get::<Vec<BoqRow>>(&format!("/financial/projects/{project}/boq")).await.unwrap_or_default();
                    row.map(|row| Dlg::Purchase { row, boq })
                }
            };
            match next {
                Ok(d) => dialog.set(Some(d)),
                Err(e) => problem.set(Some(e.message())),
            }
        });
    });
    let delete_group = use_callback(move |g: LedgerGroup| {
        spawn(async move {
            problem.set(None);
            let next = match g.kind {
                LedgerGroupKind::Income => api::get::<IncomeRow>(&format!("/financial/incomes/{}", g.id)).await.map(Dlg::DeleteIncome),
                LedgerGroupKind::Purchase => api::get::<PurchaseRow>(&format!("/financial/purchases/{}", g.id)).await.map(Dlg::DeletePurchase),
            };
            match next {
                Ok(d) => dialog.set(Some(d)),
                Err(e) => problem.set(Some(e.message())),
            }
        });
    });
    let view_files = use_callback(move |g: LedgerGroup| {
        spawn(async move {
            problem.set(None);
            let files = match g.kind {
                LedgerGroupKind::Income => api::get::<IncomeRow>(&format!("/financial/incomes/{}", g.id)).await.map(|r| r.files),
                LedgerGroupKind::Purchase => api::get::<PurchaseRow>(&format!("/financial/purchases/{}", g.id)).await.map(|r| r.files),
            };
            match files {
                Ok(f) if !f.is_empty() => dialog.set(Some(Dlg::Files(f))),
                Ok(_) => {}
                Err(e) => problem.set(Some(e.message())),
            }
        });
    });
    // Row keys and the row menu (the highlighted row, its files, its edit, its delete).
    let ids: Vec<Uuid> = shown.iter().map(|g| g.id).collect();
    let key_rows = shown.clone();
    let on_cmd = use_callback(move |c: Cmd| {
        let Cmd::Row(r) = c else { return };
        let hot = (*HOT.peek()).and_then(|h| key_rows.iter().find(|g| g.id == h).cloned());
        match r {
            Row::Up | Row::Down | Row::Home | Row::End | Row::PageUp | Row::PageDown => {
                move_hot(&ids, r);
            }
            Row::Edit => {
                if let Some(g) = hot {
                    edit_group.call(g);
                }
            }
            Row::Toggle => {
                if let Some(g) = hot.filter(|g| g.files > 0) {
                    view_files.call(g);
                }
            }
            Row::Delete => {
                if let Some(g) = hot.filter(|g| approve && g.files == 0) {
                    delete_group.call(g);
                }
            }
            _ => {}
        }
    });
    use_rows(Rows::Ledger);
    use_cmd(|c| matches!(c, Cmd::Row(_)), move |c| on_cmd.call(c));
    let menu_rows = shown.clone();
    let on_menu = use_callback(move |req: MenuReq| {
        let Some(g) = menu_rows.iter().find(|g| g.id.to_string() == req.id).cloned() else { return };
        // A middle-click opens the files of a row that has them, else its form.
        if req.middle {
            if g.files > 0 {
                view_files.call(g);
            } else {
                edit_group.call(g);
            }
            return;
        }
        *HOT.write() = Some(g.id);
        let mut items = vec![];
        if g.files > 0 {
            let row = g.clone();
            items.push(Item::new("View files", move || view_files.call(row.clone())));
        }
        let row = g.clone();
        items.push(Item::new(if edit { "Edit" } else { "View" }, move || edit_group.call(row.clone())));
        // This row's own running balance, not the last one's (BMP-928-H09).
        let balance = g.balance.format();
        items.push(Item::new("Copy running balance", move || copy(app, balance.clone())));
        if approve && g.files == 0 {
            let row = g.clone();
            items.push(Item::danger("Delete", move || delete_group.call(row.clone())));
        }
        open_menu(&req, items);
    });
    use_menu("ledger", move |req| on_menu.call(req));
    // Quick search: nothing to show here beyond the tab itself.
    use_effect(move || {
        if FOCUS.read().as_ref().is_some_and(|f| f.tab == "Ledger") {
            *FOCUS.write() = None;
        }
    });
    let current = dialog();
    rsx! {
        div { class: "space-y-3", "data-testid": "fin-ledger",
            div { class: "grid grid-cols-2 lg:grid-cols-4 gap-3", "data-testid": "fin-led-summary",
                Stat { id: "income", label: "Total income", cents: s.income }
                Stat { id: "disbursed", label: "Disbursed", cents: s.disbursed }
                Stat { id: "pending", label: "Pending", cents: s.pending }
                div { class: "card p-4",
                    p { class: "eyebrow", "Cash balance" }
                    p { class: "text-lg font-semibold tabular-nums", "data-testid": "fin-led-sum-cash", "data-cents": "{s.cash.0}", "{s.cash.format()}" }
                    span { "data-testid": "fin-led-cash-badge", "data-sign": if s.cash.0 < 0 { "negative" } else { "positive" },
                        if s.cash.0 < 0 {
                            Pill { tone: Tone::Red, text: "Negative" }
                        } else {
                            Pill { tone: Tone::Green, text: "Positive" }
                        }
                    }
                }
            }
            div { class: "flex flex-wrap items-end gap-3 no-print", "data-testid": "fin-led-filters",
                div {
                    label { class: "label", r#for: "fin-led-text-input", "Search" }
                    input { id: "fin-led-text-input", r#type: "search", class: "field", "data-testid": "fin-led-text", "data-fin-search": "1", placeholder: "Description, counterparty or category", value: "{typed().text}", oninput: move |e| typed.write().text = e.value() }
                }
                div {
                    label { class: "label", r#for: "fin-led-from-input", "From" }
                    input { id: "fin-led-from-input", r#type: "date", class: "field", "data-testid": "fin-led-from", value: "{typed().from}", oninput: move |e| typed.write().from = e.value() }
                }
                div {
                    label { class: "label", r#for: "fin-led-to-input", "To" }
                    input { id: "fin-led-to-input", r#type: "date", class: "field", "data-testid": "fin-led-to", value: "{typed().to}", oninput: move |e| typed.write().to = e.value() }
                }
                div {
                    label { class: "label", r#for: "fin-led-min-input", "Amount from" }
                    input { id: "fin-led-min-input", class: "field w-32", "data-testid": "fin-led-min", inputmode: "decimal", value: "{typed().min}", oninput: move |e| typed.write().min = e.value() }
                }
                div {
                    label { class: "label", r#for: "fin-led-max-input", "Amount to" }
                    input { id: "fin-led-max-input", class: "field w-32", "data-testid": "fin-led-max", inputmode: "decimal", value: "{typed().max}", oninput: move |e| typed.write().max = e.value() }
                }
                span { class: "text-sm text-muted pb-2", "data-testid": "fin-led-shown", "data-shown": "{shown.len()}", "data-total": "{data.groups.len()}", "Showing {shown.len()} of {data.groups.len()}" }
                if edit {
                    button { class: "btn-primary sm:ml-auto", "data-testid": "fin-led-add-income", onclick: move |_| dialog.set(Some(Dlg::NewIncome)), "Add income" }
                }
            }
            if let Some(p) = problem() {
                p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-led-error", "{p}" }
            }
            if data.groups.is_empty() {
                div { class: "card p-6", "data-testid": "fin-led-empty",
                    EmptyState { icon: "layers", title: "The ledger is empty", body: "Incomes and purchases appear here, with a running balance." }
                    if edit {
                        div { class: "flex justify-center",
                            button { class: "btn-secondary", "data-testid": "fin-led-empty-add", onclick: move |_| dialog.set(Some(Dlg::NewIncome)), "Add income" }
                        }
                    }
                }
            } else {
                div { class: "card overflow-x-auto",
                    table { class: "w-full min-w-[60rem] text-sm text-left", "data-testid": "fin-led-table",
                        thead {
                            tr { class: "text-muted",
                                th { class: "py-2 px-3 font-medium", "Date" }
                                th { class: "py-2 px-3 font-medium", "Description" }
                                th { class: "py-2 px-3 font-medium", "Counterparty" }
                                th { class: "py-2 px-3 font-medium", "Category" }
                                th { class: "py-2 px-3 font-medium", "Amount" }
                                th { class: "py-2 px-3 font-medium", "Paid" }
                                th { class: "py-2 px-3 font-medium", "Balance" }
                                th { class: "py-2 px-3 font-medium", "" }
                            }
                        }
                        tbody {
                            if shown.is_empty() {
                                tr { td { colspan: "8", class: "py-4 px-3 text-muted", "data-testid": "fin-led-none", "No entries match these filters." } }
                            }
                            for g in shown.iter() {
                                LedgerRow {
                                    key: "{g.id}",
                                    g: g.clone(),
                                    open: open() == Some(g.id),
                                    edit: edit,
                                    approve: approve,
                                    on_toggle: move |id| open.set(toggle_open(open(), id)),
                                    on_edit: edit_group,
                                    on_delete: delete_group,
                                    on_files: view_files,
                                }
                            }
                        }
                    }
                }
            }
            match current {
                Some(Dlg::NewIncome) => rsx! { IncomeModal { project: project, row: None, sources: sources, categories: categories, edit: edit, approve: approve, on_close: move |_| dialog.set(None) } },
                Some(Dlg::Income(r)) => rsx! { IncomeModal { project: project, row: Some(r), sources: sources, categories: categories, edit: edit, approve: approve, on_close: move |_| dialog.set(None) } },
                Some(Dlg::Purchase { row, boq }) => rsx! {
                    PurchaseModal {
                        project: project,
                        row: Some(row),
                        stage: None,
                        notice: None,
                        boq: boq,
                        suppliers: suppliers,
                        edit: edit,
                        approve: approve,
                        on_close: move |_| dialog.set(None),
                        on_delete: move |r| dialog.set(Some(Dlg::DeletePurchase(r))),
                    }
                },
                Some(Dlg::DeleteIncome(r)) => rsx! {
                    DeleteDialog {
                        title: "Delete this income?",
                        path: format!("/financial/incomes/{}/delete", r.id),
                        version: r.version,
                        undo_label: format!("income {}", r.amount.as_ref().map(|a| a.text.clone()).unwrap_or_default()),
                        record: r.id,
                        on_done: move |gone: bool| {
                            dialog.set(None);
                            if gone {
                                refresh();
                            }
                        },
                    }
                },
                Some(Dlg::DeletePurchase(r)) => rsx! {
                    DeleteDialog {
                        title: format!("Delete \u{201c}{}\u{201d}?", r.item_name),
                        path: format!("/financial/projects/{project}/purchases/delete"),
                        version: r.version,
                        items: vec![VersionedId { id: r.id, version: r.version }],
                        undo_label: r.item_name.clone(),
                        on_done: move |gone: bool| {
                            dialog.set(None);
                            if gone {
                                refresh();
                            }
                        },
                    }
                },
                Some(Dlg::Files(files)) => rsx! { Gallery { files: files, start: 0, on_close: move |_| dialog.set(None) } },
                None => rsx! {},
            }
        }
    }
}

#[component]
fn Stat(id: &'static str, label: &'static str, cents: Cents) -> Element {
    rsx! {
        div { class: "card p-4",
            p { class: "eyebrow", "{label}" }
            p { class: "text-lg font-semibold tabular-nums", "data-testid": "fin-led-sum-{id}", "data-cents": "{cents.0}", "{cents.format()}" }
        }
    }
}

#[component]
fn LedgerRow(g: LedgerGroup, open: bool, edit: bool, approve: bool, on_toggle: EventHandler<Uuid>, on_edit: EventHandler<LedgerGroup>, on_delete: EventHandler<LedgerGroup>, on_files: EventHandler<LedgerGroup>) -> Element {
    let income = g.kind == LedgerGroupKind::Income;
    let kind = if income { "income" } else { "purchase" };
    let id = g.id;
    let (for_edit, for_delete, for_files) = (g.clone(), g.clone(), g.clone());
    let expandable = !income && !g.children.is_empty();
    let date_text = if g.date.is_some() { date(g.date) } else { "Undated".to_string() };
    rsx! {
        tr { class: if HOT() == Some(id) { "align-top border-t border-line bg-accent-soft" } else { "align-top border-t border-line" }, "data-testid": "fin-led-row", "data-kind": "{kind}", "data-id": "{id}", "data-open": "{open}", "data-menu": "ledger", "aria-selected": "{HOT() == Some(id)}",
            td { class: "py-2 px-3 whitespace-nowrap", "data-testid": "fin-led-date", "{date_text}" }
            td { class: "py-2 px-3",
                div { class: "flex flex-wrap items-center gap-2",
                    if expandable {
                        button { class: "font-medium text-left hover:underline", "data-testid": "fin-led-expand", "aria-expanded": "{open}", onclick: move |_| on_toggle.call(id), "{g.description}" }
                    } else {
                        span { class: "font-medium", "data-testid": "fin-led-description", "{g.description}" }
                    }
                    if income {
                        span { class: "pill bg-tag-green-bg text-tag-green-text", "Income" }
                    }
                    if g.files > 0 {
                        span { class: "hint", "data-testid": "fin-led-file-count", "{g.files} files" }
                    }
                }
            }
            td { class: "py-2 px-3", "data-testid": "fin-led-counterparty", "{g.counterparty.clone().unwrap_or_default()}" }
            td { class: "py-2 px-3", "data-testid": "fin-led-category", "{g.category.clone().unwrap_or_default()}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-led-amount", "data-cents": "{g.amount.0}", "{g.amount.format()}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-led-paid", "data-cents": "{g.paid.0}",
                if income { "\u{2014}" } else { "{g.paid.format()}" }
            }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-led-balance", "data-cents": "{g.balance.0}", "{g.balance.format()}" }
            td { class: "py-2 px-3",
                div { class: "flex flex-wrap justify-end gap-1",
                    if g.files > 0 {
                        button { class: "btn-ghost text-xs", "data-testid": "fin-led-files", onclick: move |_| on_files.call(for_files.clone()), "View files" }
                    }
                    button { class: "btn-ghost text-xs", "data-testid": "fin-led-edit", onclick: move |_| on_edit.call(for_edit.clone()), if edit { "Edit" } else { "View" } }
                    if approve && g.files == 0 {
                        button { class: "btn-danger text-xs", "data-testid": "fin-led-delete", onclick: move |_| on_delete.call(for_delete.clone()), "Delete" }
                    }
                }
            }
        }
        if open {
            for c in g.children.iter() {
                ChildRow { key: "{c.id}", c: c.clone() }
            }
        }
    }
}

#[component]
fn ChildRow(c: LedgerChild) -> Element {
    let date_text = if c.date.is_some() { date(c.date) } else { "Undated".to_string() };
    rsx! {
        tr { class: "align-top border-t border-line bg-hover", "data-testid": "fin-led-child", "data-id": "{c.id}", "data-kind": "{serde_json::to_value(c.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()}",
            td { class: "py-2 px-3 whitespace-nowrap", "data-testid": "fin-led-child-date", "{date_text}" }
            td { class: "py-2 px-3 pl-8", colspan: "3", "{c.label}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-led-child-amount", "data-cents": "{c.amount.0}", "{c.amount.format()}" }
            td { class: "py-2 px-3" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-led-child-balance", "data-cents": "{c.balance.0}", "{c.balance.format()}" }
            td { class: "py-2 px-3" }
        }
    }
}

// ------------------------------------------------------------------ the income form

#[component]
fn IncField(id: &'static str, label: &'static str, errs: Signal<FieldErrors>, key_name: &'static str, children: Element) -> Element {
    rsx! {
        div {
            label { class: "label", r#for: "fin-inc-{id}-input", "{label}" }
            {children}
            if let Some(w) = word_for(errs, key_name) {
                p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-inc-error-{id}", "{w}" }
            }
        }
    }
}

/// An income: new (`row` is `None`) or an existing one. Viewers get the same form with nothing to change.
#[component]
pub(crate) fn IncomeModal(project: Uuid, row: Option<IncomeRow>, sources: Vec<String>, categories: Vec<String>, edit: bool, approve: bool, on_close: EventHandler<()>) -> Element {
    let mut target = use_signal(|| row.as_ref().map(|r| (r.id, r.version)));
    let imported = row.as_ref().is_some_and(|r| r.origin == "import");
    let start = match &row {
        Some(r) => income_form(r),
        None => {
            let d = load_income_defaults(project);
            IncomeInput { date: Some(manila_today(Utc::now())), amount: String::new(), source: d.source, category: d.category, notes: String::new(), duplicate_ok: false }
        }
    };
    let mut when = use_signal(|| day_text(start.date));
    let mut amount = use_signal(|| start.amount.clone());
    let mut source = use_signal(|| start.source.clone());
    let mut category = use_signal(|| start.category.clone());
    let mut notes = use_signal(|| start.notes.clone());
    let receipts = use_receipts("income", row.as_ref().map(|r| r.id), row.as_ref().map(|r| r.files.clone()).unwrap_or_default());
    let mut errs = use_signal(FieldErrors::new);
    let mut form_error = use_signal(|| None::<String>);
    let mut duplicate = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut key = use_signal(api::new_request_key);
    let input = move || IncomeInput { date: parse_day(&when()), amount: amount(), source: source(), category: category(), notes: notes(), duplicate_ok: false };
    // Words already shown clear as the field is fixed; a field's first words come on blur or on save.
    use_effect(move || {
        let full = validate_income(&input()).err().unwrap_or_default();
        let mut shown = errs.peek().clone();
        let keys: Vec<String> = shown.keys().cloned().collect();
        keys.iter().for_each(|k| settle(&mut shown, &full, k));
        if shown != *errs.peek() {
            errs.set(shown);
        }
    });
    let mut check = move |field: &str| {
        let all = validate_income(&input()).err().unwrap_or_default();
        let mut shown = errs();
        settle(&mut shown, &all, field);
        errs.set(shown);
    };
    let reading = validate_income(&input()).ok().map(|v| v.amount);
    let send = use_callback(move |ok: bool| {
        let mut form = input();
        form.duplicate_ok = ok;
        if let Err(bad) = validate_income(&form) {
            errs.set(bad);
            form_error.set(None);
            return;
        }
        errs.set(FieldErrors::new());
        form_error.set(None);
        duplicate.set(None);
        busy.set(true);
        spawn(async move {
            let current = target();
            let remembered = IncomeDefaults { source: form.source.trim().to_string(), category: form.category.trim().to_string() };
            let result = match current {
                Some((id, version)) => api::put::<IncomeUpdate, IncomeRow>(&format!("/financial/incomes/{id}"), &IncomeUpdate { version, income: form }).await,
                None => {
                    let body = serde_json::to_value(&form).unwrap_or(Value::Null);
                    api::send_keyed("POST", &format!("/financial/projects/{project}/incomes"), Some(&body), Some(&key()))
                        .await
                        .and_then(|t| serde_json::from_str::<IncomeRow>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into())))
                }
            };
            match result {
                Ok(saved) => {
                    storage_set(&income_defaults_key(project), &serde_json::to_string(&remembered).unwrap_or_default());
                    // From here the form is on the saved record, so a picture the server refuses can be fixed and saved again.
                    target.set(Some((saved.id, saved.version)));
                    let mut owner = receipts.owner;
                    owner.set(Some(saved.id));
                    refresh();
                    receipts.flush().await;
                    busy.set(false);
                    if receipts.has_refused() {
                        form_error.set(Some("The income is saved, but a picture could not be attached. Fix it below, or close this form.".into()));
                    } else {
                        on_close.call(());
                    }
                }
                // A create has no version, so its only 409 is the duplicate warning (D-84).
                Err(api::ApiFail::Server(409, words)) if current.is_none() && !ok => {
                    busy.set(false);
                    duplicate.set(Some(words));
                }
                Err(e) => {
                    busy.set(false);
                    if matches!(e, api::ApiFail::Server(..)) {
                        key.set(api::new_request_key());
                    }
                    form_error.set(Some(e.message()));
                }
            }
        });
    });
    let title = if row.is_some() { "Income" } else { "Add income" };
    let changed = use_snapshot((when(), amount(), source(), category(), notes()));
    let guard = use_guard(edit && (changed || receipts.has_waiting()), on_close);
    rsx! {
        Modal { title: title, wide: true, on_close: move |_| guard.request.call(()),
            div { class: "space-y-4", "data-testid": "fin-inc-form",
                if imported {
                    span { "data-testid": "fin-inc-imported", Pill { tone: Tone::Blue, text: "Imported" } }
                }
                fieldset { class: "space-y-4 min-w-0", disabled: !edit,
                    div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                        IncField { id: "date", label: "Date", errs: errs, key_name: "date",
                            input { id: "fin-inc-date-input", r#type: "date", class: "field w-full", "data-testid": "fin-inc-date", value: "{when}", oninput: move |e| when.set(e.value()), onblur: move |_| check("date") }
                        }
                        IncField { id: "amount", label: "Amount", errs: errs, key_name: "amount",
                            input { id: "fin-inc-amount-input", class: "field w-full", "data-testid": "fin-inc-amount", inputmode: "decimal", value: "{amount}", oninput: move |e| amount.set(e.value()), onblur: move |_| check("amount") }
                        }
                        IncField { id: "source", label: "Source", errs: errs, key_name: "source",
                            input { id: "fin-inc-source-input", class: "field w-full", "data-testid": "fin-inc-source", list: "fin-inc-sources", autocomplete: "off", value: "{source}", oninput: move |e| source.set(e.value()), onblur: move |_| check("source") }
                            datalist { id: "fin-inc-sources",
                                for s in sources.iter() {
                                    option { key: "{s}", value: "{s}" }
                                }
                            }
                        }
                        IncField { id: "category", label: "Category", errs: errs, key_name: "category",
                            input { id: "fin-inc-category-input", class: "field w-full", "data-testid": "fin-inc-category", list: "fin-inc-categories", autocomplete: "off", value: "{category}", oninput: move |e| category.set(e.value()), onblur: move |_| check("category") }
                            datalist { id: "fin-inc-categories",
                                for c in categories.iter() {
                                    option { key: "{c}", value: "{c}" }
                                }
                            }
                        }
                    }
                    IncField { id: "notes", label: "Notes", errs: errs, key_name: "notes",
                        textarea { id: "fin-inc-notes-input", class: "field w-full", rows: "2", "data-testid": "fin-inc-notes", value: "{notes}", oninput: move |e| notes.set(e.value()), onblur: move |_| check("notes") }
                    }
                }
                div { class: "border border-line rounded-md p-3 text-sm", "data-testid": "fin-inc-live",
                    match reading {
                        Some(c) => rsx! { p { "Amount read as " span { class: "tabular-nums font-medium", "data-testid": "fin-inc-live-amount", "data-cents": "{c.0}", "{c.format()}" } } },
                        None => rsx! { p { class: "text-muted", "data-testid": "fin-inc-live-none", "The amount appears once the form is filled in correctly." } },
                    }
                }
                ReceiptsSection { r: receipts, edit: edit, approve: approve }
                if let Some(p) = form_error() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-inc-form-error", "{p}" }
                }
                div { class: "flex flex-wrap justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "fin-inc-cancel", onclick: move |_| guard.request.call(()), if edit { "Cancel" } else { "Close" } }
                    if edit {
                        button { class: "btn-primary", "data-testid": "fin-inc-save", disabled: busy(), onclick: move |_| send.call(false), "Save" }
                    }
                }
            }
        }
        ReceiptsOverlays { r: receipts }
        if let Some(words) = duplicate() {
            Modal { title: "This looks like an income already there", on_close: move |_| duplicate.set(None),
                div { class: "space-y-3", "data-testid": "fin-inc-dup", "data-fin-confirm": "1",
                    p { class: "text-sm", "data-testid": "fin-inc-dup-words", "{words}" }
                    div { class: "flex justify-end gap-2",
                        button { class: "btn-secondary", "data-testid": "fin-inc-dup-back", onclick: move |_| duplicate.set(None), "Go back" }
                        button { class: "btn-primary", "data-testid": "fin-inc-dup-save", disabled: busy(), onclick: move |_| send.call(true), "Save anyway" }
                    }
                }
            }
        }
        {guard.dialog()}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use shared::financial::Amount;

    fn day(d: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, 3, d)
    }

    fn group(date: Option<NaiveDate>, amount: i64, description: &str, who: Option<&str>, category: Option<&str>, balance: i64) -> LedgerGroup {
        LedgerGroup {
            kind: LedgerGroupKind::Purchase,
            id: Uuid::from_u128(u128::from(amount.unsigned_abs())),
            date,
            amount: Cents(amount),
            paid: Cents(0),
            description: description.into(),
            counterparty: who.map(str::to_string),
            category: category.map(str::to_string),
            files: 0,
            balance: Cents(balance),
            children: vec![],
        }
    }

    fn f(from: &str, to: &str, min: &str, max: &str, text: &str) -> Filters {
        Filters { from: from.into(), to: to.into(), min: min.into(), max: max.into(), text: text.into() }
    }

    #[test]
    fn the_date_range_is_inclusive_and_hides_undated_groups() {
        let g = group(day(10), 100_000, "Cement", None, None, 0);
        assert!(led_visible(&g, &Filters::default()));
        assert!(led_visible(&g, &f("2026-03-10", "2026-03-10", "", "", "")), "both ends are inclusive");
        assert!(!led_visible(&g, &f("2026-03-11", "", "", "", "")));
        assert!(!led_visible(&g, &f("", "2026-03-09", "", "", "")));
        let undated = group(None, 100_000, "Cement", None, None, 0);
        assert!(led_visible(&undated, &Filters::default()), "no date limit shows it");
        assert!(!led_visible(&undated, &f("2026-03-01", "", "", "", "")), "an undated group has no date to compare");
        assert!(led_visible(&g, &f("not a date", "", "", "", "")), "an unreadable date is no limit");
    }

    #[test]
    fn the_amount_range_reads_the_groups_amount() {
        let g = group(day(1), 150_000, "Cement", None, None, 0);
        assert!(led_visible(&g, &f("", "", "1,500", "1500.00", "")), "inclusive");
        assert!(!led_visible(&g, &f("", "", "1,500.01", "", "")));
        assert!(!led_visible(&g, &f("", "", "", "1,499.99", "")));
        assert!(led_visible(&g, &f("", "", "x", "", "")), "an unreadable box is no limit");
    }

    #[test]
    fn the_text_searches_the_description_the_counterparty_and_the_category() {
        let g = group(day(1), 100, "Cement bags", Some("Holcim Depot"), Some("Materials"), 0);
        assert!(led_visible(&g, &f("", "", "", "", "  CEMENT ")), "description, any case, trimmed");
        assert!(led_visible(&g, &f("", "", "", "", "holcim")), "counterparty");
        assert!(led_visible(&g, &f("", "", "", "", "materi")), "category");
        assert!(!led_visible(&g, &f("", "", "", "", "rebar")));
        assert!(!led_visible(&group(day(1), 100, "Sand", None, None, 0), &f("", "", "", "", "holcim")), "a missing counterparty never matches");
    }

    #[test]
    fn filtering_hides_rows_but_never_changes_a_balance() {
        let all = vec![group(day(1), 500_000, "Deposit", Some("Client"), None, 500_000), group(day(2), 120_000, "Rebar", Some("Steel Co"), None, 380_000), group(day(3), 80_000, "Sand", Some("Quarry"), None, 300_000)];
        let shown: Vec<&LedgerGroup> = all.iter().filter(|g| led_visible(g, &f("", "", "", "", "sand"))).collect();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].balance, Cents(300_000), "the balance is the server's, whatever else is hidden");
        assert_eq!(all.iter().map(|g| g.balance.0).collect::<Vec<_>>(), vec![500_000, 380_000, 300_000]);
    }

    #[test]
    fn one_purchase_is_open_at_a_time() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(toggle_open(None, a), Some(a), "opens");
        assert_eq!(toggle_open(Some(a), b), Some(b), "another replaces it");
        assert_eq!(toggle_open(Some(b), b), None, "the open one closes");
    }

    #[test]
    fn remembered_filters_and_income_defaults_use_their_keys_and_survive_missing_fields() {
        assert_eq!(filters_key(Uuid::nil()), "fin-ledger-00000000-0000-0000-0000-000000000000");
        assert_eq!(income_defaults_key(Uuid::nil()), "fin-income-defaults-00000000-0000-0000-0000-000000000000");
        let p: Filters = serde_json::from_str(r#"{"text":"sand","min":"10"}"#).unwrap();
        assert_eq!((p.text.as_str(), p.min.as_str(), p.from.as_str(), p.max.as_str()), ("sand", "10", "", ""));
        assert_eq!(serde_json::from_str::<Filters>("{}").unwrap(), Filters::default());
        let d: IncomeDefaults = serde_json::from_str(r#"{"source":"Client"}"#).unwrap();
        assert_eq!((d.source.as_str(), d.category.as_str()), ("Client", ""));
        let kept = IncomeDefaults { source: "Client".into(), category: "Down payment".into() };
        assert_eq!(serde_json::from_str::<IncomeDefaults>(&serde_json::to_string(&kept).unwrap()).unwrap(), kept);
    }

    #[test]
    fn a_stored_income_round_trips_into_a_valid_form() {
        let row = IncomeRow {
            id: Uuid::from_u128(1),
            origin: "native".into(),
            version: 2,
            project_id: Uuid::nil(),
            date: day(5),
            amount: Some(Amount::from(Cents(123_456))),
            source: Some("Client".into()),
            category: Some("Down payment".into()),
            notes: None,
            files: vec![],
            created_at: Utc::now(),
        };
        let form = income_form(&row);
        let v = validate_income(&form).expect("what the row sends back is valid");
        assert_eq!((v.amount, v.source.as_str(), v.category.as_str(), v.notes.as_str()), (Cents(123_456), "Client", "Down payment", ""));
        assert_eq!(form.date, day(5));
        let gap = IncomeRow { amount: None, date: None, ..row };
        let errs = validate_income(&income_form(&gap)).unwrap_err();
        assert!(errs.contains_key("amount") && errs.contains_key("date"), "an imported gap keeps the engine's words until it is completed");
    }
}

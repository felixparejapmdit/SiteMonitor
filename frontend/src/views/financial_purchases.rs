//! The Purchases tab of a Financial project (Phase 15B): the board, the table, the form and the bulk actions.
//! Every figure and every refusal comes from the server (`PurchaseRow`, `PurchaseBoard`); the page only previews
//! what the shared engine would say while a form is open (`live`) and shows the server's words as they come.

use std::collections::HashSet;

use chrono::{NaiveDate, Utc};
use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared::financial::{
    validate_purchase, Amount, PurchaseLinks, BatchInput, BoqRow, BulkStageRequest, ChargeInput, FieldErrors, PurchaseBoard, PurchaseInput, PurchaseRow, PurchaseUpdate,
    StageRequest, VersionedId,
};
use shared::money::{auto_stage, stage_gate, Cents, Stage};
use shared::residential::manila_today;
use shared::Tone;
use uuid::Uuid;

use super::financial::{date, parse_day, refresh, settle, word_for, DeleteDialog, Fig, EPOCH};
use super::financial_guard::{use_guard, use_snapshot};
use super::financial_keys::{move_hot, scroll_to, use_cmd, use_rows, FOCUS, HOT};
use super::financial_menu::{copy, open_menu, use_menu, Item, MenuReq};
use super::financial_receipts::{use_receipts, Gallery, ReceiptsOverlays, ReceiptsSection, VIEWING};
use crate::shortcuts::{Cmd, NewKind, Row, Rows};
use crate::state::{use_app, AppState};
use super::workforce_extra::Segmented;
use crate::{api, Route};
use crate::components::ui::{EmptyState, Modal, Pill, Spinner};
use crate::util::{storage_get, storage_set};

// ------------------------------------------------------------------ pure rules (unit-tested below)

/// What is remembered per project (BMP-265-04, 589-06): the view, the search, the sort and the amount range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    view: String,
    search: String,
    sort: String,
    desc: bool,
    min: String,
    max: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { view: "Board".into(), search: String::new(), sort: "date".into(), desc: false, min: String::new(), max: String::new() }
    }
}

fn prefs_key(project: Uuid) -> String {
    format!("fin-purchases-{project}")
}

fn load_prefs(project: Uuid) -> Prefs {
    storage_get(&prefs_key(project)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// The last supplier and stage used in a project (BMP-265-14, 589-07).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Defaults {
    pub supplier: String,
    pub stage: Option<Stage>,
}

pub(crate) fn defaults_key(project: Uuid) -> String {
    format!("fin-purchase-defaults-{project}")
}

pub(crate) fn load_defaults(project: Uuid) -> Defaults {
    storage_get(&defaults_key(project)).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Remembers the last supplier and stage of a project, as the Purchases form and the encoder both do.
pub(crate) fn remember(project: Uuid, supplier: &str, stage: Stage) {
    let d = Defaults { supplier: supplier.trim().to_string(), stage: Some(stage) };
    storage_set(&defaults_key(project), &serde_json::to_string(&d).unwrap_or_default());
}

pub(crate) fn stage_label(s: Stage) -> &'static str {
    match s {
        Stage::Quote => "Quote",
        Stage::Deposit => "Deposit",
        Stage::Delivered => "Delivered",
        Stage::Paid => "Paid",
    }
}

fn stage_tone(s: Option<Stage>) -> Tone {
    match s {
        Some(Stage::Deposit) => Tone::Amber,
        Some(Stage::Delivered) => Tone::Blue,
        Some(Stage::Paid) => Tone::Green,
        _ => Tone::Gray,
    }
}

/// An amount-range box: blank or unreadable means no limit on that side.
pub(crate) fn bound(text: &str) -> Option<Cents> {
    Cents::parse_input(text).ok()
}

/// Search on item and supplier, and the amount range on the effective price (BMP-265-03, 589-06).
fn pur_visible(r: &PurchaseRow, query: &str, min: Option<Cents>, max: Option<Cents>) -> bool {
    let q = query.trim().to_lowercase();
    let hit = q.is_empty() || r.item_name.to_lowercase().contains(&q) || r.supplier.as_deref().unwrap_or_default().to_lowercase().contains(&q);
    hit && min.is_none_or(|m| r.effective >= m) && max.is_none_or(|m| r.effective <= m)
}

/// Sorts by `item`, `price`, `supplier`, `stage` (pipeline order) or `date` (BMP-265-02). A stable sort keeps the server's order for ties.
fn pur_sort(rows: &mut [PurchaseRow], key: &str, desc: bool) {
    let lower = |s: &str| s.to_lowercase();
    rows.sort_by(|a, b| {
        let order = match key {
            "item" => lower(&a.item_name).cmp(&lower(&b.item_name)),
            // The stored price, as BMP's "Actual Price" column; the amount range reads the effective price.
            "price" => a.actual.as_ref().map(|x| x.cents).cmp(&b.actual.as_ref().map(|x| x.cents)),
            "supplier" => lower(a.supplier.as_deref().unwrap_or_default()).cmp(&lower(b.supplier.as_deref().unwrap_or_default())),
            "stage" => a.stage.map(Stage::rank).cmp(&b.stage.map(Stage::rank)),
            _ => a.delivery_date.cmp(&b.delivery_date),
        };
        if desc {
            order.reverse()
        } else {
            order
        }
    });
}

/// Shift-click: every row from the anchor to the clicked one, in the order shown. An anchor that is no longer shown gives the click alone.
fn range_between(order: &[Uuid], anchor: Uuid, to: Uuid) -> Vec<Uuid> {
    match (order.iter().position(|i| *i == anchor), order.iter().position(|i| *i == to)) {
        (Some(a), Some(b)) => order[a.min(b)..=a.max(b)].to_vec(),
        _ => vec![to],
    }
}

/// Moving to an earlier stage than the stored one needs a reason (D-81); a purchase with no stage has no "back".
fn is_back(stored: Option<Stage>, chosen: Stage) -> bool {
    stored.is_some_and(|s| chosen.rank() < s.rank())
}

/// What a save would do, from the shared engine: the figures and the stage it lands on (D-81).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Live {
    pub effective: Cents,
    pub paid: Cents,
    pub balance: Cents,
    pub stage: Stage,
    pub gate: Option<&'static str>,
}

pub(crate) fn live(i: &PurchaseInput) -> Option<Live> {
    let v = validate_purchase(i).ok()?;
    let m = v.money();
    let (effective, paid) = (m.effective_price().ok()?, m.paid().ok()?);
    let received: Vec<bool> = v.batches.iter().map(|b| b.received).collect();
    let stage = auto_stage(v.stage, v.down, &received);
    Some(Live { effective, paid, balance: effective.checked_sub(paid).ok()?.at_least_zero(), stage, gate: stage_gate(stage, effective, v.down, v.full) })
}

pub(crate) fn day_text(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

fn charges_sum(r: &PurchaseRow) -> Cents {
    Cents(r.charges.iter().map(|c| c.amount.cents).sum())
}

// ------------------------------------------------------------------ CSV export (Phase 16C; D-91)

const CSV_HEADER: [&str; 14] = [
    "Item", "Supplier", "Stage", "Delivery date", "Price", "Discount", "Effective price", "Down payment", "Full payment", "Paid charges", "Paid", "Balance", "BOQ items", "Files",
];

/// Whole pesos and centavos as a plain decimal: `1500.00`, no symbol, no grouping.
fn plain(c: Cents) -> String {
    format!("{}{}.{:02}", if c.0 < 0 { "-" } else { "" }, c.0.unsigned_abs() / 100, c.0.unsigned_abs() % 100)
}

/// One CSV cell: a spreadsheet would run a text that starts with `=`, `+`, `-`, `@`, a tab or a carriage return as a formula,
/// so such a text gets a leading `'`; then RFC 4180 quoting for commas, quotes and line breaks.
fn csv_cell(text: &str) -> String {
    let guarded = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_string() };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// The selected purchases as CSV text: a UTF-8 byte order mark (so Excel reads it as UTF-8), the header, one line each, CRLF between lines.
/// Every figure is the row's own (the engine's) or the engine's split of what was paid; nothing is added up here.
pub(crate) fn purchases_csv(rows: &[&PurchaseRow], boq: &[BoqRow]) -> String {
    let money = |a: Option<Cents>| a.map(plain).unwrap_or_default();
    let mut out = String::from("\u{feff}");
    out.push_str(&CSV_HEADER.join(","));
    for r in rows {
        let pay = r.money().payment().ok();
        let names: Vec<&str> = r.boq_items.iter().filter_map(|id| boq.iter().find(|b| b.id == *id)).map(|b| b.name.as_str()).collect();
        let files: Vec<&str> = r.files.iter().map(|f| f.file_name.as_str()).collect();
        let cells = [
            r.item_name.clone(),
            r.supplier.clone().unwrap_or_default(),
            r.stage.map(|s| stage_label(s).to_string()).unwrap_or_default(),
            day_text(r.delivery_date),
            money(r.actual.as_ref().map(|a| Cents(a.cents))),
            money(r.discount.as_ref().map(|a| Cents(a.cents))),
            plain(r.effective),
            money(pay.map(|p| p.down)),
            money(pay.map(|p| p.full_excl_charges)),
            money(pay.map(|p| p.paid_charges)),
            plain(r.paid),
            plain(r.balance),
            names.join("; "),
            files.join("; "),
        ];
        out.push_str("\r\n");
        out.push_str(&cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
    }
    out
}

/// `<project>-purchases-<day>.csv`, with anything a file name can't hold turned into a dash.
pub(crate) fn csv_file_name(project: &str, day: NaiveDate) -> String {
    let name: String = project.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let name = name.trim();
    format!("{}-purchases-{}.csv", if name.is_empty() { "project" } else { name }, day_text(Some(day)))
}

/// Downloads `text` as `name` through a Blob link that is released as soon as the click has been handled (L-3).
pub(crate) async fn download_text(name: &str, text: &str) {
    let ev = document::eval(
        "const [name, text] = await dioxus.recv();
const url = URL.createObjectURL(new Blob([text], { type: 'text/csv;charset=utf-8' }));
const a = document.createElement('a');
a.href = url; a.download = name; a.style.display = 'none';
document.body.appendChild(a); a.click(); a.remove();
setTimeout(() => URL.revokeObjectURL(url), 0);",
    );
    let _ = ev.send((name.to_string(), text.to_string()));
}

// ------------------------------------------------------------------ the tab

#[derive(Clone, PartialEq)]
enum Dlg {
    New,
    Edit { row: PurchaseRow, stage: Option<Stage>, notice: Option<String> },
    Delete(PurchaseRow),
}

#[component]
pub(crate) fn PurchasesTab(project: Uuid, #[props(default)] project_name: String, edit: bool, approve: bool) -> Element {
    let board = use_resource(use_reactive!(|project| async move {
        let _ = EPOCH();
        api::get::<PurchaseBoard>(&format!("/financial/projects/{project}/purchases")).await.map_err(|e| e.message())
    }));
    let boq = use_resource(use_reactive!(|project| async move {
        let _ = EPOCH();
        api::get::<Vec<BoqRow>>(&format!("/financial/projects/{project}/boq")).await.unwrap_or_default()
    }));
    let app = use_app();
    let start = use_hook(|| load_prefs(project));
    let mut view = use_signal(|| if start.view == "Table" { "Table" } else { "Board" });
    let mut prefs = use_signal(|| start.clone());
    let mut dialog = use_signal(|| None::<Dlg>);
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    // N then P opens the empty form; G then U shows the table.
    use_cmd(|c| matches!(c, Cmd::New(NewKind::Purchase) | Cmd::PurchasesTable), move |c| match c {
        Cmd::New(_) if edit => dialog.set(Some(Dlg::New)),
        Cmd::PurchasesTable => view.set("Table"),
        _ => {}
    });
    // Quick search sent us here: show the table, highlight the row or filter by the supplier.
    use_effect(move || {
        let Some(f) = FOCUS.read().clone() else { return };
        if f.project != project || f.tab != "Purchases" {
            return;
        }
        view.set("Table");
        if let Some(s) = f.supplier {
            prefs.write().search = s;
        }
        if let Some(id) = f.row {
            *HOT.write() = Some(id);
            spawn(async move {
                TimeoutFuture::new(400).await;
                scroll_to(id);
            });
        }
        *FOCUS.write() = None;
    });
    use_effect(move || {
        let saved = Prefs { view: view().into(), ..prefs() };
        storage_set(&prefs_key(project), &serde_json::to_string(&saved).unwrap_or_default());
    });
    // The rows arrive after every write, so the actions wait for them: a second move would send a stale version.
    use_effect(move || {
        let _ = board.read();
        busy.set(false);
    });
    // Moves one stage forward, or opens the form with the gate's words when the server would refuse (BMP-258-04).
    let advance = use_callback(move |row: PurchaseRow| {
        let Some(next) = row.next_stage else { return };
        if let Some(words) = row.gate.clone() {
            dialog.set(Some(Dlg::Edit { row, stage: Some(next), notice: Some(words) }));
            return;
        }
        spawn(async move {
            busy.set(true);
            problem.set(None);
            let req = StageRequest { version: row.version, stage: next, reason: String::new() };
            if let Err(e) = api::post::<StageRequest, PurchaseRow>(&format!("/financial/purchases/{}/stage", row.id), &req).await {
                problem.set(Some(e.message()));
            }
            refresh();
        });
    });
    let open = use_callback(move |row: PurchaseRow| dialog.set(Some(Dlg::Edit { row, stage: None, notice: None })));
    let remove = use_callback(move |row: PurchaseRow| dialog.set(Some(Dlg::Delete(row))));
    // A card on the board answers to the same menu as a table row.
    use_menu("card", move |req| {
        let Some(Ok(b)) = board.read().clone() else { return };
        let Some(r) = b.purchases.into_iter().find(|r| r.id.to_string() == req.id) else { return };
        if req.middle {
            open.call(r);
            return;
        }
        *HOT.write() = Some(r.id);
        open_menu(&req, purchase_items(&r, Acts { app, edit, approve, on_open: open, on_advance: advance, on_delete: remove, busy, problem }));
    });
    let Some(loaded) = board.read().clone() else {
        return rsx! { div { class: "card h-40 flex items-center justify-center", Spinner {} } };
    };
    let board_now = match loaded {
        Ok(b) => b,
        Err(e) => return rsx! { div { class: "card p-5", role: "alert", "{e}" } },
    };
    let boq_now = boq.read().clone().unwrap_or_default();
    let mut suppliers: Vec<String> = board_now.purchases.iter().filter_map(|r| r.supplier.clone()).collect();
    suppliers.sort_by_key(|s| s.to_lowercase());
    suppliers.dedup();
    let s = board_now.summary;
    let current = dialog();
    rsx! {
        div { class: "space-y-3", "data-testid": "fin-purchases",
            div { class: "grid grid-cols-2 lg:grid-cols-5 gap-3", "data-testid": "fin-pur-summary",
                Fig { id: "pur-committed", label: "Committed", amount: Amount::from(s.committed) }
                Fig { id: "pur-down", label: "Down payments", amount: Amount::from(s.down) }
                Fig { id: "pur-full", label: "Full payments", amount: Amount::from(s.full) }
                Fig { id: "pur-charges", label: "Paid charges", amount: Amount::from(s.paid_charges) }
                Fig { id: "pur-balance", label: "Balance", amount: Amount::from(s.balance) }
            }
            div { class: "flex flex-wrap items-center gap-3 no-print",
                Segmented { options: vec!["Board", "Table"], current: view, testid: "fin-pur-view" }
                span { class: "text-sm text-muted", "data-testid": "fin-pur-count", "data-total": "{board_now.purchases.len()}", "{board_now.purchases.len()} purchases" }
                if edit {
                    Link { to: Route::FinancialEncode { project: project.to_string() }, class: "btn-secondary sm:ml-auto", "data-testid": "fin-pur-encode", "Encode receipts" }
                    button { class: "btn-primary", "data-testid": "fin-pur-add", disabled: busy(), onclick: move |_| dialog.set(Some(Dlg::New)), "Add purchase" }
                }
            }
            if let Some(p) = problem() {
                p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-pur-error", "{p}" }
            }
            if board_now.purchases.is_empty() {
                div { class: "card p-6", "data-testid": "fin-pur-empty",
                    EmptyState { icon: "layers", title: "No purchases yet", body: "A purchase records what was bought, from whom, and what has been paid." }
                    if edit {
                        div { class: "flex justify-center",
                            button { class: "btn-secondary", "data-testid": "fin-pur-empty-add", onclick: move |_| dialog.set(Some(Dlg::New)), "Add purchase" }
                        }
                    }
                }
            } else if view() == "Board" {
                Board { rows: board_now.purchases.clone(), edit: edit, busy: busy, on_advance: advance, on_open: open }
            } else {
                Table { project: project, project_name: project_name.clone(), rows: board_now.purchases.clone(), boq: boq_now.clone(), edit: edit, approve: approve, prefs: prefs, busy: busy, problem: problem, on_advance: advance, on_open: open, on_delete: remove }
            }
            match current {
                Some(Dlg::New) => rsx! { PurchaseModal { project: project, row: None, stage: None, notice: None, boq: boq_now, suppliers: suppliers, edit: edit, approve: approve, on_close: move |_| dialog.set(None), on_delete: move |_| {} } },
                Some(Dlg::Edit { row, stage, notice }) => rsx! { PurchaseModal { project: project, row: Some(row), stage: stage, notice: notice, boq: boq_now, suppliers: suppliers, edit: edit, approve: approve, on_close: move |_| dialog.set(None), on_delete: move |r| dialog.set(Some(Dlg::Delete(r))) } },
                Some(Dlg::Delete(row)) => rsx! {
                    DeleteDialog {
                        title: format!("Delete \u{201c}{}\u{201d}?", row.item_name),
                        path: format!("/financial/projects/{project}/purchases/delete"),
                        version: row.version,
                        items: vec![VersionedId { id: row.id, version: row.version }],
                        undo_label: row.item_name.clone(),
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
            if let Some(files) = VIEWING() {
                Gallery { files: files, start: 0, on_close: move |_| *VIEWING.write() = None }
            }
        }
    }
}

fn set_sort(mut prefs: Signal<Prefs>, col: &str, desc: bool) {
    let mut w = prefs.write();
    w.sort = col.into();
    w.desc = desc;
}

/// A purchase with receipts is never deleted (D-85), and an imported one never.
fn deletable(r: &PurchaseRow) -> bool {
    r.origin != "import" && r.files.is_empty()
}

/// Adds a copy of a purchase (the form's button, the key and the menu).
fn duplicate_purchase(id: Uuid, mut busy: Signal<bool>, mut problem: Signal<Option<String>>) {
    spawn(async move {
        busy.set(true);
        problem.set(None);
        if let Err(e) = api::send_raw("POST", &format!("/financial/purchases/{id}/duplicate"), None).await {
            problem.set(Some(e.message()));
        }
        refresh();
    });
}

/// What a purchase's menu can do, handed over by the tab that owns the row or the card.
#[derive(Clone, Copy)]
struct Acts {
    app: AppState,
    edit: bool,
    approve: bool,
    on_open: EventHandler<PurchaseRow>,
    on_advance: EventHandler<PurchaseRow>,
    on_delete: EventHandler<PurchaseRow>,
    busy: Signal<bool>,
    problem: Signal<Option<String>>,
}

/// The menu of one purchase, only with what the person may do (BMP-430).
fn purchase_items(r: &PurchaseRow, a: Acts) -> Vec<Item> {
    let mut v = vec![];
    if !r.files.is_empty() {
        let files = r.files.clone();
        v.push(Item::new("View files", move || *VIEWING.write() = Some(files.clone())));
    }
    let row = r.clone();
    v.push(Item::new(if a.edit { "Edit" } else { "View" }, move || a.on_open.call(row.clone())));
    if a.edit {
        if r.next_stage.is_some() {
            let row = r.clone();
            v.push(Item::new("Advance stage", move || a.on_advance.call(row.clone())));
        }
        let id = r.id;
        v.push(Item::new("Duplicate", move || duplicate_purchase(id, a.busy, a.problem)));
    }
    let name = r.item_name.clone();
    v.push(Item::new("Copy name", move || copy(a.app, name.clone())));
    if a.approve && deletable(r) {
        let row = r.clone();
        v.push(Item::danger("Delete", move || a.on_delete.call(row.clone())));
    }
    v
}

// ------------------------------------------------------------------ board

#[component]
fn Board(rows: Vec<PurchaseRow>, edit: bool, busy: Signal<bool>, on_advance: EventHandler<PurchaseRow>, on_open: EventHandler<PurchaseRow>) -> Element {
    // A "No stage" column appears only when an imported purchase has none (BMP-258-01).
    let mut columns: Vec<Option<Stage>> = Stage::ALL.iter().copied().map(Some).collect();
    if rows.iter().any(|r| r.stage.is_none()) {
        columns.push(None);
    }
    rsx! {
        div { class: "grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-3", "data-testid": "fin-pur-board",
            for col in columns {
                {
                    let here: Vec<PurchaseRow> = rows.iter().filter(|r| r.stage == col).cloned().collect();
                    let (name, n) = (col.map(stage_label).unwrap_or("No stage"), here.len());
                    let id = col.map(Stage::as_str).unwrap_or("none");
                    rsx! {
                        section { key: "{id}", class: "card p-3 space-y-2 min-w-0", "data-testid": "fin-pur-col-{id}", "data-count": "{n}",
                            h3 { class: "text-sm font-semibold", "{name} " span { class: "text-muted font-normal", "({n})" } }
                            for r in here {
                                Card { key: "{r.id}", row: r, edit: edit, busy: busy, on_advance: on_advance, on_open: on_open }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Card(row: PurchaseRow, edit: bool, busy: Signal<bool>, on_advance: EventHandler<PurchaseRow>, on_open: EventHandler<PurchaseRow>) -> Element {
    let supplier = row.supplier.clone().unwrap_or_default();
    let discount = row.discount.clone().filter(|d| d.cents > 0);
    let charges = charges_sum(&row);
    let (open_row, move_row, files) = (row.clone(), row.clone(), row.files.clone());
    let stage = row.stage.map(Stage::as_str).unwrap_or("none");
    rsx! {
        article { class: if HOT() == Some(row.id) { "border border-line rounded-md p-3 space-y-1 text-sm bg-accent-soft" } else { "border border-line rounded-md p-3 space-y-1 text-sm bg-surface" }, "data-testid": "fin-pur-card", "data-id": "{row.id}", "data-stage": "{stage}", "data-menu": "card",
            button { class: "font-medium text-left hover:underline", "data-testid": "fin-pur-open", onclick: move |_| on_open.call(open_row.clone()), "{row.item_name}" }
            if !supplier.is_empty() {
                p { class: "text-muted", "{supplier}" }
            }
            p { class: "tabular-nums font-semibold", "data-testid": "fin-pur-effective", "data-cents": "{row.effective.0}", "{row.effective.format()}" }
            if let Some(d) = discount {
                p { class: "hint", "data-testid": "fin-pur-discount", "Discount {d.text}" }
            }
            if charges.0 > 0 {
                p { class: "hint", "data-testid": "fin-pur-charges", "Charges {charges.format()}" }
            }
            if row.batches_total > 0 {
                p { class: "hint", "data-testid": "fin-pur-batches", "{row.batches_received} of {row.batches_total} received" }
            }
            if !row.files.is_empty() {
                button { class: "btn-ghost text-xs", "data-testid": "fin-pur-files", "data-count": "{row.files.len()}", onclick: move |_| *VIEWING.write() = Some(files.clone()), "{row.files.len()} files" }
            }
            div { class: "flex flex-wrap items-center gap-2 pt-1",
                if row.overpaid.0 > 0 {
                    span { "data-testid": "fin-pur-overpaid", Pill { tone: Tone::Amber, text: "Overpaid" } }
                }
                if edit {
                    if let Some(next) = row.next_stage {
                        button { class: "btn-secondary text-xs ml-auto", "data-testid": "fin-pur-advance", disabled: busy(), title: row.gate.clone().unwrap_or_default(), onclick: move |_| on_advance.call(move_row.clone()), "Move to {stage_label(next)}" }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ table

/// A table cell being edited in place (BMP-265-15).
#[derive(Clone, PartialEq)]
struct Cell {
    id: Uuid,
    field: &'static str,
    draft: String,
    error: Option<String>,
}

#[component]
fn Table(
    project: Uuid,
    project_name: String,
    rows: Vec<PurchaseRow>,
    boq: Vec<BoqRow>,
    edit: bool,
    approve: bool,
    prefs: Signal<Prefs>,
    busy: Signal<bool>,
    problem: Signal<Option<String>>,
    on_advance: EventHandler<PurchaseRow>,
    on_open: EventHandler<PurchaseRow>,
    on_delete: EventHandler<PurchaseRow>,
) -> Element {
    let app = use_app();
    let mut prefs = prefs;
    let mut busy = busy;
    let mut problem = problem;
    let mut selected = use_signal(HashSet::<Uuid>::new);
    let mut anchor = use_signal(|| None::<Uuid>);
    let mut cell = use_signal(|| None::<Cell>);
    let mut deleting = use_signal(|| false);
    let mut typed = use_signal(|| prefs.peek().search.clone());
    let mut ticket = use_signal(|| 0u32);
    let p = prefs();
    let mut shown: Vec<PurchaseRow> = rows.iter().filter(|r| pur_visible(r, &p.search, bound(&p.min), bound(&p.max))).cloned().collect();
    pur_sort(&mut shown, &p.sort, p.desc);
    let order: Vec<Uuid> = shown.iter().map(|r| r.id).collect();
    // Rows that vanished after a write drop out of the selection.
    let picked: Vec<&PurchaseRow> = rows.iter().filter(|r| selected.read().contains(&r.id)).collect();
    let versioned: Vec<VersionedId> = picked.iter().map(|r| VersionedId { id: r.id, version: r.version }).collect();
    let all_on = !order.is_empty() && order.iter().all(|i| selected.read().contains(i));
    let rows_for_save = rows.clone();
    // Saving takes the cell first, so Enter followed by the blur it causes sends one write.
    let save_cell = use_callback(move |_: ()| {
        let Some(c) = cell.write().take() else { return };
        let Some(row) = rows_for_save.iter().find(|r| r.id == c.id) else { return };
        let mut input = row.input();
        match c.field {
            "item" => input.item_name = c.draft.clone(),
            "supplier" => input.supplier = c.draft.clone(),
            _ => input.actual = c.draft.clone(),
        }
        if input == row.input() {
            return;
        }
        let update = PurchaseUpdate { version: row.version, purchase: input, reason: String::new() };
        spawn(async move {
            busy.set(true);
            match api::put::<PurchaseUpdate, PurchaseRow>(&format!("/financial/purchases/{}", c.id), &update).await {
                Ok(_) => refresh(),
                Err(e) => {
                    busy.set(false);
                    cell.set(Some(Cell { error: Some(e.message()), ..c }));
                }
            }
        });
    });
    let bulk_stage = use_callback(move |stage: Stage| {
        let req = BulkStageRequest { items: versioned.clone(), stage };
        spawn(async move {
            busy.set(true);
            problem.set(None);
            match api::post::<BulkStageRequest, PurchaseBoard>(&format!("/financial/projects/{project}/purchases/stage"), &req).await {
                Ok(_) => {
                    selected.write().clear();
                    refresh();
                }
                Err(e) => {
                    busy.set(false);
                    problem.set(Some(e.message()));
                }
            }
        });
    });
    let mark_delivered = move |_| bulk_stage.call(Stage::Delivered);
    let mark_paid = move |_| bulk_stage.call(Stage::Paid);
    let delete_items: Vec<VersionedId> = picked.iter().map(|r| VersionedId { id: r.id, version: r.version }).collect();
    let n_picked = picked.len();
    // The rows as shown, in the table's order, so the file reads like the page.
    let export_rows: Vec<PurchaseRow> = shown.iter().filter(|r| selected.read().contains(&r.id)).cloned().collect();
    let export_boq = boq.clone();
    let export_selection = use_callback(move |_: ()| {
        let refs: Vec<&PurchaseRow> = export_rows.iter().collect();
        let text = purchases_csv(&refs, &export_boq);
        let name = csv_file_name(&project_name, manila_today(Utc::now()));
        spawn(async move { download_text(&name, &text).await });
    });
    let export = move |_| export_selection.call(());
    let pick = {
        let order = order.clone();
        move |(id, shift): (Uuid, bool)| {
            let from = *anchor.peek();
            let ids = match (shift, from) {
                (true, Some(a)) => range_between(&order, a, id),
                _ => vec![id],
            };
            let mut sel = selected.write();
            if shift && from.is_some() {
                sel.extend(ids);
            } else if !sel.remove(&id) {
                sel.insert(id);
            }
            drop(sel);
            anchor.set(Some(id));
        }
    };
    let pick = use_callback(pick);
    let toggle_all = {
        let order = order.clone();
        move |_| {
            let mut sel = selected.write();
            if all_on {
                order.iter().for_each(|i| {
                    sel.remove(i);
                });
            } else {
                sel.extend(order.iter().copied());
            }
        }
    };
    // The row keys: the highlight moves, the selection grows, the row opens, advances, duplicates or goes.
    let key_order = order.clone();
    let key_rows = shown.clone();
    let on_cmd = use_callback(move |c: Cmd| {
        let Cmd::Row(r) = c else { return };
        let hot = (*HOT.peek()).and_then(|h| key_rows.iter().find(|x| x.id == h).cloned());
        match r {
            Row::Up | Row::Down | Row::Home | Row::End | Row::PageUp | Row::PageDown => {
                move_hot(&key_order, r);
            }
            Row::ExtendUp | Row::ExtendDown => {
                let before = *HOT.peek();
                if let Some(now) = move_hot(&key_order, r) {
                    let mut sel = selected.write();
                    if let Some(b) = before.filter(|b| key_order.contains(b)) {
                        sel.insert(b);
                    }
                    sel.insert(now);
                    drop(sel);
                    anchor.set(Some(now));
                }
            }
            Row::Toggle => {
                if let Some(h) = hot {
                    pick.call((h.id, false));
                }
            }
            Row::SelectAll => selected.write().extend(key_order.iter().copied()),
            Row::Edit => {
                if let Some(h) = hot {
                    on_open.call(h);
                }
            }
            Row::Advance => {
                if let Some(h) = hot {
                    on_advance.call(h);
                }
            }
            Row::Duplicate => {
                if let Some(h) = hot.filter(|_| edit) {
                    duplicate_purchase(h.id, busy, problem);
                }
            }
            Row::Delete => {
                if let Some(h) = hot.filter(|h| approve && deletable(h)) {
                    on_delete.call(h);
                }
            }
            Row::CancelCell => cell.set(None),
            Row::ClearSelection => selected.write().clear(),
        }
    });
    use_rows(Rows::Purchases);
    use_cmd(|c| matches!(c, Cmd::Row(_)), move |c| on_cmd.call(c));
    // The page script needs to know a selection is open (Escape clears it before anything else).
    use_effect(move || {
        let on = !selected.read().is_empty();
        let _ = document::eval(&format!("window.__finSel = {on}"));
    });
    use_drop(|| {
        let _ = document::eval("window.__finSel = false");
    });
    // A search typed from outside (quick search by supplier) shows in the box.
    use_effect(move || {
        let wanted = prefs.read().search.clone();
        if *typed.peek() != wanted {
            typed.set(wanted);
        }
    });
    // Right-click or long press: a row's menu, the selection's menu, or a column's sort.
    let menu_rows = shown.clone();
    let menu_picked = picked.iter().map(|r| r.id).collect::<Vec<_>>();
    let on_menu = use_callback(move |req: MenuReq| {
        if req.kind == "header" {
            let col: &'static str = ["item", "supplier", "price", "stage", "date"].into_iter().find(|c| *c == req.id).unwrap_or("date");
            let items = vec![
                Item::new("Sort ascending", move || set_sort(prefs, col, false)),
                Item::new("Sort descending", move || set_sort(prefs, col, true)),
                Item::new("Clear sort", move || set_sort(prefs, "date", false)),
            ];
            open_menu(&req, items);
            return;
        }
        let Some(r) = menu_rows.iter().find(|r| r.id.to_string() == req.id).cloned() else { return };
        if req.middle {
            on_open.call(r);
            return;
        }
        *HOT.write() = Some(r.id);
        if menu_picked.len() > 1 && menu_picked.contains(&r.id) {
            let n = menu_picked.len();
            let mut items = vec![];
            if edit {
                items.push(Item::new("Mark delivered", move || bulk_stage.call(Stage::Delivered)));
                items.push(Item::new("Mark paid", move || bulk_stage.call(Stage::Paid)));
            }
            items.push(Item::new("Export CSV", move || export_selection.call(())));
            if approve {
                let mut d = deleting;
                items.push(Item::danger(format!("Delete {n}"), move || d.set(true)));
            }
            open_menu(&req, items);
        } else {
            open_menu(&req, purchase_items(&r, Acts { app, edit, approve, on_open, on_advance, on_delete, busy, problem }));
        }
    });
    use_menu("purchase", move |req| on_menu.call(req));
    use_menu("header", move |req| on_menu.call(req));
    let head = |key: &'static str, label: &'static str| {
        let on = p.sort == key;
        let arrow = if !on { "" } else if p.desc { " \u{25be}" } else { " \u{25b4}" };
        rsx! {
            th { class: "py-2 px-3 font-medium", "aria-sort": if !on { "none" } else if p.desc { "descending" } else { "ascending" }, "data-menu": "header", "data-col": "{key}",
                button { class: "hover:text-ink", "data-testid": "fin-pur-sort-{key}", onclick: move |_| {
                    let mut w = prefs.write();
                    if w.sort == key { w.desc = !w.desc } else { w.sort = key.into(); w.desc = false }
                }, "{label}{arrow}" }
            }
        }
    };
    rsx! {
        div { class: "space-y-3", "data-testid": "fin-pur-table-wrap",
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "fin-pur-search-input", "Search purchases" }
                    input { id: "fin-pur-search-input", r#type: "search", class: "field", "data-testid": "fin-pur-search", "data-fin-search": "1", placeholder: "Item or supplier", value: "{typed}", oninput: move |e| {
                        let v = e.value();
                        typed.set(v.clone());
                        let n = *ticket.peek() + 1;
                        ticket.set(n);
                        spawn(async move {
                            TimeoutFuture::new(150).await;
                            if *ticket.peek() == n {
                                prefs.write().search = v;
                            }
                        });
                    } }
                }
                div {
                    label { class: "label", r#for: "fin-pur-min-input", "Price from" }
                    input { id: "fin-pur-min-input", class: "field w-32", "data-testid": "fin-pur-min", inputmode: "decimal", value: "{p.min}", oninput: move |e| prefs.write().min = e.value() }
                }
                div {
                    label { class: "label", r#for: "fin-pur-max-input", "Price to" }
                    input { id: "fin-pur-max-input", class: "field w-32", "data-testid": "fin-pur-max", inputmode: "decimal", value: "{p.max}", oninput: move |e| prefs.write().max = e.value() }
                }
                span { class: "text-sm text-muted pb-2", "data-testid": "fin-pur-shown", "data-shown": "{shown.len()}", "data-total": "{rows.len()}", "Showing {shown.len()} of {rows.len()}" }
            }
            if n_picked > 0 {
                div { class: "card p-3 flex flex-wrap items-center gap-2", "data-testid": "fin-pur-bulk", "data-count": "{n_picked}",
                    span { class: "text-sm font-medium", "{n_picked} selected" }
                    if edit {
                        button { class: "btn-secondary text-sm", "data-testid": "fin-pur-bulk-delivered", disabled: busy(), onclick: mark_delivered, "Mark Delivered" }
                        button { class: "btn-secondary text-sm", "data-testid": "fin-pur-bulk-paid", disabled: busy(), onclick: mark_paid, "Mark Paid" }
                    }
                    if approve {
                        button { class: "btn-danger text-sm", "data-testid": "fin-pur-bulk-delete", disabled: busy(), onclick: move |_| deleting.set(true), "Delete" }
                    }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-pur-bulk-export", onclick: export, "Export CSV" }
                    button { class: "btn-ghost text-sm", "data-testid": "fin-pur-bulk-clear", onclick: move |_| selected.write().clear(), "Clear selection" }
                }
            }
            div { class: "card overflow-x-auto",
                table { class: "w-full min-w-[60rem] text-sm text-left", "data-testid": "fin-pur-table",
                    thead {
                        tr { class: "text-muted",
                            th { class: "py-2 px-3 w-8",
                                input { r#type: "checkbox", "data-testid": "fin-pur-select-all", "aria-label": "Select all shown", checked: all_on, onchange: toggle_all }
                            }
                            {head("item", "Item")}
                            {head("supplier", "Supplier")}
                            {head("price", "Price")}
                            {head("stage", "Stage")}
                            {head("date", "Delivery date")}
                            th { class: "py-2 px-3 font-medium", "BOQ items" }
                            th { class: "py-2 px-3 font-medium", "Batches" }
                            th { class: "py-2 px-3 font-medium", "" }
                        }
                    }
                    tbody {
                        if shown.is_empty() {
                            tr { td { colspan: "9", class: "py-4 px-3 text-muted", "data-testid": "fin-pur-none", "No purchases match these filters." } }
                        }
                        for r in shown.iter() {
                            {
                                let names = r.boq_items.iter().filter_map(|id| boq.iter().find(|b| b.id == *id)).map(|b| b.name.clone()).collect::<Vec<_>>().join(", ");
                                rsx! {
                                    PurRow { key: "{r.id}", row: r.clone(), boq_names: names, edit: edit, on: selected.read().contains(&r.id), cell: cell, busy: busy, on_pick: pick, on_save: save_cell, on_advance: on_advance, on_open: on_open }
                                }
                            }
                        }
                    }
                }
            }
            if deleting() {
                DeleteDialog {
                    title: format!("Delete {n_picked} purchases?"),
                    path: format!("/financial/projects/{project}/purchases/delete"),
                    version: 0,
                    items: delete_items,
                    undo_label: format!("{n_picked} purchases"),
                    on_done: move |gone: bool| {
                        deleting.set(false);
                        if gone {
                            selected.write().clear();
                            refresh();
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn PurRow(
    row: PurchaseRow,
    boq_names: String,
    edit: bool,
    on: bool,
    cell: Signal<Option<Cell>>,
    busy: Signal<bool>,
    on_pick: EventHandler<(Uuid, bool)>,
    on_save: EventHandler<()>,
    on_advance: EventHandler<PurchaseRow>,
    on_open: EventHandler<PurchaseRow>,
) -> Element {
    let id = row.id;
    let supplier = row.supplier.clone().unwrap_or_default();
    let price_edit = row.actual.as_ref().map(|a| a.text.clone()).unwrap_or_default();
    let (stage_row, open_row, files) = (row.clone(), row.clone(), row.files.clone());
    let tone = stage_tone(row.stage).pill_class();
    let stage_text = row.stage.map(stage_label).unwrap_or("No stage");
    let can_move = edit && row.next_stage.is_some();
    rsx! {
        tr { class: if HOT() == Some(id) { "align-top border-t border-line bg-accent-soft" } else { "align-top border-t border-line" }, "data-testid": "fin-pur-row", "data-id": "{id}", "data-stage": "{row.stage.map(Stage::as_str).unwrap_or(\"none\")}", "aria-selected": "{on}", "aria-current": "{HOT() == Some(id)}", "data-menu": "purchase",
            td { class: "py-2 px-3",
                input { r#type: "checkbox", "data-testid": "fin-pur-select", "aria-label": "Select {row.item_name}", checked: on, onclick: move |e| on_pick.call((id, e.modifiers().shift())) }
            }
            EditCell { id: id, field: "item", shown: row.item_name.clone(), draft: row.item_name.clone(), edit: edit, cell: cell, on_save: on_save, strong: true }
            EditCell { id: id, field: "supplier", shown: supplier.clone(), draft: supplier, edit: edit, cell: cell, on_save: on_save }
            EditCell { id: id, field: "price", shown: row.actual.as_ref().map_or_else(|| "\u{2014}".to_string(), |a| Cents(a.cents).format()), draft: price_edit, edit: edit, cell: cell, on_save: on_save, cents: row.actual.as_ref().map(|a| a.cents) }
            td { class: "py-2 px-3",
                if can_move {
                    button { class: "pill {tone}", "data-testid": "fin-pur-stage", disabled: busy(), title: row.gate.clone().unwrap_or_else(|| "Move to the next stage".into()), onclick: move |_| on_advance.call(stage_row.clone()), "{stage_text}" }
                } else {
                    span { class: "pill {tone}", "data-testid": "fin-pur-stage", "{stage_text}" }
                }
            }
            td { class: "py-2 px-3", "data-testid": "fin-pur-date", "{date(row.delivery_date)}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-pur-boq-count", title: "{boq_names}", "{row.boq_items.len()}" }
            td { class: "py-2 px-3 tabular-nums", "data-testid": "fin-pur-batch-count", "{row.batches_received}/{row.batches_total}" }
            td { class: "py-2 px-3 text-right",
                if !files.is_empty() {
                    button { class: "btn-ghost text-xs", "data-testid": "fin-pur-files", "data-count": "{files.len()}", onclick: move |_| *VIEWING.write() = Some(files.clone()), "{files.len()} files" }
                }
                button { class: "btn-ghost text-xs", "data-testid": "fin-pur-open", onclick: move |_| on_open.call(open_row.clone()), if edit { "Edit" } else { "View" } }
            }
        }
    }
}

/// One cell: its text, or an input after a double-click when the person may edit (BMP-265-15).
#[component]
fn EditCell(id: Uuid, field: &'static str, shown: String, draft: String, edit: bool, cell: Signal<Option<Cell>>, on_save: EventHandler<()>, #[props(default)] strong: bool, #[props(default)] cents: Option<i64>) -> Element {
    let mut cell = cell;
    let editing = cell.read().clone().filter(|c| c.id == id && c.field == field);
    let class = if strong { "py-2 px-3 font-medium" } else { "py-2 px-3 tabular-nums" };
    match editing {
        Some(c) => rsx! {
            td { class: "py-2 px-3", "data-testid": "fin-pur-cell-{field}", "data-fin-cell": "1",
                input {
                    class: "field w-full",
                    "data-testid": "fin-pur-cell-input",
                    value: "{c.draft}",
                    oninput: move |e| cell.set(Some(Cell { id, field, draft: e.value(), error: None })),
                    onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                    onkeydown: move |e: KeyboardEvent| match e.key() {
                        Key::Enter => on_save.call(()),
                        Key::Escape => cell.set(None),
                        _ => {}
                    },
                    onblur: move |_| on_save.call(()),
                }
                if let Some(w) = c.error {
                    p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-pur-cell-error", "{w}" }
                }
            }
        },
        None => rsx! {
            td { class: "{class}", "data-testid": "fin-pur-cell-{field}", "data-cents": cents.map(|c| c.to_string()).unwrap_or_default(), title: if edit { "Double-click to edit" } else { "" },
                ondoubleclick: move |_| {
                    if edit {
                        cell.set(Some(Cell { id, field, draft: draft.clone(), error: None }));
                    }
                },
                "{shown}"
            }
        },
    }
}

// ------------------------------------------------------------------ the form

pub(crate) fn blank_charge() -> ChargeInput {
    ChargeInput { id: None, date: None, description: String::new(), amount: String::new(), paid: true }
}

fn blank_batch() -> BatchInput {
    BatchInput { id: None, quantity: String::new(), unit: String::new(), date: None, received: false }
}

#[component]
pub(crate) fn PurchaseModal(
    project: Uuid,
    row: Option<PurchaseRow>,
    stage: Option<Stage>,
    notice: Option<String>,
    boq: Vec<BoqRow>,
    suppliers: Vec<String>,
    edit: bool,
    approve: bool,
    on_close: EventHandler<()>,
    on_delete: EventHandler<PurchaseRow>,
) -> Element {
    let mut target = use_signal(|| row.as_ref().map(|r| (r.id, r.version)));
    let receipts = use_receipts("purchase", row.as_ref().map(|r| r.id), row.as_ref().map(|r| r.files.clone()).unwrap_or_default());
    let stored = row.as_ref().and_then(|r| r.stage);
    let imported = row.as_ref().is_some_and(|r| r.origin == "import");
    let start = match &row {
        Some(r) => PurchaseInput { stage: stage.unwrap_or_else(|| r.stage.unwrap_or(Stage::Quote)), ..r.input() },
        None => {
            let d = load_defaults(project);
            PurchaseInput {
                item_name: String::new(),
                supplier: d.supplier,
                actual: String::new(),
                discount: String::new(),
                stage: d.stage.unwrap_or(Stage::Quote),
                delivery_date: Some(manila_today(Utc::now())),
                down: String::new(),
                down_date: None,
                full: String::new(),
                full_date: None,
                full_includes_charges: false,
                boq_items: vec![],
                charges: vec![],
                batches: vec![],
                duplicate_ok: false,
            }
        }
    };
    let mut item = use_signal(|| start.item_name.clone());
    let mut supplier = use_signal(|| start.supplier.clone());
    let mut actual = use_signal(|| start.actual.clone());
    let mut discount = use_signal(|| start.discount.clone());
    let mut chosen = use_signal(|| start.stage);
    let mut delivery = use_signal(|| day_text(start.delivery_date));
    let mut down = use_signal(|| start.down.clone());
    let mut down_date = use_signal(|| day_text(start.down_date));
    let mut full = use_signal(|| start.full.clone());
    let mut full_date = use_signal(|| day_text(start.full_date));
    let mut includes = use_signal(|| start.full_includes_charges);
    let links = use_signal(|| start.boq_items.clone());
    let charges = use_signal(|| start.charges.clone());
    let mut batches = use_signal(|| start.batches.clone());
    let mut reason = use_signal(String::new);
    let mut errs = use_signal(FieldErrors::new);
    let mut form_error = use_signal(|| None::<String>);
    let mut duplicate = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut key = use_signal(api::new_request_key);
    let input = move || PurchaseInput {
        item_name: item(),
        supplier: supplier(),
        actual: actual(),
        discount: discount(),
        stage: chosen(),
        delivery_date: parse_day(&delivery()),
        down: down(),
        down_date: parse_day(&down_date()),
        full: full(),
        full_date: parse_day(&full_date()),
        full_includes_charges: includes(),
        boq_items: links(),
        charges: charges(),
        batches: batches(),
        duplicate_ok: false,
    };
    // Words already shown clear as the field is fixed; a field's first words come on blur or on save.
    use_effect(move || {
        let full_errs = validate_purchase(&input()).err().unwrap_or_default();
        let mut shown = errs.peek().clone();
        let keys: Vec<String> = shown.keys().cloned().collect();
        keys.iter().for_each(|k| settle(&mut shown, &full_errs, k));
        if shown != *errs.peek() {
            errs.set(shown);
        }
    });
    let mut check = move |field: String| {
        let all = validate_purchase(&input()).err().unwrap_or_default();
        let mut shown = errs();
        settle(&mut shown, &all, &field);
        errs.set(shown);
    };
    let going_back = is_back(stored, chosen());
    let figures = live(&input());
    let send = use_callback(move |ok: bool| {
        let mut form = input();
        form.duplicate_ok = ok;
        let mut bad = validate_purchase(&form).err().unwrap_or_default();
        if is_back(stored, form.stage) && reason().trim().is_empty() {
            bad.insert("reason".into(), "Say why this purchase moves back a stage.".into());
        }
        if !bad.is_empty() {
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
            let (remembered_supplier, remembered_stage) = (form.supplier.clone(), form.stage);
            let result = match current {
                Some((id, version)) => {
                    let update = PurchaseUpdate { version, purchase: form, reason: reason() };
                    api::put::<PurchaseUpdate, PurchaseRow>(&format!("/financial/purchases/{id}"), &update).await
                }
                None => {
                    let body = serde_json::to_value(&form).unwrap_or(Value::Null);
                    api::send_keyed("POST", &format!("/financial/projects/{project}/purchases"), Some(&body), Some(&key()))
                        .await
                        .and_then(|t| serde_json::from_str::<PurchaseRow>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into())))
                }
            };
            match result {
                Ok(saved) => {
                    remember(project, &remembered_supplier, remembered_stage);
                    // From here the form is on the saved record, so a picture the server refuses can be fixed and saved again.
                    target.set(Some((saved.id, saved.version)));
                    let mut owner = receipts.owner;
                    owner.set(Some(saved.id));
                    refresh();
                    receipts.flush().await;
                    busy.set(false);
                    if receipts.has_refused() {
                        form_error.set(Some("The purchase is saved, but a picture could not be attached. Fix it below, or close this form.".into()));
                    } else {
                        on_close.call(());
                    }
                }
                // A create has no version, so its only 409 is the duplicate warning (D-82); the failed reply released the key.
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
    let copy = move |_| async move {
        let Some((id, _)) = target() else { return };
        busy.set(true);
        match api::send_raw("POST", &format!("/financial/purchases/{id}/duplicate"), None).await {
            Ok(_) => {
                refresh();
                on_close.call(());
            }
            Err(e) => {
                busy.set(false);
                form_error.set(Some(e.message()));
            }
        }
    };
    let title = if row.is_some() { "Purchase" } else { "Add purchase" };
    // A purchase with receipts can't be deleted (D-85), and an imported one never.
    let delete_row = row.clone().filter(|r| r.origin != "import" && receipts.files.read().is_empty());
    let changed = use_snapshot((input(), reason()));
    let guard = use_guard(edit && (changed || receipts.has_waiting()), on_close);
    rsx! {
        Modal { title: title, wide: true, on_close: move |_| guard.request.call(()),
            div { class: "space-y-4", "data-testid": "fin-pur-form",
                if let Some(n) = notice {
                    p { class: "text-sm rounded-md p-2 bg-tag-amber-bg text-tag-amber-text", role: "alert", "data-testid": "fin-pur-notice", "{n}" }
                }
                if imported {
                    span { "data-testid": "fin-pur-imported", Pill { tone: Tone::Blue, text: "Imported" } }
                }
                fieldset { class: "space-y-4 min-w-0", disabled: !edit,
                    div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                        Field { id: "item", label: "Item", errs: errs, key_name: "item_name",
                            input { id: "fin-pur-item-input", class: "field w-full", "data-testid": "fin-pur-item", value: "{item}", oninput: move |e| item.set(e.value()), onblur: move |_| check("item_name".into()) }
                        }
                        Field { id: "supplier", label: "Supplier", errs: errs, key_name: "supplier",
                            input { id: "fin-pur-supplier-input", class: "field w-full", "data-testid": "fin-pur-supplier", list: "fin-pur-suppliers", autocomplete: "off", value: "{supplier}", oninput: move |e| supplier.set(e.value()), onblur: move |_| check("supplier".into()) }
                            datalist { id: "fin-pur-suppliers",
                                for s in suppliers.iter() {
                                    option { key: "{s}", value: "{s}" }
                                }
                            }
                        }
                        Field { id: "actual", label: "Price", errs: errs, key_name: "actual",
                            input { id: "fin-pur-actual-input", class: "field w-full", "data-testid": "fin-pur-actual", inputmode: "decimal", value: "{actual}", oninput: move |e| actual.set(e.value()), onblur: move |_| check("actual".into()) }
                        }
                        Field { id: "discount", label: "Discount", errs: errs, key_name: "discount",
                            input { id: "fin-pur-discount-input", class: "field w-full", "data-testid": "fin-pur-discount-input", inputmode: "decimal", value: "{discount}", oninput: move |e| discount.set(e.value()), onblur: move |_| check("discount".into()) }
                        }
                        Field { id: "delivery", label: "Delivery date", errs: errs, key_name: "delivery_date",
                            input { id: "fin-pur-delivery-input", r#type: "date", class: "field w-full", "data-testid": "fin-pur-delivery", value: "{delivery}", oninput: move |e| delivery.set(e.value()), onblur: move |_| check("delivery_date".into()) }
                        }
                        div {
                            label { class: "label", r#for: "fin-pur-stage-input", "Stage" }
                            select { id: "fin-pur-stage-input", class: "field w-full", "data-testid": "fin-pur-stage-input", onchange: move |e| chosen.set(Stage::parse(&e.value()).unwrap_or(Stage::Quote)),
                                for s in Stage::ALL {
                                    option { key: "{s.as_str()}", value: "{s.as_str()}", selected: chosen() == s, disabled: is_back(stored, s) && !approve, "{stage_label(s)}" }
                                }
                            }
                            if stored.is_some_and(|s| s.rank() > 0) && !approve {
                                p { class: "hint", "data-testid": "fin-pur-stage-hint", "Moving back a stage needs Approve Financial decisions." }
                            }
                        }
                    }
                    if going_back {
                        div {
                            label { class: "label", r#for: "fin-pur-reason-input", "Why does this purchase move back a stage?" }
                            textarea { id: "fin-pur-reason-input", class: "field w-full", rows: "2", "data-testid": "fin-pur-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                            if let Some(w) = word_for(errs, "reason") {
                                p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-pur-error-reason", "{w}" }
                            }
                        }
                    }
                    div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                        Field { id: "down", label: "Down payment", errs: errs, key_name: "down",
                            input { id: "fin-pur-down-input", class: "field w-full", "data-testid": "fin-pur-down", inputmode: "decimal", value: "{down}", oninput: move |e| down.set(e.value()), onblur: move |_| check("down".into()) }
                        }
                        div {
                            label { class: "label", r#for: "fin-pur-down-date-input", "Down payment date" }
                            input { id: "fin-pur-down-date-input", r#type: "date", class: "field w-full", "data-testid": "fin-pur-down-date", value: "{down_date}", oninput: move |e| down_date.set(e.value()) }
                        }
                        Field { id: "full", label: "Full payment", errs: errs, key_name: "full",
                            input { id: "fin-pur-full-input", class: "field w-full", "data-testid": "fin-pur-full", inputmode: "decimal", value: "{full}", oninput: move |e| full.set(e.value()), onblur: move |_| check("full".into()) }
                        }
                        div {
                            label { class: "label", r#for: "fin-pur-full-date-input", "Full payment date" }
                            input { id: "fin-pur-full-date-input", r#type: "date", class: "field w-full", "data-testid": "fin-pur-full-date", value: "{full_date}", oninput: move |e| full_date.set(e.value()) }
                        }
                    }
                    label { class: "flex items-center gap-2 text-sm",
                        input { r#type: "checkbox", "data-testid": "fin-pur-includes", checked: includes(), onchange: move |e| includes.set(e.checked()) }
                        "The full payment includes the paid charges"
                    }
                    BoqPicker { boq: boq.clone(), links: links }
                    if let Some((pid, _)) = target() { LinkedReplacements { id: pid } }
                    ChargesList { charges: charges, errs: errs, on_check: move |f: String| check(f) }
                    section { class: "space-y-2", "data-testid": "fin-pur-batches-list",
                        div { class: "flex items-center justify-between",
                            h3 { class: "text-sm font-semibold", "Delivery batches" }
                            button { class: "btn-ghost text-xs", r#type: "button", "data-testid": "fin-pur-batch-add", onclick: move |_| batches.write().push(blank_batch()), "Add batch" }
                        }
                        for (i, b) in batches().into_iter().enumerate() {
                            div { key: "{i}", class: "space-y-1", "data-testid": "fin-pur-batch",
                                div { class: "grid grid-cols-2 sm:grid-cols-[7rem_7rem_8rem_auto_auto] gap-2 items-center",
                                    input { class: "field", "data-testid": "fin-pur-batch-quantity", "aria-label": "Batch {i + 1} quantity", inputmode: "decimal", placeholder: "Quantity", value: "{b.quantity}", oninput: move |e| batches.write()[i].quantity = e.value(), onblur: move |_| check(format!("batches.{}.quantity", i + 1)) }
                                    input { class: "field", "data-testid": "fin-pur-batch-unit", "aria-label": "Batch {i + 1} unit", placeholder: "Unit", value: "{b.unit}", oninput: move |e| batches.write()[i].unit = e.value(), onblur: move |_| check(format!("batches.{}.unit", i + 1)) }
                                    input { class: "field", r#type: "date", "aria-label": "Batch {i + 1} date", value: "{day_text(b.date)}", oninput: move |e| batches.write()[i].date = parse_day(&e.value()) }
                                    label { class: "flex items-center gap-1 text-sm",
                                        input { r#type: "checkbox", "data-testid": "fin-pur-batch-received", checked: b.received, onchange: move |e| batches.write()[i].received = e.checked() }
                                        "Received"
                                    }
                                    button { class: "btn-ghost text-xs", r#type: "button", "data-testid": "fin-pur-batch-remove", onclick: move |_| { batches.write().remove(i); }, "Remove" }
                                }
                                for f in ["quantity", "unit"] {
                                    if let Some(w) = word_for(errs, &format!("batches.{}.{f}", i + 1)) {
                                        p { key: "{f}", class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-pur-error-batch-{f}", "{w}" }
                                    }
                                }
                            }
                        }
                    }
                }
                ReceiptsSection { r: receipts, edit: edit, approve: approve }
                div { class: "border border-line rounded-md p-3 text-sm space-y-1", "data-testid": "fin-pur-live",
                    match figures {
                        Some(l) => rsx! {
                            div { class: "grid grid-cols-2 sm:grid-cols-4 gap-2",
                                p { "Effective price " span { class: "tabular-nums font-medium", "data-testid": "fin-pur-live-effective", "data-cents": "{l.effective.0}", "{l.effective.format()}" } }
                                p { "Paid " span { class: "tabular-nums font-medium", "data-testid": "fin-pur-live-paid", "data-cents": "{l.paid.0}", "{l.paid.format()}" } }
                                p { "Balance " span { class: "tabular-nums font-medium", "data-testid": "fin-pur-live-balance", "data-cents": "{l.balance.0}", "{l.balance.format()}" } }
                                p { "Saves as " span { class: "font-medium", "data-testid": "fin-pur-live-stage", "data-stage": "{l.stage.as_str()}", "{stage_label(l.stage)}" } }
                            }
                            if let Some(g) = l.gate {
                                p { class: "hint text-tag-red-text", "data-testid": "fin-pur-live-gate", "{g}" }
                            }
                        },
                        None => rsx! { p { class: "text-muted", "data-testid": "fin-pur-live-none", "The figures appear once the form is filled in correctly." } },
                    }
                }
                if let Some(p) = form_error() {
                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-pur-form-error", "{p}" }
                }
                div { class: "flex flex-wrap items-center justify-between gap-2",
                    div { class: "flex flex-wrap gap-2",
                        if edit && target().is_some() {
                            button { class: "btn-secondary", "data-testid": "fin-pur-duplicate", disabled: busy(), onclick: copy, "Duplicate" }
                        }
                        if let (true, Some(r)) = (approve, delete_row) {
                            button { class: "btn-danger", "data-testid": "fin-pur-delete", onclick: move |_| on_delete.call(r.clone()), "Delete" }
                        }
                    }
                    div { class: "flex flex-wrap justify-end gap-2 ml-auto",
                        button { class: "btn-secondary", "data-testid": "fin-pur-cancel", onclick: move |_| guard.request.call(()), if edit { "Cancel" } else { "Close" } }
                        if edit {
                            button { class: "btn-primary", "data-testid": "fin-pur-save", disabled: busy(), onclick: move |_| send.call(false), "Save" }
                        }
                    }
                }
            }
        }
        ReceiptsOverlays { r: receipts }
        if let Some(words) = duplicate() {
            Modal { title: "This looks like a purchase already there", on_close: move |_| duplicate.set(None),
                div { class: "space-y-3", "data-testid": "fin-pur-dup", "data-fin-confirm": "1",
                    p { class: "text-sm", "data-testid": "fin-pur-dup-words", "{words}" }
                    div { class: "flex justify-end gap-2",
                        button { class: "btn-secondary", "data-testid": "fin-pur-dup-back", onclick: move |_| duplicate.set(None), "Go back" }
                        button { class: "btn-primary", "data-testid": "fin-pur-dup-save", disabled: busy(), onclick: move |_| send.call(true), "Save anyway" }
                    }
                }
            }
        }
        {guard.dialog()}
    }
}

/// Residential replacement requests linked to this purchase (Phase 17). Nothing at all when there are none.
#[component]
fn LinkedReplacements(id: Uuid) -> Element {
    let links = use_resource(use_reactive!(|id| async move { api::get::<PurchaseLinks>(&format!("/financial/purchases/{id}/links")).await.ok() }));
    let Some(Some(l)) = links.read().clone().filter(|l| l.as_ref().is_some_and(|l| !l.replacements.is_empty())) else { return rsx! {} };
    rsx! {
        section { class: "space-y-2", "data-testid": "fin-pur-replacements",
            h3 { class: "text-sm font-semibold", "Linked replacement requests" }
            ul { class: "divide-y divide-line text-sm border border-line rounded-md",
                for r in l.replacements.iter() {
                    li { key: "{r.id}", class: "px-2 py-1.5 flex flex-wrap gap-x-3", "data-testid": "fin-pur-replacement",
                        Link { to: Route::MaintResidentialReplacement { id: r.id }, class: "underline", "{r.label.clone().unwrap_or_else(|| \"Replacement request\".into())}" }
                        if let Some(s) = r.stage { span { class: "text-muted", "{s.label()}" } }
                    }
                }
            }
        }
    }
}

/// The BOQ items a purchase is linked to: a search box and a checklist. Shared by the purchase form and the encoder.
#[component]
pub(crate) fn BoqPicker(boq: Vec<BoqRow>, links: Signal<Vec<Uuid>>) -> Element {
    let mut links = links;
    let mut link_query = use_signal(String::new);
    let query = link_query().trim().to_lowercase();
    let options: Vec<BoqRow> = boq.iter().filter(|b| query.is_empty() || b.name.to_lowercase().contains(&query) || links.read().contains(&b.id)).cloned().collect();
    rsx! {
        section { class: "space-y-2", "data-testid": "fin-pur-links",
            h3 { class: "text-sm font-semibold", "BOQ items ", span { class: "text-muted font-normal", "data-testid": "fin-pur-links-count", "({links.read().len()} linked)" } }
            input { class: "field w-full", r#type: "search", "data-testid": "fin-pur-boq-search", "aria-label": "Search BOQ items", placeholder: "Search BOQ items", value: "{link_query}", oninput: move |e| link_query.set(e.value()) }
            div { class: "max-h-40 overflow-y-auto border border-line rounded-md divide-y divide-line",
                if options.is_empty() {
                    p { class: "p-2 text-sm text-muted", "No BOQ items match." }
                }
                for b in options {
                    label { key: "{b.id}", class: "flex items-center gap-2 px-2 py-1.5 text-sm", "data-testid": "fin-pur-boq-option", "data-name": "{b.name}",
                        input { r#type: "checkbox", checked: links.read().contains(&b.id), onchange: move |e| {
                            let mut l = links.write();
                            l.retain(|i| *i != b.id);
                            if e.checked() {
                                l.push(b.id);
                            }
                        } }
                        "{b.name}"
                    }
                }
            }
        }
    }
}

/// A purchase's other charges. `on_check` is told the field name when a box loses focus. Shared with the encoder.
#[component]
pub(crate) fn ChargesList(charges: Signal<Vec<ChargeInput>>, errs: Signal<FieldErrors>, on_check: EventHandler<String>) -> Element {
    let mut charges = charges;
    rsx! {
        section { class: "space-y-2", "data-testid": "fin-pur-charges-list",
            div { class: "flex items-center justify-between",
                h3 { class: "text-sm font-semibold", "Charges" }
                button { class: "btn-ghost text-xs", r#type: "button", "data-testid": "fin-pur-charge-add", onclick: move |_| charges.write().push(blank_charge()), "Add charge" }
            }
            for (i, c) in charges().into_iter().enumerate() {
                div { key: "{i}", class: "space-y-1", "data-testid": "fin-pur-charge",
                    div { class: "grid grid-cols-2 sm:grid-cols-[8rem_1fr_8rem_auto_auto] gap-2 items-center",
                        input { class: "field", r#type: "date", "aria-label": "Charge {i + 1} date", value: "{day_text(c.date)}", oninput: move |e| charges.write()[i].date = parse_day(&e.value()) }
                        input { class: "field", "data-testid": "fin-pur-charge-description", "aria-label": "Charge {i + 1} description", placeholder: "Description", value: "{c.description}", oninput: move |e| charges.write()[i].description = e.value(), onblur: move |_| on_check.call(format!("charges.{}.description", i + 1)) }
                        input { class: "field", "data-testid": "fin-pur-charge-amount", "aria-label": "Charge {i + 1} amount", inputmode: "decimal", placeholder: "Amount", value: "{c.amount}", oninput: move |e| charges.write()[i].amount = e.value(), onblur: move |_| on_check.call(format!("charges.{}.amount", i + 1)) }
                        label { class: "flex items-center gap-1 text-sm",
                            input { r#type: "checkbox", "data-testid": "fin-pur-charge-paid", checked: c.paid, onchange: move |e| charges.write()[i].paid = e.checked() }
                            "Paid"
                        }
                        button { class: "btn-ghost text-xs", r#type: "button", "data-testid": "fin-pur-charge-remove", onclick: move |_| { charges.write().remove(i); }, "Remove" }
                    }
                    for f in ["description", "amount"] {
                        if let Some(w) = word_for(errs, &format!("charges.{}.{f}", i + 1)) {
                            p { key: "{f}", class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-pur-error-charge-{f}", "{w}" }
                        }
                    }
                }
            }
        }
    }
}

/// A labelled form field with its words under it.
#[component]
pub(crate) fn Field(id: &'static str, label: &'static str, errs: Signal<FieldErrors>, key_name: &'static str, #[props(default = "fin-pur")] prefix: &'static str, children: Element) -> Element {
    rsx! {
        div {
            label { class: "label", r#for: "{prefix}-{id}-input", "{label}" }
            {children}
            if let Some(w) = word_for(errs, key_name) {
                p { class: "hint text-tag-red-text", role: "alert", "data-testid": "{prefix}-error-{id}", "{w}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::financial::{BatchRow, ChargeRow};

    /// Distinct ids without uuid's `v4` feature, which the frontend doesn't enable.
    fn uid() -> Uuid {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Uuid::from_u128(u128::from(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))
    }

    fn row(item: &str, supplier: &str, effective: i64, stage: Option<Stage>, day: Option<&str>) -> PurchaseRow {
        PurchaseRow {
            id: uid(),
            origin: "native".into(),
            version: 1,
            project_id: Uuid::nil(),
            item_name: item.into(),
            supplier: Some(supplier.into()),
            actual: Some(Cents(effective).into()),
            discount: None,
            stage,
            delivery_date: day.and_then(|d| d.parse().ok()),
            down: None,
            down_date: None,
            full: None,
            full_date: None,
            full_includes_charges: Some(false),
            boq_items: vec![],
            charges: vec![],
            batches: vec![],
            effective: Cents(effective),
            paid: Cents(0),
            balance: Cents(effective),
            overpaid: Cents(0),
            batches_received: 0,
            batches_total: 0,
            next_stage: None,
            gate: None,
            created_at: Utc::now(),
            files: vec![],
        }
    }

    fn names(rows: &[PurchaseRow]) -> Vec<&str> {
        rows.iter().map(|r| r.item_name.as_str()).collect()
    }

    #[test]
    fn search_matches_item_or_supplier_and_the_range_reads_the_effective_price() {
        let r = row("Cement", "Holcim Depot", 150_000, Some(Stage::Quote), None);
        assert!(pur_visible(&r, "", None, None));
        assert!(pur_visible(&r, "  CEM ", None, None), "item, any case, trimmed");
        assert!(pur_visible(&r, "holcim", None, None), "supplier");
        assert!(!pur_visible(&r, "rebar", None, None));
        assert!(pur_visible(&r, "", bound("1,500"), bound("1500.00")), "both ends are inclusive");
        assert!(!pur_visible(&r, "", bound("1,500.01"), None));
        assert!(!pur_visible(&r, "", None, bound("1,499.99")));
        assert!(pur_visible(&r, "", bound(""), bound("x")), "a blank or unreadable box is no limit");
    }

    #[test]
    fn sorting_follows_the_pipeline_for_stage_and_reverses_for_descending() {
        let mut rows = vec![
            row("b", "Zed", 300, Some(Stage::Paid), Some("2026-03-02")),
            row("A", "amy", 100, Some(Stage::Quote), Some("2026-03-03")),
            row("c", "Bob", 200, Some(Stage::Delivered), Some("2026-03-01")),
            row("d", "Cy", 200, None, None),
        ];
        pur_sort(&mut rows, "item", false);
        assert_eq!(names(&rows), ["A", "b", "c", "d"], "item ignores case");
        pur_sort(&mut rows, "supplier", false);
        assert_eq!(names(&rows), ["A", "c", "d", "b"]);
        pur_sort(&mut rows, "price", true);
        assert_eq!(names(&rows)[0], "b");
        pur_sort(&mut rows, "stage", false);
        assert_eq!(names(&rows), ["d", "A", "c", "b"], "no stage, then quote, delivered, paid");
        pur_sort(&mut rows, "date", false);
        assert_eq!(names(&rows), ["d", "c", "b", "A"]);
        pur_sort(&mut rows, "date", true);
        assert_eq!(names(&rows), ["A", "b", "c", "d"]);
    }

    #[test]
    fn a_shift_range_runs_between_the_anchor_and_the_click_in_either_direction() {
        let ids: Vec<Uuid> = (0..5).map(|_| uid()).collect();
        assert_eq!(range_between(&ids, ids[1], ids[3]), ids[1..=3]);
        assert_eq!(range_between(&ids, ids[3], ids[1]), ids[1..=3]);
        assert_eq!(range_between(&ids, ids[2], ids[2]), vec![ids[2]]);
        assert_eq!(range_between(&ids, uid(), ids[4]), vec![ids[4]], "an anchor no longer shown selects the click alone");
    }

    #[test]
    fn only_a_move_to_an_earlier_stage_needs_a_reason() {
        assert!(is_back(Some(Stage::Delivered), Stage::Deposit));
        assert!(!is_back(Some(Stage::Delivered), Stage::Delivered));
        assert!(!is_back(Some(Stage::Quote), Stage::Paid));
        assert!(!is_back(None, Stage::Quote), "an imported purchase with no stage has no back");
    }

    #[test]
    fn remembered_choices_use_the_documented_keys_and_survive_missing_fields() {
        assert_eq!(prefs_key(Uuid::nil()), "fin-purchases-00000000-0000-0000-0000-000000000000");
        assert_eq!(defaults_key(Uuid::nil()), "fin-purchase-defaults-00000000-0000-0000-0000-000000000000");
        let p: Prefs = serde_json::from_str(r#"{"view":"Table","desc":true}"#).unwrap();
        assert_eq!((p.view.as_str(), p.sort.as_str(), p.desc), ("Table", "date", true));
        let d = Defaults { supplier: "Holcim".into(), stage: Some(Stage::Deposit) };
        assert_eq!(serde_json::from_str::<Defaults>(&serde_json::to_string(&d).unwrap()).unwrap(), d);
    }

    fn form() -> PurchaseInput {
        PurchaseInput {
            item_name: "Cement".into(),
            supplier: "Holcim".into(),
            actual: "1,000".into(),
            discount: "100".into(),
            stage: Stage::Quote,
            delivery_date: parse_day("2026-03-01"),
            down: String::new(),
            down_date: None,
            full: String::new(),
            full_date: None,
            full_includes_charges: false,
            boq_items: vec![],
            charges: vec![ChargeInput { id: None, date: None, description: "Hauling".into(), amount: "200".into(), paid: false }],
            batches: vec![],
            duplicate_ok: false,
        }
    }

    #[test]
    fn the_live_figures_come_from_the_engine_and_the_stage_it_would_save_as() {
        let l = live(&form()).unwrap();
        assert_eq!((l.effective, l.paid, l.balance, l.stage, l.gate), (Cents(110_000), Cents(0), Cents(110_000), Stage::Quote, None));
        let down = live(&PurchaseInput { down: "300".into(), ..form() }).unwrap();
        assert_eq!((down.stage, down.paid), (Stage::Deposit, Cents(30_000)), "a down payment moves a quote to Deposit");
        let batch = |received| BatchInput { id: None, quantity: "2".into(), unit: String::new(), date: None, received };
        let got = live(&PurchaseInput { batches: vec![batch(true), batch(true)], ..form() }).unwrap();
        assert_eq!(got.stage, Stage::Delivered, "every batch received");
        let unpaid = live(&PurchaseInput { stage: Stage::Paid, ..form() }).unwrap();
        assert_eq!(unpaid.gate, Some("Record a payment before setting Paid"), "the gate's words");
        assert!(live(&PurchaseInput { actual: "0".into(), ..form() }).is_none(), "an invalid form has no figures");
    }

    #[test]
    fn the_charge_total_and_a_stored_row_round_trip_into_the_form() {
        let mut r = row("Rebar", "Steel Co", 50_000, Some(Stage::Quote), Some("2026-03-01"));
        r.charges = vec![ChargeRow { id: uid(), origin: "native".into(), version: 1, date: None, description: "Hauling".into(), amount: Cents(1_500).into(), paid: Some(false) }];
        r.batches = vec![BatchRow { id: uid(), origin: "native".into(), version: 1, quantity: "2".into(), unit: None, date: None, received: Some(true) }];
        assert_eq!(charges_sum(&r), Cents(1_500));
        let i = r.input();
        assert!(live(&i).is_some(), "what the row sends back is valid");
        assert_eq!((i.charges[0].paid, i.batches[0].received, i.charges[0].id.is_some()), (false, true, true));
    }

    #[test]
    fn csv_cells_are_quoted_for_commas_quotes_and_line_breaks() {
        assert_eq!(csv_cell("Cement"), "Cement");
        assert_eq!(csv_cell("Nails, 3 inch"), "\"Nails, 3 inch\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn a_cell_a_spreadsheet_would_run_as_a_formula_gets_a_leading_apostrophe() {
        for lead in ["=SUM(A1)", "+1", "-1", "@cmd", "\tTab", "\rReturn"] {
            let cell = csv_cell(lead);
            assert!(cell.trim_matches('"').starts_with('\''), "{lead:?} is guarded, got {cell:?}");
        }
        assert_eq!(csv_cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_cell("=1,2"), "\"'=1,2\"", "guarded first, then quoted");
        assert_eq!(csv_cell("a=b"), "a=b", "only the first character counts");
        assert_eq!(csv_cell(""), "");
    }

    #[test]
    fn the_csv_has_a_byte_order_mark_the_header_plain_amounts_and_iso_dates() {
        let mut r = row("Cement, grey", "Holcim", 150_000, Some(Stage::Paid), Some("2026-03-01"));
        r.down = Some(Cents(50_000).into());
        r.full = Some(Cents(100_000).into());
        r.full_includes_charges = Some(false);
        r.paid = Cents(150_000);
        r.balance = Cents(0);
        let text = purchases_csv(&[&r], &[]);
        assert!(text.starts_with('\u{feff}'), "UTF-8 byte order mark first");
        let lines: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(lines.len(), 2, "header and one row");
        assert_eq!(lines[0], "Item,Supplier,Stage,Delivery date,Price,Discount,Effective price,Down payment,Full payment,Paid charges,Paid,Balance,BOQ items,Files");
        assert_eq!(lines[1], "\"Cement, grey\",Holcim,Paid,2026-03-01,1500.00,,1500.00,500.00,1000.00,0.00,1500.00,0.00,,");
    }

    #[test]
    fn an_empty_selection_is_only_the_header_and_the_file_name_is_safe() {
        let text = purchases_csv(&[], &[]);
        assert_eq!(text.trim_start_matches('\u{feff}').split("\r\n").count(), 1);
        assert_eq!(plain(Cents(5)), "0.05");
        assert_eq!(plain(Cents(123_456_789)), "1234567.89");
        let day = parse_day("2026-12-07").unwrap();
        assert_eq!(csv_file_name("Villa: Phase 2/3", day), "Villa- Phase 2-3-purchases-2026-12-07.csv");
        assert_eq!(csv_file_name("  ", day), "project-purchases-2026-12-07.csv");
    }
}

//! The costing view of a Financial project (Phase 16C; D-91; BMP-325-01/02, 790-05/06): the four headline figures, the purchases,
//! the BOQ, the incomes and every receipt picture on one printable page. Every figure and every total row is the server's
//! (`TotalsReply`, the purchase summary); the page adds nothing up, so it can never disagree with the dashboard (790-06).

use chrono::Utc;
use dioxus::prelude::*;
use shared::financial::{Amount, AttachmentRow, BoqRow, IncomeRow, ProjectRow, PurchaseBoard, PurchaseRow, TotalsReply};
use shared::residential::manila_today;
use uuid::Uuid;

use super::financial::{can_view, date, denied, use_entry, FinNav, EPOCH};
use super::financial_closeout::status_look;
use super::financial_purchases::stage_label;
use super::financial_receipts::Gallery;
use crate::api;
use crate::components::ui::{EmptyState, Pill, SkeletonPage};
use crate::state::use_app;
use crate::Route;

/// The four cards, read straight from the totals: BOQ total (budget), purchases (committed), variance (BOQ minus purchases)
/// and the cash balance (income minus what was disbursed).
pub(crate) fn cards(t: &TotalsReply) -> [(&'static str, &'static str, Amount); 4] {
    [
        ("budget", "BOQ total", t.budget.clone()),
        ("committed", "Purchases", t.committed.clone()),
        ("variance", "Variance (BOQ minus purchases)", t.variance.clone()),
        ("cash", "Cash balance (income minus paid out)", t.cash.clone()),
    ]
}

/// The records that have receipt pictures, each with its name and its pictures in order.
pub(crate) fn receipt_groups(purchases: &[PurchaseRow], incomes: &[IncomeRow]) -> Vec<(String, Vec<AttachmentRow>)> {
    let mut out: Vec<(String, Vec<AttachmentRow>)> = purchases.iter().filter(|p| !p.files.is_empty()).map(|p| (format!("Purchase: {}", p.item_name), p.files.clone())).collect();
    out.extend(incomes.iter().filter(|i| !i.files.is_empty()).map(|i| {
        let who = i.source.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "income".into());
        (format!("Income: {who}, {}", date(i.date)), i.files.clone())
    }));
    out
}

fn text(a: &Option<Amount>) -> String {
    a.as_ref().map(|a| a.text.clone()).unwrap_or_else(|| "\u{2014}".into())
}

fn cents(a: &Option<Amount>) -> String {
    a.as_ref().map(|a| a.cents.to_string()).unwrap_or_default()
}

#[component]
pub fn CostingPage(id: Uuid) -> Element {
    let app = use_app();
    use_entry(app);
    let project = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<ProjectRow>(&format!("/financial/projects/{id}")).await.map_err(|e| e.message())
    }));
    let totals = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<TotalsReply>(&format!("/financial/projects/{id}/totals")).await.map_err(|e| e.message())
    }));
    let board = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<PurchaseBoard>(&format!("/financial/projects/{id}/purchases")).await.map_err(|e| e.message())
    }));
    let boq = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<Vec<BoqRow>>(&format!("/financial/projects/{id}/boq")).await.map_err(|e| e.message())
    }));
    let incomes = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<Vec<IncomeRow>>(&format!("/financial/projects/{id}/incomes")).await.map_err(|e| e.message())
    }));
    let mut viewing = use_signal(|| None::<(Vec<AttachmentRow>, usize)>);
    if !can_view(app) {
        return denied("fin-denied", "Financial records aren't open to you", "Ask the Office Admin for \u{201c}See Financial records\u{201d} in Access.");
    }
    let (Some(project), Some(totals), Some(board), Some(boq), Some(incomes)) =
        (project.read().clone(), totals.read().clone(), board.read().clone(), boq.read().clone(), incomes.read().clone())
    else {
        return rsx! { SkeletonPage {} };
    };
    let (Ok(project), Ok(t), Ok(board), Ok(boq), Ok(incomes)) = (project, totals, board, boq, incomes) else {
        return rsx! { div { class: "card p-6", "data-testid": "fin-missing", EmptyState { icon: "alert", title: "This project doesn't exist or isn't open to you." } } };
    };
    let groups = receipt_groups(&board.purchases, &incomes);
    let s = board.summary;
    let status = project.status.clone().map(|s| status_look(&s));
    let thead = "text-left text-muted";
    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "fin-costing",
            FinNav { current: "overview" }
            div { class: "flex flex-wrap items-center gap-3 no-print",
                Link { to: Route::FinancialProject { id: id }, class: "text-sm text-accent hover:underline", "data-testid": "fin-cost-back", "\u{2190} Back to the project" }
                button { class: "btn-secondary text-sm ml-auto", "data-testid": "fin-cost-print", onclick: move |_| { let _ = document::eval("window.print()"); }, "Print" }
            }
            // The sheet is one table, so its header (project, client, status, dates) repeats on every printed page.
            table { class: "cost-sheet w-full table-fixed", "data-testid": "fin-cost-sheet",
                thead {
                    tr { td { class: "pb-3",
                        div { class: "space-y-1", "data-testid": "fin-cost-header",
                            div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-1",
                                h1 { class: "text-2xl font-semibold tracking-tight", "data-testid": "fin-cost-title", "{project.name}" }
                                if let Some((tone, words)) = status {
                                    Pill { tone: tone, text: words }
                                }
                            }
                            div { class: "flex flex-wrap gap-x-4 text-sm text-muted",
                                if !project.client.is_empty() { span { "data-testid": "fin-cost-client", "Client: {project.client}" } }
                                span { "data-testid": "fin-cost-start", "Started {date(project.start_date)}" }
                                span { "data-testid": "fin-cost-printed", "Printed {date(Some(manila_today(Utc::now())))}" }
                            }
                        }
                    } }
                }
                tbody {
                    tr { td {
                        div { class: "space-y-5",
                            div { class: "grid grid-cols-2 lg:grid-cols-4 gap-3", "data-testid": "fin-cost-cards",
                                for (key, label, amount) in cards(&t) {
                                    div { key: "{key}", class: "card p-4",
                                        p { class: "eyebrow", "{label}" }
                                        p { class: "text-lg font-semibold tabular-nums", "data-testid": "fin-cost-card-{key}", "data-cents": "{amount.cents}", "{amount.text}" }
                                    }
                                }
                            }
                            section { class: "space-y-2", "data-testid": "fin-cost-purchases",
                                h2 { class: "text-sm font-semibold", "Purchases" }
                                div { class: "card overflow-x-auto",
                                    table { class: "w-full text-sm min-w-[40rem]",
                                        thead { tr { class: "{thead}",
                                            th { class: "py-2 px-3 font-medium", "Item" }
                                            th { class: "py-2 px-3 font-medium", "Supplier" }
                                            th { class: "py-2 px-3 font-medium", "Stage" }
                                            th { class: "py-2 px-3 font-medium", "Delivery date" }
                                            th { class: "py-2 px-3 font-medium text-right", "Effective price" }
                                            th { class: "py-2 px-3 font-medium text-right", "Paid" }
                                            th { class: "py-2 px-3 font-medium text-right", "Balance" }
                                        } }
                                        tbody {
                                            if board.purchases.is_empty() {
                                                tr { td { colspan: "7", class: "py-3 px-3 text-muted", "data-testid": "fin-cost-purchases-none", "No purchases." } }
                                            }
                                            for p in board.purchases.iter() {
                                                tr { key: "{p.id}", class: "border-t border-line", "data-testid": "fin-cost-purchase",
                                                    td { class: "py-2 px-3 font-medium", "{p.item_name}" }
                                                    td { class: "py-2 px-3", {p.supplier.clone().unwrap_or_default()} }
                                                    td { class: "py-2 px-3", {p.stage.map(stage_label).unwrap_or("No stage")} }
                                                    td { class: "py-2 px-3", "{date(p.delivery_date)}" }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "{p.effective.format()}" }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "{p.paid.format()}" }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "{p.balance.format()}" }
                                                }
                                            }
                                            tr { class: "border-t border-line font-semibold", "data-testid": "fin-cost-purchases-total",
                                                td { colspan: "4", class: "py-2 px-3", "Total" }
                                                td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{s.committed.0}", "{s.committed.format()}" }
                                                td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{s.paid.0}", "{s.paid.format()}" }
                                                td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{s.balance.0}", "{s.balance.format()}" }
                                            }
                                        }
                                    }
                                }
                            }
                            section { class: "space-y-2", "data-testid": "fin-cost-boq",
                                h2 { class: "text-sm font-semibold", "Bill of quantities" }
                                div { class: "card overflow-x-auto",
                                    table { class: "w-full text-sm min-w-[32rem]",
                                        thead { tr { class: "{thead}",
                                            th { class: "py-2 px-3 font-medium", "Item" }
                                            th { class: "py-2 px-3 font-medium text-right", "Quantity" }
                                            th { class: "py-2 px-3 font-medium", "Unit" }
                                            th { class: "py-2 px-3 font-medium text-right", "Unit price" }
                                            th { class: "py-2 px-3 font-medium text-right", "Total" }
                                        } }
                                        tbody {
                                            if boq.is_empty() {
                                                tr { td { colspan: "5", class: "py-3 px-3 text-muted", "data-testid": "fin-cost-boq-none", "No BOQ items." } }
                                            }
                                            for b in boq.iter() {
                                                tr { key: "{b.id}", class: "border-t border-line", "data-testid": "fin-cost-boq-row",
                                                    td { class: "py-2 px-3 font-medium", "{b.name}" }
                                                    td { class: "py-2 px-3 text-right tabular-nums", {b.quantity.clone().unwrap_or_else(|| "\u{2014}".into())} }
                                                    td { class: "py-2 px-3", {b.unit.clone().unwrap_or_default()} }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "{text(&b.unit_price)}" }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{cents(&b.total)}", "{text(&b.total)}" }
                                                }
                                            }
                                            tr { class: "border-t border-line font-semibold", "data-testid": "fin-cost-boq-total",
                                                td { colspan: "4", class: "py-2 px-3", "Total" }
                                                td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{t.budget.cents}", "{t.budget.text}" }
                                            }
                                        }
                                    }
                                }
                            }
                            section { class: "space-y-2", "data-testid": "fin-cost-incomes",
                                h2 { class: "text-sm font-semibold", "Incomes" }
                                div { class: "card overflow-x-auto",
                                    table { class: "w-full text-sm min-w-[28rem]",
                                        thead { tr { class: "{thead}",
                                            th { class: "py-2 px-3 font-medium", "Date" }
                                            th { class: "py-2 px-3 font-medium", "Source" }
                                            th { class: "py-2 px-3 font-medium", "Category" }
                                            th { class: "py-2 px-3 font-medium text-right", "Amount" }
                                        } }
                                        tbody {
                                            if incomes.is_empty() {
                                                tr { td { colspan: "4", class: "py-3 px-3 text-muted", "data-testid": "fin-cost-incomes-none", "No incomes." } }
                                            }
                                            for i in incomes.iter() {
                                                tr { key: "{i.id}", class: "border-t border-line", "data-testid": "fin-cost-income",
                                                    td { class: "py-2 px-3", "{date(i.date)}" }
                                                    td { class: "py-2 px-3", {i.source.clone().unwrap_or_default()} }
                                                    td { class: "py-2 px-3", {i.category.clone().unwrap_or_default()} }
                                                    td { class: "py-2 px-3 text-right tabular-nums", "{text(&i.amount)}" }
                                                }
                                            }
                                            tr { class: "border-t border-line font-semibold", "data-testid": "fin-cost-incomes-total",
                                                td { colspan: "3", class: "py-2 px-3", "Total" }
                                                td { class: "py-2 px-3 text-right tabular-nums", "data-cents": "{t.income.cents}", "{t.income.text}" }
                                            }
                                        }
                                    }
                                }
                            }
                            section { class: "space-y-2", "data-testid": "fin-cost-receipts",
                                h2 { class: "text-sm font-semibold", "Receipts" }
                                if groups.is_empty() {
                                    p { class: "hint", "data-testid": "fin-cost-receipts-none", "No receipt pictures yet." }
                                }
                                for (label, files) in groups {
                                    div { key: "{label}", class: "cost-group space-y-1", "data-testid": "fin-cost-group",
                                        p { class: "text-sm font-medium", "{label}" }
                                        ul { class: "flex flex-wrap gap-2",
                                            for (n, f) in files.clone().into_iter().enumerate() {
                                                li { key: "{f.id}",
                                                    button { r#type: "button", class: "block w-24 h-24 rounded-md border border-line overflow-hidden bg-hover cost-thumb", "data-testid": "fin-cost-thumb", "aria-label": "Open {f.file_name}",
                                                        onclick: {
                                                            let files = files.clone();
                                                            move |_| viewing.set(Some((files.clone(), n)))
                                                        },
                                                        if f.stored {
                                                            img { class: "w-full h-full object-cover", src: "/api/financial/attachments/{f.id}", alt: "{f.file_name}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } }
                }
            }
            if let Some((files, start)) = viewing() {
                Gallery { files: files, start: start, on_close: move |_| viewing.set(None) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use shared::financial::AttachmentRow;
    use shared::money::{Cents, Sanity, StageCounts};

    fn amount(c: i64) -> Amount {
        Cents(c).into()
    }

    fn totals() -> TotalsReply {
        TotalsReply {
            project_id: Uuid::nil(),
            budget: amount(1_000_000),
            committed: amount(640_000),
            paid: amount(500_000),
            pending: amount(140_000),
            pending_by_purchase: amount(140_000),
            overpaid: amount(0),
            committed_balance: amount(360_000),
            income: amount(800_000),
            cash: amount(300_000),
            variance: amount(360_000),
            used_permille: Some(640),
            sanity: Sanity { ok: true, has_warnings: false, discrepancies: vec![] },
            ambiguous_purchases: 0,
            open_review_items: 0,
            stage_counts: StageCounts::default(),
            boq_done: 0,
            boq_total: 0,
            top_remaining: vec![],
            badge: "Reconciled".into(),
        }
    }

    fn file(n: u128) -> AttachmentRow {
        AttachmentRow {
            id: Uuid::from_u128(n),
            origin: "native".into(),
            version: 1,
            owner_type: "purchase".into(),
            owner_id: Uuid::nil(),
            ordinal: 0,
            file_name: format!("r{n}.webp"),
            content_type: None,
            size_bytes: 1,
            stored: true,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn the_four_cards_read_the_variance_and_cash_from_the_totals_and_add_nothing_up() {
        let t = totals();
        let got = cards(&t);
        let ids: Vec<&str> = got.iter().map(|c| c.0).collect();
        assert_eq!(ids, ["budget", "committed", "variance", "cash"]);
        assert_eq!(got[2].2, t.variance, "variance is the server's, not committed minus budget worked out here");
        assert_eq!(got[3].2, t.cash, "cash is the server's");
        let mut other = totals();
        other.variance = amount(7);
        other.cash = amount(9);
        assert_eq!((cards(&other)[2].2.cents, cards(&other)[3].2.cents), (7, 9), "whatever the server says is what shows");
    }

    #[test]
    fn only_records_with_pictures_make_a_receipt_group() {
        assert!(receipt_groups(&[], &[]).is_empty());
        let income = IncomeRow {
            id: Uuid::from_u128(5),
            origin: "native".into(),
            version: 1,
            project_id: Uuid::nil(),
            date: None,
            amount: None,
            source: Some("Client".into()),
            category: None,
            notes: None,
            files: vec![file(1), file(2)],
            created_at: Utc::now(),
        };
        let bare = IncomeRow { files: vec![], ..income.clone() };
        let groups = receipt_groups(&[], &[income, bare]);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].0.starts_with("Income: Client"));
        assert_eq!(groups[0].1.len(), 2);
    }
}

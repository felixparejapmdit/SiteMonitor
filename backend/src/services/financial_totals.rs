//! A project's dashboard figures, read from the database. The route (`routes::financial`, after its
//! `ViewFinancial` check) and the BMP import's reconciliation (`financial_import`) share it.

use sea_orm::ConnectionTrait;
use shared::financial::{Board, RemainingItem, TotalsReply};
use shared::money::{self, BoqLine, BoqStatus, Cents, Charge, ProjectStatus, Purchase, PurchaseLine, Qty, Stage};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::financial_write::{self as write, stmt, BOQ_ORDER, OPEN_REVIEWS_OF_PROJECT};

fn cents(r: &sea_orm::QueryResult, col: &str) -> AppResult<Option<Cents>> {
    Ok(r.try_get::<Option<i64>>("", col)?.map(Cents))
}

/// A project's figures as the dashboard shows them, read from the database (no permission check: the caller does it).
pub async fn project_totals(db: &impl ConnectionTrait, id: Uuid) -> AppResult<TotalsReply> {
    let project = db
        .query_one(stmt(&format!("SELECT p.source_id, p.status, p.returned_cents, {OPEN_REVIEWS_OF_PROJECT} AS open_reviews FROM bmp_projects p WHERE p.id = $1"), vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("project"))?;
    let status = project.try_get::<Option<String>>("", "status")?.and_then(|s| ProjectStatus::parse(&s));
    let returned = cents(&project, "returned_cents")?;
    let open_reviews: i64 = project.try_get("", "open_reviews")?;

    let boq = db
        .query_all(stmt(&format!("SELECT id, item_name, quantity_e4, est_unit_cents, est_total_cents FROM bmp_boq_items WHERE project_id = $1 {BOQ_ORDER}"), vec![id.into()]))
        .await?
        .iter()
        .map(|r| {
            Ok(BoqLine {
                id: r.try_get::<Uuid>("", "id")?.to_string(),
                name: r.try_get("", "item_name")?,
                quantity: r.try_get::<Option<i64>>("", "quantity_e4")?.map(Qty),
                est_unit: cents(r, "est_unit_cents")?,
                est_total: cents(r, "est_total_cents")?,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;

    let charges = db.query_all(stmt("SELECT purchase_id, amount_cents, paid FROM bmp_charges WHERE project_id = $1 ORDER BY purchase_id, created_at, id", vec![id.into()])).await?;
    let mut charges_of: std::collections::HashMap<Uuid, Vec<Charge>> = std::collections::HashMap::new();
    for c in &charges {
        charges_of.entry(c.try_get("", "purchase_id")?).or_default().push(Charge { amount: Cents(c.try_get("", "amount_cents")?), paid: c.try_get("", "paid")? });
    }
    let purchases = db
        .query_all(stmt(
            "SELECT id, item_name, actual_cents, discount_cents, down_cents, full_cents, full_includes_charges FROM bmp_purchases WHERE project_id = $1 ORDER BY source_created_at NULLS LAST, created_at, id",
            vec![id.into()],
        ))
        .await?
        .iter()
        .map(|r| {
            let pid: Uuid = r.try_get("", "id")?;
            Ok(PurchaseLine {
                id: pid.to_string(),
                name: r.try_get("", "item_name")?,
                money: Purchase {
                    actual: cents(r, "actual_cents")?,
                    discount: cents(r, "discount_cents")?,
                    down: cents(r, "down_cents")?,
                    full: cents(r, "full_cents")?,
                    full_includes_charges: r.try_get("", "full_includes_charges")?,
                    charges: charges_of.remove(&pid).unwrap_or_default(),
                },
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let incomes = db
        .query_all(stmt("SELECT amount_cents FROM bmp_incomes WHERE project_id = $1", vec![id.into()]))
        .await?
        .iter()
        .map(|r| Ok(cents(r, "amount_cents")?.unwrap_or_default()))
        .collect::<AppResult<Vec<_>>>()?;

    let overflow = |_| AppError::bad("These amounts are too large to add up.");
    let totals = money::totals(&boq, &purchases, &incomes).map_err(overflow)?;
    let sanity = money::verify(&id.to_string(), status, returned, &boq, &purchases, &incomes).map_err(overflow)?;
    let ambiguous = purchases.iter().filter(|p| p.money.full_payment_is_ambiguous()).count() as i64;

    let stages = db
        .query_all(stmt("SELECT stage FROM bmp_purchases WHERE project_id = $1", vec![id.into()]))
        .await?
        .iter()
        .map(|r| Ok(r.try_get::<Option<String>>("", "stage")?.as_deref().and_then(Stage::parse)))
        .collect::<AppResult<Vec<_>>>()?;
    let rows = write::boq_rows(db, id).await?;
    let statuses: Vec<BoqStatus> = rows.iter().map(|r| r.status).collect();
    let (boq_done, boq_total) = money::completion(&statuses);
    let top_remaining = money::top_remaining(&statuses, 5)
        .into_iter()
        .map(|i| RemainingItem {
            id: rows[i].id,
            name: rows[i].name.clone(),
            total: rows[i].total.clone().unwrap_or_else(|| Cents::ZERO.into()),
            status: rows[i].status,
        })
        .collect();
    let board = Board { stage_counts: money::stage_counts(stages), boq_done, boq_total, top_remaining };
    Ok(TotalsReply::new(id, totals, sanity, ambiguous, open_reviews, board))
}

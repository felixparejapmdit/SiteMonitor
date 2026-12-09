//! Closeout, reopen and the ledger read (Phase 16A; BMP-201-11, 222, 249, 675, 1024-M02/M03/M09; D-86, D-87).
//!
//! Same contract as the other Financial write paths: each function runs in the caller's transaction,
//! checks its permission first, locks the project row, checks the version, writes and appends one audit
//! row (CLOSEOUT or REOPEN, with before and after). Nothing here commits. Writes stay allowed on a closed
//! project (D-80). The returned amount is never a ledger outflow (222-05; owner question O-19).

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use shared::financial::{CloseoutRequest, CloseoutStatus, ReopenRequest};
use shared::financial_ledger::{ledger, Ledger};
use shared::money::Cents;
use shared::residential::manila_today;
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::financial_import::manila_midnight;
use crate::services::financial_income::income_rows;
use crate::services::financial_purchase::purchase_board;
use crate::services::financial_write::{audit, count, project_state, reason, sealed_text, stale, stmt, Entry};
use crate::state::CurrentUser;

const MAX_LINE: usize = 200;
const MAX_NOTES: usize = 2000;

fn too_large<E>(_: E) -> AppError {
    AppError::bad("These amounts are too large to add up.")
}

/// Income minus paid, signed: the closeout's default return is `max(0, surplus)`.
pub async fn surplus(db: &impl ConnectionTrait, project: Uuid) -> AppResult<Cents> {
    let paid = purchase_board(db, project).await?.summary.paid;
    let income = Cents::sum(income_rows(db, project).await?.iter().map(|i| Cents(i.amount.as_ref().map_or(0, |a| a.cents)))).map_err(too_large)?;
    income.checked_sub(paid).map_err(too_large)
}

/// A project's ledger, built from its purchase board and its incomes (D-87).
pub async fn project_ledger(db: &impl ConnectionTrait, project: Uuid) -> AppResult<Ledger> {
    let board = purchase_board(db, project).await?;
    let incomes = income_rows(db, project).await?;
    ledger(&board.purchases, &incomes).map_err(too_large)
}

fn line(what: &str, text: &str, max: usize) -> AppResult<String> {
    let t = text.trim();
    if t.chars().count() > max {
        return Err(AppError::bad(format!("Keep the {what} under {max} characters.")));
    }
    Ok(t.to_string())
}

/// Closeout counts the purchases' money, so an unsettled owner question about it comes first (D-86).
async fn refuse_open_review(db: &impl ConnectionTrait, project: Uuid) -> AppResult<()> {
    let open = count(
        db,
        "SELECT count(*) AS n FROM bmp_review_items r JOIN bmp_purchases p ON p.source_id = r.source_key \
         WHERE p.project_id = $1 AND r.collection = 'purchases' AND r.status = 'Open' AND r.kind IN ('AmbiguousFullPayment', 'MissingFlag')",
        project,
    )
    .await?;
    if open > 0 {
        return Err(AppError::Conflict("Settle the open review items first: they change the totals a closeout records.".into()));
    }
    Ok(())
}

/// Audits or completes a project (D-86). Completed also records the return (the Manila day, the amount, the
/// reference). Completed goes back to Audited only through `reopen`; Completed to Completed edits the closeout.
pub async fn closeout(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, req: &CloseoutRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let auditor = line("auditor's name", &req.auditor, MAX_LINE)?;
    let reference = line("reference", &req.reference, MAX_LINE)?;
    let notes = line("notes", &req.notes, MAX_NOTES)?;
    let before = project_state(db, project).await?;
    stale(req.version, before.version)?;
    if before.status.as_deref() == Some("completed") && req.status == CloseoutStatus::Audited {
        return Err(AppError::Conflict("This project is completed. Reopen it first to take it back to Audited.".into()));
    }
    refuse_open_review(db, project).await?;
    let now = Utc::now();
    match req.status {
        CloseoutStatus::Audited => {
            db.execute(stmt(
                "UPDATE bmp_projects SET status = 'audited', audited_at = COALESCE(audited_at, $2), audited_by_sealed = $3, closeout_notes_sealed = $4, \
                 version = version + 1, updated_at = now() WHERE id = $1",
                vec![project.into(), now.into(), sealed_text(&auditor)?.into(), sealed_text(&notes)?.into()],
            ))
            .await?;
        }
        CloseoutStatus::Completed => {
            let today = manila_today(now);
            let day = req.return_date.unwrap_or(today);
            if day > today {
                return Err(AppError::bad("The return date can't be in the future."));
            }
            let cap = surplus(db, project).await?.at_least_zero();
            let returned = if req.returned.trim().is_empty() {
                cap
            } else {
                Cents::parse_input(&req.returned).map_err(|e| AppError::bad(format!("Returned amount: {e}")))?
            };
            if returned > cap {
                return Err(AppError::bad(format!("The returned amount can't be more than the surplus, {}.", cap.format())));
            }
            let closed = manila_midnight(day).ok_or_else(|| AppError::bad("That return date can't be used."))?;
            db.execute(stmt(
                "UPDATE bmp_projects SET status = 'completed', audited_at = COALESCE(audited_at, $2), closed_at = $3, returned_cents = $4, return_ref_sealed = $5, \
                 audited_by_sealed = $6, closeout_notes_sealed = $7, version = version + 1, updated_at = now() WHERE id = $1",
                vec![project.into(), now.into(), closed.into(), returned.0.into(), sealed_text(&reference)?.into(), sealed_text(&auditor)?.into(), sealed_text(&notes)?.into()],
            ))
            .await?;
        }
    }
    let after = project_state(db, project).await?;
    audit(db, me, Entry { entity: "project", id: project, project, action: "CLOSEOUT", before: Some(before.snapshot()), after: Some(after.snapshot()), reason: None }).await
}

/// Takes a closed project back to active (D-86): clears the dates, the returned amount and the reference,
/// keeps the auditor and the notes (as BMP). Needs a reason.
pub async fn reopen(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, req: &ReopenRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    if req.reason.trim().is_empty() {
        return Err(AppError::bad("Say why this project is being reopened."));
    }
    let why = reason(&req.reason)?;
    let before = project_state(db, project).await?;
    stale(req.version, before.version)?;
    if !matches!(before.status.as_deref(), Some("audited" | "completed")) {
        return Err(AppError::Conflict("This project isn't closed.".into()));
    }
    db.execute(stmt(
        "UPDATE bmp_projects SET status = 'active', audited_at = NULL, audited_at_raw = NULL, closed_at = NULL, closed_at_raw = NULL, returned_cents = NULL, \
         return_ref_sealed = NULL, version = version + 1, updated_at = now() WHERE id = $1",
        vec![project.into()],
    ))
    .await?;
    let after = project_state(db, project).await?;
    audit(db, me, Entry { entity: "project", id: project, project, action: "REOPEN", before: Some(before.snapshot()), after: Some(after.snapshot()), reason: Some(why) }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::financial_income::create_income;
    use crate::services::financial_income::tests::{day, income_form, purchase_form, setup, Fx};
    use crate::services::financial_purchase::create_purchase;
    use crate::services::financial_write::detail;
    use crate::services::financial_write::tests::audits;
    use chrono::Duration;
    use shared::financial::PurchaseInput;
    use shared::money::{verify, DiscrepancyKind, ProjectStatus, PurchaseLine};

    /// Income 1,000.00 and one purchase paid 600.00: the surplus is 400.00.
    async fn funded(fx: &Fx) {
        create_income(&fx.txn, &fx.editor, fx.project, &income_form("1000", "Client")).await.unwrap();
        create_purchase(&fx.txn, &fx.editor, fx.project, &purchase_form("Cement", "600", true)).await.unwrap();
    }

    fn req(version: i32, status: CloseoutStatus) -> CloseoutRequest {
        CloseoutRequest { version, status, returned: String::new(), return_date: None, reference: String::new(), auditor: "Ann".into(), notes: "Reconciled".into() }
    }

    #[tokio::test]
    async fn closeout_audits_or_completes_with_the_return_and_reopen_clears_it() {
        let Some(fx) = setup().await else { return };
        funded(&fx).await;
        assert_eq!(surplus(&fx.txn, fx.project).await.unwrap(), Cents(40_000));
        assert!(matches!(closeout(&fx.txn, &fx.editor, fx.project, &req(1, CloseoutStatus::Audited)).await, Err(AppError::Forbidden(_))), "an editor can't close out");
        assert!(matches!(reopen(&fx.txn, &fx.editor, fx.project, &ReopenRequest { version: 1, reason: "x".into() }).await, Err(AppError::Forbidden(_))));
        assert!(matches!(closeout(&fx.txn, &fx.approver, fx.project, &req(9, CloseoutStatus::Audited)).await, Err(AppError::Conflict(_))), "a stale version");

        closeout(&fx.txn, &fx.approver, fx.project, &req(1, CloseoutStatus::Audited)).await.unwrap();
        let p = detail(&fx.txn, fx.project).await.unwrap();
        assert_eq!((p.status.as_deref(), p.version, p.auditor.as_str(), p.closeout_notes.as_str(), p.surplus), (Some("audited"), 2, "Ann", "Reconciled", Cents(40_000)));
        assert!(p.audited_at.is_some() && p.closed_at.is_none() && p.returned.is_none(), "audited sets no return");

        let done = |returned: &str, date| CloseoutRequest { returned: returned.into(), return_date: date, reference: "REF-1".into(), ..req(2, CloseoutStatus::Completed) };
        let today = manila_today(Utc::now());
        assert!(matches!(closeout(&fx.txn, &fx.approver, fx.project, &done("500", None)).await, Err(AppError::BadRequest(m)) if m.contains("400.00")), "above the surplus, with the surplus in words");
        assert!(matches!(closeout(&fx.txn, &fx.approver, fx.project, &done("-1", None)).await, Err(AppError::BadRequest(_))));
        assert!(matches!(closeout(&fx.txn, &fx.approver, fx.project, &done("1", Some(today + Duration::days(1)))).await, Err(AppError::BadRequest(m)) if m.contains("future")));
        closeout(&fx.txn, &fx.approver, fx.project, &done("", None)).await.unwrap();
        let p = detail(&fx.txn, fx.project).await.unwrap();
        assert_eq!((p.status.as_deref(), p.returned.as_ref().map(|a| a.cents), p.return_ref.as_str()), (Some("completed"), Some(40_000), "REF-1"), "blank means the whole surplus");
        assert_eq!(p.closed_at, manila_midnight(today), "the Manila day, never the UTC one");
        assert!(matches!(closeout(&fx.txn, &fx.approver, fx.project, &req(3, CloseoutStatus::Audited)).await, Err(AppError::Conflict(m)) if m.contains("Reopen")), "Completed goes back to Audited only through Reopen");
        closeout(&fx.txn, &fx.approver, fx.project, &CloseoutRequest { returned: "100".into(), return_date: Some(day(2)), ..req(3, CloseoutStatus::Completed) }).await.unwrap();
        let p = detail(&fx.txn, fx.project).await.unwrap();
        assert_eq!((p.returned.as_ref().map(|a| a.cents), p.closed_at, p.version), (Some(10_000), manila_midnight(day(2)), 4), "Completed to Completed edits the closeout");
        assert_eq!(audits(&fx.txn, "CLOSEOUT").await, 3, "one row per closeout");

        // The engine is content when the returned amount is the surplus.
        let board = purchase_board(&fx.txn, fx.project).await.unwrap();
        let lines: Vec<PurchaseLine> = board.purchases.iter().map(|r| PurchaseLine { id: r.id.to_string(), name: r.item_name.clone(), money: r.money() }).collect();
        let sane = verify("p", Some(ProjectStatus::Completed), Some(Cents(40_000)), &[], &lines, &[Cents(100_000)]).unwrap();
        assert!(sane.discrepancies.iter().all(|d| d.kind != DiscrepancyKind::CloseoutUnbalanced));

        let r = |reason: &str, version| ReopenRequest { version, reason: reason.into() };
        assert!(matches!(reopen(&fx.txn, &fx.approver, fx.project, &r(" ", 4)).await, Err(AppError::BadRequest(_))), "a reason is needed");
        reopen(&fx.txn, &fx.approver, fx.project, &r("Late invoice", 4)).await.unwrap();
        let p = detail(&fx.txn, fx.project).await.unwrap();
        assert_eq!((p.status.as_deref(), p.audited_at, p.closed_at, p.returned.is_none(), p.return_ref.as_str()), (Some("active"), None, None, true, ""), "dates, return and reference are cleared");
        assert_eq!((p.auditor.as_str(), p.closeout_notes.as_str()), ("Ann", "Reconciled"), "the auditor and the notes stay (as BMP)");
        assert_eq!(audits(&fx.txn, "REOPEN").await, 1);
        assert!(matches!(reopen(&fx.txn, &fx.approver, fx.project, &r("again", 5)).await, Err(AppError::Conflict(m)) if m.contains("isn't closed")));
    }

    #[tokio::test]
    async fn the_ledger_of_a_project_follows_its_purchases_and_incomes() {
        let Some(fx) = setup().await else { return };
        create_income(&fx.txn, &fx.editor, fx.project, &income_form("1000", "Client")).await.unwrap();
        create_purchase(&fx.txn, &fx.editor, fx.project, &PurchaseInput { delivery_date: Some(day(5)), ..purchase_form("Cement", "600", true) }).await.unwrap();
        let l = project_ledger(&fx.txn, fx.project).await.unwrap();
        assert_eq!(l.groups.len(), 2);
        assert_eq!((l.summary.income, l.summary.disbursed, l.summary.cash), (Cents(100_000), Cents(60_000), Cents(40_000)));
        assert_eq!(l.groups[0].balance, l.summary.cash, "the final balance is the cash");
    }
}

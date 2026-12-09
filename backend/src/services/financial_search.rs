//! The Financial quick search (Phase 16D; D-92; BMP-366-01..09): materials, sellers, BOQ items and projects, at most ten
//! of each, best first: a name that starts with the text, then a word that starts with it, then any substring.
//! Only plain columns are read (item names, suppliers, project names); sealed fields are never searched. The route
//! checks "See Financial records".

use sea_orm::ConnectionTrait;
use shared::financial::Amount;
use shared::financial_search::{parse, patterns, BoqHit, FinancialSearch, MaterialHit, Only, ProjectHit, SellerHit, GROUP_LIMIT, SCAN_LIMIT};
use shared::money::Cents;
use shared::Permission;
use uuid::Uuid;

use crate::error::AppResult;
use crate::services::financial_write::stmt;
use crate::state::CurrentUser;

/// Purchases with their effective price (as the engine works it out: net of discount, plus the charges). With a project
/// given, only its newest `SCAN_LIMIT` purchases are in scope (BMP-366-06). `$1` is the project.
const SCOPED: &str = "WITH scoped AS (
  SELECT p.id, p.project_id, p.item_name, p.supplier,
         GREATEST(0, GREATEST(0, COALESCE(p.actual_cents, 0) - COALESCE(p.discount_cents, 0))
           + COALESCE((SELECT SUM(c.amount_cents) FROM bmp_charges c WHERE c.purchase_id = p.id), 0))::BIGINT AS effective
  FROM bmp_purchases p
  WHERE $1::uuid IS NULL OR p.id IN (SELECT id FROM bmp_purchases WHERE project_id = $1 ORDER BY created_at DESC, id DESC LIMIT 40)
)";

/// `ORDER BY` for a text column: starts with, a word starts with, contains; then A to Z. `$3` and `$4` are the first two patterns.
fn best(col: &str) -> String {
    format!("ORDER BY CASE WHEN {col} ILIKE $3 ESCAPE '\\' THEN 0 WHEN {col} ILIKE $4 ESCAPE '\\' THEN 1 ELSE 2 END, lower({col})")
}

pub async fn search(db: &impl ConnectionTrait, me: &CurrentUser, project: Option<Uuid>, q: &str) -> AppResult<FinancialSearch> {
    me.require(Permission::ViewFinancial)?;
    let (only, text) = parse(q);
    let mut out = FinancialSearch::default();
    if text.is_empty() {
        return Ok(out);
    }
    debug_assert_eq!(SCAN_LIMIT, 40, "the scope in SCOPED");
    let [starts, word, any] = patterns(&text);
    let args = |extra: Vec<sea_orm::Value>| -> Vec<sea_orm::Value> {
        let mut v: Vec<sea_orm::Value> = vec![project.into(), any.clone().into(), starts.clone().into(), word.clone().into()];
        v.extend(extra);
        v
    };
    let limit = GROUP_LIMIT;

    if only.is_none_or(|o| o == Only::Materials) {
        let sql = format!(
            "{SCOPED} SELECT s.id, s.project_id, pr.name AS project_name, s.item_name, s.supplier, s.effective
             FROM scoped s JOIN bmp_projects pr ON pr.id = s.project_id
             WHERE s.item_name ILIKE $2 ESCAPE '\\' {} , s.id LIMIT {limit}",
            best("s.item_name")
        );
        for r in db.query_all(stmt(&sql, args(vec![]))).await? {
            out.materials.push(MaterialHit {
                id: r.try_get("", "id")?,
                project: r.try_get("", "project_id")?,
                project_name: r.try_get("", "project_name")?,
                item: r.try_get("", "item_name")?,
                supplier: r.try_get("", "supplier")?,
                price: Amount::from(Cents(r.try_get("", "effective")?)),
            });
        }
    }
    if only.is_none_or(|o| o == Only::Sellers) {
        let sql = format!(
            "{SCOPED} SELECT s.supplier, COUNT(*)::BIGINT AS n, COALESCE(SUM(s.effective), 0)::BIGINT AS spend
             FROM scoped s WHERE s.supplier ILIKE $2 ESCAPE '\\' GROUP BY s.supplier {} , s.supplier LIMIT {limit}",
            best("s.supplier")
        );
        for r in db.query_all(stmt(&sql, args(vec![]))).await? {
            let supplier: String = r.try_get("", "supplier")?;
            // Where a choice opens: the project with most of this supplier's purchases.
            let top = format!(
                "{SCOPED} SELECT s.project_id, pr.name FROM scoped s JOIN bmp_projects pr ON pr.id = s.project_id
                 WHERE s.supplier = $5 GROUP BY s.project_id, pr.name ORDER BY COUNT(*) DESC, pr.name, s.project_id LIMIT 1"
            );
            let Some(p) = db.query_one(stmt(&top, args(vec![supplier.clone().into()]))).await? else { continue };
            out.sellers.push(SellerHit {
                supplier,
                spend: Amount::from(Cents(r.try_get("", "spend")?)),
                purchases: r.try_get("", "n")?,
                project: p.try_get("", "project_id")?,
                project_name: p.try_get("", "name")?,
            });
        }
    }
    if only.is_none_or(|o| o == Only::Boq) {
        let sql = format!(
            "SELECT b.id, b.project_id, pr.name AS project_name, b.item_name
             FROM bmp_boq_items b JOIN bmp_projects pr ON pr.id = b.project_id
             WHERE b.item_name ILIKE $2 ESCAPE '\\' {} , b.id LIMIT {limit}",
            best("b.item_name")
        );
        for r in db.query_all(stmt(&sql, args(vec![]))).await? {
            out.boq.push(BoqHit { id: r.try_get("", "id")?, project: r.try_get("", "project_id")?, project_name: r.try_get("", "project_name")?, item: r.try_get("", "item_name")? });
        }
    }
    if only.is_none() {
        let sql = format!("SELECT pr.id, pr.name, pr.status FROM bmp_projects pr WHERE pr.name ILIKE $2 ESCAPE '\\' {} , pr.id LIMIT {limit}", best("pr.name"));
        for r in db.query_all(stmt(&sql, args(vec![]))).await? {
            out.projects.push(ProjectHit { id: r.try_get("", "id")?, name: r.try_get("", "name")?, status: r.try_get("", "status")? });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::financial_purchase::create_purchase;
    use crate::services::financial_write::tests::{item, project, start, who};
    use crate::services::financial_write::{create_project, insert_boq};
    use shared::financial::{ChargeInput, PurchaseInput};
    use shared::money::Stage;
    use shared::{Permission, UserRole};

    fn form(name: &str, supplier: &str, actual: &str) -> PurchaseInput {
        PurchaseInput {
            item_name: name.into(),
            supplier: supplier.into(),
            actual: actual.into(),
            discount: String::new(),
            stage: Stage::Quote,
            // The purchase rule needs a delivery date (D-80).
            delivery_date: chrono::NaiveDate::from_ymd_opt(2026, 12, 1),
            down: String::new(),
            down_date: None,
            full: String::new(),
            full_date: None,
            full_includes_charges: false,
            boq_items: vec![],
            charges: vec![],
            batches: vec![],
            duplicate_ok: true,
        }
    }

    /// Ranking (starts, word, substring), the three prefixes, `%` and `_` as themselves, the 40-purchase scope, effective
    /// prices, sealed fields left alone and the permission, in one transaction.
    #[tokio::test]
    async fn the_search_ranks_limits_escapes_and_reads_only_plain_columns() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let a = create_project(&txn, &editor, &project("Tower A")).await.unwrap();
        let b = create_project(&txn, &editor, &project("Annex Tower")).await.unwrap();
        let buy = |p: Uuid, input: PurchaseInput| {
            let (txn, editor) = (&txn, &editor);
            async move { create_purchase(txn, editor, p, &input).await.unwrap() }
        };

        // Ranking: starts with, then a word that starts with it, then a substring; A to Z inside a rank.
        for name in ["Rebar 12mm", "Steel rebar", "Prebar kit", "Rebar 10mm"] {
            buy(a, form(name, "Acme", "100")).await;
        }
        let found: Vec<String> = search(&txn, &editor, None, "rebar").await.unwrap().materials.into_iter().map(|m| m.item).collect();
        assert_eq!(found, ["Rebar 10mm", "Rebar 12mm", "Steel rebar", "Prebar kit"], "starts, then a word, then a substring");

        // Effective price: net of the discount, plus the charges.
        let mut priced = form("Cement bags", "Holcim Depot", "1000");
        priced.discount = "100".into();
        priced.charges = vec![ChargeInput { id: None, date: None, description: "Delivery".into(), amount: "50".into(), paid: true }];
        let bags = buy(a, priced).await;
        buy(b, form("Cement mix", "Holcim Depot", "200")).await;
        let hits = search(&txn, &editor, None, "cement bags").await.unwrap();
        assert_eq!(hits.materials[0].price.cents, 95_000, "1000 - 100 + 50");
        // The SQL repeats the engine's formula; it must give the engine's own figure.
        let engine = crate::services::financial_purchase::purchase_row(&txn, bags).await.unwrap().effective;
        assert_eq!(hits.materials[0].price.cents, engine.0, "the search's price is the engine's effective price");
        // A seller: spend is the sum of effective prices, and a choice opens the project with most of its purchases.
        let sellers = search(&txn, &editor, None, "holcim").await.unwrap().sellers;
        assert_eq!((sellers.len(), sellers[0].supplier.as_str(), sellers[0].purchases, sellers[0].spend.cents), (1, "Holcim Depot", 2, 115_000));
        assert_eq!(sellers[0].project_name, "Annex Tower", "a tie goes to the project that sorts first");

        // Prefixes limit the search to one group.
        insert_boq(&txn, &editor, a, None, &item("Cement board", "1", "1")).await.unwrap();
        let all = search(&txn, &editor, None, "cement").await.unwrap();
        assert!(!all.materials.is_empty() && !all.boq.is_empty());
        let only = search(&txn, &editor, None, "@boq cement").await.unwrap();
        assert!(only.materials.is_empty() && only.sellers.is_empty() && only.projects.is_empty() && only.boq.len() == 1);
        assert!(search(&txn, &editor, None, "@material cement").await.unwrap().boq.is_empty());
        assert!(search(&txn, &editor, None, "@seller holcim").await.unwrap().materials.is_empty());
        assert!(search(&txn, &editor, None, "   ").await.unwrap().materials.is_empty(), "no text, no hits");
        let projects = search(&txn, &editor, None, "tower").await.unwrap().projects;
        assert_eq!(projects.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Tower A", "Annex Tower"], "a name that starts with it first");

        // `%` and `_` are plain characters.
        buy(a, form("100% cotton", "Acme", "1")).await;
        buy(a, form("Pipe_A", "Acme", "1")).await;
        buy(a, form("Pipe B", "Acme", "1")).await;
        assert_eq!(search(&txn, &editor, None, "%").await.unwrap().materials.len(), 1, "% finds only a name with a %");
        let underscore: Vec<String> = search(&txn, &editor, None, "pipe_").await.unwrap().materials.into_iter().map(|m| m.item).collect();
        assert_eq!(underscore, ["Pipe_A"], "_ is not a wildcard");

        // Ten at most.
        for n in 0..12 {
            buy(b, form(&format!("Gravel {n:02}"), "Quarry", "1")).await;
        }
        assert_eq!(search(&txn, &editor, None, "gravel").await.unwrap().materials.len(), 10);

        // With a project given, only its newest 40 purchases are looked through.
        let c = create_project(&txn, &editor, &project("Scan")).await.unwrap();
        buy(c, form("Oldest widget", "Acme", "1")).await;
        // One transaction stamps every row alike, so the first is made older by hand.
        txn.execute_unprepared("UPDATE bmp_purchases SET created_at = created_at - interval '1 day' WHERE item_name = 'Oldest widget'").await.unwrap();
        for n in 0..40 {
            buy(c, form(&format!("Filler {n}"), "Acme", "1")).await;
        }
        assert!(search(&txn, &editor, Some(c), "oldest widget").await.unwrap().materials.is_empty(), "the 41st newest is out of the scan");
        assert_eq!(search(&txn, &editor, None, "oldest widget").await.unwrap().materials.len(), 1, "without a project every purchase is looked through");
        assert_eq!(search(&txn, &editor, Some(c), "filler 3").await.unwrap().materials.len(), 10, "inside the scan");

        // Sealed fields are never searched: the client name is sealed at rest.
        let sealed = search(&txn, &editor, None, "acme").await.unwrap();
        assert!(sealed.projects.is_empty(), "a project's client is not a search field");

        // "See Financial records" is the only way in: a viewer-less admin, a VIP with everything else and a Maytungkulin are refused.
        let all = [Permission::EditFinancial, Permission::ApproveFinancial];
        let refused = [who(UserRole::OfficeAdmin, &all, actor), who(UserRole::Maytungkulin, &[Permission::ViewFinancial], actor)];
        for me in &refused {
            assert!(matches!(search(&txn, me, None, "tower").await, Err(crate::error::AppError::Forbidden(_))), "{:?} is refused", me.0.role);
        }
        txn.rollback().await.unwrap();
    }
}

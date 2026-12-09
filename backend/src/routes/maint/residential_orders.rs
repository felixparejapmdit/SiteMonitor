//! Phase 11B: the reads behind the Residential work pages (list and one order) and the activity choices.
//!
//! The row-to-view SQL is Phase 11A's (`residential_work::view_select`). Zone scope is applied in SQL
//! (`VISIBLE`) before the limit; a record outside the person's zones is a 404. No notes, reporters or reasons.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use sea_orm::ConnectionTrait;
use serde::{Deserialize, Serialize};
use chrono::{NaiveDate, Utc};
use shared::residential::manila_today;
use shared::residential_work::{WorkLifecycle, WorkOrderView};
use shared::Permission;
use uuid::Uuid;

use super::residential::{require_reach, zone_filter, VISIBLE};
use super::residential_work::view_select;
use super::{count, need, row, rows, Scope};
use crate::error::{AppError, AppResult};
use crate::services::residential_alerts::PLAN_UNRESOLVED;
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/work-orders", get(list))
        .route("/maintenance/residential/work-orders/{id}", get(one))
        .route("/maintenance/residential/activities", get(activities))
        .route("/maintenance/residential/roster", get(roster))
        .route("/maintenance/residential/plans", get(plans))
}

const FROM: &str = "FROM res_work_orders r LEFT JOIN res_zones z ON z.id = r.zone_id";

/// Open work first, then the scheduled date, then the id.
const ORDER: &str = "CASE WHEN r.lifecycle IN ('Draft', 'Planned', 'Assigned', 'InProgress', 'Submitted') THEN 0 ELSE 1 END, r.scheduled_date NULLS LAST, r.id";

#[derive(Deserialize, Default)]
pub(crate) struct OrderQuery {
    zone: Option<String>,
    /// `open` or one lifecycle name.
    lifecycle: Option<String>,
    /// `native` or `import`.
    origin: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
pub struct OrdersPage {
    pub items: Vec<WorkOrderView>,
    pub total: i64,
}

/// The WHERE tail (after `VISIBLE`) for a query; every value is parsed, never pasted.
fn filters(q: &OrderQuery) -> AppResult<String> {
    let mut out = zone_filter(q.zone.as_deref())?;
    match q.lifecycle.as_deref().filter(|s| !s.is_empty()) {
        None => {}
        Some("open") => out.push_str(" AND r.lifecycle IN ('Draft', 'Planned', 'Assigned', 'InProgress', 'Submitted')"),
        Some(s) => out.push_str(&format!(" AND r.lifecycle = '{}'", WorkLifecycle::parse(s).ok_or_else(|| AppError::bad("lifecycle must be open or a work lifecycle."))?.key())),
    }
    match q.origin.as_deref().filter(|s| !s.is_empty()) {
        None => {}
        Some(o @ ("native" | "import")) => out.push_str(&format!(" AND r.origin = '{o}'")),
        Some(_) => return Err(AppError::bad("origin must be native or import.")),
    }
    Ok(out)
}

pub(crate) async fn list_in(db: &impl ConnectionTrait, scope: &Scope, q: &OrderQuery) -> AppResult<OrdersPage> {
    let f = filters(q)?;
    let (limit, offset) = (q.limit.unwrap_or(50).clamp(1, 200), q.offset.unwrap_or(0).max(0));
    let total = count(db, &format!("SELECT count(*) AS n {FROM} WHERE {VISIBLE}{f}"), vec![scope.sql()]).await?;
    let items = rows(db, &format!("{} {FROM} WHERE {VISIBLE}{f} ORDER BY {ORDER} LIMIT {limit} OFFSET {offset}", view_select()), vec![scope.sql()]).await?;
    Ok(OrdersPage { items, total })
}

async fn list(State(state): State<AppState>, user: CurrentUser, Query(q): Query<OrderQuery>) -> AppResult<Json<OrdersPage>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(list_in(&state.db, &scope, &q).await?))
}

/// The order, plus who submitted it (an id only: the page uses it to hide Verify from the submitter).
#[derive(Serialize)]
pub struct OrderDetail {
    #[serde(flatten)]
    pub order: WorkOrderView,
    pub submitted_by: Option<Uuid>,
}

pub(crate) async fn one_in(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<OrderDetail> {
    let order: WorkOrderView = row(db, &format!("{} FROM res_work_orders r WHERE r.id = $1", view_select()), vec![id.into()]).await?.ok_or_else(|| AppError::not_found("work order"))?;
    require_reach(db, scope, order.zone_id, "work order").await?;
    #[derive(Deserialize)]
    struct Who {
        by: Option<Uuid>,
    }
    let submitted_by = row::<Who>(db, "SELECT jsonb_build_object('by', submitted_by) AS j FROM res_work_orders WHERE id = $1", vec![id.into()]).await?.and_then(|w| w.by);
    Ok(OrderDetail { order, submitted_by })
}

async fn one(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<OrderDetail>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(one_in(&state.db, &scope, id).await?))
}

#[derive(Serialize, Deserialize)]
struct Activity {
    id: Uuid,
    name: String,
}

/// The catalogue the new-work form picks from (names are the activity's, not a person's).
async fn activities(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Activity>>> {
    need(&user, Permission::ViewResidential)?;
    Ok(Json(rows(&state.db, "SELECT jsonb_build_object('id', id, 'name', COALESCE(name, 'Unnamed activity')) AS j FROM res_activity_types ORDER BY sort_order NULLS LAST, name, id", vec![]).await?))
}

/// One plan for the Plans page. `past` is a plan whose date has gone with nothing done about it; `order_id` is the
/// work order it was converted into (converting again opens the same one).
#[derive(Serialize, Deserialize)]
pub struct PlanListRow {
    pub id: Uuid,
    pub activity: String,
    pub zone_id: Option<Uuid>,
    pub zone_name: Option<String>,
    pub scheduled_date: Option<NaiveDate>,
    pub status: String,
    pub zone_wide: bool,
    pub past: bool,
    pub order_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct PlansPage {
    pub items: Vec<PlanListRow>,
    pub total: i64,
}

#[derive(Deserialize, Default)]
struct PlanQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

const PLANS_FROM: &str = "FROM res_planned_tasks r LEFT JOIN res_zones z ON z.id = r.zone_id LEFT JOIN res_activity_types act ON act.id = r.activity_type_id";

pub(crate) async fn plans_in(db: &impl ConnectionTrait, scope: &Scope, today: NaiveDate, limit: i64, offset: i64) -> AppResult<PlansPage> {
    let (limit, offset) = (limit.clamp(1, 200), offset.max(0));
    let total = count(db, &format!("SELECT count(*) AS n {PLANS_FROM} WHERE {VISIBLE}"), vec![scope.sql()]).await?;
    let past = format!("(r.scheduled_date < DATE '{today}' AND {PLAN_UNRESOLVED})");
    let items = rows(
        db,
        &format!(
            "SELECT jsonb_build_object('id', r.id, 'activity', COALESCE(act.name, 'Activity not in the catalogue'), 'zone_id', z.id, 'zone_name', z.name, 'scheduled_date', r.scheduled_date,              'status', COALESCE(r.status, ''), 'zone_wide', r.zone_wide, 'past', {past}, 'order_id', (SELECT o.id FROM res_work_orders o WHERE o.from_plan_id = r.id)) AS j              {PLANS_FROM} WHERE {VISIBLE} ORDER BY CASE WHEN {past} THEN 0 ELSE 1 END, r.scheduled_date NULLS LAST, r.source_id, r.id LIMIT {limit} OFFSET {offset}"
        ),
        vec![scope.sql()],
    )
    .await?;
    Ok(PlansPage { items, total })
}

async fn plans(State(state): State<AppState>, user: CurrentUser, Query(q): Query<PlanQuery>) -> AppResult<Json<PlansPage>> {
    need(&user, Permission::ViewResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(plans_in(&state.db, &scope, manila_today(Utc::now()), q.limit.unwrap_or(100), q.offset.unwrap_or(0)).await?))
}

#[derive(Serialize)]
struct Person {
    id: Uuid,
    label: String,
    /// "Guard" or "Technician", as stored: not sensitive, and the access page's guard picker needs it.
    kind: String,
}

/// Who a work order can be assigned to: the active people on the Residential roster. A name shows only to
/// those who set Residential up (as on the zone timeline); everyone else sees "Technician 2".
async fn roster(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Person>>> {
    need(&user, Permission::WorkResidential)?;
    #[derive(Deserialize)]
    struct Raw {
        id: Uuid,
        kind: String,
        name: serde_json::Value,
    }
    let raw: Vec<Raw> = rows(&state.db, "SELECT jsonb_build_object('id', id, 'kind', kind, 'name', name_sealed) AS j FROM res_people WHERE active ORDER BY kind, source_key, id LIMIT 500", vec![]).await?;
    let manager = user.0.can(Permission::ManageResidential);
    let mut seen = std::collections::HashMap::<String, usize>::new();
    let mut out = vec![];
    for r in raw {
        let n = seen.entry(r.kind.clone()).or_default();
        *n += 1;
        let name = if manager { super::residential::plain(r.name)? } else { String::new() };
        out.push(Person { id: r.id, label: if name.is_empty() { format!("{} {n}", r.kind) } else { name }, kind: r.kind });
    }
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sea_orm::{DatabaseTransaction, TransactionTrait};
    use sha2::{Digest, Sha256};

    use super::super::st;
    use super::*;
    use crate::services::residential_import::{import_in, Options};

    const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    /// Request text reaches SQL here, so it may only select fixed names (Phase 20 raw-SQL review).
    #[test]
    fn the_order_filters_paste_only_fixed_names() {
        let q = |lifecycle: &str, origin: &str, zone: &str| OrderQuery { lifecycle: Some(lifecycle.into()), origin: Some(origin.into()), zone: Some(zone.into()), ..Default::default() };
        assert_eq!(filters(&OrderQuery::default()).unwrap(), "");
        assert!(filters(&q("open", "native", "")).unwrap().ends_with("AND r.origin = 'native'"));
        assert!(filters(&q("InProgress", "import", "")).unwrap().contains("r.lifecycle = 'InProgress'"));
        for hostile in ["'; DROP TABLE res_work_orders; --", "InProgress' OR '1'='1", "open) --", "in_progress"] {
            assert!(filters(&q(hostile, "", "")).is_err(), "{hostile}");
            assert!(filters(&q("", hostile, "")).is_err(), "{hostile}");
            assert!(filters(&q("", "", hostile)).is_err(), "{hostile}");
        }
    }

    #[test]
    fn filters_parse_their_values_and_refuse_the_rest() {
        let q = |l: &str, o: &str| OrderQuery { lifecycle: Some(l.into()), origin: Some(o.into()), ..Default::default() };
        assert_eq!(filters(&OrderQuery::default()).unwrap(), "");
        let f = filters(&q("open", "native")).unwrap();
        assert!(f.contains("'Submitted'") && f.contains("r.origin = 'native'"));
        assert!(filters(&q("Blocked", "")).unwrap().contains("r.lifecycle = 'Blocked'"));
        assert!(filters(&q("x'; DROP TABLE users; --", "")).is_err() && filters(&q("", "other")).is_err());
        assert!(filters(&OrderQuery { zone: Some("not-a-uuid".into()), ..Default::default() }).is_err());
    }

    async fn fixture(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        txn
    }

    async fn id_of(txn: &DatabaseTransaction, sql: &str) -> Uuid {
        txn.query_one(st(sql, vec![])).await.unwrap().expect(sql).try_get("", "id").unwrap()
    }

    #[tokio::test]
    async fn the_list_total_equals_the_count_under_each_filter_and_open_work_comes_first() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        for (lifecycle, date) in [("Planned", "2026-12-02"), ("Closed", "2026-11-01"), ("Blocked", "2026-12-03")] {
            txn.execute(st("INSERT INTO res_work_orders (origin, lifecycle, zone_id, scheduled_date) VALUES ('native', $2, $1, $3::date)", vec![z1.into(), lifecycle.into(), date.into()])).await.unwrap();
        }
        let office = Scope { areas: vec![], allowed: None };
        let all = list_in(&txn, &office, &OrderQuery { limit: Some(200), ..Default::default() }).await.unwrap();
        assert_eq!(all.total as usize, all.items.len());
        let direct = |sql: &'static str| count(&txn, sql, vec![]);
        assert_eq!(all.total, direct("SELECT count(*) AS n FROM res_work_orders").await.unwrap());
        for (lifecycle, origin, sql) in [
            ("open", "", "SELECT count(*) AS n FROM res_work_orders WHERE lifecycle IN ('Draft', 'Planned', 'Assigned', 'InProgress', 'Submitted')"),
            ("Closed", "", "SELECT count(*) AS n FROM res_work_orders WHERE lifecycle = 'Closed'"),
            ("", "native", "SELECT count(*) AS n FROM res_work_orders WHERE origin = 'native'"),
            ("", "import", "SELECT count(*) AS n FROM res_work_orders WHERE origin = 'import'"),
        ] {
            let page = list_in(&txn, &office, &OrderQuery { lifecycle: Some(lifecycle.into()), origin: Some(origin.into()), ..Default::default() }).await.unwrap();
            assert_eq!(page.total, direct(sql).await.unwrap(), "{lifecycle}/{origin}");
        }
        // The limit never changes the total, and open work leads.
        let first = list_in(&txn, &office, &OrderQuery { limit: Some(1), ..Default::default() }).await.unwrap();
        assert_eq!((first.total, first.items.len()), (all.total, 1));
        let open_n = all.items.iter().take_while(|o| o.lifecycle.as_deref().is_some_and(|l| WorkLifecycle::parse(l).is_some_and(WorkLifecycle::is_open))).count() as i64;
        assert_eq!(open_n, direct("SELECT count(*) AS n FROM res_work_orders WHERE lifecycle IN ('Draft', 'Planned', 'Assigned', 'InProgress', 'Submitted')").await.unwrap());
        let plans = plans_in(&txn, &office, "2027-01-11".parse().unwrap(), 200, 0).await.unwrap();
        assert_eq!(plans.total as usize, plans.items.len());
        assert!(plans.items.iter().take_while(|p| p.past).count() == plans.items.iter().filter(|p| p.past).count(), "past-date plans lead");
        assert!(plans.items.iter().any(|p| p.past), "the synthetic plans of 10 Jan are past on 11 Jan");
        let one = one_in(&txn, &office, all.items[0].id).await.unwrap();
        assert_eq!(one.order.id, all.items[0].id);
        assert!(one_in(&txn, &office, Uuid::new_v4()).await.is_err());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_zone_scoped_account_sees_only_its_zones_and_gets_404_elsewhere() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ($1, 'Test map', '/x.svg')", vec![map.into()])).await.unwrap();
        txn.execute(st("INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ($1, $2, 'Test zone', 'MajorResidential')", vec![area.into(), map.into()])).await.unwrap();
        let z1 = id_of(&txn, "SELECT id FROM res_zones WHERE source_id = 'z1'").await;
        txn.execute(st("UPDATE res_zones SET spatial_area_id = $2, historical = false WHERE id = $1", vec![z1.into(), area.into()])).await.unwrap();
        txn.execute(st("INSERT INTO res_work_orders (origin, lifecycle, zone_id) VALUES ('native', 'Planned', $1)", vec![z1.into()])).await.unwrap();
        let scoped = Scope { areas: vec![], allowed: Some(HashSet::from([area])) };
        let page = list_in(&txn, &scoped, &OrderQuery::default()).await.unwrap();
        assert!(page.total >= 1 && page.items.iter().all(|o| o.zone_id == Some(z1)), "only the linked zone");
        assert_eq!(page.total, count(&txn, &format!("SELECT count(*) AS n FROM res_work_orders WHERE zone_id = '{z1}'"), vec![]).await.unwrap());
        let office_total = list_in(&txn, &Scope { areas: vec![], allowed: None }, &OrderQuery::default()).await.unwrap().total;
        let elsewhere = count(&txn, &format!("SELECT count(*) AS n FROM res_work_orders WHERE zone_id IS DISTINCT FROM '{z1}'"), vec![]).await.unwrap();
        assert_eq!(office_total, page.total + elsewhere);
        if let Some(other) = txn.query_one(st(&format!("SELECT id FROM res_work_orders WHERE zone_id IS DISTINCT FROM '{z1}' LIMIT 1"), vec![])).await.unwrap() {
            let id: Uuid = other.try_get("", "id").unwrap();
            assert!(one_in(&txn, &scoped, id).await.is_err(), "a record outside the zones is a 404");
        }
        let nobody = Scope { areas: vec![], allowed: Some(HashSet::new()) };
        assert_eq!(list_in(&txn, &nobody, &OrderQuery::default()).await.unwrap().total, 0);
        txn.rollback().await.unwrap();
    }
}

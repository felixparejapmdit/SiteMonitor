//! Phase 10: the Residential dashboard, zones and rooms, over the imported history (`res_*`).
//!
//! Honest counts: each KPI is one predicate (`src`) used by the overview count, the per-zone
//! counts and the `/items` list, so a number always opens exactly the records it counts.
//! Zone scope is applied in SQL (`VISIBLE`) before any limit. Imported "completed" work is history,
//! never verified. Room labels and people appear only on a zone page; sealed columns open with the vault.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::Deserialize;
use serde_json::{json, Value};
use shared::residential::*;
use shared::Permission;
use uuid::Uuid;

use super::{count, need, notify, row, rows, st, Scope};
use crate::error::{AppError, AppResult};
use crate::services::residential_alerts::{ALERT_OPEN, EVIDENCE, PLAN_UNRESOLVED};
use crate::services::vault;
use crate::state::{AppState, CurrentUser};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/maintenance/residential/overview", get(overview))
        .route("/maintenance/residential/items", get(items))
        .route("/maintenance/residential/zones/{id}", get(zone))
        .route("/maintenance/residential/zones/{id}/area", put(link_area))
        .route("/maintenance/residential/review", get(review))
        .route("/maintenance/residential/review/{id}/resolve", post(resolve))
}

// ------------------------------------------------------------------ the one predicate per count

/// The days a request counts from (Manila dates) and the window it asks for.
pub(crate) struct Ctx {
    pub(crate) today: NaiveDate,
    pub(crate) from: NaiveDate,
    pub(crate) to: NaiveDate,
}

impl Ctx {
    pub(crate) fn at(now: DateTime<Utc>, w: Window) -> Ctx {
        let today = manila_today(now);
        let (from, to) = w.range(today);
        Ctx { today, from, to }
    }
}

/// A zone-scoped person sees a zone only when it is live and linked to a map zone they work in
/// (`$1`: the allowed map zones, NULL for everyone). A record with no zone is office-wide only.
/// The Rust twin is `shared::residential::zone_visible`.
pub(crate) const VISIBLE: &str = "($1::jsonb IS NULL OR (NOT z.historical AND z.spatial_area_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)))";

const PLANS: &str = "res_planned_tasks r LEFT JOIN res_zones z ON z.id = r.zone_id LEFT JOIN res_activity_types act ON act.id = r.activity_type_id";
const ACCESS: &str = "res_access_requests r LEFT JOIN res_work_orders o ON o.id = r.work_order_id LEFT JOIN res_zones z ON z.id = COALESCE(r.zone_id, o.zone_id) LEFT JOIN res_activity_types act ON act.id = o.activity_type_id";
const ORDERS: &str = "res_work_orders r LEFT JOIN res_zones z ON z.id = r.zone_id LEFT JOIN res_activity_types act ON act.id = r.activity_type_id";
pub(crate) const EQUIPMENT: &str = "res_equipment r LEFT JOIN res_zones z ON z.id = r.zone_id";
/// A review item belongs to the zone of the record it is about; items about nothing with a zone have none.
const REVIEW: &str = "(SELECT ri.*, CASE ri.collection \
    WHEN 'workOrders' THEN (SELECT w.zone_id FROM res_work_orders w WHERE w.source_id = ri.source_key) \
    WHEN 'plannedTasks' THEN (SELECT p.zone_id FROM res_planned_tasks p WHERE p.source_id = ri.source_key) \
    WHEN 'legacyEquipment' THEN (SELECT e.zone_id FROM res_equipment e WHERE e.source_id = ri.source_key) \
    WHEN 'zones' THEN (SELECT q.id FROM res_zones q WHERE q.source_id = ri.source_key) \
    WHEN 'workOrderTasks' THEN (SELECT w.zone_id FROM res_work_order_tasks t JOIN res_work_orders w ON w.id = t.work_order_id WHERE t.source_id = ri.source_key) \
    WHEN 'approvals' THEN (SELECT w.zone_id FROM res_access_requests a JOIN res_work_orders w ON w.id = a.work_order_id WHERE a.source_id = ri.source_key) \
    WHEN 'reminders' THEN (SELECT w.zone_id FROM res_reminders m JOIN res_work_orders w ON w.id = m.work_order_id WHERE m.source_id = ri.source_key) \
    WHEN 'replacementRequests' THEN (SELECT e.zone_id FROM res_replacement_requests q JOIN res_equipment e ON e.id = q.device_id WHERE q.source_id = ri.source_key) \
    END AS zone_id FROM res_review_items ri) r LEFT JOIN res_zones z ON z.id = r.zone_id";

/// What a KPI counts: where from, which records, how an item shows and in what order.
struct Src {
    from: &'static str,
    pred: String,
    cols: &'static str,
    order: &'static str,
}

const ZONE_COLS: &str = "'zone_id', z.id, 'zone_name', z.name";

fn src(k: Kpi, c: &Ctx) -> Option<Src> {
    Some(match k {
        Kpi::Due => Src {
            from: PLANS,
            pred: format!("r.scheduled_date BETWEEN DATE '{}' AND DATE '{}'", c.from, c.to),
            cols: "'id', r.id, 'kind', 'plan', 'title', COALESCE(act.name, 'Activity not in the catalogue'), 'detail', CASE WHEN r.zone_wide THEN 'Zone-wide' ELSE '' END, 'date', r.scheduled_date, 'status', COALESCE(r.status, '')",
            order: "r.scheduled_date, r.source_id",
        },
        Kpi::PastDatePlans => Src {
            from: PLANS,
            pred: format!("r.scheduled_date < DATE '{}' AND {PLAN_UNRESOLVED}", c.today),
            cols: "'id', r.id, 'kind', 'plan', 'title', COALESCE(act.name, 'Activity not in the catalogue'), 'detail', CASE WHEN r.zone_wide THEN 'Zone-wide' ELSE '' END, 'date', r.scheduled_date, 'status', COALESCE(r.status, '')",
            order: "r.scheduled_date, r.source_id",
        },
        Kpi::Blocked => Src {
            from: ACCESS,
            // Imported history only (Phase 10's meaning); a native request has a decision, not `approved`, and its blocks are PermissionBlocked alerts.
            pred: "r.origin = 'import' AND r.approved IS NOT TRUE".into(),
            cols: "'id', r.id, 'kind', 'access', 'title', 'Access request: ' || COALESCE(act.name, 'work order'), 'detail', CASE WHEN r.approved IS FALSE THEN 'Denied' ELSE 'No answer yet' END, 'date', (r.requested_at AT TIME ZONE 'Asia/Manila')::date, 'status', CASE WHEN r.approved IS FALSE THEN 'Denied' ELSE 'Pending' END",
            order: "r.requested_at NULLS LAST, r.source_id",
        },
        Kpi::Unverified => Src {
            from: ORDERS,
            pred: "r.import_status IN ('historical_completed', 'historical_open') AND r.verified_at IS NULL".into(),
            cols: "'id', r.id, 'kind', 'order', 'title', COALESCE(act.name, 'Activity not in the catalogue'), 'detail', CASE WHEN r.import_status = 'historical_completed' THEN 'Imported, not verified' ELSE 'Imported, open' END, 'date', r.scheduled_date, 'status', COALESCE(r.status, '')",
            order: "r.scheduled_date DESC NULLS LAST, r.source_id",
        },
        Kpi::AssetExceptions => Src {
            from: EQUIPMENT,
            pred: format!("(lower(coalesce(r.status, '')) <> 'ok' OR (r.eol_date IS NOT NULL AND r.eol_date <= DATE '{}'))", c.today + chrono::Duration::days(EOL_WARNING_DAYS)),
            cols: "'id', r.id, 'kind', 'equipment', 'title', COALESCE(r.label, 'Equipment'), 'detail', concat_ws(' \u{b7} ', r.category, CASE WHEN r.eol_date IS NOT NULL THEN 'End of life ' || r.eol_date::text END), 'date', r.eol_date, 'status', COALESCE(r.status, 'unknown')",
            order: "r.eol_date NULLS LAST, r.source_id",
        },
        Kpi::DataQuality => Src {
            from: REVIEW,
            pred: "r.status = 'Open'".into(),
            cols: "'id', r.id, 'kind', 'review', 'title', r.rule, 'detail', r.detail, 'date', NULL::date, 'status', r.status",
            order: "r.rule, r.source_key",
        },
        Kpi::Critical => Src {
            from: "res_alerts r LEFT JOIN res_zones z ON z.id = r.zone_id",
            pred: format!("r.severity = 'Critical' AND r.lifecycle IN {ALERT_OPEN}"),
            cols: "'id', r.id, 'kind', 'alert', 'title', r.rule, 'detail', r.next_action, 'date', (r.opened_at AT TIME ZONE 'Asia/Manila')::date, 'status', r.lifecycle",
            order: "r.opened_at, r.id",
        },
        Kpi::MonitoringDue => Src {
            from: "res_monitoring_definitions r JOIN res_zones z ON z.id = r.zone_id LEFT JOIN res_check_catalog cc ON cc.key = r.check_key",
            pred: format!("r.active AND r.next_due IS NOT NULL AND r.next_due <= DATE '{}'", c.to),
            cols: "'id', r.id, 'kind', 'monitoring', 'title', COALESCE(cc.label, r.check_key), 'detail', CASE WHEN r.next_due < (now() AT TIME ZONE 'Asia/Manila')::date THEN 'Missed' ELSE 'Due' END, 'date', r.next_due, 'status', CASE WHEN r.active THEN 'Active' ELSE 'Inactive' END",
            order: "r.next_due, r.id",
        },
    })
}

fn bad_kpi(k: Kpi) -> AppError {
    AppError::bad(format!("\u{201c}{}\u{201d} is not tracked yet (Phase 11).", k.label()))
}

pub(crate) async fn total(db: &impl ConnectionTrait, k: Kpi, c: &Ctx, scope: &Scope) -> AppResult<i64> {
    let s = src(k, c).ok_or_else(|| bad_kpi(k))?;
    count(db, &format!("SELECT count(*) AS n FROM {} WHERE {VISIBLE} AND ({})", s.from, s.pred), vec![scope.sql()]).await
}

/// Zone filter for `/items`: none, the bucket, or one zone.
pub(crate) fn zone_filter(z: Option<&str>) -> AppResult<String> {
    Ok(match z.map(str::trim).filter(|z| !z.is_empty()) {
        None => String::new(),
        Some("unmapped") => " AND (z.id IS NULL OR z.historical)".into(),
        Some(id) => format!(" AND z.id = '{}'", id.parse::<Uuid>().map_err(|_| AppError::bad("zone must be a zone id or \u{201c}unmapped\u{201d}."))?),
    })
}

pub(crate) async fn page(db: &impl ConnectionTrait, k: Kpi, c: &Ctx, scope: &Scope, zone: &str, limit: i64, offset: i64) -> AppResult<(i64, Vec<ResItem>)> {
    let s = src(k, c).ok_or_else(|| bad_kpi(k))?;
    let n = count(db, &format!("SELECT count(*) AS n FROM {} WHERE {VISIBLE} AND ({}){zone}", s.from, s.pred), vec![scope.sql()]).await?;
    let sql = format!(
        "SELECT jsonb_build_object({}, {ZONE_COLS}) AS j FROM {} WHERE {VISIBLE} AND ({}){zone} ORDER BY {}, r.id LIMIT {limit} OFFSET {offset}",
        s.cols, s.from, s.pred, s.order
    );
    Ok((n, rows(db, &sql, vec![scope.sql()]).await?))
}

/// Counts per KPI: overall, per live zone and in the "Unmapped / historical" bucket.
#[derive(Default)]
struct Tally {
    total: ZoneCounts,
    by_zone: HashMap<Uuid, ZoneCounts>,
    bucket: ZoneCounts,
}

async fn tally(db: &impl ConnectionTrait, c: &Ctx, scope: &Scope) -> AppResult<Tally> {
    let mut t = Tally::default();
    for k in Kpi::ALL.into_iter().filter(|k| k.tracked()) {
        t.total.set(k, total(db, k, c, scope).await?);
        let s = src(k, c).ok_or_else(|| bad_kpi(k))?;
        let sql = format!("SELECT z.id AS zid, COALESCE(z.historical, false) AS hist, count(*) AS n FROM {} WHERE {VISIBLE} AND ({}) GROUP BY z.id, z.historical", s.from, s.pred);
        for r in db.query_all(st(&sql, vec![scope.sql()])).await? {
            let (zid, hist, n) = (r.try_get::<Option<Uuid>>("", "zid")?, r.try_get::<bool>("", "hist")?, r.try_get::<i64>("", "n")?);
            match zid {
                Some(id) if !hist => t.by_zone.entry(id).or_default().set(k, n),
                _ => t.bucket.set(k, t.bucket.get(k).unwrap_or(0) + n),
            }
        }
    }
    Ok(t)
}

// ------------------------------------------------------------------ zones

#[derive(Deserialize)]
struct ZoneRec {
    id: Uuid,
    name: String,
    level: Option<String>,
    historical: bool,
    spatial_area_id: Option<Uuid>,
    overdue_threshold_days: Option<i32>,
    warning_threshold_days: Option<i32>,
    sort_order: Option<i32>,
    source_id: String,
    rooms: i64,
}

const ZONE_SQL: &str = "SELECT jsonb_build_object('id', z.id, 'name', z.name, 'level', z.level, 'historical', z.historical, 'spatial_area_id', z.spatial_area_id, \
    'overdue_threshold_days', z.overdue_threshold_days, 'warning_threshold_days', z.warning_threshold_days, 'sort_order', z.sort_order, 'source_id', z.source_id, \
    'rooms', (SELECT count(*) FROM res_rooms rm WHERE rm.zone_id = z.id)) AS j FROM res_zones z";

/// Seals personal text (`None` for blank text, so the column stays NULL).
pub(crate) fn seal_text(s: &str) -> AppResult<Option<Value>> {
    let s = s.trim();
    Ok(if s.is_empty() { None } else { Some(vault::seal(&Value::String(s.into()))?) })
}

/// A record's zone is within this person's reach (the office sees all; a record with no zone is office-wide only).
pub(crate) async fn in_reach(db: &impl ConnectionTrait, scope: &Scope, zone: Option<Uuid>) -> AppResult<bool> {
    if scope.allowed.is_none() {
        return Ok(true);
    }
    Ok(match zone {
        None => false,
        Some(z) => zone_rec(db, z).await?.is_some_and(|z| visible(scope, &z)),
    })
}

/// A hidden record is a 404, like any record outside the person's zones.
pub(crate) async fn require_reach(db: &impl ConnectionTrait, scope: &Scope, zone: Option<Uuid>, what: &str) -> AppResult<()> {
    if in_reach(db, scope, zone).await? {
        Ok(())
    } else {
        Err(AppError::not_found(what))
    }
}

/// A live zone in reach, for a new record: historical zones take no new records.
pub(crate) async fn writable_zone(db: &impl ConnectionTrait, scope: &Scope, id: Uuid) -> AppResult<()> {
    let z = zone_rec(db, id).await?.filter(|z| visible(scope, z)).ok_or_else(|| AppError::not_found("zone"))?;
    if z.historical {
        return Err(AppError::bad("A historical zone takes no new records."));
    }
    Ok(())
}

fn visible(scope: &Scope, z: &ZoneRec) -> bool {
    zone_visible(scope.allowed.is_some(), z.historical, z.spatial_area_id, |a| scope.sees(a))
}

/// What monitoring knows about each live zone (aliases `d` and `o` as in `EVIDENCE`): the checks defined, the
/// evidence, whether every scheduled check is current, the checks already missed and the findings not yet verified.
async fn coverage(db: &impl ConnectionTrait, c: &Ctx) -> AppResult<HashMap<Uuid, Coverage>> {
    let sql = format!(
        "SELECT jsonb_build_object('zone_id', z.id, \
         'definitions', (SELECT count(*) FROM res_monitoring_definitions d WHERE d.zone_id = z.id AND d.active), \
         'evidenced', EXISTS (SELECT 1 FROM res_monitoring_definitions d JOIN res_monitoring_observations o ON o.definition_id = d.id WHERE d.zone_id = z.id AND d.active AND {EVIDENCE}), \
         'current', NOT EXISTS (SELECT 1 FROM res_monitoring_definitions d WHERE d.zone_id = z.id AND d.active AND ((d.frequency_days IS NOT NULL AND (d.next_due IS NULL OR d.next_due < DATE '{today}'))              OR NOT EXISTS (SELECT 1 FROM res_monitoring_observations o WHERE o.definition_id = d.id AND {EVIDENCE}))),          'open_alerts', (SELECT count(*) FROM res_alerts a WHERE a.zone_id = z.id AND a.lifecycle IN {ALERT_OPEN}),          'open_findings', (SELECT count(*) FROM res_findings f WHERE f.zone_id = z.id AND f.status <> 'Verified'), \
         'missed', (SELECT count(*) FROM res_monitoring_definitions d WHERE d.zone_id = z.id AND d.active AND d.next_due < DATE '{today}')) AS j \
         FROM res_zones z WHERE NOT z.historical",
        today = c.today
    );
    #[derive(Deserialize)]
    struct Row {
        zone_id: Uuid,
        #[serde(flatten)]
        cov: Coverage,
    }
    Ok(rows::<Row>(db, &sql, vec![]).await?.into_iter().map(|r| (r.zone_id, r.cov)).collect())
}

fn judge(c: &ZoneCounts, cov: &Coverage) -> (ZoneStatus, bool) {
    zone_status(c, cov)
}

async fn zone_rec(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Option<ZoneRec>> {
    row(db, &format!("{ZONE_SQL} WHERE z.id = $1"), vec![id.into()]).await
}

// ------------------------------------------------------------------ overview

#[derive(Deserialize, Default)]
struct WindowQuery {
    window: Option<String>,
}

fn window_of(w: &Option<String>) -> AppResult<Window> {
    match w.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        None => Ok(Window::default()),
        Some(s) => Window::parse(s).ok_or_else(|| AppError::bad("window must be today, 7d or 30d.")),
    }
}

async fn overview(State(state): State<AppState>, user: CurrentUser, Query(q): Query<WindowQuery>) -> AppResult<Json<Overview>> {
    need(&user, Permission::ViewResidential)?;
    let window = window_of(&q.window)?;
    let c = Ctx::at(Utc::now(), window);
    let scope = Scope::load(&state.db, &user).await?;
    let db = &state.db;
    let t = tally(db, &c, &scope).await?;
    let cover = coverage(db, &c).await?;

    let freshness: Option<Freshness> = row(
        db,
        "SELECT jsonb_build_object('exported_at', exported_at, 'imported_at', created_at, 'source_hash', left(source_sha256, 12), 'approved_override', approved_override) AS j \
         FROM res_import_batches ORDER BY created_at DESC LIMIT 1",
        vec![],
    )
    .await?;

    let kpis = Kpi::ALL
        .into_iter()
        .map(|k| KpiCount { key: k.key().into(), label: k.label().into(), count: t.total.get(k), note: k.note().into() })
        .collect();

    let recs: Vec<ZoneRec> = rows(db, &format!("{ZONE_SQL} WHERE NOT z.historical AND {VISIBLE} ORDER BY z.sort_order NULLS LAST, z.source_id"), vec![scope.sql()]).await?;
    let mut keyed: Vec<_> = recs
        .into_iter()
        .map(|z| {
            let counts = t.by_zone.get(&z.id).copied().unwrap_or_default();
            let (status, coverage_unknown) = judge(&counts, &cover.get(&z.id).copied().unwrap_or_default());
            let key = sort_key(status, &counts, z.sort_order, &z.source_id);
            (key, ZoneRow { id: Some(z.id), name: z.name, historical: false, linked: z.spatial_area_id.is_some(), rooms: z.rooms, counts, status, coverage_unknown })
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut zones: Vec<ZoneRow> = keyed.into_iter().map(|(_, z)| z).collect();
    // The bucket (no zone, or a historical placeholder) is office-wide only.
    if scope.allowed.is_none() {
        let rooms = count(db, "SELECT count(*) AS n FROM res_rooms rm LEFT JOIN res_zones z ON z.id = rm.zone_id WHERE z.id IS NULL OR z.historical", vec![]).await?;
        let (status, coverage_unknown) = judge(&t.bucket, &Coverage::default());
        zones.push(ZoneRow { id: None, name: "Unmapped / historical".into(), historical: true, linked: false, rooms, counts: t.bucket, status, coverage_unknown });
    }

    let (_, plans) = page(db, Kpi::Due, &c, &scope, "", 50, 0).await?;
    let schedule = plans.into_iter().map(|p| PlanLine { date: p.date, zone: p.zone_name.unwrap_or_else(|| "Unmapped / historical".into()), activity: p.title }).collect();
    let s = src(Kpi::DataQuality, &c).ok_or_else(|| bad_kpi(Kpi::DataQuality))?;
    let by_rule = db
        .query_all(st(&format!("SELECT r.rule AS rule, count(*) AS n FROM {} WHERE {VISIBLE} AND ({}) GROUP BY r.rule ORDER BY r.rule", s.from, s.pred), vec![scope.sql()]))
        .await?;
    let mut review_by_rule = vec![];
    for r in by_rule {
        review_by_rule.push(RuleCount { rule: r.try_get("", "rule")?, count: r.try_get("", "n")? });
    }
    Ok(Json(Overview { window, from: c.from, to: c.to, freshness, kpis, zones, panels: Panels { schedule, review_by_rule } }))
}

#[derive(Deserialize)]
struct ItemsQuery {
    kpi: String,
    zone: Option<String>,
    window: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn items(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ItemsQuery>) -> AppResult<Json<ItemsPage>> {
    need(&user, Permission::ViewResidential)?;
    let k = Kpi::parse(&q.kpi).ok_or_else(|| AppError::bad("Unknown count."))?;
    let c = Ctx::at(Utc::now(), window_of(&q.window)?);
    let scope = Scope::load(&state.db, &user).await?;
    let (limit, offset) = (q.limit.unwrap_or(50).clamp(1, 200), q.offset.unwrap_or(0).max(0));
    let (total, items) = page(&state.db, k, &c, &scope, &zone_filter(q.zone.as_deref())?, limit, offset).await?;
    Ok(Json(ItemsPage { kpi: k.key().into(), label: k.label().into(), total, items }))
}

// ------------------------------------------------------------------ one zone

/// An opened sealed value as text (a list of names reads as "A, B").
pub(crate) fn plain(v: Value) -> AppResult<String> {
    Ok(match vault::open(v)? {
        Value::String(s) => s,
        Value::Null => String::new(),
        Value::Array(a) => a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned)).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    })
}

fn at_of(j: &Value) -> Option<DateTime<Utc>> {
    serde_json::from_value(j["at"].clone()).ok().flatten()
}

fn text(j: &Value, k: &str) -> String {
    j[k].as_str().unwrap_or_default().to_string()
}

async fn review_rows(db: &impl ConnectionTrait, scope: &Scope, filter: &str) -> AppResult<Vec<ReviewRow>> {
    rows(
        db,
        &format!(
            "SELECT jsonb_build_object('id', r.id, 'rule', r.rule, 'collection', r.collection, 'source_key', r.source_key, 'detail', r.detail, 'status', r.status, \
             'resolution', r.resolution, {ZONE_COLS}) AS j FROM {REVIEW} WHERE {VISIBLE}{filter} ORDER BY r.status, r.rule, r.source_key LIMIT 500"
        ),
        vec![scope.sql()],
    )
    .await
}

async fn zone(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Query(q): Query<WindowQuery>) -> AppResult<Json<ZoneDetail>> {
    need(&user, Permission::ViewResidential)?;
    let c = Ctx::at(Utc::now(), window_of(&q.window)?);
    let scope = Scope::load(&state.db, &user).await?;
    let db = &state.db;
    // A zone outside this person's reach is a 404, like any hidden record.
    let z = zone_rec(db, id).await?.filter(|z| visible(&scope, z)).ok_or_else(|| AppError::not_found("zone"))?;
    let counts = tally(db, &c, &scope).await?.by_zone.get(&id).copied().unwrap_or_default();
    let (status, coverage_unknown) = judge(&counts, &coverage(db, &c).await?.get(&id).copied().unwrap_or_default());
    let zone = ZoneHead {
        id,
        name: z.name,
        level: z.level,
        historical: z.historical,
        spatial_area_id: z.spatial_area_id,
        area_label: z.spatial_area_id.map(|a| scope.label(a)),
        overdue_threshold_days: z.overdue_threshold_days,
        warning_threshold_days: z.warning_threshold_days,
        rooms: z.rooms,
        counts,
        status,
        coverage_unknown,
    };

    let mut rooms = vec![];
    for r in db.query_all(st("SELECT id, label_sealed FROM res_rooms WHERE zone_id = $1 ORDER BY sort_order", vec![id.into()])).await? {
        rooms.push(RoomRow { id: r.try_get("", "id")?, label: plain(r.try_get::<Value>("", "label_sealed")?)? });
    }
    let orders: Vec<OrderRow> = rows(
        db,
        "SELECT jsonb_build_object('id', r.id, 'activity', COALESCE(act.name, 'Activity not in the catalogue'), 'status', COALESCE(r.lifecycle, r.status, ''), 'import_status', COALESCE(r.import_status, ''), \
         'scheduled_date', r.scheduled_date, 'tasks', (SELECT count(*) FROM res_work_order_tasks t WHERE t.work_order_id = r.id), \
         'origin', r.origin, 'lifecycle', r.lifecycle, 'verified', r.verified_at IS NOT NULL) AS j \
         FROM res_work_orders r LEFT JOIN res_activity_types act ON act.id = r.activity_type_id WHERE r.zone_id = $1 \
         ORDER BY COALESCE(r.scheduled_date, (r.source_created_at AT TIME ZONE 'Asia/Manila')::date) DESC NULLS LAST, r.source_id NULLS LAST, r.id LIMIT 200",
        vec![id.into()],
    )
    .await?;
    let plans: Vec<PlanRow> = rows(
        db,
        "SELECT jsonb_build_object('id', r.id, 'activity', COALESCE(act.name, 'Activity not in the catalogue'), 'status', COALESCE(r.status, ''), 'scheduled_date', r.scheduled_date, 'zone_wide', r.zone_wide) AS j \
         FROM res_planned_tasks r LEFT JOIN res_activity_types act ON act.id = r.activity_type_id WHERE r.zone_id = $1 ORDER BY r.scheduled_date NULLS LAST, r.source_id LIMIT 200",
        vec![id.into()],
    )
    .await?;

    // The timeline opens notes; the people behind them only for those who set Residential up.
    let manager = user.0.can(Permission::ManageResidential);
    let who = |v: Value| -> AppResult<String> {
        Ok(if !manager {
            "Restricted".into()
        } else {
            Some(plain(v)?).filter(|s| !s.is_empty()).unwrap_or_else(|| "\u{2014}".into())
        })
    };
    let mut timeline = vec![];
    let sources: [(&str, &str); 3] = [
        (
            "order",
            "SELECT jsonb_build_object('at', COALESCE(r.completed_at, r.actual_end, r.entered_at, r.source_created_at, r.scheduled_date::timestamp AT TIME ZONE 'Asia/Manila'), 'title', COALESCE(act.name, 'Work order'), \
             'status', CASE WHEN r.origin = 'native' THEN r.lifecycle WHEN r.verified_at IS NOT NULL THEN 'Imported, verified' WHEN r.import_status = 'historical_completed' THEN 'Imported, not verified' ELSE 'Imported, open' END, 'note', r.notes_sealed, 'actor', r.technician_names_sealed) AS j \
             FROM res_work_orders r LEFT JOIN res_activity_types act ON act.id = r.activity_type_id WHERE r.zone_id = $1",
        ),
        (
            "plan",
            "SELECT jsonb_build_object('at', COALESCE(r.source_created_at, r.scheduled_date::timestamp AT TIME ZONE 'Asia/Manila'), 'title', COALESCE(act.name, 'Plan'), \
             'status', COALESCE(r.status, ''), 'note', r.notes_sealed, 'actor', r.technician_names_sealed) AS j \
             FROM res_planned_tasks r LEFT JOIN res_activity_types act ON act.id = r.activity_type_id WHERE r.zone_id = $1",
        ),
        (
            "access",
            "SELECT jsonb_build_object('at', COALESCE(r.responded_at, r.requested_at), 'title', 'Access request: ' || COALESCE(act.name, CASE WHEN r.scope = 'Zone' THEN 'whole zone' ELSE 'work order' END), \
             'status', CASE WHEN r.revoked_at IS NOT NULL THEN 'Revoked' WHEN r.origin = 'native' THEN r.decision WHEN r.approved IS TRUE THEN 'Approved' WHEN r.approved IS FALSE THEN 'Denied' ELSE 'Pending' END, 'note', r.notes_sealed, \
             'actor', COALESCE(r.responder_sealed, r.requested_guard_sealed)) AS j \
             FROM res_access_requests r LEFT JOIN res_work_orders o ON o.id = r.work_order_id LEFT JOIN res_activity_types act ON act.id = o.activity_type_id WHERE COALESCE(r.zone_id, o.zone_id) = $1",
        ),
    ];
    for (kind, sql) in sources {
        for r in db.query_all(st(sql, vec![id.into()])).await? {
            let j: Value = r.try_get("", "j")?;
            timeline.push(TimelineRow {
                at: at_of(&j),
                kind: kind.into(),
                title: text(&j, "title"),
                status: text(&j, "status"),
                note: plain(j["note"].clone())?,
                actor: who(j["actor"].clone())?,
            });
        }
    }
    timeline.sort_by(|a, b| b.at.cmp(&a.at));
    timeline.truncate(300);

    let review = review_rows(db, &scope, &format!(" AND r.status = 'Open' AND z.id = '{id}'")).await?;
    Ok(Json(ZoneDetail { zone, rooms, orders, plans, timeline, review }))
}

// ------------------------------------------------------------------ writes (ManageResidential)

pub(crate) async fn audit(db: &impl ConnectionTrait, actor: Uuid, entity: &str, id: Uuid, action: &str, before: Value, after: Value, reason: &str) -> AppResult<()> {
    db.execute(st(
        "INSERT INTO res_audit_events (actor, entity, entity_id, action, before, after, reason) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        vec![actor.into(), entity.into(), id.to_string().into(), action.into(), before.into(), after.into(), reason.into()],
    ))
    .await?;
    Ok(())
}

/// Links or unlinks a zone inside the caller's transaction (tests roll it back).
async fn link_area_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, req: &LinkAreaRequest) -> AppResult<()> {
    let reason = req.reason.trim();
    if reason.is_empty() {
        return Err(AppError::bad("Say why the zone is linked or unlinked (it stays in the history)."));
    }
    db.execute(st("SELECT id FROM res_zones WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let z = zone_rec(db, id).await?.filter(|z| visible(scope, z)).ok_or_else(|| AppError::not_found("zone"))?;
    if z.historical {
        return Err(AppError::bad("A historical zone has no place on the map, so it can't be linked."));
    }
    if let Some(area) = req.spatial_area_id {
        scope.writable(area)?;
    }
    if z.spatial_area_id == req.spatial_area_id {
        return Ok(());
    }
    db.execute(st("UPDATE res_zones SET spatial_area_id = $2 WHERE id = $1", vec![id.into(), req.spatial_area_id.into()])).await?;
    let action = if req.spatial_area_id.is_some() { "link_area" } else { "unlink_area" };
    audit(db, actor, "res_zones", id, action, json!({ "spatial_area_id": z.spatial_area_id }), json!({ "spatial_area_id": req.spatial_area_id }), reason).await
}

async fn link_area(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<LinkAreaRequest>) -> AppResult<Json<Value>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    link_area_in(&txn, user.0.id, &scope, id, &req).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct ReviewQuery {
    status: Option<String>,
    rule: Option<String>,
}

async fn review(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ReviewQuery>) -> AppResult<Json<Vec<ReviewRow>>> {
    need(&user, Permission::ViewResidential)?;
    let mut filter = String::new();
    match q.status.as_deref().filter(|s| !s.is_empty()) {
        None => {}
        Some(s @ ("Open" | "Resolved")) => filter.push_str(&format!(" AND r.status = '{s}'")),
        Some(_) => return Err(AppError::bad("status must be Open or Resolved.")),
    }
    if let Some(rule) = q.rule.as_deref().filter(|s| !s.is_empty()) {
        if !rule.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(AppError::bad("Unknown rule."));
        }
        filter.push_str(&format!(" AND r.rule = '{rule}'"));
    }
    let scope = Scope::load(&state.db, &user).await?;
    Ok(Json(review_rows(&state.db, &scope, &filter).await?))
}

/// Resolves a review item inside the caller's transaction (tests roll it back).
async fn resolve_in(db: &impl ConnectionTrait, actor: Uuid, scope: &Scope, id: Uuid, resolution: &str) -> AppResult<ReviewRow> {
    let resolution = resolution.trim();
    if resolution.is_empty() {
        return Err(AppError::bad("Say how this was resolved (it stays in the history)."));
    }
    let locked = db.query_one(st("SELECT status FROM res_review_items WHERE id = $1 FOR UPDATE", vec![id.into()])).await?;
    let item = match locked {
        Some(_) => review_rows(db, scope, &format!(" AND r.id = '{id}'")).await?.into_iter().next(),
        None => None,
    }
    .ok_or_else(|| AppError::not_found("review item"))?;
    if item.status != "Open" {
        return Err(AppError::Conflict("This item is already resolved.".into()));
    }
    db.execute(st("UPDATE res_review_items SET status = 'Resolved', resolution = $2, resolved_by = $3, resolved_at = now() WHERE id = $1", vec![id.into(), resolution.into(), actor.into()])).await?;
    audit(db, actor, "res_review_items", id, "resolve", json!({ "status": "Open" }), json!({ "status": "Resolved" }), resolution).await?;
    Ok(ReviewRow { status: "Resolved".into(), resolution: Some(resolution.into()), ..item })
}

async fn resolve(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ResolveRequest>) -> AppResult<Json<ReviewRow>> {
    need(&user, Permission::ManageResidential)?;
    let scope = Scope::load(&state.db, &user).await?;
    let txn = state.db.begin().await?;
    let item = resolve_in(&txn, user.0.id, &scope, id, &req.resolution).await?;
    txn.commit().await?;
    notify(&state).await;
    Ok(Json(item))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sea_orm::DatabaseTransaction;
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::services::residential_import::{import_in, Options};

    const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn the_window_and_today_are_manila_dates_whatever_the_server_clock() {
        // 17:00 UTC on 5 Dec is already 6 Dec in Manila.
        let c = Ctx::at(at("2026-12-05T17:00:00Z"), Window::Week);
        assert_eq!((c.today.to_string(), c.from.to_string(), c.to.to_string()), ("2026-12-06".into(), "2026-12-06".into(), "2026-12-12".into()));
        let due = src(Kpi::Due, &c).unwrap().pred;
        assert_eq!(due, "r.scheduled_date BETWEEN DATE '2026-12-06' AND DATE '2026-12-12'");
        let today = Ctx::at(at("2026-12-05T15:59:00Z"), Window::Today);
        assert_eq!(src(Kpi::Due, &today).unwrap().pred, "r.scheduled_date BETWEEN DATE '2026-12-05' AND DATE '2026-12-05'");
    }

    #[test]
    fn each_count_has_one_predicate_and_every_count_is_tracked() {
        let c = Ctx::at(at("2026-12-06T00:00:00Z"), Window::Month);
        let past = src(Kpi::PastDatePlans, &c).unwrap().pred;
        assert!(past.starts_with("r.scheduled_date < DATE '2026-12-06' AND NOT ("), "{past}");
        assert!(src(Kpi::AssetExceptions, &c).unwrap().pred.contains("<= DATE '2027-01-05'"), "today + the proposed 30 days");
        assert_eq!(src(Kpi::Blocked, &c).unwrap().pred, "r.origin = 'import' AND r.approved IS NOT TRUE", "false or null, imported rows only");
        assert!(past.contains("converted_at IS NULL") && past.contains("'Confirmed'"), "a converted or matched plan is no longer to review");
        assert_eq!(src(Kpi::Critical, &c).unwrap().pred, "r.severity = 'Critical' AND r.lifecycle IN ('Open', 'Acknowledged', 'Assigned')", "acknowledging does not clear it");
        assert_eq!(src(Kpi::MonitoringDue, &c).unwrap().pred, "r.active AND r.next_due IS NOT NULL AND r.next_due <= DATE '2027-01-04'", "due within the window, or already missed");
        for k in Kpi::ALL.into_iter().filter(|k| k.tracked()) {
            let s = src(k, &c).unwrap();
            assert!(s.from.contains(" z ON ") || s.from.contains("res_zones z"), "{k:?} joins its zone as z");
        }
    }

    #[test]
    fn the_zone_filter_takes_a_zone_id_or_the_bucket_only() {
        assert_eq!(zone_filter(None).unwrap(), "");
        assert_eq!(zone_filter(Some("")).unwrap(), "");
        assert!(zone_filter(Some("unmapped")).unwrap().contains("z.historical"));
        let id = Uuid::from_u128(7);
        assert_eq!(zone_filter(Some(&id.to_string())).unwrap(), format!(" AND z.id = '{id}'"));
        assert!(zone_filter(Some("1' OR '1'='1")).is_err());
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); everything runs in a transaction that is rolled back ----

    async fn fixture(db: &sea_orm::DatabaseConnection) -> DatabaseTransaction {
        let txn = db.begin().await.unwrap();
        let all: Vec<&str> = crate::tables::ALL.iter().map(|(t, _)| *t).filter(|t| t.starts_with("res_") || *t == "fin_replacement_links").collect();
        crate::testdb::estate_lock(&txn).await;
        txn.execute_unprepared(&format!("TRUNCATE {}", all.join(", "))).await.unwrap();
        let sha = format!("{:x}", Sha256::digest(FIXTURE.as_bytes()));
        import_in(&txn, FIXTURE.as_bytes(), "synthetic.json", &Options { commit: true, approved_sha256: Some(sha) }).await.unwrap();
        txn
    }

    fn office() -> Scope {
        Scope { areas: vec![], allowed: None }
    }

    async fn map_zone(txn: &DatabaseTransaction) -> Uuid {
        let (map, area) = (Uuid::new_v4(), Uuid::new_v4());
        txn.execute(st("INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ($1, 'Test map', '/x.svg')", vec![map.into()])).await.unwrap();
        txn.execute(st("INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ($1, $2, 'Test zone', 'MajorResidential')", vec![area.into(), map.into()])).await.unwrap();
        area
    }

    async fn audits(txn: &DatabaseTransaction, action: &str) -> i64 {
        count(txn, &format!("SELECT count(*) AS n FROM res_audit_events WHERE entity = 'res_zones' AND action = '{action}'"), vec![]).await.unwrap()
    }

    async fn zone_id(txn: &DatabaseTransaction, source: &str) -> Uuid {
        txn.query_one(st("SELECT id FROM res_zones WHERE source_id = $1", vec![source.into()])).await.unwrap().unwrap().try_get("", "id").unwrap()
    }

    #[tokio::test]
    async fn every_count_equals_the_records_behind_it_and_the_zones_add_up() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let scope = office();
        for w in Window::ALL {
            let c = Ctx::at(Utc::now(), w);
            let t = tally(&txn, &c, &scope).await.unwrap();
            for k in Kpi::ALL.into_iter().filter(|k| k.tracked()) {
                let n = t.total.get(k).unwrap();
                let (listed, items) = page(&txn, k, &c, &scope, "", 200, 0).await.unwrap();
                assert_eq!((listed, items.len() as i64), (n, n), "{k:?} {w:?}: the count and its list");
                let mut zones = t.bucket.get(k).unwrap();
                for z in t.by_zone.values() {
                    zones += z.get(k).unwrap();
                }
                assert_eq!(zones, n, "{k:?} {w:?}: zone rows plus the bucket");
                let (in_bucket, _) = page(&txn, k, &c, &scope, &zone_filter(Some("unmapped")).unwrap(), 200, 0).await.unwrap();
                assert_eq!(in_bucket, t.bucket.get(k).unwrap(), "{k:?} {w:?}: the bucket opens its records");
            }
        }
        // The fixture has something in every honest count it can have: all four orders are unverified history.
        let c = Ctx::at(Utc::now(), Window::Week);
        let t = tally(&txn, &c, &scope).await.unwrap();
        assert_eq!(t.total.unverified, 4);
        assert!(t.total.data_quality > 0 && t.total.blocked >= 2 && t.total.asset_exceptions >= 1);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn critical_and_monitoring_due_equal_their_lists_and_normal_needs_current_evidence() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        crate::services::residential_alerts::ensure_catalog(&txn).await.unwrap();
        let scope = office();
        let c = Ctx::at(Utc::now(), Window::Week);
        let z1 = zone_id(&txn, "z1").await;
        let missed = c.today - chrono::Duration::days(1);
        txn.execute(st("INSERT INTO res_monitoring_definitions (zone_id, check_key, frequency_days, next_due) VALUES ($1, 'leaks', 7, $2)", vec![z1.into(), missed.into()])).await.unwrap();
        txn.execute(st(
            "INSERT INTO res_findings (zone_id, severity, description_sealed) VALUES ($1, 'Critical', to_jsonb('Synthetic'::text))",
            vec![z1.into()],
        ))
        .await
        .unwrap();
        crate::services::residential_alerts::sweep(&txn, Utc::now()).await.unwrap();
        let t = tally(&txn, &c, &scope).await.unwrap();
        assert_eq!((t.total.critical, t.total.monitoring_due), (1, 1));
        for k in [Kpi::Critical, Kpi::MonitoringDue] {
            let (listed, items) = page(&txn, k, &c, &scope, "", 200, 0).await.unwrap();
            assert_eq!((listed, items.len() as i64, t.by_zone[&z1].get(k).unwrap()), (1, 1, 1), "{k:?}: the count, its list and its zone");
        }
        // Acknowledging does not clear the Critical count.
        txn.execute_unprepared("UPDATE res_alerts SET lifecycle = 'Acknowledged' WHERE severity = 'Critical'").await.unwrap();
        assert_eq!(total(&txn, Kpi::Critical, &c, &scope).await.unwrap(), 1);
        txn.execute_unprepared("UPDATE res_alerts SET lifecycle = 'Resolved' WHERE severity = 'Critical'").await.unwrap();
        assert_eq!(total(&txn, Kpi::Critical, &c, &scope).await.unwrap(), 0);
        let cover = coverage(&txn, &c).await.unwrap();
        let (status, unknown) = judge(&t.by_zone[&z1], &cover[&z1]);
        assert_eq!((status, unknown), (ZoneStatus::Critical, true), "a missed check and no evidence: never normal");
        assert_eq!((cover[&z1].definitions, cover[&z1].evidenced, cover[&z1].current, cover[&z1].missed, cover[&z1].open_findings), (1, false, false, 1, 1));

        // A zone with a current, evidenced check and nothing open is the only kind that is Verified normal.
        let zn: Uuid = txn
            .query_one(st("INSERT INTO res_zones (source_id, name) VALUES ('zn', 'Quiet zone') RETURNING id", vec![]))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        let none = cover_of(&txn, &c, zn).await;
        assert_eq!(judge(&ZoneCounts::default(), &none), (ZoneStatus::Unknown, true), "no definitions: unknown");
        let def: Uuid = txn
            .query_one(st("INSERT INTO res_monitoring_definitions (zone_id, check_key, frequency_days, next_due) VALUES ($1, 'leaks', 7, $2) RETURNING id", vec![zn.into(), (c.today + chrono::Duration::days(7)).into()]))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        assert_eq!(judge(&ZoneCounts::default(), &cover_of(&txn, &c, zn).await), (ZoneStatus::Unknown, true), "a check but no evidence: unknown");
        txn.execute(st("INSERT INTO res_monitoring_observations (definition_id, observed_at, result_kind) VALUES ($1, now(), 'Observation')", vec![def.into()])).await.unwrap();
        assert_eq!(judge(&ZoneCounts::default(), &cover_of(&txn, &c, zn).await), (ZoneStatus::VerifiedNormal, false));
        txn.execute(st("INSERT INTO res_findings (zone_id, severity, description_sealed) VALUES ($1, 'Routine', to_jsonb('Synthetic'::text))", vec![zn.into()])).await.unwrap();
        assert_eq!(judge(&ZoneCounts::default(), &cover_of(&txn, &c, zn).await).0, ZoneStatus::Attention, "an open finding");
        txn.rollback().await.unwrap();
    }

    async fn cover_of(txn: &DatabaseTransaction, c: &Ctx, zone: Uuid) -> Coverage {
        coverage(txn, c).await.unwrap().get(&zone).copied().unwrap_or_default()
    }

    #[tokio::test]
    async fn a_zone_scoped_account_sees_only_zones_linked_to_its_areas() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (area, z1) = (map_zone(&txn).await, zone_id(&txn, "z1").await);
        txn.execute(st("UPDATE res_zones SET spatial_area_id = $2 WHERE id = $1", vec![z1.into(), area.into()])).await.unwrap();
        let scoped = Scope { areas: vec![], allowed: Some(HashSet::from([area])) };
        let c = Ctx::at(Utc::now(), Window::Month);
        let seen: Vec<Uuid> = rows::<Value>(&txn, &format!("SELECT to_jsonb(z.id) AS j FROM res_zones z WHERE NOT z.historical AND {VISIBLE}"), vec![scoped.sql()])
            .await
            .unwrap()
            .into_iter()
            .map(|v| serde_json::from_value(v).unwrap())
            .collect();
        assert_eq!(seen, vec![z1], "only the linked zone");
        let all = tally(&txn, &c, &office()).await.unwrap();
        let mine = tally(&txn, &c, &scoped).await.unwrap();
        assert_eq!(mine.total, mine.by_zone[&z1], "everything this person counts is in that zone");
        assert_eq!(mine.bucket, ZoneCounts::default(), "no bucket, no zone-less records");
        assert!(mine.total.total() < all.total.total());
        let (_, items) = page(&txn, Kpi::Unverified, &c, &scoped, "", 200, 0).await.unwrap();
        assert!(!items.is_empty() && items.iter().all(|i| i.zone_id == Some(z1)));
        // Review items with no zone are office-wide only.
        let none = review_rows(&txn, &scoped, "").await.unwrap();
        assert!(none.iter().all(|r| r.zone_id == Some(z1)));
        let everyone = review_rows(&txn, &office(), "").await.unwrap();
        assert!(everyone.iter().any(|r| r.zone_id.is_none()) && everyone.len() > none.len());
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn linking_needs_a_reason_and_writes_an_audit_row() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let (area, z1, actor) = (map_zone(&txn).await, zone_id(&txn, "z1").await, Uuid::new_v4());
        let scope = Scope {
            areas: vec![shared::SpatialArea {
                id: area,
                base_map_id: Uuid::nil(),
                parent_id: None,
                name: "Test zone".into(),
                zone_class: shared::ZoneClass::MajorResidential,
                polygon_points: vec![],
                is_archived: false,
            }],
            allowed: None,
        };
        let before = audits(&txn, "link_area").await;
        let no_reason = LinkAreaRequest { spatial_area_id: Some(area), reason: "  ".into() };
        assert!(link_area_in(&txn, actor, &scope, z1, &no_reason).await.is_err(), "a reason is required");
        link_area_in(&txn, actor, &scope, z1, &LinkAreaRequest { spatial_area_id: Some(area), reason: "Matches the guest house".into() }).await.unwrap();
        assert_eq!(audits(&txn, "link_area").await, before + 1);
        let linked = zone_rec(&txn, z1).await.unwrap().unwrap();
        assert_eq!(linked.spatial_area_id, Some(area));
        let ghost = zone_id(&txn, "ghost_zone").await;
        assert!(link_area_in(&txn, actor, &scope, ghost, &LinkAreaRequest { spatial_area_id: Some(area), reason: "x".into() }).await.is_err(), "a historical zone can't be linked");
        let unlink = LinkAreaRequest { spatial_area_id: None, reason: "Wrong building".into() };
        link_area_in(&txn, actor, &scope, z1, &unlink).await.unwrap();
        assert_eq!(audits(&txn, "unlink_area").await, 1);
        assert_eq!(zone_rec(&txn, z1).await.unwrap().unwrap().spatial_area_id, None);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn resolving_needs_a_reason_and_is_audited() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let scope = office();
        let item: Uuid = txn.query_one(st("SELECT id FROM res_review_items WHERE status = 'Open' LIMIT 1", vec![])).await.unwrap().expect("the fixture raises review items").try_get("", "id").unwrap();
        assert!(resolve_in(&txn, Uuid::new_v4(), &scope, item, " ").await.is_err(), "a reason is required");
        // `resolved_by` references users: resolve as a real account (the e2e database always has them).
        let Some(user) = txn.query_one(st("SELECT id FROM users LIMIT 1", vec![])).await.unwrap() else { return txn.rollback().await.unwrap() };
        let user: Uuid = user.try_get("", "id").unwrap();
        let done = resolve_in(&txn, user, &scope, item, "Checked with the office").await.unwrap();
        assert_eq!((done.status.as_str(), done.resolution.as_deref()), ("Resolved", Some("Checked with the office")));
        assert_eq!(count(&txn, "SELECT count(*) AS n FROM res_audit_events WHERE entity = 'res_review_items' AND action = 'resolve'", vec![]).await.unwrap(), 1);
        assert!(resolve_in(&txn, user, &scope, item, "again").await.is_err(), "already resolved");
        txn.rollback().await.unwrap();
    }
}

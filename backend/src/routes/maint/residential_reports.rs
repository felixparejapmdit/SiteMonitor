//! Phase 11A: the Residential daily, weekly and monthly reports (JSON, or CSV with `?format=csv`).
//!
//! Every figure reuses the dashboard's predicates (`src`/`total`), so a report count equals the list behind it.
//! A metric with no data is `null` and reads "No data", never 0. Imported historical timestamps never count as on
//! time: they were not verified. Technician assignments are counts by roster id, never names.

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use sea_orm::ConnectionTrait;
use serde::Deserialize;
use shared::residential::{manila_today, Freshness, Kpi};
use shared::residential_work::*;
use shared::Permission;

use super::residential::{total, Ctx, EQUIPMENT, VISIBLE};
use super::{count, need, row, rows, Scope};
use crate::error::{AppError, AppResult};
use crate::services::residential_alerts::TASK_DONE;
use crate::state::AppState;
use crate::state::CurrentUser;

pub fn routes() -> Router<AppState> {
    Router::new().route("/maintenance/residential/reports/{kind}", get(report))
}

#[derive(Deserialize, Default)]
struct ReportQuery {
    date: Option<NaiveDate>,
    format: Option<String>,
}

/// The days a report covers (Manila dates): the day, the Monday-to-Sunday week, or the calendar month.
fn period(kind: ReportKind, date: NaiveDate) -> (NaiveDate, NaiveDate) {
    match kind {
        ReportKind::Daily => (date, date),
        ReportKind::Weekly => {
            let monday = date - Duration::days(date.weekday().num_days_from_monday() as i64);
            (monday, monday + Duration::days(6))
        }
        ReportKind::Monthly => {
            let first = date.with_day(1).expect("the first of a month");
            let next = if date.month() == 12 { NaiveDate::from_ymd_opt(date.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(date.year(), date.month() + 1, 1) };
            (first, next.expect("a valid date") - Duration::days(1))
        }
    }
}

fn some_if(known: bool, n: i64) -> Option<i64> {
    known.then_some(n)
}

/// A count of records the scope sees (`z` joined by the caller).
async fn n(db: &impl ConnectionTrait, scope: &Scope, from: &str, filter: &str) -> AppResult<i64> {
    count(db, &format!("SELECT count(*) AS n FROM {from} WHERE {VISIBLE} AND ({filter})"), vec![scope.sql()]).await
}

const ORDERS: &str = "res_work_orders r LEFT JOIN res_zones z ON z.id = r.zone_id";
const FINDINGS: &str = "res_findings f JOIN res_zones z ON z.id = f.zone_id";
const DEFS: &str = "res_monitoring_definitions d JOIN res_zones z ON z.id = d.zone_id";
const ALERTS: &str = "res_alerts a LEFT JOIN res_zones z ON z.id = a.zone_id";
const TASKS: &str = "res_work_order_tasks t JOIN res_work_orders r ON r.id = t.work_order_id LEFT JOIN res_zones z ON z.id = r.zone_id";
const REQUESTS: &str = "res_replacement_requests q LEFT JOIN res_equipment e ON e.id = q.device_id LEFT JOIN res_zones z ON z.id = e.zone_id";

pub async fn build(db: &impl ConnectionTrait, scope: &Scope, kind: ReportKind, date: NaiveDate, now: DateTime<Utc>) -> AppResult<ResidentialReport> {
    let (from, to) = period(kind, date);
    let c = Ctx { today: date, from, to };
    let snapshot: Option<Freshness> = row(
        db,
        "SELECT jsonb_build_object('exported_at', exported_at, 'imported_at', created_at, 'source_hash', left(source_sha256, 12), 'approved_override', approved_override) AS j \
         FROM res_import_batches ORDER BY created_at DESC LIMIT 1",
        vec![],
    )
    .await?;
    let (native, defs, findings_any) = (n(db, scope, ORDERS, "r.origin = 'native'").await? > 0, n(db, scope, DEFS, "true").await? > 0, n(db, scope, FINDINGS, "true").await? > 0);
    let tracked = defs || findings_any; // monitoring is in use, so a zero is a real zero
    let (f, t) = (from.to_string(), to.to_string());
    let mut sections = vec![];

    if kind == ReportKind::Daily {
        let due_orders = n(db, scope, ORDERS, &format!("r.origin = 'native' AND r.scheduled_date BETWEEN DATE '{f}' AND DATE '{t}' AND r.lifecycle NOT IN ('Verified', 'Closed')")).await?;
        let assignments: Vec<Breakdown> = rows(
            db,
            &format!(
                "SELECT jsonb_build_object('label', a.v, 'count', count(*)) AS j FROM {ORDERS} CROSS JOIN LATERAL jsonb_array_elements_text(r.assignee_ids) AS a(v) \
                 WHERE {VISIBLE} AND r.origin = 'native' AND r.scheduled_date BETWEEN DATE '{f}' AND DATE '{t}' GROUP BY a.v ORDER BY a.v"
            ),
            vec![scope.sql()],
        )
        .await?;
        sections.push(ReportSection {
            title: "Due today".into(),
            metrics: vec![
                Metric::count("due_plans", "Plans scheduled today", Some(total(db, Kpi::Due, &c, scope).await?)),
                Metric::count("due_orders", "Work orders scheduled today (open)", some_if(native, due_orders)),
                Metric::count("past_date_plans", "Past-date plans to review", Some(total(db, Kpi::PastDatePlans, &c, scope).await?)),
                Metric::count("blocked", "Access blockers (requests not approved)", Some(total(db, Kpi::Blocked, &c, scope).await?)),
            ],
            breakdown: vec![],
        });
        sections.push(ReportSection {
            title: "Technician assignments (roster ids, no names)".into(),
            metrics: vec![Metric::count("assigned_orders", "Work orders with a technician assigned", some_if(native, assignments.iter().map(|b| b.count).sum()))],
            breakdown: assignments,
        });
        let open = n(db, scope, FINDINGS, "f.status <> 'Verified'").await?;
        let critical = n(db, scope, FINDINGS, "f.status <> 'Verified' AND f.severity = 'Critical'").await?;
        let age = snapshot.as_ref().and_then(|s| s.exported_at).map(|at| (date - manila_today(at)).num_days());
        sections.push(ReportSection {
            title: "Findings and snapshot".into(),
            metrics: vec![
                Metric::count("open_findings", "Open findings", some_if(tracked, open)),
                Metric::count("critical_findings", "Open Critical findings", some_if(tracked, critical)),
                Metric::count("snapshot_age_days", "Imported snapshot age (days)", age),
            ],
            breakdown: vec![],
        });
    }

    if kind == ReportKind::Weekly {
        #[derive(Deserialize)]
        struct Zone {
            warning: Option<i32>,
            overdue: Option<i32>,
            last: Option<NaiveDate>,
        }
        let zones: Vec<Zone> = rows(
            db,
            &format!(
                "SELECT jsonb_build_object('warning', z.warning_threshold_days, 'overdue', z.overdue_threshold_days, 'last', \
                 (SELECT max((o.observed_at AT TIME ZONE 'Asia/Manila')::date) FROM res_monitoring_definitions d JOIN res_monitoring_observations o ON o.definition_id = d.id \
                  WHERE d.zone_id = z.id AND {})) AS j FROM res_zones z WHERE NOT z.historical AND {VISIBLE} \
                 AND EXISTS (SELECT 1 FROM res_monitoring_definitions d WHERE d.zone_id = z.id AND d.active)",
                crate::services::residential_alerts::EVIDENCE
            ),
            vec![scope.sql()],
        )
        .await?;
        let states: Vec<Aging> = zones.iter().map(|z| inspection_aging(z.last, date, z.warning, z.overdue)).collect();
        let tally = |a: Aging| states.iter().filter(|s| **s == a).count() as i64;
        let label = |a: Aging| match a {
            Aging::Current => "Current",
            Aging::Warning => "Warning",
            Aging::Overdue => "Overdue",
            Aging::Unknown => "Unknown (no evidence)",
        };
        sections.push(ReportSection {
            title: "Inspection coverage".into(),
            metrics: vec![
                Metric::rate("coverage", "Zones with current evidence / zones with checks", tally(Aging::Current), zones.len() as i64, "Current means inside the zone's warning threshold."),
                Metric::count("zones_with_checks", "Zones with monitoring checks", some_if(!zones.is_empty(), zones.len() as i64)),
            ],
            breakdown: if zones.is_empty() { vec![] } else { [Aging::Current, Aging::Warning, Aging::Overdue, Aging::Unknown].map(|a| Breakdown { label: label(a).into(), count: tally(a) }).to_vec() },
        });
        let since = manila_midnight(date - Duration::days(29));
        let until = manila_midnight(date + Duration::days(1));
        let recurring = count(
            db,
            &format!(
                "SELECT count(*) AS n FROM (SELECT f.zone_id FROM {FINDINGS} WHERE {VISIBLE} AND f.created_at >= '{}' AND f.created_at < '{}' GROUP BY f.zone_id HAVING count(*) > 1) x",
                since.to_rfc3339(),
                until.to_rfc3339()
            ),
            vec![scope.sql()],
        )
        .await?;
        sections.push(ReportSection {
            title: "Recurring defects".into(),
            metrics: vec![Metric::count("recurring_zones", "Zones with more than one finding in 30 days", some_if(tracked, recurring))],
            breakdown: vec![],
        });
        let submitted = n(db, scope, ORDERS, "r.origin = 'native' AND r.lifecycle = 'Submitted'").await?;
        let resolved_findings = n(db, scope, FINDINGS, "f.status = 'Resolved'").await?;
        let resolved_alerts = n(db, scope, ALERTS, "a.lifecycle = 'Resolved'").await?;
        let alerts_any = n(db, scope, ALERTS, "true").await? > 0;
        sections.push(ReportSection {
            title: "Verification backlog".into(),
            metrics: vec![
                Metric::count("submitted_orders", "Work orders submitted, not verified", some_if(native, submitted)),
                Metric::count("resolved_findings", "Findings resolved, not verified", some_if(tracked, resolved_findings)),
                Metric::count("resolved_alerts", "Alerts resolved, not verified", some_if(alerts_any, resolved_alerts)),
            ],
            breakdown: vec![],
        });
    }

    if kind == ReportKind::Monthly {
        // On time: a verified native task done by its order's due date, over the native tasks that came due.
        // Imported history is never counted: it was not verified here.
        let eligible_to = to.min(date);
        let eligible = format!("r.origin = 'native' AND t.origin = 'native' AND r.lifecycle <> 'Draft' AND r.scheduled_date BETWEEN DATE '{f}' AND DATE '{eligible_to}'");
        let den = n(db, scope, TASKS, &eligible).await?;
        let num = n(db, scope, TASKS, &format!("{eligible} AND r.verified_at IS NOT NULL AND ({TASK_DONE}) AND t.done_at IS NOT NULL AND (t.done_at AT TIME ZONE 'Asia/Manila')::date <= r.scheduled_date")).await?;
        sections.push(ReportSection {
            title: "Compliance".into(),
            metrics: vec![Metric::rate("on_time", "On-time rate", num, den, "Verified tasks done by their due date, over tasks that came due. Imported history is not counted.")],
            breakdown: vec![],
        });
        let equipment = n(db, scope, EQUIPMENT, "true").await?;
        let eol_past = n(db, scope, EQUIPMENT, &format!("r.eol_date IS NOT NULL AND r.eol_date <= DATE '{date}'")).await?;
        let eol_soon = n(db, scope, EQUIPMENT, &format!("r.eol_date > DATE '{date}' AND r.eol_date <= DATE '{}'", date + Duration::days(shared::residential::EOL_WARNING_DAYS))).await?;
        sections.push(ReportSection {
            title: "Asset risk".into(),
            metrics: vec![
                Metric::count("asset_exceptions", "Equipment not OK, or near end of life", some_if(equipment > 0, total(db, Kpi::AssetExceptions, &c, scope).await?)),
                Metric::count("eol_passed", "Equipment past end of life", some_if(equipment > 0, eol_past)),
                Metric::count("eol_soon", "Equipment reaching end of life within 30 days", some_if(equipment > 0, eol_soon)),
            ],
            breakdown: vec![],
        });
        let requests = n(db, scope, REQUESTS, "true").await?;
        let confirmed = n(db, scope, REQUESTS, "q.po_confirmed IS TRUE").await?;
        let by_decision: Vec<Breakdown> = rows(
            db,
            &format!("SELECT jsonb_build_object('label', COALESCE(NULLIF(q.decision, ''), 'No decision'), 'count', count(*)) AS j FROM {REQUESTS} WHERE {VISIBLE} GROUP BY q.decision ORDER BY q.decision"),
            vec![scope.sql()],
        )
        .await?;
        sections.push(ReportSection {
            title: "Replacement progress".into(),
            metrics: vec![
                Metric::count("replacement_requests", "Replacement requests", some_if(requests > 0, requests)),
                Metric::count("po_confirmed", "Purchase orders confirmed", some_if(requests > 0, confirmed)),
            ],
            breakdown: by_decision,
        });
        let review = total(db, Kpi::DataQuality, &c, scope).await?;
        sections.push(ReportSection {
            title: "Data quality".into(),
            metrics: vec![Metric::count("open_review", "Open import-review items", snapshot.as_ref().map(|_| review))],
            breakdown: vec![],
        });
        // Monitoring in use: open findings at the end of the month (a point-in-time figure).
        let open = n(db, scope, FINDINGS, "f.status <> 'Verified'").await?;
        sections.push(ReportSection { title: "Findings".into(), metrics: vec![Metric::count("open_findings", "Open findings", some_if(tracked, open))], breakdown: vec![] });
    }
    Ok(ResidentialReport { kind, date, from, to, generated_at: now, snapshot_exported_at: snapshot.and_then(|s| s.exported_at), sections })
}

async fn report(State(state): State<AppState>, user: CurrentUser, Path(kind): Path<String>, Query(q): Query<ReportQuery>) -> AppResult<Response> {
    need(&user, Permission::ViewResidential)?;
    let kind = ReportKind::from_path(&kind).ok_or_else(|| AppError::bad("The report is daily, weekly or monthly."))?;
    let now = Utc::now();
    let date = q.date.unwrap_or_else(|| manila_today(now));
    let scope = Scope::load(&state.db, &user).await?;
    let rep = build(&state.db, &scope, kind, date, now).await?;
    Ok(match q.format.as_deref().filter(|f| !f.is_empty()) {
        None | Some("json") => axum::Json(rep).into_response(),
        Some("csv") => (
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"residential-{}-{}.csv\"", kind.key().to_lowercase(), date)),
            ],
            rep.csv(),
        )
            .into_response(),
        Some(_) => return Err(AppError::bad("format must be json or csv.")),
    })
}

#[cfg(test)]
mod tests {
    use sea_orm::{DatabaseTransaction, TransactionTrait};
    use sha2::{Digest, Sha256};
    use uuid::Uuid;

    use super::super::st;
    use super::*;
    use crate::services::residential_import::{import_in, Options};

    const FIXTURE: &str = include_str!("../../../tests/fixtures/residential_synthetic.json");

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn periods_are_the_day_the_monday_week_and_the_calendar_month() {
        assert_eq!(period(ReportKind::Daily, d("2026-12-07")), (d("2026-12-07"), d("2026-12-07")));
        assert_eq!(period(ReportKind::Weekly, d("2026-12-09")), (d("2026-12-07"), d("2026-12-13")));
        assert_eq!(period(ReportKind::Weekly, d("2026-12-13")), (d("2026-12-07"), d("2026-12-13")), "Sunday closes the week");
        assert_eq!(period(ReportKind::Monthly, d("2026-12-07")), (d("2026-12-01"), d("2026-12-31")));
        assert_eq!(period(ReportKind::Monthly, d("2026-02-10")), (d("2026-02-01"), d("2026-02-28")));
        assert_eq!(some_if(false, 0), None, "no data is not zero");
        assert_eq!(some_if(true, 0), Some(0));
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

    fn metric<'a>(r: &'a ResidentialReport, key: &str) -> &'a Metric {
        r.sections.iter().flat_map(|s| &s.metrics).find(|m| m.key == key).unwrap_or_else(|| panic!("{key}"))
    }

    #[tokio::test]
    async fn report_counts_match_the_lists_and_no_data_is_null_never_zero() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let scope = Scope { areas: vec![], allowed: None };
        let (now, today) = (Utc::now(), manila_today(Utc::now()));
        let daily = build(&txn, &scope, ReportKind::Daily, today, now).await.unwrap();
        let c = Ctx { today, from: today, to: today };
        for (key, k) in [("due_plans", Kpi::Due), ("past_date_plans", Kpi::PastDatePlans), ("blocked", Kpi::Blocked)] {
            let listed = super::super::residential::page(&txn, k, &c, &scope, "", 200, 0).await.unwrap().0;
            assert_eq!(metric(&daily, key).value, Some(listed as f64), "{key} equals its list");
        }
        assert_eq!(metric(&daily, "due_orders").value, None, "no native work yet: No data, not 0");
        assert_eq!(metric(&daily, "open_findings").value, None, "monitoring isn't set up: No data, not 0");
        assert_eq!(metric(&daily, "assigned_orders").display(), "No data");
        assert!(daily.snapshot_exported_at.is_some() || metric(&daily, "snapshot_age_days").value.is_none());
        let weekly = build(&txn, &scope, ReportKind::Weekly, today, now).await.unwrap();
        assert_eq!(metric(&weekly, "coverage").value, None, "no zone has a check: No data");
        assert_eq!(metric(&weekly, "submitted_orders").value, None);
        let monthly = build(&txn, &scope, ReportKind::Monthly, today, now).await.unwrap();
        assert_eq!(metric(&monthly, "on_time").value, None, "no eligible tasks: No data, not 0%");
        let review = super::super::residential::page(&txn, Kpi::DataQuality, &c, &scope, "", 200, 0).await.unwrap().0;
        assert_eq!(metric(&monthly, "open_review").value, Some(review as f64));
        assert!(review > 0 && metric(&monthly, "replacement_requests").value.is_some());
        let csv = daily.csv();
        assert!(csv.starts_with("Confidential: internal\r\nGenerated at,"));
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn the_on_time_rate_counts_only_verified_native_tasks_done_by_their_due_date() {
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = fixture(&db).await;
        let scope = Scope { areas: vec![], allowed: None };
        let (now, today) = (Utc::now(), manila_today(Utc::now()));
        let z: Uuid = txn.query_one(st("SELECT id FROM res_zones WHERE source_id = 'z1'", vec![])).await.unwrap().unwrap().try_get("", "id").unwrap();
        let due = today - Duration::days(1);
        // One verified order with a task done on time and one done late; one unverified order with a task done on time.
        for (verified, tasks) in [(true, [(0, "done"), (2, "done")]), (false, [(0, "done"), (0, "pending")])] {
            let o: Uuid = txn
                .query_one(st(
                    &format!("INSERT INTO res_work_orders (origin, lifecycle, zone_id, scheduled_date, verified_at) VALUES ('native', 'Submitted', $1, DATE '{due}', {}) RETURNING id", if verified { "now()" } else { "NULL" }),
                    vec![z.into()],
                ))
                .await
                .unwrap()
                .unwrap()
                .try_get("", "id")
                .unwrap();
            for (i, (late_days, status)) in tasks.iter().enumerate() {
                let done_at = shared::residential_work::manila_midnight(due) + Duration::hours(12) + Duration::days(*late_days);
                txn.execute(st(
                    "INSERT INTO res_work_order_tasks (work_order_id, label, sort_order, status, origin, done_at) VALUES ($1, 'T', $2, $3, 'native', $4)",
                    vec![o.into(), (i as i32).into(), (*status).into(), (*status == "done").then_some(done_at).into()],
                ))
                .await
                .unwrap();
            }
        }
        let monthly = build(&txn, &scope, ReportKind::Monthly, due, now).await.unwrap();
        let m = metric(&monthly, "on_time");
        assert_eq!(m.value, Some(1.0 / 4.0), "1 verified on-time task of 4 that came due; imported history is not counted");
        assert_eq!(m.display(), "25%");
        txn.rollback().await.unwrap();
    }
}

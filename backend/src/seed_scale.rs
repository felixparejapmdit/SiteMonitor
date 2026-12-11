//! `backend seed-scale`: synthetic maintenance records at Service 5 scale, to
//! measure the maintenance lists, the dashboard and the alert sweep (R-12).
//!
//! Scratch databases only: it refuses unless the database name ends in `_e2e`,
//! and production refuses the command before connecting. It builds on the
//! sample estate, so run it after `backend reset-sample` and
//! `POST /api/settings/sample-data` (zones, equipment and workforce), once.
//! Every name in it is synthetic.
//!
//! The ratios (Service 5: 2,523 work orders, 7,571 preventive tasks, 916
//! equipment records, 346 planned candidates; the sample estate gives the
//! zones and the people):
//! - equipment topped up to 916 live records, each with a maintenance profile,
//!   12 monthly readings (1 in 30 outside limits, half of those retested) and
//!   4 quarterly service records;
//! - 346 preventive plans (every 7, 14, 30 or 90 days, for a year and the
//!   coming month), trimmed to the newest 7,571 tasks: past ones done or 2%
//!   missed, the rest due;
//! - one daily SM-F01 round per live zone for 365 days, each with its numbered
//!   form: today's out, 1% never returned, the rest encoded with 18 answers;
//! - 3,154 concerns (1.25 per work order): two in three found on that day's
//!   round (a defect answer), the rest SM-F02 slips;
//! - 2,523 work orders, one for each of four concerns in five, with the lead
//!   and one more assignee, two work logs, a verification, materials on every
//!   third and their events: the newest 76 open, every 50th older one
//!   cancelled, the rest closed. Of the 631 concerns without one, the newest 60
//!   are open and the rest closed or cancelled by a disposition.

use anyhow::{bail, ensure};
use chrono::{Local, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use shared::maintenance::{item_key, ChecklistTemplate, TemplateItem, TemplateStatus, SM_F01_PROPOSED};
use uuid::Uuid;

use crate::routes::maint::{count, insert, row, st};

pub const WORK_ORDERS: i64 = 2523;
pub const PM_TASKS: i64 = 7571;
pub const EQUIPMENT: i64 = 916;
pub const CONCERNS: i64 = 3154;

/// The `_e2e` rule of the Playwright guard and the database unit tests.
pub fn scratch(database: &str) -> bool {
    database.ends_with("_e2e")
}

pub async fn run(db: &DatabaseConnection) -> anyhow::Result<String> {
    let name = db.query_one(st("SELECT current_database()::text AS n", vec![])).await?.map(|r| r.try_get::<String>("", "n")).transpose()?.unwrap_or_default();
    ensure!(scratch(&name), "refused: seed-scale writes synthetic records only into a scratch database whose name ends in _e2e");
    if count(db, "SELECT count(*) AS n FROM maint_work_orders", vec![]).await? > 0 {
        bail!("this database already has work orders: run `backend reset-sample` and load the sample data first");
    }
    let areas = crate::services::all_areas(db).await?;
    let live: Vec<Uuid> = areas.iter().filter(|a| crate::services::workforce_zones::active(&areas, a.id)).map(|a| a.id).collect();
    let workers: Vec<Uuid> = db
        .query_all(st("SELECT id FROM workers WHERE NOT archived ORDER BY name, id", vec![]))
        .await?
        .iter()
        .filter_map(|r| r.try_get("", "id").ok())
        .collect();
    ensure!(!live.is_empty() && workers.len() >= 3, "load the sample data first (POST /api/settings/sample-data): it needs live zones and at least three workers");
    let admin = crate::services::system_user(db).await?;
    let template = published_template(db, admin).await?;

    let list = |ids: &[Uuid]| format!("{{{}}}", ids.iter().map(Uuid::to_string).collect::<Vec<_>>().join(","));
    let items = format!("{{{}}}", template.items.iter().map(|i| format!("\"{}\"", i.key.replace(['"', '\'', '\\'], ""))).collect::<Vec<_>>().join(","));
    let sql = SQL
        .replace("@TODAY@", &Local::now().date_naive().to_string())
        .replace("@ADMIN@", &admin.to_string())
        .replace("@TEMPLATE@", &template.id.to_string())
        .replace("@AREAS@", &list(&live))
        .replace("@WORKERS@", &list(&workers))
        .replace("@ITEMS@", &items);
    let txn = db.begin().await?;
    txn.execute_unprepared(&sql).await?;
    let got = [
        ("work orders", count(&txn, "SELECT count(*) AS n FROM maint_work_orders", vec![]).await?, WORK_ORDERS),
        ("preventive tasks", count(&txn, "SELECT count(*) AS n FROM maint_pm_occurrences", vec![]).await?, PM_TASKS),
        ("live equipment", count(&txn, "SELECT count(*) AS n FROM assets WHERE NOT is_retired", vec![]).await?, EQUIPMENT),
        ("concerns", count(&txn, "SELECT count(*) AS n FROM maint_concern_details", vec![]).await?, CONCERNS),
    ];
    for (what, n, want) in got {
        ensure!(n == want, "seed-scale made {n} {what}, expected {want}; nothing was saved");
    }
    txn.commit().await?;
    let mut out = vec![format!("seeded in {name}:")];
    for t in ["maint_work_orders", "maint_work_assignees", "maint_work_logs", "maint_pm_plans", "maint_pm_occurrences", "maint_asset_profiles", "maint_readings", "maint_service_records",
        "maint_occurrences", "maint_forms", "maint_inspections", "maint_inspection_answers", "maint_concern_details"]
    {
        out.push(format!("  {t}: {}", count(db, &format!("SELECT count(*) AS n FROM {t}"), vec![]).await?));
    }
    out.push(format!("  assets (live): {}", count(db, "SELECT count(*) AS n FROM assets WHERE NOT is_retired", vec![]).await?));
    db.execute_unprepared("ANALYZE").await?;
    Ok(out.join("\n"))
}

/// The SM-F01 daily checklist, published (the rounds need a published version).
async fn published_template(db: &DatabaseConnection, admin: Uuid) -> anyhow::Result<ChecklistTemplate> {
    if let Some(mut t) = row::<ChecklistTemplate>(db, "SELECT to_jsonb(x) AS j FROM maint_templates x WHERE slug = 'sm-f01-daily' ORDER BY version DESC LIMIT 1", vec![]).await? {
        if t.status != TemplateStatus::Published {
            db.execute(st("UPDATE maint_templates SET status = 'Published', published_at = now(), published_by = $2 WHERE id = $1", vec![t.id.into(), admin.into()])).await?;
            t.status = TemplateStatus::Published;
        }
        return Ok(t);
    }
    let t = ChecklistTemplate {
        id: Uuid::new_v4(),
        slug: "sm-f01-daily".into(),
        form_code: "SM-F01".into(),
        name: "Daily Sub-Zone Inspection".into(),
        version: 1,
        status: TemplateStatus::Published,
        items: SM_F01_PROPOSED.iter().map(|l| TemplateItem { key: item_key(l), label: l.to_string(), technical_only: false }).collect(),
        created_at: Utc::now(),
        created_by: Some(admin),
        published_at: Some(Utc::now()),
        published_by: Some(admin),
    };
    insert(db, "maint_templates", &t).await?;
    Ok(t)
}

/// One script in one transaction; temporary tables carry the numbering.
const SQL: &str = r#"
CREATE TEMP TABLE s_ctx ON COMMIT DROP AS
SELECT DATE '@TODAY@' AS today, '@ADMIN@'::uuid AS admin, '@TEMPLATE@'::uuid AS template,
       '@AREAS@'::uuid[] AS areas, '@WORKERS@'::uuid[] AS workers, '@ITEMS@'::text[] AS items;
CREATE TEMP TABLE s_areas ON COMMIT DROP AS
SELECT u.id, u.i::int AS i FROM s_ctx c, unnest(c.areas) WITH ORDINALITY AS u(id, i);

-- Equipment: topped up to 916 live records, each with a profile.
INSERT INTO assets (id, name, mobility, current_area_id, parent_asset_id, health, active_issue_report, impact_level, repair_eta, is_retired)
SELECT gen_random_uuid(), 'Synthetic equipment ' || lpad(g::text, 4, '0'), (ARRAY['FixedInfrastructure', 'MobileMachinery', 'ModularComponent'])[1 + g % 3],
       c.areas[1 + g % cardinality(c.areas)], NULL, CASE WHEN g % 40 = 0 THEN 'NeedsMaintenance' ELSE 'Operational' END, NULL, 'NoImpact', NULL, FALSE
FROM s_ctx c, generate_series(1, GREATEST(0, 916 - (SELECT count(*)::int FROM assets WHERE NOT is_retired))) g;
CREATE TEMP TABLE s_assets ON COMMIT DROP AS
SELECT x.id, x.current_area_id AS area, x.n, (ARRAY['Pool', 'Elevator', 'Ups', 'Genset', 'WaterPurification', 'Other'])[1 + x.n % 6] AS kind
FROM (SELECT a.id, a.current_area_id, (row_number() OVER (ORDER BY a.name, a.id))::int AS n FROM assets a WHERE NOT a.is_retired) x;
INSERT INTO maint_asset_profiles (asset_id, kind, indoor, model, serial_no, contractor, certificate_no, certificate_expiry, next_service_due, out_of_service, out_of_service_reason, notes, version)
SELECT a.id, a.kind, a.n % 2 = 0, 'Synthetic model ' || (a.n % 17), 'SN-SYN-' || lpad(a.n::text, 5, '0'), 'Synthetic Services Co.',
       CASE WHEN a.kind = 'Elevator' THEN 'CERT-SYN-' || lpad(a.n::text, 5, '0') ELSE '' END,
       CASE WHEN a.kind = 'Elevator' THEN c.today + (a.n * 13 % 730) - 30 END,
       c.today + (a.n * 7 % 380) - 15, a.n % 97 = 0, CASE WHEN a.n % 97 = 0 THEN 'Synthetic: waiting for parts' ELSE '' END, '', 0
FROM s_assets a, s_ctx c
ON CONFLICT (asset_id) DO NOTHING;
INSERT INTO maint_reading_limits (id, asset_id, parameter, unit, min, max, version, approved_by_name, approved_at, recorded_by)
SELECT gen_random_uuid(), a.id, l.parameter, l.unit, l.lo, l.hi, 1, 'Synthetic licensed operator', (c.today - 400)::timestamptz, c.admin
FROM s_assets a CROSS JOIN s_ctx c
JOIN (VALUES ('Pool', 'pH', '', 7.2::float8, 7.8::float8), ('Pool', 'Free chlorine', 'ppm', 1, 3), ('WaterPurification', 'TDS', 'ppm', NULL, 500),
             ('Genset', 'Oil pressure', 'psi', 30, NULL), ('Ups', 'Battery voltage', 'V', 48, 56)) AS l(kind, parameter, unit, lo, hi) ON l.kind = a.kind;

-- Twelve monthly readings each; 1 in 30 outside limits, every second of those retested.
CREATE TEMP TABLE s_readings ON COMMIT DROP AS
SELECT gen_random_uuid() AS id, r.asset_id, r.n, r.taken_at, r.bad, r.limited, r.good, CASE WHEN r.bad THEN r.worse ELSE r.good END AS vals, CASE WHEN r.bad THEN r.oob ELSE '[]'::jsonb END AS oob
FROM (SELECT a.id AS asset_id, a.n, a.kind IN ('Pool', 'WaterPurification', 'Genset', 'Ups') AS limited,
             ((c.today - 1 - (11 - k) * 30) + time '09:00')::timestamptz AS taken_at,
             a.kind IN ('Pool', 'WaterPurification', 'Genset', 'Ups') AND (a.n + k) % 30 = 0 AS bad,
             CASE a.kind WHEN 'Pool' THEN '{"pH": 7.5, "Free chlorine": 2.0}'::jsonb WHEN 'WaterPurification' THEN '{"TDS": 320}'::jsonb
                         WHEN 'Genset' THEN '{"Oil pressure": 45}'::jsonb WHEN 'Ups' THEN '{"Battery voltage": 52.5}'::jsonb
                         ELSE jsonb_build_object('Runtime hours', 100 * (k + 1)) END AS good,
             CASE a.kind WHEN 'Pool' THEN '{"pH": 8.4, "Free chlorine": 2.0}'::jsonb WHEN 'WaterPurification' THEN '{"TDS": 640}'::jsonb
                         WHEN 'Genset' THEN '{"Oil pressure": 18}'::jsonb ELSE '{"Battery voltage": 44.0}'::jsonb END AS worse,
             CASE a.kind WHEN 'Pool' THEN '["pH"]'::jsonb WHEN 'WaterPurification' THEN '["TDS"]'::jsonb
                         WHEN 'Genset' THEN '["Oil pressure"]'::jsonb ELSE '["Battery voltage"]'::jsonb END AS oob
      FROM s_assets a, s_ctx c, generate_series(0, 11) k) r;
INSERT INTO maint_readings (id, asset_id, taken_at, operator_name, operator_worker_id, form_serial, "values", observations, chemical_additions, retest_of, out_of_limit, limits_version, recorded_by, recorded_at)
SELECT r.id, r.asset_id, r.taken_at, 'Synthetic operator', NULL, '', r.vals, '', '', NULL, r.oob, CASE WHEN r.limited THEN 1 ELSE 0 END, c.admin, r.taken_at
FROM s_readings r, s_ctx c;
INSERT INTO maint_readings (id, asset_id, taken_at, operator_name, operator_worker_id, form_serial, "values", observations, chemical_additions, retest_of, out_of_limit, limits_version, recorded_by, recorded_at)
SELECT gen_random_uuid(), r.asset_id, r.taken_at + interval '2 hours', 'Synthetic operator', NULL, '', r.good, '', '', r.id, '[]'::jsonb, 1, c.admin, r.taken_at + interval '2 hours'
FROM s_readings r, s_ctx c WHERE r.bad AND r.n % 2 = 0;
INSERT INTO maint_service_records (id, asset_id, kind, on_date, provider, description, certificate_no, certificate_expiry, next_service_due, authorized_by_name, recorded_by, recorded_at)
SELECT gen_random_uuid(), a.id, CASE WHEN a.kind = 'Elevator' AND k = 0 THEN 'Inspection' ELSE 'Service' END, c.today - 1 - (a.n % 90) - k * 91,
       'Synthetic Services Co.', 'Synthetic quarterly service', '', NULL, NULL, 'Synthetic supervisor', c.admin, ((c.today - 1 - (a.n % 90) - k * 91) + time '15:00')::timestamptz
FROM s_assets a, s_ctx c, generate_series(0, 3) k;

-- Preventive plans and their tasks, trimmed to the newest 7,571.
CREATE TEMP TABLE s_plans ON COMMIT DROP AS
SELECT gen_random_uuid() AS id, g AS n, a.id AS asset_id, a.area AS area_id, (ARRAY[7, 14, 30, 90])[1 + g % 4] AS every_days,
       (ARRAY[1, 3, 7, 14])[1 + g % 4] AS window_days, c.today - 365 + g % 7 AS starts_on
FROM s_ctx c, generate_series(1, 346) g JOIN s_assets a ON a.n = 1 + (g * 2) % (SELECT count(*)::int FROM s_assets);
INSERT INTO maint_pm_plans (id, title, area_id, asset_id, every_days, window_days, qualified_role, instructions, disruptive, starts_on, ended_on, approved_by, created_by, created_at)
SELECT p.id, 'Synthetic preventive task ' || lpad(p.n::text, 3, '0'), p.area_id, p.asset_id, p.every_days, p.window_days, '', 'Synthetic instructions', p.n % 10 = 0,
       p.starts_on, NULL, c.admin, c.admin, p.starts_on::timestamptz
FROM s_plans p, s_ctx c;
CREATE TEMP TABLE s_pm ON COMMIT DROP AS
SELECT p.id AS plan_id, p.n, k, p.starts_on + k * p.every_days AS due_on, p.window_days
FROM s_plans p, s_ctx c, generate_series(0, 400) k WHERE p.starts_on + k * p.every_days <= c.today + 30;
DELETE FROM s_pm WHERE (plan_id, k) IN (SELECT plan_id, k FROM s_pm ORDER BY due_on, plan_id, k LIMIT GREATEST(0, (SELECT count(*) FROM s_pm) - 7571));
INSERT INTO maint_pm_occurrences (id, plan_id, occurrence_key, due_on, window_end, status, quiet_day_conflict, done_at, done_by_worker_id, notes, recorded_by, tasks, exceptions, verified_by_name)
SELECT gen_random_uuid(), o.plan_id, o.plan_id::text || ':' || o.due_on::text, o.due_on, o.due_on + o.window_days, s.status, FALSE,
       CASE WHEN s.status = 'Done' THEN ((o.due_on + o.window_days / 2) + time '10:00')::timestamptz END,
       CASE WHEN s.status = 'Done' THEN c.workers[1 + (o.n + o.k) % cardinality(c.workers)] END, '', CASE WHEN s.status = 'Done' THEN c.admin END,
       CASE WHEN s.status = 'Done' THEN 'Synthetic checklist completed' ELSE '' END, '', CASE WHEN s.status = 'Done' THEN 'Synthetic supervisor' ELSE '' END
FROM s_pm o CROSS JOIN s_ctx c
CROSS JOIN LATERAL (SELECT CASE WHEN o.due_on + o.window_days >= c.today THEN 'Due' WHEN (o.n + o.k) % 50 = 0 THEN 'Missed' ELSE 'Done' END AS status) s;

-- A monitor and a daily SM-F01 round per live zone, for 365 days.
INSERT INTO maint_monitor_assignments (id, worker_id, area_id, role, effective_from, effective_to, coverage, notes, ended_reason, approved_by, created_by, created_at)
SELECT gen_random_uuid(), c.workers[1 + a.i % cardinality(c.workers)], a.id, 'ZoneMonitor', c.today - 400, NULL, '', 'Synthetic', '', c.admin, c.admin, now()
FROM s_areas a, s_ctx c;
CREATE TEMP TABLE s_sched ON COMMIT DROP AS
SELECT gen_random_uuid() AS id, a.id AS area_id, a.i, c.workers[1 + a.i % cardinality(c.workers)] AS worker FROM s_areas a, s_ctx c;
INSERT INTO maint_schedules (id, template_slug, area_id, frequency, weekday, due_time, assignee_worker_id, starts_on, ended_on, notes, created_by, created_at)
SELECT s.id, 'sm-f01-daily', s.area_id, 'Daily', NULL, '09:00', s.worker, c.today - 364, NULL, 'Synthetic', c.admin, now() FROM s_sched s, s_ctx c;
CREATE TEMP TABLE s_rounds ON COMMIT DROP AS
SELECT gen_random_uuid() AS id, gen_random_uuid() AS form_id, gen_random_uuid() AS inspection_id, s.id AS schedule_id, s.area_id, s.i, s.worker,
       c.today - k AS due_on, k AS age, CASE WHEN k = 0 THEN 'Issued' WHEN (s.i + k) % 100 = 0 THEN 'Missing' ELSE 'Encoded' END AS status
FROM s_sched s, s_ctx c, generate_series(0, 364) k;
INSERT INTO maint_occurrences (id, schedule_id, occurrence_key, area_id, template_id, due_on, due_time, assignee_worker_id, status, reason, created_at)
SELECT r.id, r.schedule_id, r.schedule_id::text || ':' || r.due_on::text, r.area_id, c.template, r.due_on, '09:00', r.worker, r.status, '', (r.due_on - 1)::timestamptz
FROM s_rounds r, s_ctx c;
CREATE TEMP TABLE s_forms ON COMMIT DROP AS
SELECT r.form_id, r.id, r.area_id, r.worker, r.due_on, r.status, ((r.due_on - 1) + time '16:00')::timestamptz AS issued_at, extract(year FROM r.due_on - 1)::int AS yr,
       (row_number() OVER (PARTITION BY extract(year FROM r.due_on - 1) ORDER BY r.due_on, r.i))::int AS seq
FROM s_rounds r;
INSERT INTO maint_forms (id, serial, form_code, template_id, occurrence_id, area_id, assignee_worker_id, due_on, status, issued_at, issued_by, returned_at, received_by, reason, print_count, last_printed_at)
SELECT f.form_id, 'SM-F01-' || f.yr || '-' || lpad((f.seq + COALESCE(m.last, 0))::text, 6, '0'), 'SM-F01', c.template, f.id, f.area_id, f.worker, f.due_on, f.status, f.issued_at, c.admin,
       CASE WHEN f.status = 'Encoded' THEN (f.due_on + time '12:00')::timestamptz END, CASE WHEN f.status = 'Encoded' THEN 'Synthetic office clerk' ELSE '' END,
       CASE WHEN f.status = 'Missing' THEN 'Synthetic: not returned' ELSE '' END, 1, f.issued_at
FROM s_forms f CROSS JOIN s_ctx c LEFT JOIN maint_serials m ON m.scope = 'SM-F01-' || f.yr;
INSERT INTO maint_serials (scope, last) SELECT 'SM-F01-' || yr, max(seq) FROM s_forms GROUP BY yr
ON CONFLICT (scope) DO UPDATE SET last = maint_serials.last + excluded.last;
INSERT INTO maint_inspections (id, form_id, occurrence_id, area_id, template_id, revision, supersedes, status, inspector_worker_id, inspector_name, reviewer_name, started_at, ended_at,
                               received_at, late, encoded_by, encoded_at, submitted_at, reviewed_by, reviewed_at, correction_reason, version, encoders)
SELECT r.inspection_id, r.form_id, r.id, r.area_id, c.template, 1, NULL, CASE WHEN r.age <= 2 THEN 'Submitted' ELSE 'Accepted' END, r.worker, 'Synthetic inspector',
       CASE WHEN r.age <= 2 THEN '' ELSE 'Synthetic reviewer' END, (r.due_on + time '09:00')::timestamptz, (r.due_on + time '09:30')::timestamptz,
       (r.due_on + time '12:00')::timestamptz, FALSE, c.admin, (r.due_on + time '14:00')::timestamptz, (r.due_on + time '14:00')::timestamptz,
       NULL, CASE WHEN r.age > 2 THEN (r.due_on + time '16:00')::timestamptz END, '', 0, jsonb_build_array(c.admin)
FROM s_rounds r, s_ctx c WHERE r.status = 'Encoded';

-- Concerns: two in three found on that day's round in the zone, the rest SM-F02 slips.
CREATE TEMP TABLE s_concerns ON COMMIT DROP AS
SELECT q.id, q.n, q.area_id, q.day, q.priority, ((q.day + time '14:00')::timestamptz + (q.n % 60) * interval '1 minute') AS created_at,
       r.inspection_id AS source_inspection, NULL::uuid AS asset_id
FROM (SELECT gen_random_uuid() AS id, n, c.areas[1 + n % cardinality(c.areas)] AS area_id, c.today - 365 + (n - 1) * 365 / 3154 AS day,
             CASE WHEN n % 97 = 0 THEN 'P1' ELSE (ARRAY['P3', 'P2', 'P3', 'P4', 'P3', 'P4', 'P3', 'P2', 'P4', 'P3'])[1 + n % 10] END AS priority
      FROM s_ctx c, generate_series(1, 3154) n) q
LEFT JOIN s_rounds r ON q.n % 3 <> 0 AND r.area_id = q.area_id AND r.due_on = q.day AND r.status = 'Encoded';
UPDATE s_concerns q SET asset_id = (SELECT a.id FROM s_assets a WHERE a.area = q.area_id ORDER BY a.n OFFSET q.n % 30 LIMIT 1) WHERE q.n % 4 = 0;
-- One work order for each of four concerns in five; the newest 76 open, every 50th older one cancelled.
CREATE TEMP TABLE s_orders ON COMMIT DROP AS
SELECT o.*, extract(year FROM o.day)::int AS yr, (row_number() OVER (PARTITION BY extract(year FROM o.day) ORDER BY o.w))::int AS seq
FROM (SELECT gen_random_uuid() AS id, q.id AS issue_id, q.n, q.area_id, q.asset_id, q.priority, q.day, q.w,
             CASE WHEN q.w > 2447 THEN (ARRAY['AwaitingAssessment', 'Assigned', 'InProgress', 'AwaitingMaterials', 'AwaitingApproval', 'AwaitingContractor', 'Mitigated',
                                              'AwaitingVerification', 'FailedVerification'])[1 + q.w % 9]
                  WHEN q.w % 50 = 0 THEN 'Cancelled' ELSE 'Closed' END AS status,
             c.workers[1 + q.w % cardinality(c.workers)] AS lead, c.workers[1 + (q.w + 1) % cardinality(c.workers)] AS crew,
             c.workers[1 + (q.w + 2) % cardinality(c.workers)] AS verifier, q.created_at + interval '1 hour' AS created_at
      FROM (SELECT x.*, (row_number() OVER (ORDER BY x.n))::int AS w FROM s_concerns x WHERE x.n % 5 <> 1) q, s_ctx c) o;
INSERT INTO decision_alerts (id, work_item_id, area_id, urgency, category, title, issue_description, mitigation_action_taken, option_a_label, option_b_label, status,
                             created_at, resolved_at, photo_url, reported_by, office_note, domain, origin)
SELECT q.id, NULL, q.area_id, CASE q.priority WHEN 'P1' THEN 'Urgent' WHEN 'P2' THEN 'High' ELSE 'Standard' END,
       CASE WHEN q.asset_id IS NULL THEN 'RoutineUpdate' ELSE 'EquipmentBreakdown' END, 'Synthetic concern ' || lpad(q.n::text, 5, '0'),
       'Synthetic description for load testing', '', NULL, NULL, 'OfficeApproved', q.created_at, NULL, NULL, NULL, NULL, 'Maintenance', 'Paper'
FROM s_concerns q;
INSERT INTO maint_concern_details (issue_id, priority, category, location_detail, asset_id, reporter_worker_id, reporter_name, discovered_at, immediate_action, notified,
                                   notified_at, f02_serial, source_inspection_id, received_at, encoded_by, encoded_at, status, owner_worker_id, owner_department,
                                   target_date, closed_at, related_f01_serial, reviewer_name, disposition, disposition_reason, version)
SELECT q.id, q.priority, 'Synthetic', '', q.asset_id, NULL, 'Synthetic reporter', q.created_at - interval '3 hours', '', '', NULL,
       CASE WHEN q.source_inspection IS NULL THEN 'SM-F02-SYN-' || lpad(q.n::text, 5, '0') ELSE '' END, q.source_inspection, q.created_at - interval '1 hour',
       c.admin, q.created_at, s.status, CASE WHEN s.status <> 'Open' THEN COALESCE(o.lead, c.workers[1 + q.n % cardinality(c.workers)]) END, '',
       CASE WHEN s.status NOT IN ('Closed', 'Cancelled') THEN q.day + 7 END,
       CASE WHEN s.status IN ('Closed', 'Cancelled') THEN q.created_at + interval '1 day 2 hours' END, '', '', s.disposition,
       CASE WHEN s.disposition <> '' THEN 'Synthetic disposition' ELSE '' END, 0
FROM s_concerns q CROSS JOIN s_ctx c LEFT JOIN s_orders o ON o.issue_id = q.id
CROSS JOIN LATERAL (
    SELECT CASE WHEN o.id IS NULL THEN CASE WHEN q.n > 3154 - 300 THEN CASE WHEN q.n % 2 = 0 THEN 'Open' ELSE 'Assigned' END
                                            WHEN q.n % 3 = 0 THEN 'Cancelled' ELSE 'Closed' END
                WHEN o.status IN ('Closed', 'Cancelled') THEN 'Closed'
                WHEN o.status = 'AwaitingVerification' THEN 'AwaitingVerification'
                WHEN o.status IN ('InProgress', 'FailedVerification') THEN 'InProgress'
                WHEN o.status IN ('AwaitingMaterials', 'AwaitingApproval', 'AwaitingContractor') THEN 'AwaitingMaterials'
                WHEN o.status = 'Mitigated' THEN 'Mitigated' ELSE 'Assigned' END AS status,
           CASE WHEN o.id IS NULL AND q.n <= 3154 - 300 THEN CASE WHEN q.n % 3 = 0 THEN 'Duplicate' ELSE 'Resolved without a work order' END
                WHEN o.status = 'Cancelled' THEN 'No longer applicable' ELSE '' END AS disposition) s;
INSERT INTO maint_concern_events (id, issue_id, kind, detail, reason, actor, at)
SELECT gen_random_uuid(), q.id, 'created', jsonb_build_object('source', CASE WHEN q.source_inspection IS NULL THEN 'SM-F02 slip' ELSE 'SM-F01 defect' END, 'priority', q.priority),
       '', c.admin, q.created_at
FROM s_concerns q, s_ctx c;
INSERT INTO maint_inspection_answers (inspection_id, item_key, result, reason, observation, location_detail, asset_id, f02_ref, issue_id, new_priority)
SELECT r.inspection_id, it.key, CASE WHEN d.hit THEN 'Defect' ELSE 'Ok' END, '', CASE WHEN d.hit THEN 'Synthetic defect observation' ELSE '' END, '', NULL, '',
       CASE WHEN d.hit THEN q.id END, CASE WHEN d.hit THEN q.priority END
FROM s_rounds r CROSS JOIN s_ctx c CROSS JOIN LATERAL unnest(c.items) WITH ORDINALITY AS it(key, i)
LEFT JOIN s_concerns q ON q.source_inspection = r.inspection_id
CROSS JOIN LATERAL (SELECT q.id IS NOT NULL AND it.i = 1 + q.n % cardinality(c.items) AS hit) d
WHERE r.status = 'Encoded';

INSERT INTO maint_work_orders (id, wo_number, title, scope, priority, status, status_reason, area_id, asset_id, work_item_id, lead_worker_id, supervisor_name, contractor,
                               safety_notes, materials_estimate, target_date, warranty_until, created_by, created_at, completed_at, completed_by, closed_at, cancel_reason,
                               cancel_approved_by, reopen_count, version, completion_results)
SELECT o.id, 'WO-' || o.yr || '-' || lpad((o.seq + COALESCE(m.last, 0))::text, 6, '0'), 'Synthetic repair ' || lpad(o.w::text, 5, '0'), 'Synthetic scope', o.priority,
       o.status, '', o.area_id, o.asset_id, NULL, o.lead, 'Synthetic supervisor', '', '', '', o.day + 7, NULL, c.admin, o.created_at,
       CASE WHEN o.status IN ('Closed', 'AwaitingVerification', 'FailedVerification') THEN o.created_at + interval '6 hours' END,
       CASE WHEN o.status IN ('Closed', 'AwaitingVerification', 'FailedVerification') THEN c.admin END,
       CASE WHEN o.status = 'Closed' THEN o.created_at + interval '1 day' END, CASE WHEN o.status = 'Cancelled' THEN 'Synthetic: no longer needed' ELSE '' END,
       CASE WHEN o.status = 'Cancelled' THEN c.admin END, 0, 0, CASE WHEN o.status = 'Closed' THEN 'Synthetic: completed as planned' ELSE '' END
FROM s_orders o CROSS JOIN s_ctx c LEFT JOIN maint_serials m ON m.scope = 'WO-' || o.yr;
INSERT INTO maint_serials (scope, last) SELECT 'WO-' || yr, max(seq) FROM s_orders GROUP BY yr
ON CONFLICT (scope) DO UPDATE SET last = maint_serials.last + excluded.last;
INSERT INTO maint_work_order_issues (work_order_id, issue_id) SELECT o.id, o.issue_id FROM s_orders o;
INSERT INTO maint_work_assignees (work_order_id, worker_id) SELECT o.id, o.lead FROM s_orders o UNION SELECT o.id, o.crew FROM s_orders o;
INSERT INTO maint_work_logs (id, work_order_id, worker_id, task, started_at, ended_at, notes, recorded_by, recorded_at)
SELECT gen_random_uuid(), o.id, CASE WHEN k = 0 THEN o.lead ELSE o.crew END, 'Synthetic task', o.created_at + interval '1 hour' + k * interval '2 hours',
       o.created_at + interval '2 hours 30 minutes' + k * interval '2 hours', '', c.admin, o.created_at + interval '5 hours'
FROM s_orders o CROSS JOIN s_ctx c CROSS JOIN generate_series(0, 1) k
WHERE o.status NOT IN ('AwaitingAssessment', 'Assigned', 'Cancelled');
INSERT INTO maint_verifications (id, work_order_id, verifier_worker_id, criteria, tests, passed, remaining_defects, follow_up, recorded_by, recorded_at)
SELECT gen_random_uuid(), o.id, o.verifier, 'Synthetic criteria', 'Synthetic tests', o.status = 'Closed', CASE WHEN o.status = 'Closed' THEN '' ELSE 'Synthetic remaining defect' END,
       '', c.admin, o.created_at + interval '20 hours'
FROM s_orders o, s_ctx c WHERE o.status IN ('Closed', 'FailedVerification');
INSERT INTO maint_work_materials (id, work_order_id, item, quantity, unit, batch, recorded_by, recorded_at)
SELECT gen_random_uuid(), o.id, 'Synthetic material', 1 + o.w % 5, 'pcs', '', c.admin, o.created_at + interval '3 hours'
FROM s_orders o, s_ctx c WHERE o.w % 3 = 0 AND o.status <> 'Cancelled';
INSERT INTO maint_work_events (id, work_order_id, kind, detail, reason, actor, at)
SELECT gen_random_uuid(), o.id, 'created', jsonb_build_object('issue_ids', jsonb_build_array(o.issue_id)), '', c.admin, o.created_at FROM s_orders o, s_ctx c;
INSERT INTO maint_work_events (id, work_order_id, kind, detail, reason, actor, at)
SELECT gen_random_uuid(), o.id, 'status', jsonb_build_object('from', 'AwaitingAssessment', 'to', o.status), '', c.admin, o.created_at + interval '1 day'
FROM s_orders o, s_ctx c WHERE o.status IN ('Closed', 'Cancelled');
"#;

#[cfg(test)]
mod tests {
    #[test]
    fn only_scratch_databases() {
        assert!(super::scratch("sitemonitor_e2e"));
        assert!(!super::scratch("sitemonitor"));
        assert!(!super::scratch("sitemonitor_e2e_copy"));
    }
}

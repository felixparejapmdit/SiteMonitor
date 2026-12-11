# Phase 11 report: Residential work, monitoring, schedule and alerts

**Date:** 2026-12-07 (Asia/Singapore). **Status:** delivered in two parts:
- 11A: shared rules, backend, migration 31;
- 11B: pages and e2e.

Both were tested on the synthetic fixture (Verification below). Decisions D-70 to D-73 await owner confirmation. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 08, proceed to phase 09 to phase 12" authorizes this phase.
No production restart, deployment or production migration was performed.

## Result (11A: rules and backend)

- **Permissions (D-70).** Two new permissions, off by default:
  - `WorkResidential` ("Do Residential work");
  - `ManageResidentialAlerts` ("Handle Residential alerts").
  - Same grant rules as D-68. The total is 49.
- **Native work orders** sit beside the imported history in `res_work_orders`, with `origin` set to `native` or `import`.
  - **Lifecycle:** Draft → Planned → Assigned → InProgress → Submitted → Verified → Closed.
  - Blocked and Deferred need a reason, and go back to Planned.
  - QA rejection sends Submitted back to InProgress with a reason.
  - Verifying needs `ManageResidentialAlerts`, from someone other than the submitter.
  - Each transition is a pure, unit-tested function and writes an audit row. Updates carry a `version`; a stale one answers 409.
  - Work time (`actual_start`, `actual_end`) is kept apart from entry time and from who reported it.
  - Imported orders stay read-only history. The only exception is Verified: a person confirms the historical record.
  - A CHECK keeps the two kinds apart: imported rows have a source id and import status, native rows have a lifecycle.
- **Plans.**
  - Convert creates one native order. Converting again returns the same order, and the plan is kept.
  - Reconcile proposes matches (same zone and activity, within ±7 days, shared rooms or task labels) with a score and reasons. A person confirms or rejects each; nothing is linked automatically.
  - A converted plan, or one with a confirmed match, is no longer a past-date plan.
- **Monitoring (D-72).**
  - A catalogue of 14 suggested checks, marked as proposals with no ranges.
  - Check definitions per zone, room or equipment.
  - Observations of five kinds. Pass/fail needs a result, Numeric needs a value, and Not accessible or Not applicable need a reason. Database CHECKs enforce the same rules.
  - Logging an observation moves the next due date on. Not accessible doesn't count as coverage.
  - A failed check, or a reading outside an entered range, opens a finding (High by default). A finding stays open until it is verified.
  - No first due date, range or unit is invented.
- **Alerts** (`res_alerts`, apart from General Maintenance's `maint_alerts`).
  - Rules: Critical, PastScheduledDate, DueToday, InspectionAging (21/30 days unless the zone has its own thresholds), MonitoringMissed, StaleReminder, IncompleteChecklist.
  - The sweep runs every five minutes with the scheduler, and on demand. It is idempotent: an open alert is kept. A resolved or verified alert whose condition returns is reopened, and the reopening is counted.
  - Lifecycle: acknowledge, assign, resolve (a note is required), and verify, by someone other than the resolver.
  - History is append-only (`res_alert_events`, trigger).
  - Escalation targets and quiet hours (D-71) are shown on each alert. Delivery is the office dashboard only (O-11).
  - Resolving a stale imported reminder records who suppressed it. The import's own flag is untouched.
- **Overview (Phase 10).**
  - Critical (open Critical alerts) and Monitoring due (definitions due in the window or missed) are now counted, and each still opens its exact records.
  - A zone reads "Verified normal" only with current evidence on every active check, no open alert and no unverified finding (D-73).
- **Reports.** Daily, weekly (Monday to Sunday) and monthly (calendar month), as JSON or CSV.
  - The CSV starts with a "Confidential: internal" line and the generation time. A cell starting with `= + - @` gets a leading `'`.
  - A metric with no data is null ("No data").
  - Imported history never counts as on time.
- **Migration** `m20261222_000031_residential_work` (additive):
  - new columns on orders, tasks, plans and reminders;
  - seven new tables: `res_plan_matches`, `res_check_catalog`, `res_monitoring_definitions`, `res_monitoring_observations`, `res_findings`, `res_alerts` and `res_alert_events`.
  - `source_id` and `import_status` on orders and tasks become nullable, for native rows.
  - The new tables are in the package registry, migration 30 is restorable, and the new sealed columns are in `RES_SEALED`.

### Lead review changes before merging 11A

- The migration no longer calls application code to seed the catalogue: a migration stays frozen. The catalogue is seeded at first use.
- A new check no longer gets "today" as its first due date when none was entered (D-72).
- Spec 53 now expects all eight KPI cards to carry a count.

## Result (11B: pages)

- **Sub-navigation** at the top of every Residential page: Overview, Action Center, Work, Plans, Monitoring, Reports and Review. A link shows only to people who can open its page.
- **Action Center** (`/maintenance/residential/alerts`):
  - open alerts by severity, then deadline, then age, with lifecycle and zone filters;
  - Acknowledge, Assign, Resolve (a note is required) and Verify (hidden for the resolver), for `ManageResidentialAlerts` holders;
  - "Run sweep" shows the sweep's summary.
- **Work** (`/maintenance/residential/work` and `/work/:id`):
  - native and imported orders, with zone, lifecycle and origin filters; "New work order";
  - the checklist, and the next steps the shared transition rules allow, each with a reason where the rule needs one;
  - imported orders read "Imported, not verified"; Verify is their only action;
  - every change sends `version`; a stale one reads "Someone else changed this; reload to see their change".
- **Plans:** past-date plans first, labelled "Past date: review". Convert (a second click opens the same order). "Find matches" shows each candidate's score and reasons; Confirm and Reject need a reason.
- **Monitoring:**
  - definitions by zone, "Log observation" (the result kind decides the fields), and findings;
  - managers get "New check" (no first due date reads "Not scheduled") and a catalogue editor.
- **Reports:** Daily, Weekly and Monthly with a date picker. A metric with no data reads "No data". "Download CSV".
- **Zone page:** a Monitoring tab. The Work tab lists native orders, with "New work order" pre-filled.
- **Overview:** the Critical and Monitoring due cards carry counts. An Action Center panel shows the top 5 open alerts.
- **One read-only backend module**, `routes/maint/residential_orders.rs`:
  - routes: the work-order list and detail, activities, the roster and plans;
  - zone scope in SQL before any limit; a record outside scope answers 404;
  - the roster shows names only with `ManageResidential`, and otherwise "Technician 2".
- Spec 36 covers the new routes. Spec 54 is new.

### Lead review changes before merging 11B

- Spec 54 had a line break inside a string literal, so the file didn't compile. Fixed.
- After Phase 12A merged, spec 54 records a guard's approval before work starts (D-74). It also sets the design for the account that opens the page, because each person has their own design.

## Affected files

| File | Change |
|---|---|
| `backend/src/migrations/m20261222_000031_residential_work.rs`, `migrations/mod.rs` | New migration 31 and its tests |
| `backend/src/routes/maint/residential_work.rs` | New: native work orders, transitions, plans, reconcile |
| `backend/src/routes/maint/residential_watch.rs` | New: checks, observations, findings, alerts |
| `backend/src/routes/maint/residential_reports.rs` | New: daily, weekly and monthly reports, JSON and CSV |
| `backend/src/routes/maint/residential_orders.rs` | New (11B): work-order reads, activities, roster, plans |
| `backend/src/routes/maint/residential.rs`, `routes/maint/mod.rs` | Critical and Monitoring due counts, Verified normal; route registration |
| `backend/src/services/residential_alerts.rs`, `services/mod.rs`, `services/scheduler.rs` | New: the alert sweep, run every five minutes |
| `backend/src/services/residential_import.rs`, `seed.rs` | Imported rows marked `origin = 'import'`; sample data |
| `backend/src/services/vault.rs`, `package.rs`, `backend/src/tables.rs` | Sealed columns, package registry, migration 30 restorable |
| `shared/src/residential_work.rs` | New: DTOs and pure rules (lifecycle, matching, observations, alerts, timing) |
| `shared/src/access.rs`, `lib.rs`, `residential.rs` | Two permissions (49 in all); zone status |
| `frontend/src/views/maint/residential_work.rs`, `residential_plans.rs`, `residential_watch.rs` | New (11B): the pages |
| `frontend/src/views/maint/residential.rs`, `views/maint/mod.rs`, `frontend/src/main.rs`, `frontend/src/api.rs` | Overview counts and Action Center panel, zone tabs, routes, `api::patch` |
| `e2e/tests/54-residential-work.spec.ts` | New (11B) |
| `e2e/tests/36-design-system.spec.ts`, `42-role-matrix.spec.ts`, `53-residential.spec.ts` | New routes in both designs; the permission matrix; eight counted KPI cards |
| `README.md`, `reports/ROUTE_INVENTORY.md` | 49 permissions; the regenerated route inventory |

## Verification

- **Unit tests** (database tests on the scratch `sitemonitor_e2e`), all passing with no warnings, with or without tests compiled:
  - after 11A: backend 170, shared 64, frontend 36;
  - after 11B: backend 173, shared 64, frontend 36;
  - after 12A, which runs all Phase 11 tests too: backend 190, shared 73, frontend 36.
- **End to end**, on isolated scratch data (port 8738, `sitemonitor_e2e`):
  - 11A: spec 53 passed 8 of 8 after the KPI-count change (`data/e2e/run-p11a-53.log`). Specs 36 and 42 passed.
  - 11B's own run stopped before any test: spec 54 didn't compile (`run-p11b-focused.log`).
  - Spec 54's first real run was on the merged 12A build. Specs 53, 36 and 42 passed in full there (`run-p12a-focused.log`). Spec 54 then needed corrections to the test only, none to the app:
    1. an access approval must name its guard (a Phase 12 rule);
    2. the design is set for the account that opens the page;
    3. the stale-version test waits for the page to load, and silences live updates, which otherwise reload the page at once;
    4. a move a finding's lifecycle doesn't allow answers 409 (a conflict with its state), not 400;
    5. "No data" is checked on the monthly on-time rate, because a count reads a real 0 once its feature has data;
    6. fixed dates became dates relative to today.
  - Final: spec 54 passed 11 of 11 (`data/e2e/run-p12a-54-pass.log`).
- The full suite passed 406 of 406 at Phase 12's close (`data/e2e/run-p12-close-full.log`; see `PHASE_12_REPORT.md`).

## Rollback and compatibility

- **Code checkpoint:** `data/backups/close-phase1112-20261207-0426/`, shared with Phase 12 and taken at its close (SHA256SUMS verified).
- **Migration 31** is additive. Its `down` deletes native work orders with their tasks and rooms, drops the seven new tables and the new columns, and makes `source_id` and `import_status` NOT NULL again. Native work recorded after the upgrade is lost on rollback, so take a package before rolling back. Imported history is untouched.
- Older packages restore: migration 30 is in `RESTORABLE_OLDER`, and the new tables start empty.
- A stored grant of an unknown permission is ignored by older code, as with earlier permissions.

## Open questions for the owner

- O-40: may the person who submitted work send it back (QA rejection), or only someone else? Today anyone with `WorkResidential` may.
- O-11: escalation delivery outside the office dashboard.
- D-70 to D-73.

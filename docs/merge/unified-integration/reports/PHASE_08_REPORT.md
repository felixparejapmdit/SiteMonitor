# Phase 08 report: General Maintenance classification

**Date:** 2026-12-06 (Asia/Singapore). **Status:** implementation delivered and
verified on isolated scratch data (Fix round, Results). Decisions D-52 to D-60
await owner confirmation. Changes are in the working tree.
The user's instruction to complete Phases 06, 07 and 08 authorizes this phase.
No production restart, deployment or production migration was performed.

## Result

- The existing paper workflow remains General Maintenance at its old URLs.
  `MaintenanceCategory` types General and Residential separately. The General
  API rejects a Residential category request (403) or an invalid category (400).
  Residential records/pages/imports remain Phase 09 onward.
- Additive migration `m20261220_000029_general_maintenance` creates
  `maintenance_classifications`, plus nullable turnover `area_id` and
  `incoming_user_id`. Existing native roots and recurring maintenance projects
  are General; ambiguous legacy Maintenance repairs enter office review.
  The Office Admin records an explicit General decision and reason. No record
  is automatically guessed Residential. The database also refuses a crafted
  package that tries to label a native General record Residential.
- Native record creation registers General alongside the existing write.
  Startup, sample creation, restore and workspace classification reconcile
  mappings idempotently. Join/history rows inherit their root. The table is in
  the central package/reset registry; older packages rebuild missing mappings.
- Turnovers are zone-scoped before the list cap. Zone-limited staff must choose
  a zone; estate-wide and legacy unscoped turnover text remains office-only.
  New records identify an eligible incoming account, resolved server-side.
  Only that account may acknowledge, never the writer. Legacy names require
  an Office Admin designation with reason before acknowledgement.
- The minimal incoming-account picker returns only eligible account IDs and
  names. It exposes no phones, assigned-zone lists, worker or pay details.
- P1 acknowledgement requires ManageIssues, or ManageIncidents for incident /
  vacant-duty alerts. Manual estate-wide sweeps and report snapshots require
  ViewMaintenance and an office-wide role, matching the reports screen.
- Inspection automation uses the same idempotent generator as the existing
  Generate action, at startup and before the five-minute alert sweep. Existing
  rounds, exceptions, inspectors and checklist versions are never rewritten.
  Unpublished checklists and archived zones produce no new inspections.
- Existing batched list reads, SQL zone filters and closed-concern pagination
  from Phase 03 are retained.

## Paper forms and legacy mapping

See [GENERAL_MAINTENANCE_FORMS_AUDIT.md](GENERAL_MAINTENANCE_FORMS_AUDIT.md)
for actual SM-F01–F12 fields/print/serial coverage and explicit remaining gaps.
In particular, only F01 has the full controlled issuance lifecycle; F02 has
no dedicated blank print; F08 has no structured pool-restriction approval;
F10/F11 do not have the proposed immutable checklist versions. This phase
audits these gaps rather than claiming them implemented.

Existing routine projects and equipment health remain their original records;
General maintenance work can explicitly link a project/equipment record.
Monitor responsibility does not expand the account's zone permissions.

## Verification

New meaningful checks:

- `classification_is_additive_idempotent_and_does_not_guess_repairs`: real
  scratch PostgreSQL, transaction rollback, known General vs pending repair,
  preserved explicit decision and a database denial of Residential tampering.
- `scheduled_rounds_catch_up_once_and_keep_existing_exceptions`: real scratch
  PostgreSQL, missing rounds once, published versions, archived-zone exclusion,
  unpublished template exclusion and preservation of an existing exception.
- `e2e/tests/50-general-maintenance.spec.ts`: old/General URL equivalence,
  category isolation, review decisions, scoped turnovers and named identity,
  unauthorized P1 actions, report/sweep permission matching.
- Existing spec 29 fixture now names Ana's account and zone instead of allowing
  any person other than the writer to acknowledge a free-text incoming name.

Integrated command results are recorded by the lead after the shared build
and focused regression run; no passing result is inferred from test existence.

## Rollback and compatibility

Migration 29 is additive: original paper records and serials are unchanged.
Before rollback, export the package and retain the pre-change code checkpoint.
An older binary ignores the new classification table/nullable columns. A
forward correction is preferred; removing migration 29 drops only category
decisions and the new incoming-account/zone metadata, losing those decisions.
Do not drop the table/columns or remove a migration record on a live system
without an approved data-preserving rollback plan.

Packages through migration 28 remain accepted. Restored legacy turnovers keep
their paper names and cannot be acknowledged until the office designates an
eligible incoming account. Pending category reviews remain pending on restore.

No Residential schema, financial money engine, source-data import or external
emergency notification channel is part of this phase.

## Fix round (2026-12-06, evening)

The review, fixes and verification are described in `PHASE_07_REPORT.md` §8. Every decision below is **proposed, awaiting owner confirmation** (`DECISION_LOG.md` D-52 to D-60).

### Corrections to the sections above

- **Turnovers (D-53, C-26).** "New records identify an eligible incoming account" changed: the API accepts its earlier body again. Typed `outgoing_name` and `incoming_name`, with `incoming_user_id` optional. The typed name is stored as written. A named account must be eligible, and only it acknowledges. Without one, nobody acknowledges until the Office Admin designates an account. Spec 32's name-only turnover works again. The browser form still asks for the account.
- **Re-designation (D-55).** The Office Admin may re-designate, with a reason that is logged, when the named account is deactivated or lost its incident permission or zone. The picker includes the admin when eligible.
- **Automatic inspections (D-57).** The catch-up window is max(earliest schedule start, today − 31 days) to today + 6. It no longer reaches back to the earliest start. Owner question O-36: forward only instead?
- **Classification (D-58).** Migration 29 keeps its own frozen table list (unit test `the_frozen_tables_match_the_classification_registry`). A project write reconciles only the work-item mappings, not every maintenance table.
- **Lists before the cap.** The incidents list (zone, open, night) and the alerts list (zone, area-less alerts, the incident-permission rule) now filter in SQL before their 500-row cap. Inspections' "To encode" and "Review" do the same before their 1,000-row cap. A zone-limited reader on a busy estate no longer gets a short or empty list. Database tests: `the_zone_night_and_open_filters_apply_before_the_cap`, `the_zone_and_permission_filters_apply_before_the_cap`, `pending_and_submitted_apply_before_the_cap`.
- **Category isolation (D-49)** is tested route by route: spec 31 "[D-49] …". So are the default Office Admin, Office Staff and Maytungkulin refusals ("[plan-03:15] …"). The category-review panel is tested in both designs and with the switch off (spec 52).

### Restore drill (D-06), 2026-12-06 21:40

| Step | Result |
|---|---|
| Source | `data/backups/pre-fixround-phase07-08-20261206-1607/sitemonitor.dump`, the live database at `000021`. SHA256SUMS verified |
| Restore into `sitemonitor_restore_drill` (recreated; never live or e2e) | 58 tables |
| `backend audit-data` with a debug build of the merged code | 000022–000029 applied in 1.7 s. 175 workers; every `_plain` count 0; no unreadable enum values |
| `backend verify-key`, read-only with the live key | 175 worker profiles opened, 0 failed |
| Row counts after migration | All 58 original tables unchanged. New: `idempotency_keys` 0, `profile_change_requests` 0, `maintenance_classifications` 3 |
| Classification | The 3 live report snapshots became General ("Existing General Maintenance paper workflow") |
| Server start on the migrated copy (port 8739, a scratch copy of the key, 45 s) | `/api/health` ok. The scheduler saved a new snapshot, which was classified at once. 0 inspection rounds and 0 alerts were generated, because the live data has no schedules |

**Not covered:**
- `down()` for migrations 28 and 29.
- A signed-in session on the drill copy.
- The live database itself: it is still at `000021`, and the live server was not restarted.

### Results

- **Unit tests:** backend 133 (database tests on `sitemonitor_e2e`, 0 skipped), frontend 36, shared 44: all pass, with no warnings.
- **End to end:**
  - Specs 31 and 51 passed on the final build (rerun 2).
  - Specs 50 (all 7 tests) and 52 passed in rerun 1, before D-62.
  - Specs 29, 30, 34 and 47 passed in the full run, before the last three changes.
  - A full run on the final build then passed: 378 of 378 (`data/e2e/run-final-build.log`).
- **Failures in the full run that touched Phase 08:** specs 32, 33, 50 and 51, all test mistakes. Spec 51 also found the `/api` 404 gap (D-62). Details in `PHASE_07_REPORT.md` §8.5.
- **Register:** the Phase 08 rows (HOST-015-10, HOST-238-32, HOST-444-01/02/03/05/06/07/09/10, AUTH-016-07) now cite the passing tests; `parity_check.py` reports 0 errors.

# Phase 10 report: Residential dashboard, zones and rooms

**Date:** 2026-12-07 (Asia/Singapore). **Status:** implementation delivered and tested on the synthetic fixture (Results below). Decisions D-68 and D-69 await owner confirmation. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 08, proceed to phase 09 to phase 12" authorizes this phase.
No production restart, deployment or production migration was performed. Phase 10 adds no migration.

## Result

- **Permissions (D-68).** Two new permissions, both off by default for every role and marked sensitive in the Access matrix:
  - `ViewResidential`, "See Residential Maintenance": read the overview, zones, rooms, work history and the import review;
  - `ManageResidential`, "Set up Residential Maintenance": link a Residential zone to a map zone and resolve import-review items, with a reason that is logged.
  - Grantable to Office Admin, Office Staff and Site Monitor. VIP is hard-denied (owner question O-05) and so is Maytungkulin. The permission count is now 47.
  - Both need the Maintenance module and `AccessMaintenance`. The maintenance gate still refuses `?category=Residential` on the General API.
- **Zone scope.** A Residential zone is visible to an account that isn't zone-limited, or to one that works in the zone's linked map area.
  - Unlinked and historical zones are office-wide only, and so are review items with no zone.
  - The filter is applied in SQL before any limit, as `Scope::sql()` does elsewhere. A hidden zone answers 404.
- **API** (`/api/maintenance/residential/…`, in `backend/src/routes/maint/residential.rs`):

  | Method and path | Permission | What it does |
  |---|---|---|
  | `GET /overview?window=today\|7d\|30d` | ViewResidential | Freshness, KPIs, the zone matrix with an "Unmapped / historical" bucket, the window's plans and review counts |
  | `GET /items?kpi=&zone=&window=` | ViewResidential | The records behind a count, paginated with a total |
  | `GET /zones/{id}` | ViewResidential | Zone header, rooms, recent work, plans and a timeline |
  | `PUT /zones/{id}/area` | ManageResidential | Link or unlink a map zone; a reason is required and audited |
  | `GET /review?status=Open\|Resolved` | ViewResidential | The import review queue |
  | `POST /review/{id}/resolve` | ManageResidential | Resolve an item; a reason is required and audited |

- **Honest numbers.**
  - Each KPI has one SQL predicate, shared by its count, its per-zone counts and `/items`. The zone rows plus the bucket add up to every global count.
  - `critical` and `monitoring_due` read "Not tracked yet" (no count) until Phase 11.
  - Plans dated before today and not done are "past-date plans" for review, never "overdue" and never closed.
  - Imported completed work reads "Imported, not verified".
  - The overview shows the snapshot's export time, import time, a hash prefix and whether the hash was an approved override.
  - Zone status is Critical, Attention, Watch or Unknown. VerifiedNormal cannot appear until Phase 11 checks exist, and coverage stays "unknown".
- **Asset exceptions.** Equipment whose status isn't OK, or whose end-of-life date is within `EOL_WARNING_DAYS` = 30 days (proposed, D-69).
- **Privacy.** No room labels or names appear on the overview. Room labels are opened server-side only on a zone page in scope. Actor names in the timeline show only with `ManageResidential`; otherwise "Restricted". Review details carry no personal data.
- **Pages** (Dioxus, shared components and tokens only, no design branching):
  - `/maintenance/residential`: the window control (Today, 7 days, 30 days), "Print briefing", the freshness line, KPI cards that open their records, the sortable zone matrix and the panels. The window and sort are saved per person in localStorage (`// shortcut: per device, not per account`).
  - `/maintenance/residential/items`: the records behind a card or a zone cell.
  - `/maintenance/residential/zones/:id`: `PageTabs` Overview, Rooms, Work and History. `ManageResidential` holders get "Link to map zone" (a `Modal` with a required reason).
  - `/maintenance/residential/review`: the queue, filterable by rule and status; `ManageResidential` holders resolve with a reason.
  - Navigation: the "Residential Maintenance" category control is a link for `ViewResidential` holders and stays the disabled signpost otherwise. No sidebar entries were added; the category switch is enough.
- **Sample data.** `reset-sample` also imports the synthetic fixture through the Phase 09 importer, with its own hash approved, and moves plan dates to today, +3 and −4 days so the windows have content. Fresh installs stay empty.
- **Live updates.** Maintenance broadcasts now also reach `ViewResidential` holders (`ws.rs`).

## Affected files

| File | Change |
|---|---|
| `shared/src/residential.rs` | New: windows, KPI keys, zone status, the zone-scope rule, `EOL_WARNING_DAYS`, Manila dates |
| `shared/src/lib.rs`, `shared/src/access.rs` | The two permissions, labels, defaults, grantability and hard denials |
| `backend/src/routes/maint/residential.rs` | New: the six routes and their DB tests |
| `backend/src/routes/maint/mod.rs` | Merges the routes; the gate is unchanged for General |
| `backend/src/seed.rs` | Sample data imports the fixture |
| `backend/src/ws.rs` | Maintenance broadcasts reach `ViewResidential` holders |
| `backend/src/main.rs` | `reset-sample` loads the data key before seeding |
| `frontend/src/views/maint/residential.rs` | New: the four pages |
| `frontend/src/views/maint/mod.rs`, `frontend/src/main.rs` | Category link and the four routes |
| `e2e/tests/53-residential.spec.ts` | New |
| `e2e/tests/36-design-system.spec.ts`, `e2e/tests/42-role-matrix.spec.ts` | The four routes in both designs; the permission matrix |
| `README.md`, `reports/ROUTE_INVENTORY.md` | 47 permissions; the regenerated route inventory |

## Verification

All run on 2026-12-07 against `sitemonitor_e2e` (port 8738), never the live database.

- **Unit tests (no DB):**
  - windows start today and include their last day;
  - the day is Manila's, not the server's;
  - untracked counts are None, never 0;
  - zone status ranks exceptions and never claims VerifiedNormal;
  - counts add up and exceptions sort first;
  - the zone-scope rule;
  - each count has one predicate;
  - the zone filter takes a zone id or the bucket only;
  - permission labels, defaults, grantability and hard denials.
- **DB tests:**
  - `every_count_equals_the_records_behind_it_and_the_zones_add_up`;
  - `a_zone_scoped_account_sees_only_zones_linked_to_its_areas`;
  - `linking_needs_a_reason_and_writes_an_audit_row`;
  - `resolving_needs_a_reason_and_is_audited`.
- **Totals:** backend 149, shared 51, frontend 36, all passing, with 0 skipped and 0 warnings.
- **End to end, focused run** (specs 53, 36, 42, 49, 50, 31, 33, 34):
  - **First run:** 48 passed and 2 failed. Both failures came from one real bug: `backend reset-sample` sealed the sample Residential text with a throwaway key, because the command never loaded the data key, so the zone page answered 400.
    - Fix: `reset-sample` loads the server's key first (`main.rs`).
    - Server start-up and the in-app "Load sample data" already had the key.
  - **Rerun:** 64 of 64 passed in 7.3 minutes, including all of spec 53 in both designs and the four new routes in spec 36. Logs: `data/e2e/run-p10-focused.log` and `run-p10-focused-2.log`.
- **Full run:** the last full run (378 of 378) was on the Phase 07/08 build. A full run on the final build is planned after Phase 12.
- **Register:** the Phase 10 rows cite these tests. `parity_check.py` reports 0 errors, and `route_inventory.py --check` matches the code.

## Rollback and compatibility

- **Code checkpoint:** `data/backups/close-phase0910-20261207-0026/` (shared with Phase 09; SHA256SUMS verified).
- No migration. Reverting the code removes the pages, routes and permissions. A stored grant of an unknown permission is ignored by older code, as with earlier permissions.
- Linking a zone writes `res_zones.spatial_area_id` and an audit row. Unlinking restores the earlier state; the audit row stays.

## Open questions for the owner

- D-68: the two permissions, their defaults and who may hold them (O-05 for VIP).
- D-69: `EOL_WARNING_DAYS` = 30.
- D-04: the real file, for real counts on the overview.

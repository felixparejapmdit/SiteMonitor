# Construction Progress: progress log

One resumable log for Phases 25–31. The governing documents are [POST_AUDIT_DIRECTIVE.md](POST_AUDIT_DIRECTIVE.md), which overrides the original proposal where they conflict, and the [audit](audit/).

## Status

**Phase 25 / B0: done (2026-12-09).** Checkpoint commit `1916d74`, tag `checkpoint/phase-24`, not pushed.
**Phase 26 / B1: done (2026-12-09), uncommitted.** **Phase 27 / B2: done (2026-12-10), uncommitted.** **Phase 28 / B3: done (2026-12-10), uncommitted; one page fix awaits the B4 e2e run (see B3 verification).** **Phase 29 / B4: done (2026-12-10), uncommitted.** **Phase 30 / B5: done (2026-12-10), uncommitted.** **Phase 31 / B6: done (2026-12-10), uncommitted; live restarted on this build.**

## Decisions D1–D9: APPROVED by the owner (2026-12-09)

All nine as recommended in POST_AUDIT_DIRECTIVE:
- **D1:** a `category` column; `stream` stays the workspace key; repairs stay in Maintenance.
- **D2:** the VIP 99% lock is kept; physical, verified and accepted progress are stored separately.
- **D3:** Financial owns the costed BOQ and purchases; Construction shows a price-free projection.
- **D4:** add Projects, Daily Updates, Materials and Reports; keep Schedule, Issues, History, Crew and Job Orders.
- **D5:** self-correction within 900 s (server clock); approval after that; no self-approval.
- **D6:** one shared `inv_` ledger.
- **D7:** `cp_project_members`, plus separate `cp_` inspections and alerts.
- **D8:** Asia/Manila by default; submit at 16:30 and publish at 17:00; the host timezone is preserved.
- **D9:** the VIP sees publications only after B3 is verified.

## Phase 25 / B0: results

| Step | Result |
|---|---|
| Baseline export | `data/baselines/phase25-20261209/` (`projects.csv`, `access.csv`, `SHA256SUMS`; git-ignored). Live DB: 0 projects, 0 phases, 4 accounts; migration `000035`. |
| Backup | `pg_dump` of the live DB to `data/backups/phase25-checkpoint/` (`sitemonitor.dump`, `SHA256SUMS`, `row-counts.txt`). Read-only. |
| Restore test | Restored into the temporary `sitemonitor_restore_check`: every table row count matched, then it was dropped. |
| Credentials (O-47) | Role password rotated. `DATABASE_URL` is only in the git-ignored `.env`. `backend/src/main.rs` has no default and fails with a clear message. The README, `.env.example` and `scripts/scratch-windows.ps1` (which reads `.env`) carry no password. `git_hygiene.py` KNOWN entries removed. Live server restarted on `.env`; `/api/ready` returns 200. History is not rewritten; the old value is useless after rotation. |
| Stackdumps (O-44) | Removed from the index; still ignored. |
| Hygiene | `ok: 0 unknown findings, 9 known in 4 files` (497 files). |
| Unit tests | backend 303, shared 132, frontend 107 passed (after the changes; DB tests on `sitemonitor_e2e`). |
| e2e smoke | `00-guard` + `11-navigation`: 32 passed. |
| Commit | `1916d74` on `feature/user-accounts`: 345 files (phases 02–24, the B0 changes, the audit). Tag `checkpoint/phase-24`. **Not pushed.** |

Before any remote push: confirm the rotated password is the one in use. It is.

## Carried-forward known issues (not in scope for B0)

- Spec 60 test 4 fails: a notifications request after sign-out.
- Gate 3 parity rows are pending.
- NAS restore drill (O-52).
- Real-data reconciliation (O-26).
- Job-order self-approval.
- No HTTP rate limiter.

## Phase 26 / B1: foundation (implemented 2026-12-09, verification below)

**Migration** `m20261227_000036_construction_foundation`, additive.
- `work_items` gains:
  - `category` (D1; CHECK, and only on construction projects);
  - `version` and `updated_at`;
  - `archived_at`, `timezone` (Asia/Manila), `report_submit_by` 16:30 and `report_publish_at` 17:00 (D8);
  - `progress_mode` (Phases | Activities);
  - cached `physical_progress_e4`, `verified_progress_e4` and `accepted_progress_e4`.
- `project_phases` gains `version` and `updated_at`.
- New tables:
  - `cp_templates` and `cp_template_items` (versioned by slug);
  - `cp_activities` (one `Phase`-source milestone per phase, plus `Plan` activities);
  - `cp_accomplishments` (with CHECKs: no self-verification, a reversal needs a reason, an event can't repeat, work stays in its own project);
  - `cp_project_members`;
  - `cp_audit_events` (append-only trigger, no foreign keys).
- The `cp_touch` trigger bumps `version` on every real change, whoever writes. The backfill runs before the triggers exist, so it changes no versions.
- Recorded work is never cascaded away: deleting a project or phase that has accomplishments is refused.

**Engine** (`shared/src/construction.rs`):
- Phases stay the packages; activity weights are normalized within their phase.
- Fixed decimal (`Qty` in e4; percentages in e4).
- Physical, verified and accepted progress are kept apart.
- Exact sums at 1e-8; the shown value rounds down; the 99% hold still applies.

**Single writer:** `services::construction::recalc` stores `calculated_progress` and the e4 cache.
- It is called from `complete_phase`, project update (when phases change), sign-off and the activity routes.
- On Phases mode it uses the legacy formula; on Activities mode, the roll-up.
- `complete_phase` refuses Activities-mode projects.
- Outside this writer:
  - `complete_task`, for maintenance tasks and repairs, not construction;
  - the sample seed's stored values.

**Milestone sync:**
- `sync_project` runs after create and update.
- `sync_all` runs after restore (older packages have no milestones) and after the sample load.

**Concurrency (`PUT /api/work-items/{id}`):**
- The row is re-read under `FOR UPDATE` inside the transaction.
- A `version` that is sent must match, otherwise 409.
- Older clients send none and are still serialized by the lock.
- The editor sends the version it loaded.

**Permissions** (71; group "Construction progress"): `ViewConstructionProgress`, `RecordDailyProgress`, `VerifyAccomplishments`, `PublishProgressReports`, `ManageConstructionSchedule`, `ManageMaterials`, `ManageStock`, `ApproveVariations`, `ViewProgressAudit`.
- Off for every role by default.
- They require `AccessConstruction`.
- A VIP gets none of them (D9, until B3).

**DataScope:** `Construction`, heard by holders of `ViewConstructionProgress` (backend `ws.rs` and frontend `sync.rs`, `CONSTRUCTION_EPOCH`).

**Access (D7):** `require_project` checks the grant, then the workspace and zone (`require_job`), then construction projects only, then the team.
- People with `ManageProjects` reach every team.
- On a project with a team, others need a role of at least the one required.
- With no team, workspace and zone decide reading, and only project managers write.

**API** (`/api/construction`), each write audited and versioned:
- `GET/POST projects/{id}/activities`;
- `PUT activities/{id}` (version required);
- `POST activities/{id}/archive` (version and reason);
- `GET/POST projects/{id}/members`, `PUT/DELETE projects/{id}/members/{user}` (`previous` role check);
- `GET projects/{id}/audit`;
- `GET/POST templates`.
- No prices in any response (D3).

**Backup:** all six `cp_` tables are registered as Estate; restore accepts packages made at migration 035.

**Moved to later batches:**
- **B2:** applying a template to a new project and the category picker. The contract is frozen.
- **B3:** the Activities-mode switch endpoint, with recording.

### B1 verification

- Unit and DB tests (run after all B1 changes): backend 308 passed (303 + 5 new DB tests, executed against `sitemonitor_e2e`, not skipped); shared 141 passed; frontend 107 passed; `registry_matches_the_database` passed; `cargo check` clean.
- e2e, first attempt: **not executed.** Playwright's web server timed out (300 s) while compiling the release backend after the 20-minute frontend bundle, so no test ran. Fix: prebuild `cargo build -p backend --release` into `target/e2e-backend` before every e2e run.
- e2e, second attempt after the prebuild (specs 72, 01, 42, 69, 14, 24, 62 on `sitemonitor_e2e`, port 8738): **52 passed, 0 failed** (1.8 min of tests after a ~20 min frontend bundle). B1 accepted.
- B3 obligation found while planning B2: in Activities mode a phase's milestone keeps a share of its phase, so switching a project to Activities mode must archive the milestone of every phase that has Plan activities.

## Phase 27 / B2: portfolio (implemented 2026-12-10)

- **Migration 037** `m20261228_000037_portfolio_prefs`: `cp_portfolio_prefs` (user FK, cascade; favourites `UUID[]` ≤ 500; views JSONB array; version). Registered as `Kept` (per account, like appearance), so Clear data and restore leave it alone. 036 added to `RESTORABLE_OLDER`.
- **Shared contract** (`shared/src/construction.rs`): `PortfolioRow`, `Portfolio`, `PortfolioPrefs`, `SavedView`, `PortfolioSort`, `PortfolioShow`, `check_prefs`, `template_phases`. `SaveWorkItemRequest.template_id` (`serde(default)`).
- **API**:
  - `GET /api/construction/portfolio` makes one batched query for rows and one for teams. It returns no prices and no planned or forecast figure.
  - Reach uses the same rule as `require_project`, through the new shared `services::construction::reaches`, which `require_project` now calls too. A DB test compares the list with `require_project` for admin, staff, team member, Site Monitor, a person out of zone, a person without the grant, and the VIP.
  - `PUT /api/construction/portfolio/prefs` replaces favourites and views whole. A stale version returns 409.
- **Template apply**:
  - `POST /api/work-items` with `template_id` needs ManageConstructionSchedule as well as ManageProjects.
  - The phases must equal the template's phases, otherwise 400. The template's Plan activities are added and the milestones stay.
  - The project stays in Phases mode, and the action is audited as `applied`.
- **UI (both designs; no Rust design branches)**:
  - `ProgressBar` gains optional `planned` and `label` props, backward compatible. `planned` is never passed until B5, when a real baseline exists.
  - New `Disclosure` component and `focus_main()`.
  - Token-only `.project-list`, `.project-row`, `.project-row-meta`, `.progress-planned` and `.disclosure-chevron` classes.
  - New page `/construction/projects` (`views/construction_projects.rs`):
    - category tabs All, Construction, Renovation and Remediation; search by name, zone or phase; Show and Sort controls; a favourites-only filter; saved views; favourites.
    - Each row has its own toggle, separate from the Open project link. A row's details load only when opened. Reloads keep the rows, the open rows and the scroll position.
    - "Planned by now", "Forecast finish", "Daily updates" and "Materials" say "Not available yet".
  - The nav shows Projects in the Construction workspace, and among the estate pages when workspaces are off, **only for people granted "See construction progress"**. That permission is off for everyone by default, so the page stays invisible until an admin grants it.
  - The project editor has a "Kind of work" picker and a "Start from a template" picker, shown only to people holding the planning grant.
  - Breadcrumb and skip link, both additive.
- **Tests**: shared 142 passed (+1), frontend 109 passed (+2), backend 310 passed (+2 DB tests: list/`require_project` parity, template apply). e2e: new spec 73; `/construction/projects` added to spec 36's route list (Marco gets ViewConstructionProgress there).
- **Batch timing (directive: measure the first two batches).** B1 and B2 each took about one working session, most of it build and e2e wall-clock time. Each e2e run costs about 20 minutes of frontend bundling before the tests start. There is no forecast for B3 to B6 beyond "several sessions each"; B4 (inventory, XL) is the largest.

### B2 verification

- e2e run 1 (specs 73, 72, 36, 11 on `sitemonitor_e2e`, backend prebuilt): **13 passed, 1 failed, 9 did not run.**
  - Specs 73 (6/6), 72 (5/5) and 11 (2/2) passed.
  - Spec 36 failed in its setup: its hard-coded route count was 57 and is now 58, so its 9 design tests did not run.
  - Fixed: count updated to 58. Spec 73 now waits for the favourite save before reloading. Preference saves on the page now go one at a time, so two quick clicks can no longer cause a spurious 409.
  - **Spec 36 has not been run yet.** It runs in the next e2e run, together with B3.
- e2e run 2 (with B3): spec 36 passed in both designs, including `/construction/projects`. **B2 accepted.**

## Phase 28 / B3: daily updates and reports (implemented 2026-12-10)

- **Migration 038** `m20261229_000038_construction_reporting`:
  - `cp_daily_reports`: one per project and day; Draft, Submitted, Verified or Returned; the day's kind (work, no work, curing, blocked, non-working); workers, hours and concerns. CHECKs: the verifier is not the sender, a sent blocked day names its blocker.
  - `cp_obligations`: due, met and late; a late mark is never cleared.
  - `cp_accomplishments` gains `report_id` (same-project FK), workers, hours and a note; a CHECK forbids accepting one's own work.
  - `cp_report_photos`.
  - `cp_publications`: append-only, revision and supersedes, `calc_version`, a frozen JSONB snapshot.
  - The timezone is held to Asia/Manila. Tables registered (`Estate`); 037 added to `RESTORABLE_OLDER`.
- **API** (`routes/construction_daily.rs`). Every write checks its permission and team role, runs in one transaction with its audit row, and checks versions (409 when stale).
  - `GET /construction/daily` is the queue: today, plus late or returned days, to write; sent days to verify.
  - A day's report: GET, save, entries (counted once per device event), photos, send, verify, return (needs a reason).
  - `PUT /construction/entries/{id}` (D5): only its recorder, within 900 s, while still recorded, not after a take-back.
  - `POST /construction/entries/{id}/reverse`: needs a reason, goes on today's update, is verified like any entry, at most once.
  - Verifying is refused (403) to whoever sent the update or recorded any entry on it.
  - `POST /construction/projects/{id}/mode`: the explicit switch. It needs ManageConstructionSchedule, the Manager role, a reason and the version, and returns the percentage before and after. To activities, it archives the milestone of every phase that has planned activities. Back to phases, the milestones return.
  - Publications: publish a day, week (Monday–Sunday) or month; each publication is a new revision. The snapshot holds verified figures only, with no names of workers and no prices, and lists missing days as "not counted as zero". The consolidated report gives each reachable project's latest revision.
  - Report photos open only for people who reach the project (`routes/uploads.rs`).
- **Sweep** (scheduler, every minute, in one transaction):
  - creates today's obligation for each in-progress project counted by activities;
  - marks obligations met, and late once their due time passes (the encoders get a personal notice);
  - publishes yesterday's and today's daily report after 17:00 Manila, unless someone already did.
  - Idempotent, and it catches up after a restart.
  - Limit: obligations are made only for the current day, so a day the server was down all day has no obligation and is not listed as missing.
- **Roll-up fix**: a pending take-back of verified work no longer lowers recorded work below verified work. It counts once verified.
- **UI** (both designs, tokens only):
  - Daily updates queue.
  - A day's update page: the day form, a keyboard quantity grid (Enter records and moves down; sums like `12+3`), entries with Change and Take back, photos, send, verify or return.
  - Reports (period and day, publish, print one, print all).
  - Print pages for one report, the consolidated report and a blank paper form.
  - Project details: "Today's update", the last three completed activities, and the mode switch.
  - The nav shows Daily updates and Reports next to Projects, under the same grant.
- **Deferred**:
  - D9 (the VIP sees publications) comes after B3 is accepted. Planned with B6's hardening unless the owner wants it sooner.
  - The 15-minute expiry is checked by unit test only (an e2e test can't move the clock).

### B3 verification

- Unit and DB tests: backend 314 (4 new B3 DB tests on `sitemonitor_e2e`: sweep, publications, database rules, mode switch), shared 145, frontend 109. All passed.
- e2e run 1 (specs 74, 73, 72, 36): 21 passed. Spec 74 stopped in its own setup (a test bug: it misread the add-activity response), so 1 failed and 5 did not run.
- Review fixes, then reruns reusing the frontend bundle (`E2E_SKIP_BUNDLE=1`: server and spec changes only):
  - **spec 74: 6/6 passed**;
  - specs 72 and 73: 11/11 passed (after the roll-up fix);
  - spec 11-navigation: 2/2 passed. Earlier runs listed a wrong file name, so spec 11 hadn't run until then.
- **Not yet verified in a browser**: the day page now keeps typed day fields when the first quantity or photo creates the report. The code compiles and is in place. Its check comes with the B4 run, which rebuilds the frontend and reruns spec 74.

### Faster cycle (owner, 2026-12-10)

- Batch fixes, and run one full e2e per batch.
- Reuse the frontend bundle when only server or spec files changed. That saves about 20 minutes a rerun, with the same tests.
- Rerun only the affected specs.

## Phase 29 / B4: materials (design, 2026-12-10; as built below)

Discovery:
- Financial has `bmp_boq_items` (quantity_e4; prices are in `est_*_cents`), `bmp_purchases` (stage quote → deposit → delivered → paid; prices in `*_cents`; supplier is text), `bmp_purchase_boq` and `bmp_batches` (deliveries: quantity_e4, delivery_date, received).
- The link to construction is `fin_work_links` (work_item_id → bmp_project_id).
- There is no inventory anywhere. Maintenance's `maint_work_materials` is usage only and stays separate (D6).
- `ManageMaterials` and `ManageStock` exist and gate nothing yet.

Design (migration 039, `inv_` shared and Construction first, `cp_` for planning):
- `inv_items` (code, name, unit, category, active, version) and `inv_locations` (name, kind Site/Store, optional work_item_id, active, version).
- `inv_movements`, append-only: the item, the location, `from_bucket` → `to_bucket` (NULL = outside), qty_e4 > 0, kind, work_item/activity/plan/`bmp_batches` refs, reason, `client_event_id` UNIQUE, actor and time.
  - Buckets: Quarantine, OnHand, Issued, Consumed, Rejected.
  - Kinds: Receipt, Accept (quarantine → on hand), Reject, Issue, Consume, Return, Adjust (reason; ManageStock), Transfer.
- `inv_balances` (item, location, bucket) with qty_e4 ≥ 0 CHECK: the **single stock owner**.
  - It is written only by `services::inventory::post_movement` in the caller's transaction, which locks the balance rows `FOR UPDATE` in a fixed key order.
- `inv_reservations` (item, location, work_item, requirement, qty_e4, state Active/Released/Issued, version).
  - Reserving locks the OnHand balance row, then available = on hand − active reservations.
  - Short: 409 with the shortage. Two concurrent reservations of 80 and 60 against 100: one succeeds, the other gets shortage 40.
- `cp_material_requirements` (work_item, optional activity, item, qty_e4, required_on_site date, optional `bmp_boq_items` link checked through `fin_work_links`, version).
- `cp_procurement_plans` (requirement, qty_e4, lead_time_days, inspection_days, buffer_days, state Planned → Requested → Approved → Ordered → PartiallyDelivered/Delivered, or Cancelled; requested_by, approved_by ≠ requested_by; optional `bmp_purchases` link, same Financial project only; version).
  - Approving needs **ApproveFinancial** (the existing financial authority). Linking a purchase needs AccessFinancial + EditFinancial.
  - Delivered quantities are the Receipt movements against the plan (partial deliveries allowed).
- Price-free: no Construction query selects a `*_cents` column. A linked purchase shows only its stage and delivery date.
- Lookahead at 3, 7, 14 and 30 days, plus long-lead (order-by date passed or within the window).
  - Order-by = required − lead − inspection − buffer, in **calendar days, marked conditional** until B5 brings working calendars (directive: don't invent dates).
  - Ready only when reserved at the project's site location on or before the date. Otherwise Short (with the shortfall), Incoming (an ordered plan due in time) or At risk.
- UI: Construction → Materials (D4), tabbed Lookahead, Requirements and procurement (per project), Stock (balances and movement forms), Catalogue (items and locations). Both designs.
- Tests: DB tests (the ledger and balances agree; no negative stock; the reservation race; buckets; plan states; self-approval refused; no price column read) and e2e spec 75.

## Phase 29 / B4: materials (implemented 2026-12-10)

Changed files (uncommitted): migration `m20261230_000039_construction_materials.rs` (+ `migrations/mod.rs`, `tables.rs`: 7 Estate tables, `package.rs`: 038 is restorable-older); `shared/src/materials.rs`; `backend/src/services/inventory.rs` + `inventory_tests.rs`; `backend/src/routes/materials.rs` (registered in `routes/mod.rs`); `frontend/src/views/construction_materials.rs` (route `/construction/materials`, nav "Materials" in both sidebars); `e2e/tests/75-construction-materials.spec.ts`; spec 36 (62 routes).

As built:
- `inventory::post` is the only writer of `inv_balances`: it locks the touched balance rows in a fixed order, checks the client event id under the locks (a repeat returns the first movement), refuses below-zero (409 "short by N"), and holds reserved stock on every exit from OnHand unless issuing against that reservation.
- Issued and used stock is kept per project; on-hand, quarantine and rejected stock is pooled per location.
- Reserving locks the same OnHand row; free = on hand − active reservations.
- Lookahead readiness counts only what is reserved or issued for the requirement at the project's own site store. Incoming = ordered plans due by the date, less what arrived. Order-by = required − lead − inspection − buffer in calendar days, returned with `conditional: true` until B5 calendars.
- Plans: Planned → Requested (ManageMaterials + Supervisor) → Approved (ApproveFinancial, never the requester; DB CHECK too) → Ordered (expected date; optional purchase link needs EditFinancial and the project's linked Financial project) → receipts. Cancel needs a reason.
- Receipts against a plan never exceed it; against a Financial delivery never exceed its quantity, its purchase must be the plan's, units must match.
- Financial references are soft (no FK; see the migration header). Pickers read names, units, quantities and dates only; a unit test fails if the materials code names a `_cents` column.

Verification:
- `cargo test -p backend -p shared` (DB tests on `sitemonitor_e2e`): backend 320 passed (6 new inventory tests), shared 148 passed. Frontend `cargo check --target wasm32-unknown-unknown`: clean.
- e2e run 1 (fresh bundle; specs 75, 74, 36, 11): **21 passed, 1 failed.** Spec 74 passed in full, which confirms the B3 `take` fix. Spec 36 passed with `/construction/materials` in both designs. The failure was a spec setup bug: spec 75's Financial-link test never switched on the Workspaces module, so `/api/financial/*` returned 403. Fixed in the spec's `beforeAll`.
- e2e run 2 (spec 75, same bundle): **5 passed.** **B4 accepted.**
- Incoming stock (closed afterwards): `StockRow.incoming` is what Ordered plans still owe a project's site (ordered minus received). Rows also appear for a site that has nothing yet but has an order on its way. The Stock tab has an "Incoming" column. Spec 75 checks 50 → 20 → 0 bags as receipts arrive. Result: backend 320 and shared 148 tests passed, and spec 75 passed.

## Sidebar sections (owner request, 2026-12-10)

- **Separate pages under one sidebar item** (`views::route_sections`, one list each, shared with the page's own links):
  - Financial ("Financial records"): Overview, Review, Audit, plus Encode receipts and Import with EditFinancial.
  - Maintenance gets a new "Residential" item (ViewResidential) with its 10 sections. Before this it was reachable only from a link on the Maintenance dashboard.
- **In-page tabs as sub-items** (`views::page_tabs`): Projects, Materials, Infractions, Paper forms, Inspections, Equipment care, Emergency response. The four Maintenance pages moved from local tab state to `PAGE_TABS`, so the page and the sidebar stay in step. Like the other tabbed pages, they now remember the last tab for the session.
- **Detail and print pages light up their parent page** (`section_of`/`item_of` in `main.rs`). Sub-items are named "… tab" and "… section", so they never share a name with a top-level page (for example, Paper forms' Inspections tab).
- **Each workspace still lists only its own pages plus the shared services.** The new spec 11 test checks this for Financial, Maintenance and Construction.
- **e2e:**
  - Specs 11, 34, 49, 56: 30 passed, 1 failed. Spec 34 expected the Emergency page to open on Incidents after the walk through all tabs; the spec now picks Incidents from the sidebar.
  - Specs 11, 34, 75, 25, 28, 29, 51: 36 passed, 2 failed (specs 28 and 29: the prefixed sub-item names matched partial-name lookups).
  - Specs 11, 13, 28, 29, 34: 31 passed, 1 failed, 5 did not run (spec 34: the duplicate "Inspections" name).
  - Same five specs again, with sub-items named "… tab" and "… section": **37 passed.**
  - Acceptance run (fresh bundle; specs 11, 13, 25, 28, 29, 34, 36, 49, 51, 56, 72, 73, 74, 75), after making only the open tab `aria-current="page"`: **112 passed, 0 failed.** Accepted.
- Filtering check: Issues, Schedule and History are filtered on the server by the selected workspace (`Domain::in_view` in decisions, agenda, work_items and photos), so they belong in each workspace's own group.

## Phase 30 / B5: advanced controls (design, 2026-12-10)

Discovery (Haiku): no dates, dependencies, baselines, calendars, holidays, variations or construction equipment time ranges exist. Reuse: scheduler tick + idempotent sweep (B3 pattern), `create_notice` with `dedupe_key`, the `maint_alerts`/`res_alerts` lifecycle shape, `progress::sign_off` gate, "someone else verifies" CHECKs, `workers` (people FK) and `assets` (equipment FK). The advisor was unavailable (overloaded) before this design; it will review it at the B5 audit.

Migration 040:
- `cp_calendars` (one per project: working weekdays, version) and `cp_holidays` (estate-wide or per project).
- `cp_activities` gains `duration_days`, `planned_start`, `wait_days` (curing/waiting after finish).
- `cp_dependencies` (finish-to-start + lag; cycles refused in the service under the project lock).
- `cp_baselines` (append-only; Original, then Revised only through an approved variation) and `cp_variations` (requested → approved/rejected by someone else, ApproveVariations).
- `cp_inspections` (requested → passed/failed by someone else) and `cp_deficiencies` (open → fixed → verified by someone else, or reopened).
- `cp_assignments` (worker FK per activity and day) and `cp_equipment_bookings` (asset FK, time range; overlaps refused).
- `cp_alerts` (rule, dedupe key, severity, owner, due, escalation, acknowledgement, resolution).

Behaviour:
- Pure engine in `shared`: working-day arithmetic, CPM forward/backward pass (early/late dates, float, critical), forecast finish from verified productivity (conditional until enough verified days), next three eligible activities, separate health dimensions (schedule, verification, materials, quality, reporting).
- Planned marker and variance only with a baseline.
- The scheduler sweep raises, escalates and resolves alerts idempotently and notifies the team.
- Sign-off also requires no open deficiencies, no failed inspection without a pass after it, and no open critical alerts.
- Materials order-by uses the project calendar once one exists (`conditional` false then).
- UI: a Schedule section on the project page (activities' dates, dependencies, CPM, next three, a secondary Gantt), inspections and deficiencies, variations and baselines, alerts with acknowledge and resolve; both designs.

## Phase 30 / B5: advanced controls (implemented 2026-12-10)

As built, per the design above:
- `shared::schedule`: the engine (calendar, CPM, next three, health) and the API types.
- Migration 040 (10 tables plus the new columns on `cp_activities`), `services::schedule` (load, baselines, forecast, sign-off gate, alert sweep) and `routes::construction_schedule`. Every write is audited and locks the project row.
- The scheduler runs the alert sweep every minute, in its own transaction.
- Sign-off (`progress::sign_off`) refuses while a deficiency is unverified, a failed inspection has no later pass, or a critical alert is open. The handover content is unchanged.
- The materials lookahead counts working days on projects with a saved calendar.
- Page `/construction/projects/:id/schedule` (tabs: Plan, Baseline & changes, Quality, Crew & equipment, Alerts) is reached from the project's "Schedule" button and added to spec 36.

Crew move (owner request, 2026-12-10): Crew and Assignments sit under Shared services in every workspace, Financial included (`/workers` isn't filtered by workspace; the page gate is `reads_workforce`).

### B5 verification

- `cargo test -p backend -p shared` on `sitemonitor_e2e`: **backend 326 passed (6 new schedule DB tests), shared 157 passed (9 new engine tests), 0 failed.**
- Frontend `cargo check` (wasm32): clean, including the Financial Crew item.
- One e2e run, fresh bundle, specs 01, 02, 11, 34, 36, 45, 48, 75 and the new 76 (critical path, baseline and variation, inspection and deficiency, equipment overlap, scheduler late-start alert, the page): **60 passed, 0 failed (12.0 min).** Accepted.
- Not rerun: 72–74 (no code of theirs changed). Specs 05, 29, 62 and 69 mention sign-off or handover but don't call the sign-off endpoint. The Financial Crew item and a crew-assignment check in spec 76 (a duplicate worker, activity and day is refused) were added after this run; the B6 acceptance run covers both.
- By design: a "behind baseline" alert clears itself once every activity is done (no forecast finish), so a project that finished late isn't held at sign-off. Other critical alerts need a manager to resolve them with a note.
- Build caches cleaned: `target/` went from 39 GB to 14 GB.

## Phase 31 / B6: hardening (implemented 2026-12-10)

Built:
- **CSV plan import** (`POST /construction/projects/{id}/import`, `shared::csv`):
  - The columns are mapped by the person (guessed from the header). "Check the file" runs every row through the same checks and insert as adding an activity by hand (`insert_activity`), in one transaction under the project lock, then rolls back. An import saves every row, or none while any row has a problem.
  - A repeated import with the same `x-idempotency-key` is answered once; the dialog sends one key per file.
  - Limits: 512 KB, 1000 rows, 2000 characters per field, a column the file doesn't have refused.
  - Formula text stays text. The Plan tab of the Schedule page downloads the plan as CSV (the import template too), every field formula-guarded with `shared::csv::cell` (now also used by Financial purchases); the import takes the guard off again (`unguard`).
- **Bulk limits** (`CurrentUser::limit`, a per-person sliding minute, in memory): daily entries 120, day saves 60, consolidated reports 60, imports (checks included) 20. Past the limit: 429 with the seconds to wait. Exports in other modules stay unlimited (accepted, carried forward).
- **Job-order self-approval** (carried-forward gap) fixed: the person who asked can't approve or reject their own request, even after being given the grant (403); the Pending check stays the race guard.
- **D9, the owner sees publications:**
  - The VIP reads the publication list and a publication of a construction project they can see (`reach_publications`). Every other construction-progress grant stays stripped (`access.rs`), so schedule, plan, daily reports, portfolio and consolidated reports stay 403.
  - The owner's project page lists the latest revision of each published period ("Revised" marked), opening at `/projects/:id/reports/:pid` (added to spec 36, now 64 routes).
  - Legacy views and the 99% hold are unchanged. The snapshot carries verified figures, report-day worker counts and the blockers text the team wrote; no names or prices.

Checked, no change needed:
- **Offline:** no construction page queues writes offline (all go straight to the server), so there is no authoritative offline progress. The offline queue replays only the signed-in person's entries (`sync.rs` `flush`) and shows the server's 409 on the refused entry. The 900-second correction window (D5) is enforced on the server.
- **Account switch:** sign-out clears the offline queue, Financial undo and the encode tape, and private cached files, then reloads (every in-memory signal goes). A session ended elsewhere reloads too (spec 45 covers it).
- **Restore and append-only tables:** restore and Clear data use TRUNCATE, which the append-only row triggers don't block, and work items are never deleted. Spec 77 proves the round trip.
- **Accessibility:** spec 36 runs every route (64) in Classic and Golden Gate, light and dark, desktop and phone, with the dialog keyboard checks. The new card uses labelled fields and buttons, and status text with `role="status"`.

### Restart and rollback runbook (live server, port 8737)

1. **Rehearsal (needs the owner's approval to create a scratch database):** restore the 28 November backup (`~/tools/sitemonitor-backup-20261128-0224.dump`) into a new scratch database. Start this build on it with separate `DATABASE_URL`, `PORT`, `UPLOAD_DIR` and `DATA_KEY_FILE`, so migrations 036–040 apply. Check sign-in, counts of people and workforce records, and the Projects pages.
2. **Before the live restart:** take a `pg_dump` of the live database and download an encrypted package from Settings → Backup & restore.
3. **Restart** with `scripts/start-windows.ps1` (live mode). Migrations 036–040 apply on start.
4. **Rollback:** stop the server, drop and recreate the database (a `pg_restore --clean` leaves the new tables behind), restore the dump from step 2, and start the previous build (tag `checkpoint/phase-24`).

**Rehearsal: done 2026-12-10 (owner approved "do the rehearsal first then restart").**
- Rehearsed on a fresh copy of the live database rather than the 28 November backup: it is exactly what the restart migrates. The same copy is the rollback dump: `data/backups/sitemonitor-pre-b5b6-20261210-1217.dump` (git-ignored). Live holds 4 accounts, 175 workers, schema 035, no projects yet.
- Restored into the scratch database `sitemonitor_rehearsal` (commented as safe to drop), with a copy of the key in `data/rehearsal/` (git-ignored).
- `backend verify-key` before: 175 worker profiles opened, 0 failed, 0 plain. `backend audit-data` (applies the migrations): 036–040 applied in under a second, 0 plain values, no unreadable enum values. `verify-key` after: the same.
- 28 `cp_`/`inv_` tables exist, the 4 accounts and 175 workers are unchanged.
- The new build served the copy on port 8740: `/api/ready` 200, a protected route 401 without sign-in, and the first scheduler tick (both construction sweeps) logged no warning. Then stopped.

### B6 verification

- `cargo test -p backend -p shared` on `sitemonitor_e2e`: **backend 327 passed (the limiter window), shared 160 passed (3 CSV tests), 0 failed.**
- Frontend `cargo check` (wasm32): clean.
- **Full regression (fresh bundle, all 589 tests, 1.2 h): 560 passed, 3 failed, 26 did not run** (after the failures, in serial specs).
  - All three failures had one cause: the new published-reports section on the project page asked for publications for every person, so staff without the grant got 403, which specs 05, 13 and 69 count as page errors. Fixed: the section is for the owner (VIP with Construction access) only; staff read reports on the Construction pages.
  - Spec 77 measured on 32+ projects: portfolio p95 18 ms, plan 15 ms, schedule 44 ms, publications 17 ms, consolidated report 16 ms (budget 300 ms); Projects, Daily updates, Reports and Materials drawn in 20–26 ms (budget 100 ms median).
  - Rerun of 05, 13, 36, 69 and 77 (fresh bundle): **48 passed, 0 failed (49.8 min).** With the 560 above, all 589 tests pass. Accepted. The 560 ran on the bundle from before the fix; the fix only drops a request for staff, so they still stand. The full run's log was overwritten by the rerun, so spec 60 test 4 cannot be confirmed from it and stays carried forward. The rehearsal's copy of the live key was deleted after a hash check.

### Live restart: done 2026-12-10 (owner: "restart live once the rerun passes")

- A fresh dump just before: `data/backups/sitemonitor-pre-restart-20261210-1431.dump` (git-ignored); 4 accounts, 175 workers, schema 035.
- The live server (port 8737) was stopped; its build was kept as `target/release/backend.exe.pre-b5b6` and `target/dx/frontend/release/web/public.pre-b5b6`, and the tested build copied in; started with `scripts/start-windows.ps1`.
- After: `/api/ready` 200, the app 200, a protected route 401 without sign-in; migrations 036–040 applied (latest `m20261231_000040_construction_schedule`); 4 accounts and 175 workers; `verify-key` 175 profiles opened, 0 failed; the first scheduler tick logged no warning.
- Rollback: stop the server, rename the two `.pre-b5b6` items back, recreate the database and restore the dump above.
- The scratch database `sitemonitor_rehearsal` and `data/rehearsal/` remain; both can be deleted.

## Sidebar: workforce pages back in Construction (owner, 2026-12-10)

The owner answered D-43: Workforce records, Operations and the workforce dashboard belong to Construction, not Shared services.

- Construction lists Workforce records and Operations in its own group; Maintenance and Financial leave all three out of the sidebar and quick search.
- Opening one switches to Construction (`views::workspaces::use_construction_entry`); switching away from one goes to the overview.
- Someone without the Construction workspace keeps them under Shared services, so no grant is cut off. The server's checks are unchanged.
- Still shared: Crew, Personnel, Assignments, Clinic ledger, Infractions, Equipment, Map Studio.
- Tests: spec 24's placement test rewritten, spec 49's three-workspace test updated. Specs 24, 49 and 36 on a fresh bundle: **34 passed, 0 failed (7.7 min)**; frontend `cargo check` clean.
- Requirements check: plan 00:2 says "Workforce and administration remain shared". It still holds for data and access (one workforce, same grants, reachable from every workspace by link, Personnel and Crew still shared); only the menu placement moved, at the owner's direction.
- Live: frontend only. `target/dx/frontend/release/web/public` swapped for the tested bundle (old copy `public.pre-d43`); backend and database untouched. Live serves the new bundle; ready 200. Wider check, the 17 specs that open Workforce or Operations (05, 09–13, 15–21, 43, 44, 48, 69) on the same bundle: **132 passed, 0 failed (48.4 min)**.

## UX fast-track: guide and Encoder quick actions (owner request, 2026-12-10)

- Guide: `frontend/src/components/guide.rs` (new). Steps from effective permissions (`job_orders::prints/approves`, ManageWorkforce, AccessFinancial, role); offered on the overview and the portal (`GuideOffer`), replayed from the Guide button in `views/auth.rs` `AccountActions`. Spotlight is `.guide-spot` in `styles/input.css` (scrim and accent tokens). Remembered per account on the device (`sm-guide:{user}` in local storage), not across devices.
- Quick actions: `views/encoder.rs` (Create Job Order, Update Worker Info, Edit info and clickable names in slip, grid and card), `views/personnel.rs` (`UpdateWorkerInfo`, Edit info label, clickable name and A#). All reuse the encoder slip and `WorkerModal`; no new API, permission or migration.
- "Create Job Order" opens the encoder's slip: job orders are encoded there and printed under the existing approval rules, so there is no separate create form to reuse.
- Tests: new spec 78 (8 tests: offer and replay in both designs, Next/Back/arrows/Escape and focus return, no writes; Encoder and Personnel quick actions; print-only person; Maytungkulin; VIP; phone; workspaces on with a request waiting, which stays Pending).
- Verification (actual): frontend `cargo check` clean at each step. Full regression on bundle 1 (18:20–19:31): **591 passed**, 1 failed and 4 not run, all in spec 78 (test setup: the sample has no project groups; Jun starts without a print grant). Spec 78 reruns then found two real guide bugs, both fixed: focus left the guide when Back became disabled (now aria-disabled, one Next/Finish button), and a stale inline `transform` pushed the card off a phone (every position now sets all six properties). Final bundle, specs 05, 36 and 78 (19:38–20:34): **21 passed, 0 failed**. The 591 passes ran on bundle 1; the only later change is in `guide.rs`.
- Durations: implementation about 40 min (17:00–17:40); testing about 3 h (spec 05 alone is 40 min per run, the full suite 1.2 h, spec 78 six runs). Over the 45–90 min target because of the full regression and the two bugs the guide tests found.
- Live (owner approval, 2026-12-10): frontend only. `public` swapped for the tested bundle, old copy `public.pre-ux`; backend and database untouched; ready 200 and live serves the tested `index.html`.
- Known limits: the guide's state is per account per device; on phones it skips sidebar controls (they're in the menu); pressing J while it runs still navigates; the VIP's published-reports step shows only when a project has published reports; a person with no step on screen sees the guide close at once. Job Orders (J) still shows only while job orders or a request are waiting (FEATURES §5, spec 37).

## Financial sidebar: Ledger, BOQ, Purchases and Costing (owner request, 2026-12-10)

- Asked: "list them in the Financial sidebar". The pages already existed, but only inside a project (tabs and the Costing link), so with no project open they couldn't be found.
- Change: `financial::sections` adds the four entries; new route `/financial/open/:section` (`FinancialOpen`, `financial::OpenSection`) opens the only active project at that tab or Costing, asks which when there are several (last-opened first), and with none says so in place under the section's heading, with New project and Import a backup (live has no Financial projects yet, so this is what the owner sees first). The tab is chosen through the project's remembered tab (`fin-tab-{id}`). `same_page` tells the four entries apart. No new API, permission or migration.
- Tests: spec 11 (entries shown, picker marks the right entry, Ledger opens the Ledger tab, Costing opens costing, last-opened first); spec 36 route list 64 to 65 (not run: no shared style changed, per the new E2E testing policy). Not exercised: the one-project redirect and the no-projects state (the sample always has projects).
- Known limits: after a project opens, the sidebar marks Overview (as project pages already do); the choice lists active and audited projects only (closed ones stay behind the overview's status filter).
- Verification (actual): frontend `cargo check` clean; spec 11 run once on a fresh bundle: **3 passed, 0 failed** (13.3 s). Artifacts deleted after the run.
- Live (owner: "restart live once the tests pass"): frontend only. `public` swapped for the tested bundle, old copy `public.pre-fin-sidebar`; backend and database untouched; health 200, live serves the tested `index.html`, JS and wasm.
- E2E testing policy added to CLAUDE.md at the owner's request (no full suite unless asked; type-check first, then the one affected spec, once).

## Onboarding enhancement, batch 1: User Guide label (owner request, 2026-12-11)

- The guide button beside Change password now reads "User Guide" (sidebar, phone menu, account popover, Maytungkulin portal); the folded sidebar keeps the map icon, named "User Guide". The account row wraps, so Sign out drops to its own line in the 240 px sidebar. Files: `views/auth.rs` (`AccountActions`), comments in `components/guide.rs`.
- Tests (actual): frontend `cargo check` clean. Spec 78 on one fresh bundle: first run 6 passed, 1 failed (the new test measured the sidebar mid-animation), 2 not run. Fixes were in the test only (wait for the fold and drawer to settle, scope the phone click to the drawer); the new test then passed, and the 2 not-run tests passed (the workspaces test needs the earlier print-grant test, so they ran together). All 9 pass on this bundle. Artifacts deleted.
- Live: swapped in at the owner's request (rollback copy `public.pre-userguide`).

## Onboarding enhancement, batch 2: Page guides and the User Guide library (owner request, 2026-12-11)

- One engine, two kinds of tour: `components/guide.rs` keeps the Getting started tour (built from each person's access) and now runs page tours too (`Tour` with id, version, title and steps; a step can open a tab or a route first). Page tours store their version when finished (`sm-tour:{user}:{id}`).
- Registry: `components/tutorials.rs`, `for_route` is an exhaustive match over every route (no catch-all), so a new route does not build without a decision. Tours for about 62 pages across Construction, General Maintenance, Residential, Financial, Shared services and System; none for print, published-report and not-found pages. Steps reuse existing `data-testid`s; every selector was checked against the source (367 exact, 4 prefix).
- Shell: `PageGuideButton` above the account (sidebar), as an icon in the folded sidebar and the phone top bar; shown only where a tour exists. User Guide opens `LibraryModal` (Getting started, guides grouped like the sidebar, search, Done marks, Start opens the page first); the portal, outside the router, still starts Getting started directly.
- Assumptions for the cut-off section 6 of the brief: the library lists the open workspace plus Shared and Administration (other workspaces after switching, as the library says); record pages list a hint instead of a Start button.
- Found and fixed while testing:
  - A full-height control (Operations → Coverage) pushed the guide card off the top of the window. The card now sits at the window's foot when there is no room above or below.
  - Getting started waited 4.8 s on every absent step at its start, not only on its first step. Only a page tour's first step waits longer now.
  - On a phone, User Guide in the menu drawer opened the library under the drawer's backdrop. The drawer now closes first, and the library opens a moment later from the root scope, so focus returns to the menu button. The account popover closes too.
  - The zone page's guide pointed at cards a zone may not have. Its sections now carry `zone-projects`, `zone-maintenance` and `zone-team` (optional `testid` on `DocSection`).
- Tests (actual):
  - frontend `cargo check` clean.
  - New spec 79 (page guides): 4 tests. It tours every page in the Construction, Maintenance and Financial sidebars (39 pages, 2–14 controls lit each) and 11 record pages (3–14 lit), and fails on any write during a tour. It also covers the library (search, Start opens the page, Done mark, Escape returns focus to User Guide) and the phone top bar.
  - First run of specs 78 and 79: 2 failed and 11 did not run (the card position and the slow welcome steps). Second run: 7 passed, 2 failed and 4 did not run (the phone drawer and the zone guide). Rerun of the 7 affected tests by `--grep`: 7 passed.
  - Spec 36, once, reusing the bundle: 10 passed.
  - Audit follow-up: spec 79 now logs the lit titles. Every partly lit page was checked against the source; each missed step is a list that is empty on the sample data, a control that appears only after a check or a change, or the other audience's view (owner versus staff on Agenda and Handover). One step that a tour could never reach (Crew's Save bar) became text in the step before it.
  - Spec 79 now also tours Handover and the Infractions case, statement and person pages. Setup makes a category, a worker, a case and a statement through the API; the account gets `RecordInfractions` as a test grant.
  - A page with no heading (Handover before sign-off shows only an empty state) lit nothing, so Page guide did nothing visible there. A page tour's first step now falls back to the main area on its last try.
  - Final bundle: the record-page test passed, 15 pages lit 2–14 each.
  - The sidebar sweep (39 pages), the library and phone tests, the rest of spec 78 and spec 36 ran on the two bundles before it. Changes since then: the intro fallback, the Crew step, the menu-drawer close (drawer and top bar only), and the zone sections (record test reran).
  - Not exercised by any spec: the folded sidebar's Page guide icon, and running tours under Golden Gate (spec 36 renders every page in both designs but doesn't run tours).
  - Artifacts deleted; the e2e bundle keeps only its referenced wasm.
- Live (owner request, 2026-12-11): frontend swapped, no backend change. Health 200; the served index and wasm (`frontend_bg-dxhdc4e3a628b892863.wasm`) match the tested bundle. Rollback copy: `public.pre-pageguide`.

### Infractions sample in Load sample data (2026-12-13)

- Owner: "move the load data of infractions to port 8737 when we load sample data in Estate data page".
- `services::infractions_sample::load` runs after the workforce sample in `POST /api/settings/sample-data`, in its own transaction. It writes 5 categories, 4 action types, 2 thresholds and 7 cases (Reported, Investigation with a typed statement, Findings, Action approval with a proposed written warning, 2 Closed, Dismissed) against the sample workers by A#, dated back from today; one worker reaches the 90-day threshold. It goes through the IDM services, so references, sealed text and the audit trail are normal.
- The caller gets the IDM grants in memory only (they are off by default for every role); nothing is saved to the account's access. Worker A#s are sealed in the profile, so workers are read with `workforce::list_people`, not the plain column.
- The button's description and confirmation now name Infractions. No migration, permission or route change.
- Checks: backend and frontend `cargo check`, clippy clean in the new code, `infractions_tests` 14 passed (new: `the_sample_fills_every_stage`), spec 07 (Estate data) 4 passed on a fresh bundle.
- Live (owner: "restart live when the test passes"): backend and frontend swapped for the tested build. Dump first: `data/backups/sitemonitor-pre-idmsample-20261213-1857.dump`. Rollback copies: `target/release/backend.exe.pre-idmsample`, `public.pre-idmsample`. Health 200; exe, served index and wasm (`frontend_bg-dxhf4f8dc94125b554c.wasm`) match the tested build. Live data unchanged until someone presses Load sample data.

## Next action

Phases 25–31 are done and live. Nothing is committed: commit only when the owner asks. The rehearsal database and `data/rehearsal/` were deleted at the owner's request (2026-12-10). Carried forward: spec 60 test 4, Gate 3 parity, the NAS restore drill, real-data reconciliation, rate limits on exports outside Construction.

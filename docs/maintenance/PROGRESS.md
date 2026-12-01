# Construction and Maintenance Workspaces: Progress Log

| Phase | Status | Gate |
|---|---|---|
| 0: Audit and baseline | **Approved** 2026-12-01 (D1 to D7 as recommended) | Done |
| 1A: Workspace shell, classification, authorization | **Approved, committed** `d774029` (2026-12-01) | Done |
| 1B: Maintenance foundation | **Committed** `88a0888`; full regression 179/179. See sections 16 and 17. | Pre-approved by owner ("approved all phase … proceed to phase 2 to phase 7 after the phase 1B") |
| 2: Inspection encoding and the shared issue registry | **Committed** `5cc3173`; full regression 185/185. See section 18. | Pre-approved |
| 3: Work orders and accountability | **Committed** `445ebdb`. See section 19. | Pre-approved |
| 4: Preventive maintenance and specialized equipment | **Committed** `8fe4eac`; full regression (3 and 4) 193/193. See sections 20 and 21. | Pre-approved |
| 5: Emergency response and Overnight Duty | **Committed** `3d5fb42`. See section 22. | Pre-approved |
| 6: Alerts, dashboard and report snapshots | **Committed** on `feature/workspaces`. See section 23. | Pre-approved |
| 7: Security, backup and readiness | In progress | Production/NAS deployment still needs explicit approval | Pre-approved; production/NAS deployment still needs explicit approval |

Spec: `WORKSPACE_ARCHITECTURE.md` (governs), `PLAN.md`, `PAPER_FORMS.md`, `CLAUDE_INTEGRATION.md`.

`FEATURES_BASELINE.md` is byte-identical to `docs/FEATURES.md` (the 2026-12-01 audit). Its discrepancies are listed in section 2.

---

## 1. Working tree and safety

- **HEAD:** `6ac0f4d`.
- **Owner's uncommitted work, preserved:** worker deployment (`m20261126_000010`), `workforce_zones.rs`, map zoom/pan/aspect, 2-column duty roster, specs 21 and 22, the duty-swap test fix, and a one-line login subtitle edit in `views/auth.rs`.
- **Non-destructive copies in `~/tools/`:**
  - Working tree: `sitemonitor-worktree-backup-20261201/` (patch, untracked tar, HEAD).
  - Database dumps: `sitemonitor-backup-20261201-2009.dump` (live DB as found: 4 accounts, no estate or workforce data) and `sitemonitor-backup-20261128-0224.dump` (174 workers).
  - Uploads: `sitemonitor-uploads-backup-1201/`.
- **Current database:** the synthetic sample estate, left by the e2e baseline run. The live server is stopped. No production data was modified.
- **No commit, stash, reset or deployment** has been done.

### Superseded partial work (from the earlier v2.0 single-sidebar spec, this session)

Written before this spec replaced it. None of it has been deployed or run against the database (0 `maint_*` tables exist):

| File | State |
|---|---|
| `shared/src/maintenance.rs` (new), `shared/src/lib.rs` | Concern, intake, work-order, PM and inspection types plus pure rules; 9 unit tests pass |
| `shared/src/access.rs` | 8 maintenance permissions, VIP hard-block, 1 test |
| `shared/src/ws.rs` | `DataScope::Maintenance`, which **breaks the frontend build** (`sync.rs` non-exhaustive match) |
| `backend/src/migrations/m20261201_000011_maintenance.rs` + `mod.rs` | `maint_*` tables. **Registered, so it would run on the next start**, before approval. |
| `backend/src/routes/maintenance.rs` | Handlers; not wired into the router, not compiled |
| `backend/src/error.rs`, `backend/src/ws.rs` | `AppError::Conflict` (409) and `Hub::changed_staff`; both reusable |
| `docs/maintenance-integration-audit.md` | v2 audit; still accurate on architecture |

**Recommendation (decision D1):** move this work into a patch file under `~/tools/` and restore those files to the baseline. That keeps the tree buildable and stops schema changes before approval. Reuse its pieces deliberately in 1B to 3: the 409 conflict, staff-only WebSocket signal, atomic numbering, idempotent intake, optimistic versions, CSV formula-guard and timeline replay. Its separate concern registry is **not** reusable as-is, because the new spec requires one shared issue registry (D4).

## 2. Baseline (measured 2026-12-01, pre-maintenance tree)

| Check | Command | Result |
|---|---|---|
| WASM + backend build | `node scripts/build.mjs` | OK |
| Rust unit tests | `cargo test --release -p shared -p backend` | **52 passed** (41 backend, 11 shared) |
| E2E | `npx playwright test` (demo server) | **165 passed / 0 failed**, 23 spec files, 32.1 min (Chromium, plus WebKit for `@safari`) |
| Frontend host unit tests | `cargo test -p frontend` | **Pre-existing failure**: `Uuid::new_v4` is not available on the host build |
| Current tree (with superseded partial work) | `cargo check -p backend -p frontend` | Backend OK; **frontend E0004, a regression from my partial work** (see D1) |

**Discrepancies from FEATURES_BASELINE:**
- There are 23 specs and 165 runs, not 22 and 159: commit `6ac0f4d` added `23-duty-area-scroll`.
- The README still says "107 tests in 16 files".
- The `auth.rs` uncommitted edit isn't listed in the baseline.
- Everything else in the feature list was verified in code.

The first baseline attempt reused a live non-demo server on port 8737 and was void; it was re-run against a demo server.

## 3. Existing domain signals

- `work_items.stream`: `CapitalProject` | `RoutineMaintenance` | `ReactiveRepair` (`shared/src/models.rs:187`). Used in 11 files, including the owner document's "Block A capital / Block B maintenance", the progress updater's routine one-tap completion, and the 17:00 digest's routine lines.
- **Children with `work_item_id`, so domain derives from the parent:** `project_phases`, `site_photos` (→ `photo_call_outs`), `decision_alerts` (NOT NULL), `executive_handover_reports`, `timeline_event_records`, `manpower_ledger_entries`, `estate_agenda_items` (nullable), `notifications` (nullable).
- **Records with no parent:**
  - Agenda items: `event_type` ∈ {`TargetDeadline`, `IntrusiveMaintenance`, `RoutineMaintenance`, `VipSpecialOccasion`}.
  - Notifications: `kind` ∈ {`MorningRosterPrompt`, `DeadlineWarning`, `AnticipationCard`, `DailyDigest`, `General`}.
- **Shared and canonical:** `spatial_areas`, `base_map_versions`, `assets`, `asset_transfer_logs`, `equipment_reservations` (via agenda), `users`, `workers`, `workforce_*`, `estate_settings`.

**Classification preview** (read-only, synthetic sample estate):

| Table | Construction (`CapitalProject`) | Maintenance (`RoutineMaintenance`) | Ambiguous (`ReactiveRepair`) | No parent |
|---|---|---|---|---|
| work_items | 5 | 4 | 2 | — |
| decision_alerts | 2 | 1 | 0 | — |
| agenda items (linked) | 7 | 9 | 2 | — |
| agenda items (unlinked) | — | 1 (event type `RoutineMaintenance`) | — | — |
| site_photos | 7 | 1 | 0 | — |
| project_phases / handover | 20 / 1 | 0 / 0 | 0 / 0 | — |

## 4. Proposed feature ownership

| Construction | Maintenance | Shared core (canonical, not a workspace) |
|---|---|---|
| Capital projects, weighted phases, 99% sign-off, handover report | Routine and reactive work streams (legacy), inspections, paper forms SM-F01…F12 | Map versions, zones/sub-zones, Map Studio |
| Construction issues and decisions (photo, Draft-to-VIP) | Maintenance concerns (paper origin, no forced publication), work orders, verification | Personnel, Workforce, Service 5 pages and prints |
| Construction schedule, deadlines, crew allocation | PM plans, pools, elevators, utilities, readings | Equipment / asset registry |
| Project history and photos | Emergency incidents (linked to Overnight Duty), maintenance reports and history | Users, Access, Settings, notifications, scheduler, print, backup, audit |
| Owner Showcase (projects) | Owner Showcase (approved summaries only) | Overnight Duty roster (reused by emergency response) |

## 5. Classification and migration strategy (Phase 1A, proposed)

- **Rule source:** an explicit `domain` column only on records owned by a domain; children derive from their parent; shared records get no domain.
- **`work_items.domain`:** nullable `TEXT CHECK IN ('Construction','Maintenance')`. Backfill:
  - `CapitalProject` → Construction.
  - `RoutineMaintenance` → Maintenance.
  - `ReactiveRepair` → **left unset and queued for admin review** (D3).
- **`estate_agenda_items.domain`:** derived from the linked work item. Otherwise from `event_type`: `RoutineMaintenance`/`IntrusiveMaintenance` → Maintenance; `TargetDeadline` without a project → review; `VipSpecialOccasion` → shared (unset). Quiet Days stay shared.
- **`notifications.domain`:** derived from the work item. System notices (roster prompt, digest) stay shared.
- **`decision_alerts`, phases, photos, call-outs, handover, timeline, manpower:** no new column; derived from the work item (unambiguous).
- **New tables:**
  - `domain_reviews`: record, proposed domain, reason, decided by and when; restricted to admins.
  - `domain_changes`: an audited, append-only log of domain reassignments.
- **New column:** `users.last_workspace`, nullable.
- **Unclassified records** are visible only to admins in a review queue until they're classified. Filters switch on only after the counts reconcile.
- **IDs, URLs, timestamps and links are unchanged.** Every change is additive (new nullable columns, new tables, indexes). `down()` drops only the new objects.
- **Backup compatibility:**
  - Today, package restore rejects any schema mismatch (pre-existing). I'll allow restoring known-compatible older schemas (`000009`, `000010`), with domain backfill on restore.
  - Tests: old-package restore, new round trip, failed-restore rollback.
- **Before migrating:** `pg_dump -Fc` and an encrypted package; migrate on a copy first, then compare counts and relationships.

## 6. Proposed navigation and routes

- **Workspace switcher** under the brand, with a persistent label ("Construction" / "Maintenance"). Users with one workspace see the label only. The last workspace is remembered per account; switching never grants a role.
- **Construction** keeps every existing URL: `/`, `/projects/:id`, `/handover/:id`, `/decisions`, `/agenda`, `/archive`, `/crew`. Bookmarks keep working; list pages default to the Construction filter.
- **Maintenance:** a new `/maintenance/*` namespace.
  - Overview: `/maintenance`.
  - Later phases: `/maintenance/zones`, `/monitors`, `/inspections`, `/forms`, `/concerns`, `/work-orders`, `/pm`, `/assets`, `/pools`, `/elevators`, `/utilities`, `/emergency`, `/reports`, `/history`.
- **Legacy routine jobs** at `/projects/:id` resolve to the Maintenance workspace after an authorization check (no broken links).
- **Shared pages stay put:** `/workforce`, `/personnel`, `/operations`, `/map-studio`, `/equipment`, `/people`, `/access`, `/settings`, `/clinic`. They keep return context to the active workspace.
- **API:** existing endpoints gain a server-enforced `?domain=` filter; new maintenance endpoints live under `/api/maintenance/*`. WebSocket change signals carry a domain, and maintenance signals are never sent to VIP connections.
- **Feature flag:** a Maintenance module switch, reusing the Clinic module mechanism in Access → Modules. It's off until 1B, so no unfinished maintenance UI shows.

## 7. Permissions (proposed)

- **Workspace entry:** `AccessConstruction` and `AccessMaintenance`. Entry alone never grants records.
- **Existing permissions:** `ManageProjects`, `UpdateProgress`, `RaiseIssues`, etc. keep governing the existing work-item flows in whichever domain owns the record.
- **Later phases:** granular, deny-by-default grants:
  - Assign monitors.
  - Issue forms, encode inspections, review inspections.
  - Manage concerns, assign work, log work, verify work (no self-verification, enforced on the server).
  - PM, asset readings, incidents, maintenance reports/export, maintenance settings.
- **VIP:** approved summaries and existing decisions only, never internal maintenance records.
- **Unchanged:** `ManageAccess` self-removal and last-admin guards.
- **Default mapping:** see D2.

## 8. Reuse, extend or build new

| Need | Decision |
|---|---|
| Zones, personnel, assets, users, roster | **Reuse** (canonical) |
| Work items (legacy routine/repair) | **Extend** with `domain`; keep their phases and proof-photo flow |
| Maintenance work orders | **New linked entity**, optionally referencing a work item. The lifecycle (awaiting materials, verification, contributors) doesn't fit weighted phases; decide in Phase 3. |
| Issue registry | **Extend `decision_alerts`** as the single registry (D4): domain, origin (photo/paper), internal lifecycle, nullable `work_item_id`. The photo flow and Draft-to-VIP stay unchanged. |
| Calendar / Quiet Days | **Extend** agenda with `domain` and labels |
| Notifications | **Extend** with `domain`; emergency alerts are shown across workspaces |
| Scheduler | **Extend** later (Phase 6) with persisted occurrence keys and catch-up |
| Print | **New** maintenance templates; the Service 5 kit is untouched |
| Backup / snapshots | **Extend** package tables and schema compatibility |
| Offline queue | **Reuse**: it replays generic method/path/body as the same user, and the server re-checks. New maintenance writes are online-only (no client-side IDs). On a workspace switch, queued writes keep their original path. |

## 9. Security and infrastructure review

| Area | Finding |
|---|---|
| Auth | Every route is guarded by `auth::guard`. `CurrentUser::require` and `require_zone` exist; the Site Monitor zone scope comes from `users.assigned_area_ids`. |
| WebSocket | `DataChanged` carries no payload but goes to all roles. A domain-aware, role-filtered signal is needed for maintenance. |
| Offline | Queued writes are encrypted with WebCrypto (on HTTPS or localhost) and replayed through the normal API, so permission revocation is enforced server-side on replay. |
| Scheduler | Matches `HH:MM` once a minute and dedupes notifications by key. **No missed-job catch-up after downtime** (pre-existing). |
| Print | Service 5 kit (generated) plus `print_with()`; maintenance needs its own templates. |
| Backup | `.smpkg` covers the estate `TABLES`, workforce and uploads. Restore requires an identical schema (pre-existing limitation). |

## 10. Issues: pre-existing vs mine

**Pre-existing:**
1. Frontend host tests don't build (`uuid::new_v4`).
2. The scheduler has no catch-up after downtime.
3. Package restore needs an identical schema.
4. `decision_alerts.work_item_id` is NOT NULL, so location-only issues can't be recorded.
5. `DataChanged` signals reach VIP sockets (scope names only).
6. README test counts are stale.
7. NAS deployment is unverified.
8. Two intentional Service 5 quirks.
9. The live database was empty before this work.

**Caused by my superseded partial work:** the frontend build break, and the registered-but-unapproved migration `000011` (D1).

## 11. Checkpoint and rollback

- Before 1A, commit the owner's existing uncommitted work to a branch (for example `checkpoint/pre-workspaces`), with approval (D5).
- **Each phase runs in this order:**
  1. Dump.
  2. Migrate a copy.
  3. Reconcile counts.
  4. Run the full e2e suite.
  5. Update this log.
  6. Stop for approval.
- **Rollback:** the migration's `down()` (new objects only), or restore the dump, then run the previous binary.

## 12. Decisions needed

| # | Decision | Recommendation |
|---|---|---|
| D1 | What to do with the superseded v2 partial code | Move it to a patch file under `~/tools`, restore those files, reuse its pieces in 1B to 3 |
| D2 | Default workspace access | Office Admin and Site Monitor get **both** workspaces (today they can already reach routine and repair jobs, so removing that would be a regression). VIP: Construction summaries plus approved maintenance summaries. New maintenance capabilities are deny-by-default. |
| D3 | Legacy `ReactiveRepair` | Admin review queue (or approve "ReactiveRepair → Maintenance" as a rule) |
| D4 | Issue registry | Extend `decision_alerts` as the single registry (nullable `work_item_id`, domain, origin, internal lifecycle) instead of a second table |
| D5 | Checkpoint | Approve a checkpoint commit or branch of the existing uncommitted work before 1A |
| D6 | Database to use afterwards | Restore the empty 2026-12-01 state, the 2026-11-28 data (174 people), or keep the sample estate for development |
| D7 | Estate timezone | Server local time today; confirm Asia/Manila |

## 13. Phase 0 decisions as applied

- **D1:** the superseded v2 code is saved in `~/tools/sitemonitor-superseded-v2-20261201/` and the tree is restored. Afterwards the tree built again, at exactly the owner's 25 files.
- **D2:** Office Admin, Site Monitor and VIP default to both workspaces (no regression). New maintenance capabilities will be deny-by-default (from 1B).
- **D3:** reactive repairs go to the admin review queue.
- **D4:** issue registry extension is deferred to Phase 2 (no schema change in 1A).
- **D5:** checkpoint commit `2246bf9` on branch `checkpoint/pre-workspaces`; `main` untouched. Phase 1A work is on `feature/workspaces`, uncommitted.
- **D6:** the sample estate is kept for development; data restore is to be confirmed by the owner at the gate.
- **D7:** estate time = server local time (Asia/Manila).
- **Owner rule added:** existing Construction report formats are not modified. Verified: no print, report, digest or scheduler file is in the 1A diff.

## 14. Phase 1A: implementation record (2026-12-01)

### What was built

| Area | Change |
|---|---|
| Schema | `m20261202_000011_workspaces`, additive only. Nullable `domain` on `work_items`, `estate_agenda_items` and `notifications`; `users.last_workspace`; tables `domain_reviews` (review queue) and `domain_changes` (append-only audit); 4 indexes. |
| Classification | `services/domains.rs` `reconcile()` is idempotent and runs at start-up, after sample load, reset-sample, package restore, and project or schedule-item creation. Rules: `CapitalProject` → Construction; `RoutineMaintenance` → Maintenance; `ReactiveRepair` → review queue; schedule items and notices follow their project; unlinked maintenance event types → Maintenance; unlinked deadlines → review; owner occasions and Quiet Days are shared. |
| Classification by an admin | `POST /api/workspaces/classify` (ManageSettings, reason required): logged in `domain_changes`; children follow. Linked schedule items must be classified through their project. |
| Permissions | `AccessConstruction` and `AccessMaintenance` in a new "Workspaces" matrix group (29 permissions). Defaults: all three roles get both. |
| Server enforcement | `User::sees_domain` / `CurrentUser::require_domain`. `require_job` now checks the project's workspace for every role (404 when not allowed). Lists filtered: `/work-items`, `/decisions`, `/agenda`, `/estate/map` (zone status), `/activity`, `/photos/updates`, `/callouts/open`, `/notifications`. Detail and mutations checked: work items (detail, update, cancel, delete, sign-off, phases, tasks, delays), issues (update, review, publish, respond, delete), photos and call-outs, agenda (create linked, update, delete, reschedule). |
| View filter | `?domain=Construction|Maintenance` returns that workspace plus shared and unreviewed records; always intersected with permissions. |
| Workspace memory | `PUT /api/auth/workspace` (only an allowed workspace; switching grants nothing) → `users.last_workspace`. |
| UI | Access → Modules → **Construction and Maintenance workspaces** switch (off by default, like Clinic). While on: the switcher under the brand (desktop sidebar and phone drawer, a radio group), a workspace chip on the phone top bar, the workspace in the browser tab title, and a sidebar with the open workspace's pages (Overview/Today, Issues, Schedule, History, Crew) followed by **Shared services** (Map Studio, Equipment, Personnel, Workforce records, Operations, Clinic). Lists reload for the workspace. A deep link to a project opens its workspace. Settings → **Workspaces** holds the review queue (reason per decision). Ctrl+K follows the sidebar. |
| Owner | VIP keeps the Showcase unchanged: no switcher, both kinds of work as before. |
| Backup | `domain_reviews` and `domain_changes` are in packages and in Clear data. Packages from schema `000009`/`000010` now restore and are reclassified. |

**Not in 1A (by design or deferred):**
- No new maintenance features are exposed.
- The notification centre doesn't yet show a domain badge (notices are filtered by permission; shared notices show everywhere). Planned with Phase 6 alerts.
- Changing a project's stream later does not change its domain; domain changes go through the audited classify endpoint.

### Verification (actual results)

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **53 passed** (41 backend, 12 shared incl. the new workspace rules test) |
| `node scripts/build.mjs` (WASM + release backend) | OK |
| `e2e/tests/24-workspaces.spec.ts` | **7/7 passed**: classification when off; per-workspace lists plus unreviewed in both; switcher, title, sidebar, remembered across reload; deep link switches workspace; admin classify with required reason, 403 for non-admin, decision kept; revoked Maintenance gives 404 on detail and mutations, hidden from lists and the map, 403 on switching, label-only UI; VIP unchanged |
| Migration rehearsal on a scratch copy of the 2026-11-28 data (174 workers, no estate records) | Migrated to `000011`; 174 workers intact; `audit-data`: 13,686 records, 0 plain |
| Rollback rehearsal | The pre-1A binary **refuses to start** on a migrated DB ("migration … is missing"), so a binary-only rollback is not possible. The `down()` SQL plus deleting the `seaql_migrations` row let the pre-1A binary start with 174 workers intact. The scratch DB was then dropped. |
| Old package (`000010`, made by the pre-1A binary from the sample estate) into 1A | Restored (HTTP 200); 5 Construction, 4 Maintenance, 2 queued |
| New package round trip | Restored; the classified record and its `domain_changes` reason are kept |
| Full regression, run 1 (`npx playwright test`, all 24 specs) | **172 passed / 0 failed** (165 baseline runs plus 7 new), 32.7 min, Chromium plus WebKit `@safari`. Workspaces off for every spec except 24, so 1–23 confirm that nothing changes while the module is off. |
| Browser check (Playwright MCP, desktop 1440×860, Maintenance) | **Found a defect:** right after sign-in, the overview showed a Construction owner note and an unscoped crew count. Cause: the first list load ran before the settings arrived (unscoped) and was never reloaded; `/photos/updates` and `/callouts/open` had no view filter. **Fixed:** one `use_workspace_reload` effect reloads the scoped lists whenever the open workspace changes (including when the settings first arrive), and both endpoints take `?domain=`. Re-checked: 5 crew across 5 jobs, 0 Construction notes. "Parking Conversion" still appears only as the shared zone's own name, which is correct. Spec 24 gained this check (7/7). |
| Full regression, run 2 (after the fix) | **172 passed / 0 failed**, 37.3 min. Unit tests re-run on the final code: **53 passed**. |

### Rollback procedure (Phase 1A)

1. Stop the app.
2. Run the migration's `down()` statements, then `DELETE FROM seaql_migrations WHERE version = 'm20261202_000011_workspaces'`. Alternatively, restore the pre-upgrade `pg_dump`.
3. Start the previous build.

Packages made after 1A contain `domain_*` keys and won't restore into a pre-1A build (its schema check is strict).

## 15. Phase gates

- Phase 1A was approved and committed (`d774029`).
- The owner then pre-approved Phases 1B to 7: "i approved all phase, please proceed to phase 2 to phase 7 after the phase 1B".
- Each phase is still verified, logged here and committed separately on `feature/workspaces`.
- Nothing is pushed or deployed without explicit approval.

## 16. Phase 1B: maintenance foundation (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261203_000012_maintenance_foundation`, additive. Tables: `maint_monitor_assignments`, `maint_templates` (unique slug+version), `maint_schedules`, `maint_occurrences` (unique `occurrence_key`), `maint_serials` (counters), `maint_forms` (unique serial; at most one live form per occurrence via a partial unique index), `maint_form_events` (append-only). Included in packages and in Clear data; packages from `000011` still restore. |
| Permissions | `ViewMaintenance`, `AssignMonitors`, `ManageInspectionTemplates`, `IssueForms` in a new **Maintenance** group. **Denied by default for every role.** Never effective for VIP (filtered in `AccessOverrides::effective`, and again by `need()`). 33 permissions in total. |
| Locations | The existing nested map areas (estate → zone → sub-zone → room) are reused; no new location registry. Archived zones stay readable and take no new assignments, schedules or forms. |
| Monitors | Effective-dated primary (zone or sub-zone, by level) and backup assignments. No overlapping primaries of the same role and zone (serialized with a table lock; 409 on conflict). Ending needs a date and a reason; history is never rewritten. Coverage for any day flags gaps and overlaps. Monitoring is a separate record from work-area and crew assignment. |
| Checklists | Versioned SM-F01. The proposed checklist is seeded as a **draft awaiting approval**. Published versions never change; a new version is a draft; publishing retires the previous one; one draft at a time. |
| Schedules | Daily or weekly per zone, with a due time and a fixed inspector or the zone monitor on the day. Changes apply going forward: ending a schedule marks later unissued inspections Excepted (kept). |
| Occurrences | Generated for up to a month at a time, exactly once per schedule and day, pinned to the checklist version in force. The inspector is resolved from the schedule, then the area's or parent zone's primary monitor, then a backup; unassigned ones are reported. "Not applicable" needs a reason. |
| Paper forms | `SM-F01-YYYY-NNNNNN` serials from an only-increasing counter, never reused. Issue (one live form per inspection), print, reprint (reason, count logged), return (who received it; lateness kept), void (reason; the inspection can be reissued with a new serial), missing (reason; can still be returned later). Every step is in `maint_form_events`. |
| UI (Maintenance workspace only, for people with a maintenance permission) | **Monitor assignments** (coverage by day with Gap and Overlap flags, history, assign and end). **Paper forms** (Inspections: plan, select, issue and print; Register; Checklists; Schedules). A4 grayscale SM-F01 print with Filipino-first labels, the serial on every page, and the "blank is not OK" rule printed on the form. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **57 passed** (41 backend, 16 shared, incl. the overlap, due-date, serial, VIP-block and deny-by-default tests) |
| `node scripts/build.mjs` | OK |
| `24-workspaces` + `25-maintenance-foundation` | **14/14 passed** |
| Full regression | **179 passed / 0 failed** (33.3 min, all 25 spec files). See section 17. |

## 17. Phase 1B regression (2026-12-02)

`npx playwright test` on the committed 1B tree (`88a0888`): **179 passed / 0 failed**, 33.3 min. Workspaces stay off for specs 1 to 23, so they confirm that Construction is unchanged.

## 18. Phase 2: inspection encoding and the shared issue registry (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261204_000013_inspections_concerns`, additive. `decision_alerts.work_item_id` becomes nullable and gains nullable `domain` and `origin` columns. New tables: `maint_concern_details` (1:1 with the issue; SM-F02 serial unique when present), `maint_concern_events` (append-only history), `maint_inspections` (one row per form revision), `maint_inspection_answers`. `down()` deletes the project-less rows before restoring NOT NULL. Included in packages and in Clear data; packages from `000011` and `000012` still restore. |
| One issue registry (D4) | A maintenance concern is a `decision_alerts` row with no project, `domain = Maintenance` and `origin = Paper`, plus its details row. Every Construction list, count and status query filters `work_item_id IS NOT NULL`, so concerns never appear in Construction, in the owner's view, or in Construction reports. Construction report formats are unchanged. |
| Permissions | `EncodeInspections`, `ReviewInspections`, `ManageIssues`. Denied by default; never effective for VIP. |
| Encoding | Only a returned paper form can be encoded, under the encoder's own account. "Blank is not OK": N/A and Not inspected need the reason written on the form; a defect needs an observation. Drafts save idempotently with an optimistic version (409 on a stale edit). Times can't be in the future. Submitting needs the inspector and the start time; the form and the inspection become Encoded. |
| Defects to concerns | Each defect either links to an open concern a person picked (same place suggestions; never automatic), joins the concern of the same SM-F02 slip, or opens a new concern (P3 unless a priority was written). The observation, form serial and line stay on the concern's history. |
| Review | Never by the encoder (403). Returning needs a reason; the correction is a new revision and the original is kept. |
| Concerns | SM-F02 slips are encoded once (409 on a repeat serial). Triage sets priority, owner and target; changing the priority or an existing target needs a reason, and every change is in the history. **Send to owner** is explicit (ManageIssues plus PublishDecisions), links a project and puts the issue in the existing office review queue as a draft; nothing is published automatically and the maintenance status is unchanged. |
| UI | **Inspections** (to encode, submitted, accepted; the encoder modal mirrors the paper lines) and **Concerns** (list, new SM-F02 slip, detail with observations, history and triage). The send-to-owner action is API-only in this phase. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **60 passed** (41 backend, 19 shared, incl. the checklist-answer rules) |
| `node scripts/build.mjs` | OK |
| `24` + `25` + `26-inspections-concerns` | First run 19/20: the encoder UI test typed today 08:00, which was still in the future before 08:00 local, and the server correctly refused it. The test now uses yesterday. Re-run: spec 26 **6/6 passed**. |
| Full regression (after the commit `5cc3173`) | **185 passed / 0 failed**, 36.8 min |

Phase 3 and 4 shared types and permissions (`AssignWork`, `LogWork`, `VerifyWork`, `ManagePlans`, `RecordReadings`) are already in `shared`, because the frontend and backend read lists are shared. Their routes, pages and migrations are not registered in this commit.

## 19. Phase 3: work orders and individual accountability (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261205_000014_work_orders`, additive: `maint_work_orders` (numbered `WO-YYYY-NNNNNN` from the shared counter), `maint_work_order_issues` (a work order covers one or more concerns), `maint_work_assignees`, `maint_work_logs` (SM-F05), `maint_work_materials`, `maint_verifications` (SM-F06), `maint_work_events` (append-only). In packages and Clear data; packages from `000013` restore. |
| Assignment is not participation | Assignees and the lead are recorded separately from contributions. Only a logged contribution (who, what, start and end, never in the future) counts as work, and a work order can't be completed without one. A person's contributions are listed by `/maintenance/work-logs?worker=`. |
| Stages | Awaiting assessment, assigned (needs a lead), in progress, waiting for materials, approval or a contractor (reason required), made safe (reason required), awaiting verification. Optimistic versions (409 on a stale change). Closing happens only through verification. |
| Verification | Recorded by someone with Verify work. The verifier must not have contributed to or led the work (403), and the account that completed it can't record its verification (403). A fail needs the remaining defects and sends the work back. |
| Reopen and cancel | Reopening a closed work order needs a reason, keeps the earlier closure in the history and brings its concerns back to in progress. Cancelling needs a reason and both Assign work and Manage concerns; the canceller is recorded as approver. |
| Concerns follow their work | Each linked concern's status is derived from all of its live work orders (assigned, waiting, made safe, in progress, awaiting verification, closed) and every change lands on the concern's history. A cancelled work order doesn't close its concern. |
| UI | **Work orders**: list (open only by default), new work order from open concerns, detail with stage buttons, assign-a-lead step, contributions and materials, independent verification, reopen, cancel, history, and an A4 SM-F04/05/06 print. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **60 passed** |
| `node scripts/build.mjs` | OK |
| `24` to `27` | 24 to 26: **20/20**. 27: first run failed in the test itself (it read `row.order.id`, but the row flattens the order into `row.id`); after fixing the test, **4/4 passed**. |
| Full regression | Deferred to the Phase 4 build, to cover Phases 3 and 4 together. |

## 20. Phase 4: preventive maintenance and specialized equipment (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261206_000015_preventive_assets`, additive: `maint_asset_profiles` (1:1 with the shared equipment registry), `maint_reading_limits` (versioned), `maint_readings`, `maint_service_records`, `maint_pm_plans`, `maint_pm_occurrences` (unique key per plan and day). In packages and Clear data; packages from `000014` restore. |
| Equipment stays canonical | Pools, elevators, UPS, gensets and water purification are the existing Equipment records plus a maintenance profile (kind, indoor or outdoor pool, model, contractor, certificate, next service). No second registry. |
| Limits | No built-in "safe" values. Each set of limits is approved by a named qualified operator, versioned, and applies to readings from then on; earlier readings keep the version they were checked against. Suggested parameters per kind (indoor pools: humidity; outdoor pools: stabilizer) are only prompts. |
| Readings | Recorded as written (operator, time, values, observations, chemical additions, form serial) and never corrected. Values outside the limits in force are flagged for a retest and follow-up; a retest must follow a reading of the same equipment. Not in the future; numbers only. |
| Service and status | Service, inspection, breakdown, return to service and certificate records. A breakdown takes the equipment out of service; only a return to service with a named authorizer puts it back, and the profile form can't change that status. Certificates update the profile's number and expiry. Nothing controls equipment. |
| Preventive plans | Plans by zone (and optionally equipment) with an interval, a window and a qualified role. Tasks are generated once per plan and day (re-running creates nothing new); tasks past their window are marked Missed and kept, and can still be recorded as done late. Deferring needs a reason. Disruptive plans are flagged when a task falls on a Quiet Day (the owner's booked occasions); emergencies are handled outside plans. |
| UI | **Equipment care**: equipment with kind, zone, next service and certificate (amber within 30 days, red when past), out-of-service flag and last reading; a card per item with the profile, approved limits, a reading form (SM-F08/09/10), service records and history. **Preventive plans** tab: add a plan, generate the next 30 days, tasks with done (by whom) and defer. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **60 passed** (incl. `limits_and_pm_dates`) |
| `node scripts/build.mjs` | OK |
| `24` to `28` | 24 to 27: **21/21**. 28: first run failed in the test setup (`/api/assets` returns `{ assets: [...] }`); after fixing the test, **4/4 passed**. |
| Full regression (Phases 3 and 4) | **193 passed / 0 failed** (specs 01 to 28), 38.7 min. See section 21. |

## 21. Phases 3 and 4 regression (2026-12-02)

`npx playwright test` on `8fe4eac` (spec files 01 to 28; the later specs belong to phases not yet registered): **193 passed / 0 failed**, 38.7 min. Workspaces stay off for specs 01 to 23, so Construction is unchanged.

## 22. Phase 5: emergency response linked to Overnight Duty (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261207_000016_incidents`, additive: `maint_incidents` (numbered `INC-YYYY-NNNNNN`; an SM-F07 serial is recorded once), `maint_incident_responders`, `maint_incident_events` (append-only timeline), `maint_turnovers` (SM-F12). It also widens the `decision_alerts.origin` check to allow `Incident`; `down()` maps those back to `Paper` before restoring the old check. In packages and Clear data; packages from `000015` restore. |
| Permissions | `ViewIncidents` and `ManageIncidents` (Maintenance group, 43 permissions in total). Denied by default, never effective for the owner, and **not** implied by View maintenance: incident records are restricted. |
| Roster link | Each incident belongs to its duty night: the night runs from the evening into the morning, so anything before noon belongs to the previous day's night (an incident at 02:15 is the previous evening's duty). The people rostered that night are read from the existing Overnight Duty records and kept with the incident as a snapshot, so later roster edits don't rewrite it. Incidents outside the covered hours (earliest rostered shift start to 06:00) are flagged. The roster is read through the workforce service because personnel records are encrypted at rest. |
| Timeline | Dispatch, acknowledgment, arrival, made safe and closing times must follow each other and can't be in the future. Correcting a time already recorded needs a note. Responding needs a dispatch time; made safe needs the time and how; closing needs the time and the turnover notes. Closed incidents don't change. Every change is on the timeline with what changed. |
| Follow-up | An incident can open one linked maintenance concern for the repair (origin `Incident`), which then follows the normal concern and work order flow. |
| Turnover | The morning turnover (SM-F12) names the outgoing and incoming duty and lists every incident still open automatically. The incoming duty acknowledges it under their own account; the writer can't. |
| Not in the app | No rescue instructions and no alarm: the page says to call through DECT, security and emergency services first. Coverage from 18:00 to 21:00 is an open decision for the owner (see RUNBOOK section 7). |
| UI | **Emergency response** (shown only with an incident permission): incidents list with duty night and out-of-hours flag; record an incident; the record with roster, responders, time buttons, actions, made safe, close, open a concern, timeline and an A4 SM-F07 print. **Turnover** tab: tonight's Overnight Duty, record the turnover, acknowledge. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **62 passed** (41 backend, 21 shared, incl. `nights_cross_midnight` and `timeline_and_status_rules`) |
| `node scripts/build.mjs` | OK |
| `24` to `29` | 24 to 28 and the first three tests of 29: **31/31**. The page test in 29 first timed out in the test itself: it pressed Escape twice, but after the print preview closes the incident dialog doesn't have focus, so the second Escape did nothing. The test now clicks Close. Re-run: **4/4 passed**. |
| Found before testing | Overnight Duty and personnel records are encrypted at rest, so filtering them in SQL (`data->>'dateStr'`) would never match. The roster (and the Phase 6 vacant-post rule) read them through the workforce service instead. |

Follow-up (not blocking): when a dialog opened on top of another closes, focus should return to the one underneath so Escape keeps working from the keyboard.

## 23. Phase 6: alerts, dashboard and report snapshots (2026-12-02)

| Area | Change |
|---|---|
| Schema | `m20261208_000017_alerts_snapshots`, additive: `maint_alerts` (unique `rule:record:window` key; a snooze must carry a reason) and `maint_report_snapshots` (unique kind and period). In packages and Clear data; packages from `000016` restore. |
| Rules | Missed inspection; concern not yet triaged; concern past its target date; work order with no progress for a week; completed work not verified after two days; service due within 7 days; certificate expiring within 30 days; reading outside limits with no retest; missed preventive task; incident open for more than 12 hours; Overnight Duty post with fewer people than it needs tonight. |
| Alert life | One alert per rule, record and window, ever (re-running finds nothing new). The escalation level counts whole acknowledgment-target periods since the condition began (escalating never resets the age), up to 3, and stops once someone acknowledges it. Snoozing needs a reason and lasts at most 7 days; P1 alerts can't be snoozed. When the condition clears, the alert is resolved and kept. |
| Targets | Proposed P1 5 min, P2 30 min, P3 1 day, P4 3 days, stored in the estate settings (`maint_alert_targets`; defaults apply to existing settings). |
| Who sees what | Alerts follow the zone scope; incident alerts need the incident permissions. Alerts stay on the maintenance page and refresh live over the WebSocket; they are not sent through the role-wide notification centre, which would show them to Construction-only office staff. |
| Scheduler | The existing minute tick gains a maintenance block, only while the workspaces module is on: a sweep every five minutes, and snapshots at 06:00 (plus the week on Mondays and the month on the 1st) and 18:00. The 00:00, 07:00, 07:30 and 17:00 jobs are unchanged. |
| Snapshots | Frozen estate-wide counts (concerns by priority, overdue, closed; work orders open, awaiting verification, closed; inspections due, encoded, missed; preventive due, done, missed; incidents; readings outside limits; equipment out of service; live and escalated alerts). One per period, whether taken by the scheduler or the office's "take now". Office only: zone-limited monitors don't read estate-wide counts. Construction reports are untouched. |
| UI | **Alerts & reports**: today's counts, alerts with acknowledge, snooze (with a reason) and a link to the record, "Check now", and snapshots with an A4 print. |

**Verification:**

| Check | Result |
|---|---|
| `cargo test -p shared -p backend` | **65 passed** (41 backend, 24 shared, incl. escalation age, snapshot periods and snooze expiry) |
| `node scripts/build.mjs` | OK |
| `24` to `30` | **36/36 passed** on the first run |

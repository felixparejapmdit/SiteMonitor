# Construction and Maintenance Workspaces: Progress Log

| Phase | Status | Gate |
|---|---|---|
| 0: Audit and baseline | **Done, awaiting approval** (2026-12-01) | Owner review of this file |
| 1A: Workspace shell, classification, authorization | Not started | — |
| 1B to 7 | Not started | — |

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

## 13. Next step

Phase 1A starts only after approval of D1 to D7.

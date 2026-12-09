# Construction Progress: integration audit

Audit date: 2026-12-09. Read-only. This audit compares `docs/construction-progress/` (PLAN, UI_UX_SPEC, DOMAIN_AND_DATA, ACCEPTANCE) with the repository. Current-state evidence and file references are in [SITEMONITOR_CURRENT_STATE.md](SITEMONITOR_CURRENT_STATE.md) (cited as **CS §n**). UI detail is in [CLASSIC_UI_UX_AUDIT.md](CLASSIC_UI_UX_AUDIT.md).

## 1. Executive assessment

The module can be built inside the existing Construction workspace without a new application, database, authentication system or stack. The proposal's caution about Rust/WASM does not apply: Rust/WASM is already the approved stack.

**Strong foundations:**
- projects, zones, stable personnel IDs and workspace + zone authorization;
- idempotent writes and fixed-decimal quantities (`quantity_e4`, `Cents`);
- the weighted-phase progress engine;
- the Maintenance patterns for verification, revisions, approvals, alert deduplication and escalation, and append-only audit (from IDM).

**The core domain is mostly new:**
- quantity-based leaf activities and accomplishment events;
- daily reporting obligations with publication;
- baselines, dependencies and forecasting;
- an authoritative stock ledger with reservations.

**Prerequisites:**
- per-project access, field-level visibility, and version/archive columns on `work_items`.

**Before any code:**
- the uncommitted phases 02–24 need committing;
- four product decisions are needed: the 99% lock, material/price ownership, navigation names, and the correction window.

**Classification summary (66 requirements):**

| REUSE | ENHANCE | INTEGRATE | NEW | PRESERVE | CONFLICT | UNVERIFIED |
|---|---|---|---|---|---|---|
| 6 | 19 | 7 | 25 | 4 | 3 | 2 |

Effort: XS < ½ day, S ≈ 1–2 days, M ≈ 3–5 days, L ≈ 1–2 weeks, XL > 2 weeks. These are relative sizes for planning, not commitments. The batches (B0–B6) are defined in §9.

## 2. Feature comparison matrix

Columns: Class · Existing equivalent and evidence · Required change · Depends on · Main risk · Effort · Batch · Confidence (H/M/L).

### 2.1 Projects, structure and progress

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 1 | Guided setup, draft before activation, templates (general, interior, waterproofing, E/M, custom), duplicate without actuals | ENHANCE | `ProjectModal` with phases and weights (`frontend/src/views/project_editor.rs:112,142-164`); status `Planning` exists (`shared/src/models.rs:402-411`). No templates. | Template tables (versioned, like `maint_templates UNIQUE(slug,version)`); a draft state or reuse of Planning; a multi-step editor | 3, 43 | Changing the editor affects existing projects | M | B1 | H |
| 2 | Category construction / renovation / remediation | ENHANCE | Only stream (CapitalProject / RoutineMaintenance / ReactiveRepair) decides the workspace (`shared/src/models.rs:323-379`; `backend/src/services/domains.rs`) | Additive `work_items.category` with a CHECK. Keep stream as the workspace key. | D1 | Remediation work is currently a ReactiveRepair routed to Maintenance or review | S | B1 | H |
| 3 | WBS: project > phases/packages > measurable leaf activities with ID, quantity/unit, method, weight, duration, calendar, resources, criteria | ENHANCE | Flat `project_phases` with weights only (CS §5.1) | Keep phases as work packages; add `cp_activities` beneath them. Backfill one milestone activity per existing phase so legacy progress is unchanged. | 48 | A backfill error would change the progress shown on live projects | L | B1 | H |
| 4 | Weighted physical progress Σwᵢ·fᵢ, fixed decimal, reject invalid weights/quantities and duplicate events | ENHANCE | Integer Σ of completed phase weights (`shared/src/labels.rs:352-361`); validation of the 100% sum (`backend/src/routes/work_items.rs:311-330`) | Fractional roll-up in `shared` using e4 fixed decimal (`shared/src/money.rs` conventions); unit tests for the 56% example and invalid input | 3, 7 | Two progress engines during the transition | M | B1 | H |
| 5 | Physical, verified and accepted kept distinct; "no false 100%" | **CONFLICT** | Display lock at 99% until sign-off (`shared/src/labels.rs:365-371`); `calculated_progress` stores the locked value (`backend/src/services/progress.rs:72-87`) | Decide: keep the lock, or show 100% physical with an "awaiting acceptance" label (proposal) | D2 | The VIP pages and handover report rely on the 99 rule | S | B1 | H |
| 6 | Planned progress, dashed planned marker, variance in percentage points | NEW | No planned dates per phase; one TargetDeadline agenda item per project (`backend/src/routes/work_items.rs:51-65`) | Planned fractions from the baseline (14) and calendars; linear fallback when there's no curve | 14 | Calendar edge cases | M | B5 (marker hidden until then) | H |
| 7 | Verified and accepted accomplishments; inspection failure reverses traceably | NEW | Phase completion has no review step (`backend/src/services/progress.rs:21-48`). Pattern to copy: Maintenance verify, which blocks doer/lead/completer (`backend/src/routes/maint/work.rs:547-590`). | `cp_accomplishments` (recorded → verified → accepted; reversal rows) | 3, 43 | Self-verification must be blocked server-side | M | B3 | H |
| 38 | Project documents (drawings, permits, reports) | ENHANCE | Photos only (`site_photos`); uploads authorized per module (`backend/src/routes/uploads.rs:59-69,142-150`) | A `cp_documents` register plus a branch in `uploads::authorize` (the pattern used by IDM originals) | 43 | Attachment access control | M | B3 | M |
| 48 | Concurrency and archival on projects | ENHANCE | `work_items` / `project_phases` have no `version`, `updated_at` or archive flag; hard delete (`backend/src/routes/work_items.rs:267-288`) | Additive `version`, `updated_at`, `archived_at`; version checks as in `maint` handlers (`work.rs:557-558`) | — | Existing clients don't send a version; accept an absent version during the transition | S | B1 | H |
| 53 | CSV import with mapping, preview, validation, idempotency | NEW | Legacy importers exist, without CSV column mapping (`backend/src/services/residential_import.rs:830`, `financial_import.rs:1176` `import_in(txn, bytes, …)`) | A CSV mapper on the same transactional `import_in` shape; preview endpoint; a batch idempotency key | 3 | Injection and size limits | M | B6 | M |

### 2.2 Portfolio dashboard and activity context

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 8 | Download-manager-style rows: name, right-aligned %, thin emerald bar, secondary line | ENHANCE | "Active jobs" rows with `ProgressBar` and % (`frontend/src/views/home.rs:335-368`; `frontend/src/components/ui.rs:135-153`) | A full-width row component; health text separate from the bar; Classic styling (see the UI audit) | 56 | Golden Gate leakage via shared classes | M | B2 | H |
| 9 | Inline expansion with disclosure semantics | NEW | No shared disclosure component; views hand-roll `aria-expanded` | A `Disclosure`/`ProjectRow` component; lazy detail fetch | 8 | Focus and scroll preservation | S | B2 | H |
| 10 | Filters (category, location, owner, status, priority, exceptions), search, sort, favorites, saved views | ENHANCE | `filtered_items` in `frontend/src/views/home.rs:40` | Add filter state; favorites and saved views per account (stored like `users.appearance` JSON or a new table) | 2 | Preference isolation per account | S | B2 | M |
| 11 | Last three verified completed activities (actual duration and date) | NEW | Timeline events have no actor or work date (CS §5.1) | Query over `cp_accomplishments` and activity completion | 3, 7 | — | S | B3 | H |
| 12 | Current and parallel activities (quantity, elapsed, remaining, blockers) | NEW | — | Derived view plus a `cp_blockers` table | 3, 7 | — | S | B3 | H |
| 13 | Next three eligible activities (dependencies, forecast start, material readiness) | NEW | — | Needs dependencies (15) and readiness (27) | 15, 27 | Shows "unavailable" until B4/B5 | S | B5 | H |
| 56 | Batched portfolio summary; no per-row waterfall; 30+ projects | ENHANCE | Work items load whole (`frontend/src/state.rs:80-83`); budget specs 47/65 exist for other modules | One `GET /api/construction/portfolio` summary query; detail per expansion; a perf spec modelled on spec 47 | 4 | N+1 queries on roll-ups | M | B2 | H |

### 2.3 Schedule and forecast

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 14 | Original and revised approved baselines | NEW | Only `original_deadline` / `current_target_deadline` (`m20261107_000001:43-63`) | `cp_baselines` + items (immutable versions) | 3 | — | M | B5 | H |
| 15 | Dependencies (FS, lags), cycle rejection, critical path; Gantt secondary | NEW | None (grep for predecessor/depends_on/critical_path: no hits) | `cp_dependencies`; a CPM pass in `shared` with tests | 3, 14 | Algorithm correctness | L | B5 | H |
| 16 | Remaining duration from observed productivity, calendars, waiting periods; conditional forecast | NEW | — | Forecast service; labelled fallback; no divide-by-zero | 7, 14, 15, 27 | Stale inputs | M | B5 | H |
| 59 | Project time zone (Asia/Manila proposed) and deadline times | ENHANCE | Server uses the host local time; the container is pinned to `Asia/Singapore` (`docker-compose.yml:11,49`; `Dockerfile:40`); same UTC+8 offset, no DST | A per-project `timezone` column defaulting to the estate setting; work dates as `DATE` | D8 | Cut-off logic around midnight | S | B3 | H |

### 2.4 Daily reporting

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 17 | Daily Update Center: assigned queue, quick entry, previous totals for context | NEW | Nearest pattern: Maintenance paper forms + encoding + review (`backend/src/routes/maint/foundation.rs:33-40`; `inspections.rs:161-418`) | New page and endpoints | 7, 19, 43 | Encoding speed target (60 s) is unmeasured | L | B3 | H |
| 18 | Keyboard bulk grid; secure draft autosave | NEW | Idempotency layer on all private routes (`backend/src/routes/mod.rs:153-154`) | Grid component; server-side drafts (not offline-authoritative); per-row idempotency keys | 17 | Double counting on retry; covered by `UNIQUE(activity_id, client_event_id)` | M | B3 | H |
| 19 | Obligations on required days; no-work, curing, blocked and non-working statuses; missing ≠ zero; overdue independent; compliance | NEW | Scheduler minute tick and a deduplicating deadline monitor (`backend/src/services/scheduler.rs:75-105,317-350`) | `cp_report_obligations UNIQUE(work_item_id, work_date)`; an obligation generator job | 59, D8 | Holiday calendars | M | B3 | H |
| 20 | Workflow required/draft/submitted/returned/approved/published/exempt; review before publication | NEW | Approval pattern with no self-approval and approve-once (`backend/src/routes/maint/alerts.rs:955-982`) | `cp_daily_reports` state machine with `version` (pattern: `shared/src/maintenance.rs:910-918` `can_move`) | 19 | Self-approval | M | B3 | H |
| 21 | Immutable publication snapshots; corrected versions link to the original; late stays late | NEW | Append-only trigger pattern `idm_append_only()` (`m20261226_000035:188-201`); snapshot revisions (`m20261209_000018:43-53`) | `cp_report_publications` (snapshot JSONB + baseline + calculation version + `supersedes`) protected by a trigger | 20 | Snapshot size | M | B3 | H |
| 22 | Individual and consolidated daily/weekly/monthly reports; print/PDF; restricted fields excluded | ENHANCE | Browser printing (`window.print()`, `frontend/src/views/financial.rs:575`); CSV with formula escaping (`alerts.rs:984`); IDM print pages | Print routes built from publications; redaction applied server-side before rendering | 21, 44 | No server PDF; browser print only (acceptable per IDM precedent) | M | B3 | H |
| 46 | Self-correction within 15 minutes (elapsed < 900 s) subject to version and ownership; later corrections need approval | NEW | **Absent.** The existing policy is revision rows + `version` checks; the only tolerance is a 5-minute future-clock check (`inspections.rs:187`) | Server check on `recorded_at` vs `now()`; the same rule on import, bulk and offline replay | D5, 47 | Alternate write paths bypassing the window | M | B3 | H |

### 2.5 Materials and procurement

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 23 | Activity material requirements (spec, quantity, required date, owner) | INTEGRATE | `bmp_boq_items` (`quantity_e4`, unit, category; `m20261224_000033:124-145`), linked to projects via `fin_work_links` | `cp_material_requirements` referencing the BOQ item (optional) and the activity; no copy of prices | D3, 3 | Two sources of quantity | M | B4 | H |
| 24 | Construction users see material data without prices | **CONFLICT** | BOQ and purchases are behind `AccessFinancial` + `ViewFinancial` (`backend/src/routes/financial.rs:93-101`; `backend/src/services/financial_links.rs:58-60`) | Decide ownership; a price-free read projection for Construction | D3, 44 | Leaking money data | S | B4 | H |
| 25 | Authoritative stock ledger (on-hand, quarantined, reserved, incoming, issued, consumed) | NEW | **None** (CS §5.3). `maint_work_materials` records usage only (`m20261205_000014:85-95`) | A shared-service ledger: `inv_items`, `inv_locations`, append-only `inv_movements` | D6 | Becoming a second inventory if Maintenance doesn't post to it | XL | B4 | H |
| 26 | Atomic reservations; 100 available, requests of 80 and 60 → at least 40 short | NEW | Equipment reservations have no overlap guard (`m20261107_000001:206-212`; flagged after the fact, `backend/src/services/agenda.rs:221`) | `inv_reservations` under `SELECT … FOR UPDATE` or an advisory lock (pattern: alert sweep lock, `alerts.rs:289`); a concurrency test | 25 | Race conditions | M | B4 | H |
| 27 | Material readiness (suitable, allocated, available at location and time) | NEW | — | A derived status per requirement | 23, 25, 26 | Recalculating on every stock or schedule change | M | B4 | H |
| 28 | Procurement lead times; latest procurement start; partial delivery; quality rejection | ENHANCE | `bmp_purchases` (supplier, stage, delivery date), `bmp_batches` (quantity, delivery date, `received`; `m20261224_000033:146-225`) | Required-on-site and lead-time fields (a linked `cp_procurement_plans` table, so Financial stays untouched); receipt inspection | 23, D3 | Changing Financial's semantics | M | B4 | M |
| 29 | Lookahead 3/7/14/30 days plus long-lead items | NEW | — | A query plus a view | 28 | — | S | B4 | H |

### 2.6 Quality, scope, acceptance, alerts and resources

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 30 | Quality inspections with criteria | INTEGRATE | Maintenance template engine (versioned templates, revisions, no self-review; `m20261203_000012:42-75`, `inspections.rs:406-418`), but `maint_*` has no domain column and sits behind `maint::gate` | Either generalize with a domain column or build `cp_inspections` reusing the shared types | D7 | Crossing the Maintenance boundary | L | B5 | M |
| 31 | Deficiencies and rework reducing verified progress traceably | ENHANCE | Photo call-outs block sign-off (`backend/src/routes/photos.rs:156,246`); FailedVerification + `reopen_count` pattern | `cp_deficiencies` linked to accomplishment reversals | 7, 30 | — | M | B5 | H |
| 32 | Scope variations with approval → new baseline version | NEW | — | `cp_variations` + approval (no self-approval) | 14 | Explaining denominator changes | M | B5 | H |
| 33 | Remediation observation period and reopening | NEW | — | Observation dates and outcome on the project or activity | 2, 31 | — | S | B5 | M |
| 34 | Acceptance requires all mandatory inspections, observation and approval | ENHANCE | Sign-off gate PendingSignOff + open call-outs + handover report (`backend/src/services/progress.rs:293-315`) | Extend the gate checks | 30, 33, D2 | — | S | B5 | H |
| 35 | Alerts (missing/late reports, no progress, variance, shortage, overdue procurement, failed inspection, manpower conflict, stale forecast, blockers) with owner, acknowledgement, escalation, dedup | INTEGRATE | Maintenance alert engine (`shared/src/maint_alerts.rs:12-27,114,127`; `dedupe_key` UNIQUE; sweep under advisory lock; `alerts.rs:249-389`) | Either add a domain column to `maint_alerts` or create `cp_alerts` with the same contract; notifications reuse `notifications.dedupe_key` | most | Alert noise; maintenance regression if shared | L | B5 | M |
| 36 | Personnel per activity and manpower conflicts | INTEGRATE | Stable `workers.id`; project assignment is free text `project_group`/`assignment` (`backend/src/routes/workforce.rs:97,139,309`); headcount ledger (`manpower_ledger_entries`) | `cp_activity_assignments(worker_id FK)`; keep the headcount ledger as is | 3 | Two notions of "assigned"; workforce encoders keep text | M | B5 | M |
| 37 | Equipment per activity, no double booking | INTEGRATE | `assets`; `equipment_reservations` without time columns (CS §5.3) | Time-bounded reservations with an exclusion check | 3 | Changing agenda booking semantics | M | B5 | M |

### 2.7 Security, integrity and platform

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 39 | Zones and locations | REUSE | `spatial_areas` hierarchy (`shared/src/access.rs:447-461`) | — | — | — | — | — | H |
| 40 | Stable personnel identities | REUSE | `workers` UUID (`m20261119_000008:21-41`) | Reference only | — | — | — | — | H |
| 41 | Authentication and sessions | REUSE | `backend/src/auth.rs:34-186,496-507` | — | — | — | — | — | H |
| 42 | Server-side workspace and zone authorization | REUSE | `require_*` helpers (`backend/src/state.rs:34-98`) | — | — | — | — | — | H |
| 43 | Project-level access (manager, supervisor, encoder per project) | NEW | **None**: `require_job` = workspace + zone (`state.rs:83-90`) | `cp_project_members`; a `require_project_role` helper; checks on reads, writes and exports | D7 | Mis-scoping hides or leaks projects | M | B1 | H |
| 44 | Field-level visibility (prices, restricted personnel, security details) | NEW | Only module gates (Financial) and sealed profiles; no redaction layer | Server-side DTO projections per permission; never trust the client | 43 | Leaks in exports and print | M | B1–B3 | H |
| 45 | Role mapping: principal, admin, manager, supervisor, encoder, procurement, warehouse, auditor | ENHANCE | 62 permissions, 5 roles, per-person overrides (`shared/src/access.rs:14-381`); `ManageSchedule` already means agenda | New permissions in a new "Construction progress" group; no new roles; avoid name clashes | 43 | Privilege escalation via overrides | S | B1 | H |
| 47 | Audit (actor, timestamp, entity, reason, before/after) | ENHANCE | Timeline events have no actor; trigger-protected audit tables in Residential/BMP/IDM | `cp_audit_events` with an append-only trigger | — | — | S | B1 | H |
| 49 | Idempotent writes and retries | REUSE | `idempotency_keys` + layer (`backend/src/idempotency.rs:26-133`) | Add domain-level uniqueness on event IDs as well | — | — | — | — | H |
| 50 | Fixed-decimal arithmetic | REUSE | `Cents`, `quantity_e4` (`shared/src/money.rs`, `m20261224_000033:131`) | — | — | — | — | — | H |
| 51 | Offline drafts, reconnect, conflict surfacing | ENHANCE | Sealed FIFO queue with idempotency, cleared on sign-out; **no version or conflict detection** (`frontend/src/services/offline_queue.rs:21-40`) | Send `version` in queued writes; surface 409s; drafts are non-authoritative | 48 | Replays after the correction window | M | B6 | H |
| 52 | Principal sees authorized published data only | ENHANCE | VIP status filters (`shared/src/labels.rs:205-213`); VIP project document (`frontend/src/views/vip/project_document.rs`) | VIP progress reads come from publications | 21, D9 | Changes what the owner sees today | M | B3 | M |
| 54 | Live updates | INTEGRATE | `DataScope` (14 scopes) + hub (`shared/src/ws.rs:26-54`; `backend/src/ws.rs:45-66`) | A new scope (`Construction`) with an explicit `hears()` branch, as IDM did | — | Over-broad reloads | S | B1 | H |
| 55 | Backup, restore and clear-data cover the new tables | INTEGRATE | Package table lists and restore order (`backend/src/tables.rs`; `backend/src/services/package.rs`); IDM precedent | Register each new table; round-trip test per batch | each batch | Silent data loss on restore | S | every | H |
| 57 | Accessibility (progressbar names, disclosure, focus, reduced motion) | ENHANCE | `ProgressBar` has role and values but no accessible name (`ui.rs:135-153`); reduced-motion CSS exists | Add `aria-label`/`aria-valuetext`; a disclosure component | 9 | — | S | B2 | H |
| 64 | Rate limiting for bulk and import endpoints | NEW | Sign-in throttle only (`auth.rs:36-43`) | A per-user limiter on bulk, import and export routes | 18, 53 | — | S | B6 | M |

### 2.8 Navigation, preservation and unverified items

| # | Requirement | Class | Existing / evidence | Required change | Deps | Risk | Eff | Batch | Conf |
|---|---|---|---|---|---|---|---|---|---|
| 58 | Construction nav: Overview, All Projects, Daily Updates, Schedule, Materials, Procurement, Alerts, Reports | **CONFLICT** | The existing Construction group already has Schedule (agenda), Issues, History and Crew (`frontend/src/main.rs` `nav_for`). Procurement lives in Financial. "Alerts & reports" is a Maintenance page. | Map the names: e.g. "Projects" (new list), "Daily updates", "Materials"; keep Schedule as the agenda or merge it; Procurement as a Construction view over Financial data | D4 | Breaking muscle memory and spec routes | S | B2 | H |
| 60 | Job orders keep their meaning (crew-slip print requests) | PRESERVE | `job_order_requests` (CS §5.1) | Do not treat job orders as projects | — | — | — | — | H |
| 61 | Maintenance, Residential, Financial, Infractions, Workforce unchanged | PRESERVE | CS §5.2–5.3 | Additive only; regression at each gate | — | Shared-table edits (alerts, inspections) | — | — | H |
| 62 | Classic + Golden Gate designs, account appearance, window presentation | PRESERVE | See the UI audit | — | — | — | — | — | H |
| 63 | Rust/WASM PWA stack, no Tauri | PRESERVE | CS §2 | — | — | — | — | — | H |
| 65 | Shared-device cache isolation on account switch | UNVERIFIED | The queue and `/uploads/` cache are cleared on sign-out (`frontend/src/main.rs:274-330`); the device key store and all in-memory signals were not confirmed | Verify with an e2e account-switch test before B6 | — | Cross-account leakage | S | B6 | L |
| 66 | Deadline monitor reusable for per-project 4:30 PM / 5:00 PM deadlines | UNVERIFIED | The deadline monitor exists (`backend/src/services/scheduler.rs:317-350`); whether its time settings are per-estate or per-item was not confirmed | Read `scheduler.rs` deadline settings before B3 | 19 | — | XS | B3 | L |

## 3. Reusable components and services

| Reuse | Where | Used for |
|---|---|---|
| `require_*` authorization helpers | `backend/src/state.rs:34-98` | Every new endpoint, plus a new project-role helper |
| Idempotency layer | `backend/src/idempotency.rs` | Daily entries, bulk and imports |
| `version` check pattern | `backend/src/routes/maint/work.rs:557-558` | Reports, activities, projects |
| Status transition table | `shared/src/maintenance.rs:910-918` | Report workflow, accomplishment states |
| Independent verification (doer ≠ verifier) | `backend/src/routes/maint/work.rs:565-570` | Accomplishment verification, report approval |
| Approve-once with no self-approval | `backend/src/routes/maint/alerts.rs:955-982` | Report publication, variations |
| Append-only trigger | `idm_append_only()` (`m20261226_000035:188-201`) | Publications, audit, stock movements |
| Alert dedup and escalation contract | `shared/src/maint_alerts.rs`; `alerts.rs:249-389` | Construction alerts |
| Scheduler tick and deadline monitor | `backend/src/services/scheduler.rs` | Obligation generation, overdue sweeps |
| Fixed decimal | `shared/src/money.rs`, `quantity_e4` | Quantities and weights |
| Progress functions | `shared/src/labels.rs:352-371` | Legacy compatibility; the new roll-up lives beside them |
| UI primitives | `frontend/src/components/ui.rs` (ProgressBar, PageTabs, Modal, EmptyState, SkeletonPage, Pill, Icon) | All new pages |
| Browser print pattern | IDM print pages, `window.print()` | Daily, weekly and monthly reports |
| Backup registration | `backend/src/tables.rs`, `backend/src/services/package.rs` | New tables |

## 4. Entities: extend vs new

**Extend (additive columns only):**
- `work_items`: `category`, `version`, `updated_at`, `archived_at`, `timezone`, and `reporting_deadline` (or a settings link).
- `project_phases`: `version`.
- `bmp_*`: unchanged. Procurement planning sits in a linked table, so Financial semantics stay untouched.

**New, Construction-owned (prefix `cp_`):**
- `cp_templates` (+ items)
- `cp_activities`
- `cp_dependencies`
- `cp_baselines` (+ items)
- `cp_calendars` (+ holidays)
- `cp_accomplishments`
- `cp_blockers`
- `cp_report_obligations`
- `cp_daily_reports`
- `cp_report_publications`
- `cp_material_requirements`
- `cp_procurement_plans`
- `cp_inspections` or a generalized engine (D7)
- `cp_deficiencies`
- `cp_variations`
- `cp_project_members`
- `cp_activity_assignments`
- `cp_documents`
- `cp_audit_events`
- `cp_alerts`, or a domain column on `maint_alerts` (D7)

**New, shared service (prefix `inv_`):** `inv_items`, `inv_locations`, `inv_movements` (append-only), `inv_reservations`. One owner, used by Construction now and by Maintenance materials later.

## 5. Duplicate-implementation and ownership conflicts

| Risk | Detail | Recommendation |
|---|---|---|
| Two progress engines | Legacy binary phases vs fractional activities | Backfill one activity per phase. Compute `calculated_progress` from the new engine once a project switches, and keep the column as the cached display value. |
| Two quantity sources | BOQ (Financial) vs activity requirements | BOQ remains the costed source; requirements reference a BOQ item and carry their own approved quantity |
| Two inventories | A Construction-only stock table would duplicate a future Maintenance stock | One `inv_` ledger in shared services (D6) |
| Two "assigned" notions | Free-text `project_group` vs FK assignments | New FK assignments are authoritative for activities; workforce text stays for the roster |
| Alert tables | `maint_alerts` is Maintenance-scoped | Decide between a shared engine with a domain column and a parallel `cp_alerts` (D7) |
| Schedule | Agenda items vs activity schedule | Activities own planned dates; agenda keeps events, quiet days and the target deadline |
| Remediation | Repairs classified to Maintenance by stream | A category on Construction projects; reactive repairs stay in Maintenance (D1) |

## 6. Architecture conflicts

1. **99% display lock** vs the separation of physical, verified and accepted progress (#5).
2. **Material and price ownership** in Financial vs Construction visibility needs (#24).
3. **Navigation names** collide with existing pages (#58).
4. **Correction policy:** the existing approach is revisions + versions; the proposal adds a 15-minute self-correction window on top (#46). Not contradictory, but it is a new policy that needs approval.
5. **Workspace boundary:** reusing the Maintenance inspection or alert tables for Construction crosses `maint::gate`, whose scoping is zone-only (D7).

## 7. Affected files and modules (expected)

| Area | Files |
|---|---|
| Migrations | `backend/src/migrations/m20261227_000036_*` onward, plus `mod.rs` |
| Backend routes | new `backend/src/routes/construction/` (`mod.rs`, portfolio, activities, daily, reports, materials, schedule, quality); `routes/mod.rs`; `routes/uploads.rs` (documents) |
| Backend services | new `services/construction*.rs`, `services/inventory.rs`; `services/scheduler.rs` (obligation and sweep jobs); `services/progress.rs` (switch-over); `tables.rs`, `services/package.rs` (backup); `ws.rs` (scope) |
| Shared | new `shared/src/construction.rs` (types, roll-up, CPM, forecast with tests); `access.rs` (permissions); `ws.rs` (`DataScope`) |
| Frontend | new `frontend/src/views/construction/`; `main.rs` (routes, `nav_for`); `views/home.rs` (portfolio list); `components/ui.rs` (`ProgressBar` label, disclosure); `styles/input.css` (Classic row styles, Golden Gate block) |
| Tests | new e2e specs, plus route additions to `e2e/tests/36-design-system.spec.ts`; backend `*_tests.rs` |

## 8. Preliminary migration requirements (not created)

Every migration is additive, uses raw SQL with CHECKs (as in `m20261213_000022_enum_checks.rs`), is registered for backup, and is rehearsed on `sitemonitor_e2e` with a dump first.

1. **036 Construction foundation:**
   - `work_items` gets new columns.
   - New tables: `cp_activities` (stable `code`, `UNIQUE(work_item_id, code)`, `planned_qty_e4`, `unit`, `method` CHECK, `weight_e4`), `cp_accomplishments` (`work_date DATE`, `qty_e4`, `state`, `reverses_id`, `recorded_by`, `verified_by`, `UNIQUE(activity_id, client_event_id)`), `cp_project_members`, and `cp_audit_events` with a trigger.
   - **Backfill** one activity per existing phase (method `milestone`, weight = phase weight). Verify that every live project's percentage is unchanged before commit.
2. **037 Reporting:**
   - `cp_report_obligations UNIQUE(work_item_id, work_date)`;
   - `cp_daily_reports` (`version`, status CHECK);
   - `cp_report_publications`, trigger-protected, with `supersedes`;
   - `cp_documents`.
3. **038 Materials:**
   - the `inv_*` ledger;
   - `cp_material_requirements` (FK to the BOQ item, nullable);
   - `cp_procurement_plans` (FK to `bmp_purchases`, nullable);
   - indexes on (`item_id`, `location_id`) and (`required_on`).
4. **039 Schedule and quality:**
   - baselines, dependencies, calendars, inspections/deficiencies, variations, blockers, alerts;
   - indexes on (`work_item_id`, `status`) and (`work_item_id`, `work_date`).

## 9. Recommended implementation batches

| Batch | Content | Requirements | Can run in parallel with |
|---|---|---|---|
| **B0** | Commit phases 02–24 (owner approval); record the regression baseline; answer D1–D9 | — | — |
| **B1** | Foundation: migration 036, permissions, project members, field projections, audit, `DataScope`, backup registration, roll-up engine + backfill | 1–5, 43–45, 47, 48, 54, 55 | — |
| **B2** | Portfolio UI: summary endpoint, Classic rows, disclosure, filters, navigation mapping | 8–10, 56–58 | B3 backend (separate files) |
| **B3** | Daily reporting: obligations, update center, bulk grid, workflow, publications, prints, correction window, documents, VIP publications | 7, 11, 12, 17–22, 38, 46, 52, 59, 66 | B2, B4 |
| **B4** | Materials: `inv_` ledger, reservations, requirements, procurement plans, lookahead | 23–29 | B3 (no shared tables) |
| **B5** | Schedule, forecast, quality, variations, acceptance, alerts, resources | 6, 13–16, 30–37 | — (needs B3 and B4 data) |
| **B6** | Hardening: offline versions, CSV import, rate limits, cache isolation, performance, accessibility, pilot | 51, 53, 64, 65 + ACCEPTANCE | — |

These map onto the proposal's gates: B1+B2 ≈ Gate B, B3 ≈ C, B4 ≈ D, B5 ≈ E, B6 ≈ F.

**Do not repeat completed phases 00–24.** Run focused tests per batch and the full regression at each gate, as the Accelerated Development Protocol requires (`docs/development/ACCELERATED_DEVELOPMENT.md`).

## 10. Security and permission implications

- **Access:**
  - Every read, write, export and print checks workspace + zone (existing) + project membership (new) + field projection (new).
  - Exports and prints use the same projection as the API.
- **New permissions:**
  - Proposed: `ViewConstructionProgress`, `RecordDailyProgress`, `VerifyAccomplishments`, `PublishProgressReports`, `ManageConstructionSchedule`, `ManageMaterials`, `ManageStock`, `ApproveVariations`, `ViewProgressAudit`.
  - Do not reuse `ManageSchedule`, which means the agenda.
- **VIP:** reads publications only and never holds write grants. This matches the VIP stripping rule (`shared/src/access.rs:366-368`).
- **No self-approval:** on verification, publication and variation approval.
- **Correction window and replays:** the correction window and duplicate-event checks apply to every path, including bulk, import, offline replay and alternate endpoints.
- **Documents:** attachments get a new `uploads::authorize` branch, as the IDM originals did.
- **Pre-existing gaps to fix or accept explicitly before pilot:** job-order self-approval (CS §10) and the missing rate limiter.

## 11. Critical blockers

1. **Uncommitted phases 02–24** (156 modified, 159 untracked paths on `feature/user-accounts`). New work on top multiplies the recovery risk. This needs the owner's commit approval (O-53).
2. **Decisions D2, D3, D5 and D7.** They shape the schema of B1/B3/B4.
3. **No stock ledger.** Gate D is XL and cannot start until D6 fixes its ownership.

## 12. Unresolved product decisions

| ID | Decision | Recommended default |
|---|---|---|
| D1 | Does remediation become a Construction category, while reactive repairs stay in Maintenance? | Yes: category on Construction projects only |
| D2 | Keep the 99% lock, or show physical 100% with "awaiting acceptance"? | Show three values; keep the lock only on the VIP view |
| D3 | Who owns material requirements and prices? | Financial owns costs; Construction owns required quantities and dates through a price-free projection |
| D4 | Construction navigation names and merges | "Projects", "Daily updates", "Materials", "Reports" added; existing "Schedule" kept |
| D5 | Adopt the 15-minute self-correction window (elapsed < 900 s, server clock)? | Adopt for daily entries; publications are always revised |
| D6 | Is the stock ledger shared (Construction + Maintenance)? | Shared service, Construction first |
| D7 | Project membership model; reuse or generalize the Maintenance inspection and alert tables? | Members table; separate `cp_` tables reusing the shared types |
| D8 | Deadlines (4:30 PM submit, 5:00 PM publish), working calendar, holidays, time zone | Estate defaults; Asia/Singapore and Asia/Manila are the same UTC+8 |
| D9 | Does the VIP see only published reports (instead of live progress)? | Yes, after B3 |

## 13. Fastest safe integration strategy

1. **B0:** commit, take the baseline and record the decisions. This is under one day once the owner answers.
2. **B1, as one migration and one shared module:** the roll-up math, CPM and forecast functions live in `shared` with unit tests first. They are pure and fast to test, and the frontend and backend reuse them.
3. **Run in parallel on separate file sets:** B2 (frontend portfolio), B3 (backend reporting) and B4 (inventory service). Each registers its own tables for backup and adds its routes to spec 36.
4. **B5 after B3/B4,** then **B6 hardening** with the 30-project fixture and performance baselines measured on the same machine (spec 47 pattern).
5. **Copy existing patterns instead of inventing abstractions:**
   - verification;
   - approve-once;
   - append-only triggers;
   - alert dedup;
   - idempotency.

No duration estimate is given. The XL inventory work and the decision turnaround dominate the schedule, and neither has been measured.

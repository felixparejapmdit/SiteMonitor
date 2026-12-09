# SiteMonitor: current state before Construction Progress

Audit date: 2026-12-09. Read-only audit; no source, schema, configuration or dependency was changed. Paths are repository-relative. Line numbers were read on this date and can drift.

Evidence labels: **VERIFIED** (code read), **PARTIAL** (exists with gaps), **DOC** (documented, not re-checked in code), **MISSING** (searched for, not found), **UNVERIFIED** (not confirmed in the time available).

## 1. Executive summary

SiteMonitor is one Rust workspace: an Axum API, a Dioxus 0.7 WebAssembly PWA and a shared types crate, on PostgreSQL. The integration programme's phases 00–21 are recorded, and the Infractions module (IDM, phases 22–24) was added on 2026-12-09.

Construction today is a lean project tracker:

- **Projects:** `work_items`, each in a zone, with a status workflow.
- **Phases:** flat, weighted phases (shares sum to 100). Progress is the sum of the completed phases' shares, held at 99% until owner sign-off.
- **Around them:** a timeline of events, schedule items, photo call-outs, sign-off and an automatic handover report.

Maintenance is far richer:

- versioned work orders with independent verification;
- an inspection template engine with revisions;
- paper forms;
- a deduplicating alert and escalation engine;
- approved report snapshots.

Financial (BMP) holds the bill of quantities (BOQ) and purchase records with fixed-decimal quantities.

The authorization model is server-enforced and deny-by-default, scoped by workspace and zone. There is no per-project membership. Writes are idempotent, and the offline write queue is sealed.

Most of the proposed Construction Progress domain does not exist yet:

- quantity-based activities and accomplishment events;
- daily reporting obligations and publication;
- baselines and dependencies;
- a stock ledger and material reservations.

The proven Maintenance and IDM patterns can be reused to build them.

**Repository state.** Branch `feature/user-accounts`; HEAD is `790c80b` ("Record the integration baseline and verification (phases 00 and 01)"). `git status` shows 156 modified and 159 untracked paths: phases 02–24, including migrations 22–35, are **uncommitted**. This is the largest delivery risk in the repository, independent of the new module.

**Deployment state.** The live Windows install (port 8737) runs the current working tree's build, with migration `m20261226_000035_infractions`, since 2026-12-09. The NAS is not updated.

## 2. Architecture and technology stack

| Layer | Implementation | Evidence |
|---|---|---|
| Workspace | `shared`, `backend`, `frontend`; default members exclude frontend | `Cargo.toml:1-4` |
| Backend | Axum 0.8 (ws), Tokio, tower-http (fs, gzip, headers), SeaORM 1.1 (Postgres), tokio-cron-scheduler, argon2, aes-gcm, rusqlite (legacy import) | `backend/Cargo.toml` `[dependencies]` |
| Database | PostgreSQL: portable 17 on Windows (port 54329), `postgres:16-bookworm` on the NAS | `scripts/start-windows.ps1`, `docker-compose.yml` |
| Migrations | 35 raw-SQL SeaORM migrations, additive | `backend/src/migrations/mod.rs`, `m20261107_000001` … `m20261226_000035` |
| Frontend | Dioxus 0.7 WASM, Tailwind, service worker, manifest | `frontend/src/main.rs`, `frontend/public/sw.js`, `frontend/public/manifest.json` |
| Shared domain | Types, permissions, labels, progress math, money (`Cents`, `quantity_e4`) | `shared/src/{models,access,labels,money,financial}.rs` |
| API | REST under `/api`, behind `auth::guard`; one WebSocket `/ws` for change signals | `backend/src/routes/mod.rs:51-155`, `backend/src/ws.rs` |
| Live updates | `WsEvent::DataChanged{scopes}` with no payload; the client reloads by `DataScope` | `shared/src/ws.rs:26-99`, `frontend/src/services/live.rs:99` |
| Client state | In-memory `Signal<Option<T>>` per data set; no query-cache library | `frontend/src/state.rs:79-89`, `frontend/src/services/sync.rs:43-50,168-170` |
| Deployment | Windows start script on 8737 (local); NAS Docker with `TZ=Asia/Singapore`, app bound to 127.0.0.1 behind the DSM reverse proxy | `scripts/start-windows.ps1`, `docker-compose.yml:11,34,49`, `Dockerfile:40` |
| Backups | Encrypted `.agwcz` packages (PBKDF2 600k + AES-256-GCM); daily scheduler job | `backend/src/services/package.rs:1-8`, `backend/src/services/scheduler.rs` |

The proposal treats Rust/WASM as conditional. It is already the approved stack; Tauri and native desktop are not in use. There is nothing to add and nothing to rewrite.

## 3. Relevant repository structure

```
backend/src/routes/        work_items, estate, agenda, manpower, photos, decisions, job_orders, workforce,
                           financial, infractions, uploads, settings, maint/ (work, inspections, concerns,
                           incidents, alerts, assets, foundation, residential_*)
backend/src/services/      progress, status, agenda, domains, scheduler, workforce*, financial_*, infractions*,
                           package, vault, residential_*, media
backend/src/migrations/    35 migrations (see §8)
shared/src/                models, api, access (permissions), labels (progress math), maintenance,
                           maint_alerts, financial, money, infractions, ws
frontend/src/main.rs       routes, shell, sidebar (nav_for), NavTree, mobile drawer
frontend/src/views/        home (overview/project list), project_editor, vip/project_document,
                           staff/progress_updater, maint/*, financial*, infractions/*, appearance
frontend/src/components/   ui.rs (PageTabs, ProgressBar, Modal, EmptyState, Pill, Icon …)
frontend/styles/input.css  tokens, shared classes, Golden Gate scoped block
e2e/tests/                 72 Playwright specs
docs/merge/unified-integration/   plan, matrices, phase reports 00–21, SCHEMA_INVENTORY, ROUTE_INVENTORY
docs/merge/infraction-management/ IDM progress log
```

## 4. Development phases

| Phases | Scope | Status (source) |
|---|---|---|
| 00–01 | Baseline, verification | Committed (`790c80b`) |
| 02–21 | Security, performance, roles, portal, three workspaces, General/Residential Maintenance, Financial (BMP), cross-links, backup/offline, both designs, validation, pilot | Closed per reports; Phase 21 "prepared and documented, awaiting owner approval" (`docs/merge/unified-integration/reports/PHASE_21_REPORT.md:1-6`). **Uncommitted.** |
| 22–24 | Infractions & discipline (IDM) | Built, validated and deployed to 8737 on 2026-12-09 (`docs/merge/infraction-management/PROGRESS.md:2`). **Uncommitted.** |

**Open items carried forward (DOC):**
- The fourth test in spec 60 fails (a notifications request after sign-out).
- Gate 3 parity rows are pending.
- NAS restore drill (O-52).
- Commit the merge for CI (O-53).
- Real-data reconciliation (O-26).
- O-47: a development database password is in git history. The value was not read.

Sources: `PHASE_21_REPORT.md:108-117,173`.

None of these phases may be repeated. Construction Progress is new work on top of them.

## 5. Feature inventory relevant to the proposal

### 5.1 Construction workspace

| Capability | Status | Evidence |
|---|---|---|
| Project record (`work_items`): zone, stream, status, `calculated_progress` 0–100, original and current deadlines, leader/QC/coordinator name+phone, `active_worker_count`, before/after photos, `domain` | VERIFIED | `backend/src/migrations/m20261107_000001_create_estate_schema.rs:43-63`; `m20261202_000011_workspaces.rs:26,30`; `backend/src/entities/work_item.rs:6-27` |
| Status workflow: Planning, InProgress, Halted, PendingSignOff, CompletedAndArchived, Cancelled | VERIFIED | `shared/src/models.rs:402-411` |
| Classification: stream CapitalProject / RoutineMaintenance / ReactiveRepair determines the workspace; ambiguous repairs go to the admin review queue. **No construction/renovation/remediation category.** | VERIFIED / MISSING | `shared/src/models.rs:323-339,373-379`; `backend/src/services/domains.rs:43,65` |
| Create/edit dialog with phases and weights (client and server check: sum = 100, at most 30 phases, 1–100 each); stream fixed after creation | VERIFIED | `frontend/src/views/project_editor.rs:112,142-164`; `backend/src/routes/work_items.rs:311-330,462` |
| Phases: flat `project_phases` (name, order, `weight_percentage`, `is_completed`, `completed_at`, proof photo). **No quantity, unit, planned dates, dependencies, baseline or hierarchy.** | PARTIAL | `m20261107_000001:65-75`; `backend/src/entities/project_phase.rs:6-16` |
| Progress = Σ weights of completed phases, capped at 100, displayed 99 until sign-off; recomputed in a transaction on phase completion; all phases done → PendingSignOff | VERIFIED | `shared/src/labels.rs:352-371`; `backend/src/services/progress.rs:21-100` |
| Timeline events (title, description, milestone, delay category/days, timestamp). **No actor column, no separate work date.** | PARTIAL | `m20261107_000001:152`; `backend/src/services/progress.rs:74-83`; `backend/src/routes/work_items.rs:181-200` |
| Schedule items (`estate_agenda_items`: optional project link, time window, event type, intrusion level, conflict flag, domain); one TargetDeadline item per project. **No dependencies.** | PARTIAL | `m20261107_000001:164`; `backend/src/routes/work_items.rs:51-65`; `backend/src/routes/mod.rs:129-132` |
| Manpower: headcount ledger (`manpower_ledger_entries`: delta, resulting headcount, reason, `logged_by`); `POST /api/manpower/reallocate` | PARTIAL (counts, not people) | `m20261107_000001:77`; `backend/src/routes/manpower.rs:20,45-57` |
| QC gate: photo call-outs (open/resolved) block sign-off | VERIFIED | `backend/src/routes/photos.rs:156,246`; `backend/src/services/progress.rs:293-315` |
| Acceptance: `POST /api/work-items/{id}/sign-off` (`SignOffProjects`); automatic executive handover report (unique per project) | VERIFIED | `backend/src/routes/work_items.rs:295-302`; `m20261107_000001:178`; `backend/src/services/progress.rs:99-100,200` |
| Documents: site photos only (16:9, caption, uploader, client acknowledgement). **No document register.** | PARTIAL | `m20261107_000001:128`; `backend/src/routes/photos.rs:19-30`; `backend/src/routes/uploads.rs:59-69,142-150` |
| Project list with progress bar and percent ("Active jobs"); VIP capital-project cards | VERIFIED | `frontend/src/views/home.rs:335-368`; `frontend/src/views/vip/project_document.rs:436-444` |
| Construction dashboard: the "Dashboard" page is the workforce dashboard, not project metrics | VERIFIED | `frontend/src/main.rs:727-730`; `docs/FEATURES.md:107` |
| Link to a Financial project (one-to-one, `fin_work_links`) | VERIFIED | `m20261225_000034_financial_links.rs:1-21`; `PUT /api/work-items/{id}/financial-link` |

**Job orders are not projects.** A job order is a print request for workers' daily crew slips (`job_order_requests`: batch JSON, requested_by, Pending/Approved/Rejected), with no project link. Evidence: `m20261212_000021_job_order_requests.rs:21-31`, `m20261217_000026_job_order_status.rs:14`, `backend/src/routes/job_orders.rs:23-48,144-162`.

### 5.2 Maintenance workspace (patterns to reuse)

| Capability | Status | Evidence |
|---|---|---|
| Boundary: `maint_*` tables carry no domain column. They are scoped by zone (`Scope`) behind the `maint::gate` layer. | VERIFIED | `backend/src/routes/maint/mod.rs:192`; `backend/src/routes/mod.rs:149` |
| Work orders: P1–P4, 11 statuses, `version`; transition table; complete → AwaitingVerification; verification by someone who neither did, led nor completed the work; FailedVerification, reopen (`reopen_count`), cancel; assignees; materials used (item/qty/unit/batch; usage only) | VERIFIED | `m20261205_000014_work_orders.rs:23-95`; `shared/src/maintenance.rs:910-918`; `backend/src/routes/maint/work.rs:264,357,478,547-590,608,645` |
| Inspection templates (`UNIQUE(slug, version)`), schedules, occurrences; inspections with `revision`/`supersedes`; encode → submit (version check) → review (no self-review); a flagged answer raises a concern | VERIFIED | `m20261203_000012:42-75`; `m20261204_000013:72-99`; `backend/src/routes/maint/inspections.rs:159-161,200-201,294-303,346-368,406-418` |
| Concerns with disposition and events; linked to work orders | VERIFIED | `m20261204_000013:34,61`; `backend/src/routes/maint/work.rs:77-107` |
| Paper forms: issue/print/reprint/return/void/missing, never-reused serials, events | VERIFIED | `m20261203_000012:91-119`; `backend/src/routes/maint/foundation.rs:33-40`; `shared/src/maintenance.rs:282` |
| Equipment care: asset profiles, versioned reading limits, readings, service records, PM plans/occurrences generated by the scheduler | VERIFIED | `m20261206_000015:23-105`; `backend/src/services/scheduler.rs:56-61` |
| Emergency response (incidents) | DOC | `docs/FEATURES.md`; `m20261207_000016_incidents.rs` |
| Alert engine: 14 rules, acknowledgement windows, escalation levels 0–3, `dedupe_key` UNIQUE, sweep under advisory lock, reopen on recurrence, snooze (not for P1) | VERIFIED | `shared/src/maint_alerts.rs:12-27,114,127`; `m20261208_000017:25,40`; `backend/src/routes/maint/alerts.rs:249-389,461-487` |
| Report snapshots (Morning/Evening/Weekly/Monthly, `UNIQUE(kind, period_key, revision)`), approval with no self-approval and approve-once; CSV export with formula-injection escaping | VERIFIED (immutability by code path only, no trigger) | `m20261209_000018:43-53`; `backend/src/routes/maint/alerts.rs:849-888,955-984` |
| Residential Maintenance (zones/rooms, work, alerts with 15-minute critical escalation, append-only events by trigger) | VERIFIED (partial read) | `m20261221_000030:63-80`; `m20261222_000031:171-187`; `backend/src/routes/maint/residential_watch.rs:771` |

### 5.3 Shared services

| Service | Authoritative store | Consumers | Evidence |
|---|---|---|---|
| Zones and locations (hierarchical, archivable) | `spatial_areas` (`parent_id`, `is_archived`) | Projects, schedule, maintenance scope, workforce zones, map | `m20261107_000001:39`; `shared/src/access.rs:447-461` |
| Personnel (stable identities) | `workers` (UUID, trade, `project_group` text, `area` text, `daily_status`, `archived`, sealed `profile` JSONB) | Workforce, Operations, job orders, maintenance assignees, IDM tagging, portal | `m20261119_000008_workforce.rs:21-41`; `backend/src/services/vault.rs:1-9` |
| Project assignment of people | Free-text `project_group` / `assignment` in the worker profile, not a foreign key to `work_items` | Workforce records | `backend/src/routes/workforce.rs:97,139,309`; `backend/src/services/workforce_zones.rs` |
| Equipment | `assets`; `equipment_reservations` (asset ↔ schedule item, `UNIQUE(asset_id, agenda_item_id)`, **no time columns, no overlap constraint**; clashes are flagged after the fact) | Schedule, maintenance | `m20261107_000001:206-212`; `backend/src/routes/agenda.rs:200-216`; `backend/src/services/agenda.rs:221` |
| Inventory / stock | **MISSING**: no on-hand, stock ledger, material reservation, purchase request/order or goods receipt | — | grep for inventory, stock, on_hand, reorder, purchase_order: no hits |
| Procurement (financial view) | `bmp_purchases` (supplier, cents, stage quote/deposit/delivered/paid, delivery date), `bmp_batches` (quantity, delivery date, `received`), `bmp_purchase_boq` | Financial workspace; Residential replacement links | `m20261224_000033_financial.rs:146-225`; `backend/src/services/financial_purchase.rs:202-240` |
| Bill of quantities | `bmp_boq_items` (`quantity_e4` fixed-decimal, unit, est. cents, category Common/Special materials, `version`) | Financial | `m20261224_000033_financial.rs:124-145` |
| Infractions | 13 `idm_*` tables, append-only trigger | Shared services, all workspaces | `m20261226_000035_infractions.rs:188-201` |
| Attachments | `/uploads` behind `uploads::authorize` + `auth::guard`; per-module rules | Photos, maps, financial, infractions | `backend/src/main.rs:283-294`; `backend/src/routes/uploads.rs` |
| Notifications | `notifications` (audience, kind, `dedupe_key` UNIQUE, domain, recipient) | Deadline monitor, decisions | `backend/src/entities/notification.rs:6-22`; `backend/src/services/scheduler.rs:317-350` |

## 6. Route and navigation inventory (Construction-relevant)

The full list is in `docs/merge/unified-integration/reports/ROUTE_INVENTORY.md`. It was regenerated on 2026-12-09 and its `--check` mode matched.

- **Projects:**
  - `GET/POST /api/work-items`, `GET/PUT/DELETE /api/work-items/{id}`, `POST …/cancel`, `PUT …/financial-link`, `POST …/sign-off`, `POST …/complete-task`, `POST …/delay`, `POST /api/phases/{id}/complete`.
  - Source: `backend/src/routes/mod.rs:96-103`.
- **Crew and schedule:**
  - `POST /api/manpower/reallocate`.
  - `GET/POST /api/agenda`, `POST /api/agenda/quiet-day`, `PUT /api/agenda/{id}/reschedule`, `PUT/DELETE /api/agenda/{id}`.
  - Source: `routes/mod.rs:105,129-132`.
- **Issues, photos and call-outs:**
  - `/api/decisions` CRUD plus publish, review and respond.
  - `/api/photos`, `/api/callouts/*`.
  - Source: `routes/mod.rs:114-127`.
- **Frontend Construction sidebar** (`frontend/src/main.rs` `nav_for`, around lines 719-781):
  - Overview and Dashboard.
  - Construction group: Issues, Schedule, History, Crew.
  - Shared services: Map Studio, Equipment, Personnel, Workforce records, Operations, Clinic ledger, Infractions.
  - System & admin.
  - Project detail is `/projects/:id` (`main.rs:45`).
- **Design-system coverage:** `e2e/tests/36-design-system.spec.ts:254-280` checks 57 routes in both designs.

## 7. Data ownership matrix

| Data | Owner (authoritative) | Proposal must… |
|---|---|---|
| Projects | `work_items` (Construction) | extend, not duplicate |
| Phases / weights | `project_phases` | keep as work packages; add activities beneath |
| Zones | `spatial_areas` | reuse |
| People | `workers` | reference by `worker_id`; never copy |
| Accounts / roles | `users`, `shared/src/access.rs` | add permissions; no new auth |
| Equipment | `assets` | reuse; add time-bounded reservations if required |
| Material quantities & prices | `bmp_boq_items` (Financial) | link or derive; resolve price visibility |
| Purchases / deliveries | `bmp_purchases`, `bmp_batches` (Financial) | extend for lead times; do not fork |
| Stock on hand / reservations | none | new shared-service ledger (single owner) |
| Photos | `site_photos` | reuse |
| Alerts | `maint_alerts` (Maintenance-scoped) | reuse the pattern; decide shared vs Construction table |
| Notifications | `notifications` | reuse |

## 8. Database schema summary (Construction-relevant)

- **Concurrency.**
  - `version` columns exist on `maint_work_orders`, `maint_inspections`, `maint_concern_details`, `maint_incidents`, `maint_alerts` and the `bmp_*` tables.
  - Handlers compare `req.version` and return Conflict (`backend/src/routes/maint/work.rs:557-558`, `inspections.rs:200-201`).
  - **`work_items` and `project_phases` have no `version` or `updated_at`** (`m20261107_000001:43-75`).
  - There are no If-Match or ETag headers.
- **Soft delete.**
  - `spatial_areas.is_archived` and `workers.archived` exist.
  - `work_items` is hard-deleted, and deletion is refused once records exist (`backend/src/routes/work_items.rs:267-288`).
- **Append-only by trigger:** `res_audit_events`, `res_alert_events`, `bmp_audit_events`, `idm_*` (`idm_append_only()`). The `maint_*_events` tables are append-only by convention only.
- **Idempotency:** `idempotency_keys` (PK user + key, sealed reply), layered on all private routes; header `x-idempotency-key`. Source: `m20261214_000023:21-33`, `backend/src/idempotency.rs:26-133`, `backend/src/routes/mod.rs:153-154`.
- **Enum CHECKs:** `m20261213_000022_enum_checks.rs`; enum lists in `SCHEMA_INVENTORY.md`.
- **Transactions:** phase completion and the progress update run in one transaction (`backend/src/services/progress.rs:21-27`). The Financial and IDM writes are transactional (DOC: `PHASE_15_REPORT.md`, IDM tests).

## 9. Authentication and permissions

- **Sessions:**
  - 32-byte random token; only its SHA-256 is stored.
  - Sent as a Bearer header or the `sm_session` cookie (HttpOnly, SameSite=Lax; Secure via env).
  - 14-day sliding expiry; logout deletes the session.
  - Source: `backend/src/auth.rs:34,57-59,106-186,496-507`.
- **CSRF:** cross-site writes are refused by Origin / `Sec-Fetch-Site` (`backend/src/net.rs:85-100`).
- **Sign-in throttle:** in memory (`auth.rs:36-43,224-282`). **There is no general HTTP rate limiter.**
- **Roles:** VipClient, OfficeAdmin, SiteMonitor, OfficeStaff, Maytungkulin (`shared/src/models.rs:22-30`).
- **Permissions:**
  - 62 permissions in 13 groups (`shared/src/access.rs:14-153`).
  - Role defaults plus per-person grants and revocations (`access.rs:314-381`).
  - The VIP is stripped of write and maintenance grants (`access.rs:366-368`).
- **Enforcement:**
  - `CurrentUser` with `require`, `require_zone`, `require_workspace`, `require_domain`, `require_job` (`backend/src/state.rs:34-98`).
  - `require_job` checks the project's workspace, then the zone for zone-scoped roles (`state.rs:83-90`).
- **Missing access controls:**
  - **No per-project membership or ACL.**
  - **No general field-level redaction.**
- **Existing sensitive-data controls:**
  - Personnel profiles are sealed with AES-256-GCM.
  - Financial data needs `AccessFinancial` + `ViewFinancial` (`backend/src/routes/financial.rs:93-101`; `backend/src/services/financial_links.rs:58-60`).
- **VIP visibility:** limited to `owner_can_see` statuses (`shared/src/labels.rs:205-213`).

## 10. Reporting, approval and correction mechanisms

| Mechanism | Where | Self-approval blocked? |
|---|---|---|
| Maintenance work verification | `backend/src/routes/maint/work.rs:547-590` | Yes |
| Inspection review | `backend/src/routes/maint/inspections.rs:406-418` | Yes |
| Report snapshot approval | `backend/src/routes/maint/alerts.rs:955-982` | Yes |
| Financial stage back-move | `backend/src/services/financial_purchase.rs:202-212` (`ApproveFinancial` + reason) | N/A |
| IDM discipline approval, transcription verification | `backend/src/services/infractions.rs` (tests in `infractions_tests.rs`) | Yes (DOC/tests) |
| Job order approval | `backend/src/routes/job_orders.rs:144-162` | **No requester ≠ approver check found** |
| Construction phase completion | `backend/src/services/progress.rs:21-48` | No review step at all |

**Correction policy today:**
- Corrections are made through revisions: inspections use `supersedes`, IDM transcriptions use revision rows, and snapshots use revision rows.
- Optimistic `version` checks prevent overwrites.
- **There is no time-limited self-correction window.** The only time tolerances are 5-minute future-clock checks (`inspections.rs:187`, `work.rs:408`, `concerns.rs:107`).

**Printing:**
- Printing happens in the browser (`window.print()`, `frontend/src/views/financial.rs:575`; `s5print`, `docs/FEATURES.md:150`).
- There is no server-side PDF generation.

**Deadlines:** the scheduler's deadline monitor writes deduplicated notifications at configured times (`backend/src/services/scheduler.rs:317-350`).

## 11. Performance architecture

- **Loading:** the core lists (work items, assets, decisions) load whole into memory signals (`frontend/src/state.rs:80-83`).
- **Server-side paging** exists for:
  - IDM cases and history (`backend/src/routes/infractions.rs:138,262-278`);
  - the Financial audit log (`financial.rs:483-509`);
  - Maintenance concerns, cursor-based (`maint/concerns.rs:172-240`);
  - alerts, job orders and activity (LIMITs).
- **Lists:** no virtualization; Personnel draws 200 at a time (`frontend/src/views/personnel.rs:26-27`).
- **Measured budgets:**
  - spec 47: Maintenance list p95 ≤ 300 ms, navigation median ≤ 100 ms;
  - spec 65: Financial/Residential p95 ≤ 300 ms, totals ≤ 2 s;
  - spec 04: layout shift < 0.05.
  - The IDM timings on 5,000 cases are in `docs/merge/infraction-management/PROGRESS.md`.
- **Service worker:** `sitemonitor-v3`; `/api/` and `/ws` are never cached; navigation is network-first; hashed assets and `/uploads/` are cache-first (`frontend/public/sw.js:13-83`).
- **Offline:** offline reads of work data are **MISSING**.
- **Offline write queue:** IndexedDB, AES-GCM sealed with a device key, FIFO replay with idempotency keys. **No record versions, so no conflict detection.** Cleared on sign-out. Source: `frontend/src/services/offline_queue.rs:15-58,160`, `frontend/src/services/sync.rs:209-378`, `frontend/src/main.rs:274-330`.

## 12. Test infrastructure

| Suite | Size | Last recorded result (not executed in this audit) |
|---|---|---|
| Backend unit/integration (`cargo test`, DB tests against `sitemonitor_e2e`) | 303 tests | 303 passed, 2026-12-09 (IDM) |
| Shared | 132 tests | passed, 2026-12-09 |
| Frontend | 107 tests | passed, 2026-12-09 |
| Playwright e2e | 72 spec files, 487 `test(` calls; one worker, Chromium + WebKit `@safari` | Full regression for IDM: all specs pass except the known spec 60 test 4. Specs 11/13/24/36/45/49 passed (61 tests) on 2026-12-09 after the sidebar-scroll fix. |
| Isolation guard | `e2e/guard.ts:12`; refuses to run against a live install | — |
| Rust design guard | `frontend/src/design_guard.rs` (palette classes in `.rs`) | — |

**No tests were run during this audit.**

## 13. Known issues and unverified areas

- **Uncommitted work:** phases 02–24 (see §1).
- **Job order approval:** a requester can approve their own request (no check found).
- **Equipment reservations:** no time-overlap prevention.
- **Event history:** Maintenance event tables are not trigger-protected.
- **Rate limiting:** none beyond sign-in.
- **CSP:** `'unsafe-inline' 'unsafe-eval'` for scripts, needed by the WASM loader (`backend/src/net.rs:74`).
- **UNVERIFIED:**
  - whether the device key and every in-memory store are cleared on account switch (the queue and the uploads cache are);
  - the residential report output format;
  - the default acknowledgement windows;
  - the contents of `frontend/Dioxus.toml`;
  - whether the deadline-monitor time settings can carry per-project reporting deadlines.

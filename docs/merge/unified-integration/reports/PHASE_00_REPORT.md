# Phase 00 report: checkpoint, backups and baseline

**Date:** 2026-12-05 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Commit:** `cf40f26`
**Status:** complete. Owner approved the recommendations on 2026-12-05 and chose "keep today's access" for D-07 (see `DECISION_LOG.md`). Nothing was implemented in this phase. No source file, live database row or setting was changed; the only new database is the restore-drill copy (§2).

## 1. Summary

- The repository, live database and source documents are checkpointed (§2, §3). All four source fingerprints in `SOURCE_REGISTER.md` match.
- The architecture hooks named in `01_ARCHITECTURE.md` all exist and are located (§4).
- **The role model does not match the approved policy yet.** The code has three roles (`VipClient`, `OfficeAdmin`, `SiteMonitor`); the policy has four (VIP, Admin, Office Staff, Maytungkulin). Accounts have no link to a worker record, which Maytungkulin's "own job orders" needs (§5).
- **Two source inputs are missing:** the S5 original JSON (`full_2026-12-04_297.json`) and a BMP full backup (V3.3). Work that does not import real data can go ahead on synthetic fixtures; real imports cannot (§3).
- **Baseline: every test passes** (unit 46 + 34 + 23, deploy scripts 22, end-to-end 241 of 241 in 45.7 min) (§7). API reads are 1-40 ms on sample data; a cold page load is ~0.9 s, a warm one ~0.3 s; design switching averages 14 ms with no reloads (§8).
- 10 decisions were raised (§11); the owner approved the recommendations, and chose to keep VIP's current Maintenance access (D-07). They are recorded in `DECISION_LOG.md`.

## 2. Checkpoint

| Item | Value |
|---|---|
| Git | `feature/user-accounts` at `cf40f26`, in sync with `origin`. Uncommitted, left as they are: `bash.exe.stackdump` (modified), `.vscode/`, `USER_ACCOUNT_AUDIT.md` (untracked; identical to the committed `docs/user-account/USER_ACCOUNT_AUDIT.md`). |
| Live database | PostgreSQL 17.6 (portable, `~/tools/pgsql`, data `~/tools/sitemonitor-pgdata`, port 54329), database `sitemonitor`, 13 MB, 58 tables, 21 migrations applied, latest `m20261212_000021_job_order_requests`. |
| Live server | `target/release/backend.exe`, port 8737, live mode (no demo accounts). |
| Checkpoint dump | `data/backups/pre-integration-phase00-20261205-2302.dump` (custom format, 2,054,268 bytes). SHA-256 `a782bd68f254645a474908b41def78323a3d3aa54c580d229490770a71d71077`. `pg_restore --list` reads it and lists data for all 58 tables. Gitignored (`.gitignore:9 /data/`). |
| Personnel key | `data/keys/` holds one key file, SHA-256 `9e6a04a6…cb559`. The dump is useless for personnel fields without this exact key; it is not copied anywhere. |
| Media | `data/uploads/` is empty (0 files), so there is no media to back up today. |
| Earlier backups | `~/tools/sitemonitor-backup-20261128-0224.dump`, `…-20261201-2009.dump`, uploads copies; `data/backups/` holds 5 older pre-change dumps (29 MB). |

The checkpoint was taken with read-only `pg_dump`.

**Restore drill (run after D-06 was approved):** created `sitemonitor_restore_drill`, restored the checkpoint with `pg_restore --no-owner --exit-on-error` (exit 0, 1 s), and compared exact row counts for all 58 tables with the live database: **no differences** (175 workers, 4 users, 43 sessions, migration `000021`). The live release build then started against the restored copy on port 8740 with the live key read-only and a separate upload folder: `/api/health` and `/api/ready` returned 200, the log shows a clean start (scheduler started, no warnings, no "new key" message), and the key file's hash was unchanged. Not exercised: decrypting personnel records through the API (needs an admin sign-in). The drill database is kept until the next checkpoint; it holds a copy of live data on the same local PostgreSQL.

## 3. Source inputs

| Source | Location | SHA-256 vs `SOURCE_REGISTER.md` |
|---|---|---|
| `SITEMONITOR_FEATURES_AUDIT.md` | repo root (committed `2c17707`) | `be276907…797c`, matches |
| `S5.md` | `~/Downloads/Telegram Desktop/S5.md` (193 lines) | `347f3ac5…d0a2`, matches |
| `BMP_FEATURES_AUDIT.md` | `~/Documents/AI PROJECTS/02 BMP/` (1,206 lines) | `6f36724c…a4f1`, matches |
| `USER_ACCOUNT_AUDIT.md` | repo root, `docs/user-account/`, `~/Downloads/SiteMonitor_User_Account_Plan/` (three identical copies) | `d687b2c6…8418`, matches |

**Missing inputs**

- **S5 original JSON.** `S5.md` §2 and §13 name `full_2026-12-04_297.json` (SHA-256 `099356f9…bfa5`) as the import source. It is not on this machine (searched Downloads, Documents, Desktop). The S5 residential app's source code is not available either.
- **BMP full backup (V3.3).** None found. The BMP audit (§0, §11.2) calls it the only complete export (images and audit logs).
- The private `unified-integration/sources/` folder the package README describes does not exist yet.

**Other repositories (inspected read-only)**

- **BMP** (`~/Documents/AI PROJECTS/02 BMP`): branch `feat/ux-redesign-rust` at `f92ab3e`, plus the same 7 uncommitted files the audit describes (all modified before the audit was written, so the audit matches the tree). 56 QUnit tests in 10 modules and 7 Rust tests, as the audit says. Not run: the harness loads QUnit from a CDN and `cargo test` would write build output into that repository.
- **Golden Gate** (`~/Documents/AI PROJECTS/macos-golden-gate-hig`): `7fb8657`, the same as upstream `HEAD`. There is **no LICENSE file**, but `open-design.json` declares `"license": "MIT"`. `docs/design-system/DESIGN_SYSTEM.md:59` says the opposite ("no licence file … all rights reserved; SiteMonitor copies none of them"), and `09_UI_UX_INTEGRATION.md` asks for the actual tokens. Needs a decision (D-03).
- **`01_Rust_WC_DB`** (the Service 5 workforce app, already merged): not touched.
- `AGENTS.md` does not exist in SiteMonitor (the master prompt mentions it). `CLAUDE.md` does.

## 4. Architecture hooks (verified in code)

| Hook | Location | What the merge changes |
|---|---|---|
| `UserRole` (3 roles) | `shared/src/models.rs:21` | Two more roles (D-01); `users.role` has a CHECK constraint that must be widened by an additive migration. |
| `role_defaults` | `shared/src/access.rs:221` | Defaults for new roles; Financial permissions. |
| `Permission` (44) | `shared/src/access.rs:15` | Financial and Residential permissions; the grouping invariant test in `access.rs` must keep passing. |
| `AccessOverrides` | `shared/src/access.rs` (after `role_defaults`) | Hard denies that overrides cannot lift (VIP financial writes, Maytungkulin financial access). |
| `Domain` (Construction, Maintenance) + `Domain::ALL` | `shared/src/models.rs:317` | Add Financial. 33 references in 5 files (`main.rs`, `views/maint/mod.rs`, `views/workspaces.rs`, `access.rs`, `models.rs`). |
| Workspace CHECK constraints | live database: `users.last_workspace`, `work_items.domain`, `decision_alerts.domain`, `estate_agenda_items.domain`, `notifications.domain`, `domain_reviews.decided_domain` all allow only `'Construction','Maintenance'` | `users.last_workspace` must be widened for Financial. Widen the other five only if Financial really uses those tables (`01_ARCHITECTURE.md`: no Financial variant where it isn't needed). `users.role` allows only the three current roles. |
| `EstateSettings` | `shared/src/models.rs:758` | Module switches for Residential and Financial. |
| `DataScope` (12) | `shared/src/ws.rs:14` | Financial and Residential scopes. |
| `ALL_SCOPES` (10) | `frontend/src/services/sync.rs:16` | Already misses `Workforce` and `Maintenance` (host audit §9 item 6). |
| `sync::load` | `frontend/src/services/sync.rs:30` | New scopes. |
| `Route` (28 pages) | `frontend/src/main.rs:35` | New pages; each goes into the route list in `e2e/tests/36-design-system.spec.ts` (currently 28). |
| `nav_for` | `frontend/src/main.rs:380` | Financial navigation; Maytungkulin's reduced shell. |
| `page_tabs` | `frontend/src/views/mod.rs:77` | Tabs for new pages. |
| API router (`public` / `private`) | `backend/src/routes/mod.rs:35-47` | 162 `.route(` registrations today. |
| Maintenance scope | `backend/src/routes/maint/mod.rs:174` | General vs Residential category scope. |
| Scheduler | `backend/src/services/scheduler.rs:25` | Residential rules; bounded jobs. |
| Migration registry | `backend/src/migrations/mod.rs:31` | Additive migrations from `000022`. |
| `TABLES` | `backend/src/services/package.rs:31` | Backup/restore list. |
| `RESTORABLE_OLDER` | `backend/src/services/package.rs:88` | Older packages still restorable; no test today. |
| `ESTATE_TABLES`, `WORKFORCE_TABLES` | `backend/src/seed.rs:70`, `:81` | Reset/clear lists. They disagree with `TABLES` today (host audit §9 item 5). |
| Service worker | `frontend/public/sw.js:13` (`VERSION = "sitemonitor-v3"`) | One service worker; bump on shell changes. No second worker from BMP. |

VIP and Maintenance today: the VIP role's defaults include `AccessMaintenance` (`access.rs:221-225`), so a VIP can open the Maintenance workspace's routine work, issues, schedule and history. Internal maintenance records (monitors, inspections, concerns, work orders, alerts) are refused to `VipClient` regardless of overrides (`backend/src/routes/maint/mod.rs:129`, `routes/maint/alerts.rs:360`). The matrix says "General / Residential: Deny by default" for VIP (D-07).

## 5. Roles and accounts

**Live accounts (counts only; no names, usernames or credentials were read):**

| Role | Active | Accounts | With permission overrides | Without a password |
|---|---|---:|---:|---:|
| OfficeAdmin | yes | 1 | 1 | 0 |
| SiteMonitor | yes | 2 | 1 | 0 |
| VipClient | yes | 1 | 0 | 0 |

**Gap against the approved policy (`03_ROLE_ACCESS_MATRIX.md`)**

| Policy role | Closest today | Gap |
|---|---|---|
| VIP | `VipClient` | Financial read-only is new. Maintenance access needs D-07. |
| Admin | `OfficeAdmin` | Close match; Financial manage is new. |
| Office Staff | none | `SiteMonitor` is a field role (progress, photos, crew, equipment, issues, schedule), not office staff. |
| Maytungkulin | none | New. Needs an account-to-worker link: `users` has no `worker_id` (`backend/src/entities/user.rs`), and workers have no account link. |

The policy says never to map `SiteMonitor` accounts to Maytungkulin automatically. A per-account mapping preview (no credentials) belongs in Phase 05.

## 6. Data locations

| Data | Where | Notes |
|---|---|---|
| Live database | `~/tools/sitemonitor-pgdata` (port 54329, db `sitemonitor`) | 4 users, 175 workers, 43 sessions, no projects, map areas or workforce records. |
| Encryption key | `data/keys/` | Must travel with any backup. A missing key is regenerated silently, which makes personnel data unreadable. |
| Uploads | `data/uploads/` | Empty. |
| Backups | `data/backups/`, `~/tools/` | Gitignored / outside the repo. |
| End-to-end scratch | database `sitemonitor_e2e`, port 8738, `data/e2e/` | Reset by every e2e run. |
| NAS | not inspected | No deployment in this phase. |

## 7. Baseline tests

All runs on this PC at `cf40f26`. No test touched the live database.

| Suite | Command | Exit | Result |
|---|---|---|---|
| Shared + backend unit tests | `cargo test --locked -p shared -p backend` | 0 | backend 46 passed, shared 34 passed (plus 0-test doc target), 0 failed |
| Frontend unit tests | `cargo test --locked -p frontend` | 0 | 23 passed, 0 failed |
| NAS deploy-script tests (CI) | `python -m unittest discover -s scripts -p test_deploy_nas.py` | 0 | 22 ran, OK |
| End-to-end (Playwright, full suite, Chromium + WebKit `@safari`) | scratch runner: `DATABASE_URL=…/sitemonitor_e2e`, `PORT=8738`, `UPLOAD_DIR=data/e2e/uploads`, `DATA_KEY_FILE=data/e2e/keys/personnel.key`, separate `CARGO_TARGET_DIR`, then `npx playwright test` | 0 | **241 passed (231 Chromium, 10 WebKit), 0 failed, 0 flaky, 0 skipped, 45.7 min** (37 spec files; 218 `test(` calls, some run once per role or route). The two control sweeps alone took about 30 minutes. |

`cargo fmt --check` reports differences in files this work never touched (e.g. `backend/src/auth.rs`): the repository is not kept rustfmt-formatted and CI does not check it, so it is not a baseline failure.

CI today runs only `cargo test --locked -p backend --bin backend` and the deploy-script tests (`.github/workflows/nas-container.yml:53-54`), not the shared, frontend or e2e suites (`12_TESTING_CHECKLIST.md` requires them).

## 8. Baseline performance

**Environment:** this PC (Intel i9-10980HK, 16 threads, 32 GB, Windows 11), server and browser on the same machine (no network latency), release build, scratch database `sitemonitor_e2e` reset to the sample estate (`backend reset-sample`), then the Maintenance workspace switched on and the sample estate loaded as spec 34 does. Signed in as the demo Office Admin with the maintenance permissions granted. Headless Chromium 1440×900. Probes: `perf-probe.cjs` and `perf-maint.cjs` (session scratchpad; refuse any port but 8738). Raw results: `perf-phase00.json`, `perf-phase00-maint.json`.

**API reads** (30 timed requests after 3 warm-ups, milliseconds; proposed budget p95 ≤ 300, dashboard ≤ 2,000):

| Read | Size | p50 | p95 | max |
|---|---:|---:|---:|---:|
| `GET /api/auth/me` | 0.8 KB | 2 | 4 | 5 |
| `GET /api/estate/map` | 12 KB | 5 | 14 | 17 |
| `GET /api/work-items` | 8 KB | 2 | 4 | 9 |
| `GET /api/assets` | 6 KB | 3 | 9 | 38 |
| `GET /api/decisions` | 2 KB | 2 | 4 | 4 |
| `GET /api/agenda` | 9 KB | 3 | 6 | 6 |
| `GET /api/notifications`, `/photos/updates`, `/callouts/open`, `/settings`, `/users` | ≤ 3 KB | 1-2 | 3-4 | ≤ 5 |
| `GET /api/workers` (sample workforce) | 16 KB | 3 | 4 | 5 |
| `GET /api/job-orders` | < 0.1 KB | 4 | 7 | 7 |
| `GET /api/maintenance/dashboard` | 0.9 KB | 7 | 38 | 40 |
| `GET /api/maintenance/coverage` | 4 KB | 4 | 8 | 8 |
| `GET /api/maintenance/{alerts,concerns,inspections}` (empty) | — | 3-4 | 4-14 | ≤ 14 |

**Pages** (5 samples each): cold load to `body.app-ready` (new browser context, empty cache) p50 **887 ms**, p95 896 ms; warm reload p50 **298 ms**, p95 311 ms. In-app navigation from History via the sidebar, to the URL change plus two painted frames: Schedule 296 ms, People 293 ms, Operations 316 ms (p95 334), Settings 292 ms, Overview 166 ms (p50 of 3). That is well above the proposed 100 ms "navigation feedback" budget. Part of it is the probe's own round trips, so Phase 03 should measure it inside the page (Performance API) before drawing conclusions.

**Design switching** (spec 36, `data/design-verification/switching.json`, this run): first switch 44 ms, light→dark 15 ms, 20 repeated Classic↔Golden Gate switches averaging 14 ms (max 23 ms), layout shift 0, heap change 0 KB, no data requests, no other downloads, `main` and `aside` nodes kept (no remount, no reload). Inside the proposed 100 ms budget.

**First-visit downloads:** `frontend-dxhd36ff9ced5e71684.js` 72 KB plus `frontend_bg-dxhdf284edee654965.wasm` 5.4 MB (1.8 MB gzipped), plus the stylesheet. The build folder also holds 27 stale WASM builds (145 MB in `target/dx/.../public/assets`); browsers never fetch them, but the NAS package should ship only the current set.

**Limits:** this PC, not the NAS or a LAN; tiny synthetic data, far smaller than S5 (2,523 orders, 7,571 tasks, 916 assets) or a full BMP dataset, so the reads above say nothing yet about behaviour at source scale; no tablet or phone; 3-5 page samples. Source-scale synthetic data and in-page timing belong in Phase 03.

## 9. Proposed backup and rollback routine (for approval)

Before each phase:

1. Record `git status`, branch and commit; commit or stash nothing on the owner's behalf.
2. `pg_dump -Fc` of the live database into `data/backups/pre-integration-phaseNN-<time>.dump`; record size, SHA-256 and `pg_restore --list` table count.
3. Record the personnel key fingerprint; copy `data/uploads/` when it holds files.
4. Restore drill (needs D-06): restore the dump into a separate scratch database (`sitemonitor_restore_drill`), start the app against it on another port with the same key, and compare row counts with the source. Never restore over the live database without the owner's go-ahead.
5. Migrations stay additive; no down migration on live data.

RPO 24 h / RTO 4 h are proposals in `11_SECURITY_AND_OFFLINE.md`; they need owner approval for the NAS.

## 10. Risk register

| ID | Risk | Impact | Mitigation | Phase |
|---|---|---|---|---|
| R-01 | Three roles in code, four in the policy; `SiteMonitor` fits neither new role | Wrong access after migration | D-01; no automatic remap; mapping preview | 01, 05 |
| R-02 | No account-to-worker link | Maytungkulin "own records" cannot be enforced server-side | D-02; admin-set link, unique, never caller-supplied | 05, 06 |
| R-03 | S5 JSON and BMP V3.3 backup missing | Real imports and count reconciliation impossible | D-04; synthetic fixtures until supplied | 09, 13-16 |
| R-04 | Host defects from the audit (§9 items 2-14): core Construction status/type columns (`stream`, `status`, `zone_class`, `health`) have no CHECK while `convert::dec` panics on unknown values (the maintenance tables do have CHECKs; the audit's "only `users.role`" is too broad), missing cross-project checks, offline double-save, three disagreeing table lists, missed live scopes, no security headers, cookie and proxy trust, WebSocket scoping, session cleanup (43 sessions kept), image validation, CSV injection, non-atomic restore, "Clear data" deleting snapshots | Merging adds tables, imports and roles on top of them | Fix in Phase 02 before expanding access | 02 |
| R-05 | The e2e suite defaults to port 8737 and resets whatever `DATABASE_URL` points to (`e2e/playwright.config.ts:3`, `e2e/tests/helpers.ts:11-17`) | Running it without the scratch settings would reset the live database | Approved guard that refuses port 8737 or a database not ending in `_e2e` (D-10) | 01 |
| R-06 | The e2e bundle build writes to the same `target/dx` folder the live server serves | The live frontend changes when tests build a different tree | Same code today; separate output folder later | 03 |
| R-07 | "Service 5" names three things: the app ("Service 5 Management"), the Workforce module, and S5 residential maintenance | Confusing labels, wrong data placement | D-05; labels "Workforce" and "Residential Maintenance" | 07 |
| R-08 | Golden Gate licence unclear (manifest MIT, no LICENSE file, our docs say copy nothing) | Licence exposure if tokens are copied | D-03 | 19 |
| R-09 | Adding `Domain::Financial` ripples through 33 references, scopes, table lists, the design route list and 6 database CHECK constraints (§4) | Missed match arms, missed live updates | Exhaustive matches; tests per scope | 07 |
| R-10 | BMP defects (C-1 to C-6, H-1 to H-14), two money engines | Wrong money, data loss | Port rules into one Rust integer-centavo engine; port tests; explicit disposition per defect | 13-16 |
| R-11 | Maintenance records have no General/Residential category | Ambiguous classification | Additive column; ambiguous rows to review | 08 |
| R-12 | Data volume grows by orders of magnitude (S5 alone: 2,523 orders, 7,571 tasks, 916 assets) on a 13 MB database | Slow lists and dashboards | Synthetic data at source scale in Phase 03; pagination, indexes | 03 |
| R-13 | Restore is not atomic and table lists are hand-kept; the merge adds many tables | Partial restores | Central table registry with a test; atomic restore | 02, 18 |
| R-14 | BMP repository has 7 uncommitted files | Audit/source drift | Owner commits or stashes them in BMP (we stay read-only) | 01 |
| R-15 | VIP can open the Maintenance workspace today; matrix says deny by default | Policy mismatch | D-07 | 05 |

## 11. Decisions needed

| ID | Decision | Recommendation |
|---|---|---|
| D-01 | How the three current roles relate to the four policy roles | Keep `VipClient` = VIP and `OfficeAdmin` = Admin. Add `OfficeStaff` (least-privilege defaults, configurable) and `Maytungkulin`. Keep `SiteMonitor` as the field role it is today. Existing accounts keep their role until an admin changes it. |
| D-02 | Link accounts to workers | Nullable, unique `users.worker_id`, set only by an admin; required for a Maytungkulin account. |
| D-03 | Golden Gate tokens | Keep the current own-written stylesheet unless the author adds a LICENSE file (or confirms MIT in writing); then pin `7fb8657` and record the licence. |
| D-04 | Source data | Put `full_2026-12-04_297.json` and a BMP V3.3 full backup in a private folder (e.g. `docs/merge/unified-integration/sources/`, excluded through `.git/info/exclude`) or give their paths. Until then, synthetic fixtures only. |
| D-05 | Names | "Workforce" for Service 5 workforce; "Residential Maintenance" under Maintenance; keep the app name. |
| D-06 | Restore drill | Allow creating a new scratch database `sitemonitor_restore_drill` (never the live or e2e database) to test-restore each checkpoint. |
| D-07 | VIP and Maintenance | Decide whether VIP keeps opening the Maintenance workspace (today's default) or is denied by default as the matrix says. |
| D-08 | Phase 02 scope | Confirm the host-audit items in R-04 are fixed before any new access is added. Some change behaviour (Secure cookies by default, CSP, stricter checks). |
| D-09 | Money rules | One Rust integer-centavo engine in `shared`; confirm the legacy "committed includes quotes" rule and whether a full payment includes charges (`07_FINANCIAL_BMP.md`). |
| D-10 | E2E safety guard | Approve a small change so the e2e suite refuses to run against port 8737 or a database not ending in `_e2e`. |

## 12. Files the next phases are expected to touch (no changes made)

- Phase 01 (verification): new reports only, plus the e2e guard if D-10 is approved (`e2e/tests/helpers.ts`, `e2e/playwright.config.ts`).
- Phase 02: `backend/src/migrations/` (new additive migration with CHECK constraints), `backend/src/convert.rs`, `backend/src/routes/{assets,decisions,agenda,settings}.rs`, `backend/src/services/{package,media}.rs`, `backend/src/seed.rs`, the security-header and WebSocket code in `backend/src`, `frontend/src/api.rs`, `frontend/src/services/sync.rs`, `.github/workflows/nas-container.yml`.
- Phase 05 onward: `shared/src/{models,access,ws}.rs`, `backend/src/entities/user.rs`, `backend/src/routes/users.rs`, `frontend/src/main.rs`, new `shared`/`backend`/`frontend` modules for Residential and Financial.

## 13. Phase 01 acceptance criteria

1. D-01, D-02, D-04, D-07 and D-10 decided and recorded.
2. Source availability settled: S5 JSON and BMP V3.3 backup hashed and stored privately, or an approved "synthetic only" decision.
3. Route inventory: every front-end route and API route with its required permission and role outcome, generated from code; matches the spec 36 route list.
4. Schema inventory: all 58 tables with columns, keys, constraints and the TEXT columns that lack a CHECK.
5. Per-account role mapping preview (counts and proposed role; no credentials).
6. Unit tests and the full e2e suite still pass on scratch data; no source changes other than approved guards.

## 14. Not done in this phase

- No implementation, migration, commit, push or deployment.
- No BMP tests run (read-only repository).
- No NAS or tablet/phone measurements; performance numbers are from this PC on synthetic sample data.

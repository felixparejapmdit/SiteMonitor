# Phase 00 report: checkpoint, backups and baseline

**Date:** 2026-12-05 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Commit:** `cf40f26`
**Status:** complete. Owner approved the recommendations on 2026-12-05 and chose "keep today's access" for D-07 (see `DECISION_LOG.md`). Nothing was implemented in this phase. No source file, live database row or setting was changed; the only new database is the restore-drill copy (§2).
**Completion round (2026-12-06):** §15 lists what that round closed and what stays open, and why. Statements found wrong since are corrected in place and marked "(corrected in the completion round)".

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
| Pre-completion checkpoint (2026-12-06 03:35) | `data/backups/pre-completion-phases00-06-20261206-0335/` (Git-ignored, never committed), taken before the completion round's nine work packages: `code-tracked.patch` (the working-tree diff against HEAD `790c80b`), `code-untracked.tar` (the untracked files), `git-state.txt` (branch, HEAD and the 79 status entries) and `sitemonitor.dump`, a `pg_dump -Fc` of the live database (3,959,532 bytes, SHA-256 `fa0d22962d00e2e2e04c220eaf9b0ba6d8f6cd48a6f0d5d8728e3dd0e323f7ca`, 58 tables with data, migration `m20261212_000021_job_order_requests`). Together they are the tree and the data as Phases 00-06 were first delivered. This dump has not been restore-tested: drill part 2 (§9) ran on the Phase 00 restore copy. |

The checkpoint was taken with read-only `pg_dump`.

**Restore drill (run after D-06 was approved):** created `sitemonitor_restore_drill`, restored the checkpoint with `pg_restore --no-owner --exit-on-error` (exit 0, 1 s), and compared exact row counts for all 58 tables with the live database: **no differences** (175 workers, 4 users, 43 sessions, migration `000021`). The live release build then started against the restored copy on port 8740 with the live key read-only and a separate upload folder: `/api/health` and `/api/ready` returned 200, the log shows a clean start (scheduler started, no warnings, no "new key" message), and the key file's hash was unchanged. Not exercised: decrypting personnel records through the API (needs an admin sign-in). The drill database holds a copy of live data on the same local PostgreSQL. It was kept past the next checkpoint for drill part 2 (§9), which migrated it to `000027`, so it no longer matches the Phase 00 dump: restore a dump into it again before the next drill (corrected in the completion round).

## 3. Source inputs

| Source | Location | SHA-256 vs `SOURCE_REGISTER.md` |
|---|---|---|
| `SITEMONITOR_FEATURES_AUDIT.md` | repo root (committed `2c17707`) | `be276907…797c`, matches |
| `S5.md` | `~/Downloads/Telegram Desktop/S5.md` (193 lines) | `347f3ac5…d0a2`, matches |
| `BMP_FEATURES_AUDIT.md` | `~/Documents/AI PROJECTS/02 BMP/` (1,206 lines) | `6f36724c…a4f1`, matches |
| `USER_ACCOUNT_AUDIT.md` | repo root, `docs/user-account/`, `~/Downloads/SiteMonitor_User_Account_Plan/` (three identical copies) | `d687b2c6…8418`, matches |

**Missing inputs**

- **S5 original JSON.** `S5.md` §2 and §13 name `full_2026-12-04_297.json` (SHA-256 `099356f9…bfa5`) as the import source. It is not on this machine (searched Downloads, Documents, Desktop). The S5 residential app's source code is not available either. Its full SHA-256 is now recorded in `SOURCE_REGISTER.md`, taken from `S5.md` line 193 and marked expected, not yet supplied (completion round).
- **BMP full backup (V3.3).** None found. The BMP audit (§0, §11.2) calls it the only complete export (images and audit logs).
- The private `unified-integration/sources/` folder now exists. Git ignores everything in it except its `README.md` (`.gitignore`), which says what goes there and how to check each file against `SOURCE_REGISTER.md` (corrected in the completion round).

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

At Phase 00, CI ran only `cargo test --locked -p backend --bin backend` and the deploy-script tests (`.github/workflows/nas-container.yml:53-54`), not the shared, frontend or e2e suites (`12_TESTING_CHECKLIST.md` requires them). Phase 02 added the shared and frontend unit tests; the completion round added the database tests and an end-to-end workflow started by hand, see PHASE_01 §11 (corrected in the completion round).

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

**Added in the completion round (2026-12-06):**

- Step 4 also runs `backend verify-key` on the restored copy, with the key kept aside. It opens every sealed value in a read-only transaction, prints counts only, fails if any value does not open and never creates a key, so it shows the key really opens the restored personnel data (p00-01#5).
- Before a restart that will apply new migrations, rehearse them on the drill copy: `backend audit-data` applies pending migrations first, then reports.

**Restore drill part 2 (2026-12-06, D-06).** Run on `sitemonitor_restore_drill`, the Phase 00 checkpoint restore at migration `000021` (never the live or e2e database), with a backend built from the merged code; the live `target/release` binary was not touched.

```text
# DATABASE_URL names sitemonitor_restore_drill
backend audit-data    # applies 000022-000027, then counts personnel data readable without the key
# DATA_KEY_FILE names the live key, used read only
backend verify-key    # opens every sealed value in a read-only transaction; counts only
```

| Command | Result |
|---|---|
| `audit-data` | Migrations `000022`-`000027` applied cleanly to this copy of real data. Workers 175; `workers_plain`, `records_plain`, `snapshots_plain`, `profile_requests_plain` and `replies_plain` all 0; "unreadable enum values: none". |
| `verify-key` | `workers.profile`: 175 opened, 0 failed, 0 plain. `idempotency_keys.body` and `profile_change_requests.data` were empty. |

This is the path the live database takes at the next restart on the new code. `SCHEMA_INVENTORY.md` was then read from this migrated copy (PHASE_01 §4). Not covered: no server start on the migrated copy is recorded, and the pre-completion dump (§2) was not itself restored.

## 10. Risk register

| ID | Risk | Impact | Mitigation | Phase |
|---|---|---|---|---|
| R-01 | Three roles in code, four in the policy; `SiteMonitor` fits neither new role | Wrong access after migration | D-01; no automatic remap; mapping preview | 01, 05 |
| R-02 | No account-to-worker link | Maytungkulin "own records" cannot be enforced server-side | D-02; admin-set link, unique, never caller-supplied | 05, 06 |
| R-03 | S5 JSON and BMP V3.3 backup missing | Real imports and count reconciliation impossible | D-04; synthetic fixtures until supplied | 09, 13-16 |
| R-04 | Host defects from the audit (§9 items 2-14): core Construction status/type columns (`stream`, `status`, `zone_class`, `health`) have no CHECK while `convert::dec` panics on unknown values (the maintenance tables do have CHECKs; the audit's "only `users.role`" is too broad), missing cross-project checks, offline double-save, three disagreeing table lists, missed live scopes, no security headers, cookie and proxy trust, WebSocket scoping, session cleanup (43 sessions kept), image validation, CSV injection, non-atomic restore, "Clear data" deleting snapshots | Merging adds tables, imports and roles on top of them | Fix in Phase 02 before expanding access | 02 |
| R-05 | The e2e suite defaults to port 8737 and resets whatever `DATABASE_URL` points to (`e2e/playwright.config.ts:3`, `e2e/tests/helpers.ts:11-17`) | Running it without the scratch settings would reset the live database | Approved guard that refuses port 8737 or a database not ending in `_e2e` (D-10). **Completion round:** the guard is now `checkEnv` in `e2e/guard.ts`, run by `playwright.config.ts` before anything starts, `--list` included. It refuses unless `PORT` and `SITEMONITOR_PORT` are the same port and not 8737; the `DATABASE_URL` database name ends in `_e2e`; `STATIC_DIR` is set and is not the live web folder; `UPLOAD_DIR` and `DATA_KEY_FILE` are set and neither inside nor around `data/uploads` or `data/keys`; `CARGO_TARGET_DIR` is set and is not `target`. 28 tests in `e2e/tests/00-guard.spec.ts`. The helpers reset through the test build (`TEST_BACKEND`). **Limits:** it guards Playwright runs only (a `backend reset` or `reset-sample` started by hand is not checked; the database unit tests have their own `_e2e` check in `backend/src/testdb.rs`); a server already listening on the test port is reused whatever its settings (`reuseExistingServer: true`); the database check is by name only, so it cannot tell two checkouts' `_e2e` databases apart (R-19); paths are compared with this checkout's `data/` only (updated in the completion round). | 01 |
| R-06 | The e2e bundle build writes to the same `target/dx` folder the live server serves | The live frontend changes when tests build a different tree | Phase 03: the test app builds into `target/e2e-backend`, and Playwright refuses a missing `STATIC_DIR` or the live web folder (PHASE_03 §5). Completion round: it also refuses a missing `CARGO_TARGET_DIR` or `target`, so a test build never relinks `target/release/backend.exe`, and the helpers run the test build (`TEST_BACKEND`). The live `index.html` was not rewritten this round (SHA-256 still starts `0129f8c9af27f496`). **Limits:** a build outside Playwright (`node scripts/build.mjs`, `cargo build --release`) without `CARGO_TARGET_DIR` still writes into `target/`, which the live installation runs and serves. The live installation still runs the pre-Phase-02 backend (built 2026-12-05 19:00) and serves the Phase 02 test build of the web app (PHASE_03 §5) until the owner approves a restart on the new code (corrected in the completion round). | 03 |
| R-07 | "Service 5" names three things: the app ("Service 5 Management"), the Workforce module, and S5 residential maintenance | Confusing labels, wrong data placement | D-05; labels "Workforce" and "Residential Maintenance" | 07 |
| R-08 | Golden Gate licence unclear (manifest MIT, no LICENSE file, our docs say copy nothing) | Licence exposure if tokens are copied | D-03 | 19 |
| R-09 | Adding `Domain::Financial` ripples through 33 references, scopes, table lists, the design route list and 6 database CHECK constraints (§4) | Missed match arms, missed live updates | Exhaustive matches; tests per scope | 07 |
| R-10 | BMP defects (C-1 to C-6, H-1 to H-14), two money engines | Wrong money, data loss | Port rules into one Rust integer-centavo engine; port tests; explicit disposition per defect | 13-16 |
| R-11 | Maintenance records have no General/Residential category | Ambiguous classification | Additive column; ambiguous rows to review | 08 |
| R-12 | Data volume grows by orders of magnitude (S5 alone: 2,523 orders, 7,571 tasks, 916 assets) on a 13 MB database | Slow lists and dashboards | Synthetic data at source scale in Phase 03; pagination, indexes | 03 |
| R-13 | Restore is not atomic and table lists are hand-kept; the merge adds many tables | Partial restores | Central table registry with a test; atomic restore | 02, 18 |
| R-14 | BMP repository has 7 uncommitted files | Audit/source drift | Owner commits or stashes them in BMP (we stay read-only) | 01 |
| R-15 | VIP can open the Maintenance workspace today; matrix says deny by default | Policy mismatch | D-07 | 05 |
| R-19 | One `_e2e` database shared by several checkouts holds personnel data sealed with another checkout's `data/e2e/keys/personnel.key` (found in the completion round) | The test server refuses to start ("this server has a different data key") until `backend reset-sample` rebuilds the database. It stopped the first full run after the completion round's merge. | The refusal is intended: a server never starts on a key that cannot open stored data. Give each checkout its own `_e2e` database, or run `backend reset-sample` before a run from another checkout. Database unit tests on such a database need `SITEMONITOR_TEST_DATA_KEY_FILE` (D-41). | every phase (test runs) |
| R-20 | Work-package worktrees that share one cargo target can reuse each other's build artifacts (found in the completion round) | A worktree's test result may not reflect that worktree's code | Only main-tree runs count as results. Give each worktree its own `CARGO_TARGET_DIR`; the guard cannot see this, because it only refuses the checkout's own `target`. | every phase (test runs) |
| R-21 | Spec 47's read budget (p95 ≤ 300 ms at Service 5 scale, D-37) can fail under host load (found in the completion round) | A false failure, or a real slowdown dismissed as noise | Rerun spec 47 alone on a quiet host before calling a failure a regression. The NAS and device baseline (O-31) gives the real numbers. | 03 |

Status recorded since: R-04 and R-13 resolved and R-16 closed in Phase 02 (PHASE_02 §7, which adds R-18 for the CSP upgrade); R-06 resolved in Phase 03 (PHASE_03 §5); R-01, R-02, R-15 and R-17 in PHASE_01 §8. The completion round updated R-05 and R-06 and added R-19 to R-21.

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

1. D-01, D-02, D-04, D-07 and D-10 decided and recorded. **Status:** done in Phase 01 (`DECISION_LOG.md`).
2. Source availability settled: S5 JSON and BMP V3.3 backup hashed and stored privately, or an approved "synthetic only" decision. **Status:** settled as "synthetic only for now" in Phase 01 (D-04). The completion round added the private, Git-ignored `sources/` folder and the S5 JSON's full expected SHA-256. The files themselves wait for the owner (O-26).
3. Route inventory: every front-end route and API route with its required permission and role outcome, generated from code; matches the spec 36 route list. **Status:** done in the completion round. Regenerated from the merged code with all five roles: 195 API pairs, 2 other server routes and 28 front-end routes, all 28 in spec 36. `route_inventory.py --check` passes (PHASE_01 §3.3).
4. Schema inventory: all 58 tables with columns, keys, constraints and the TEXT columns that lack a CHECK. **Status:** done in the completion round. `scripts/schema_inventory.py` generated it from the migrated drill copy: 60 tables and 628 columns at `000027`, with keys, constraints, indexes and the 189 TEXT columns without a CHECK (PHASE_01 §4).
5. Per-account role mapping preview (counts and proposed role; no credentials). **Status:** done in Phase 01 (PHASE_01 §5).
6. Unit tests and the full e2e suite still pass on scratch data; no source changes other than approved guards. **Status:** Phase 01 re-ran specs 36 and 37 only. The completion round's main-tree results are in §15.4.

## 14. Not done in this phase

- No implementation, migration, commit, push or deployment. **Status:** still true of Phase 00. Its reports and the Phase 01 guard were committed later (`1a87246`, `790c80b`) but not pushed. Nothing was deployed on purpose; the Phase 02 test build of the web app that the live installation serves got there by accident (R-06).
- No BMP tests run (read-only repository). **Status:** still not run.
- No NAS or tablet/phone measurements; performance numbers are from this PC on synthetic sample data. **Status:** still not done; owner question O-31 asks for a date, the devices and a supervisor. Synthetic data at Service 5 scale now exists (`backend seed-scale`, spec 47; PHASE_03).

## 15. Completion round (2026-12-06)

The owner asked: "please continue, make sure phase 00 to phase 06 are 100% complete", then "proceed and complete". Nine work packages closed the open items of Phases 00-06 and were merged in the main tree on `feature/user-accounts`; nothing from the round is committed yet. This section covers Phase 00's items. Phase 01's (the guard, the inventories, their generators and CI) are in `PHASE_01_REPORT.md` §11.

### 15.1 What changed

| Item | Change | Closes |
|---|---|---|
| Checkpoint before the round (lead) | `data/backups/pre-completion-phases00-06-20261206-0335/` (§2): code patch, untracked files, Git state and a `pg_dump -Fc` of the live database at `000021`. | Steps 1-3 of the routine (§9) for this round; p00-01#12 (checkpoint before changes) |
| `backend verify-key` (WP6) | Loads the key without ever creating one (`vault::load_existing`). Opens every sealed value in `workers.profile`, `profile_change_requests.data` and `idempotency_keys.body` in a read-only transaction, prints counts only, and fails if any value does not open. Added to the routine (§9). | p00-01#5 (tool part) |
| Restore drill part 2 (lead) | Migrations `000022`-`000027` rehearsed on the Phase 00 restore copy, and the live key checked against it (§9). | p00-01#5 (drill part); p00-01#15 in part (the restore copy holds 175 workers at `000021`) |
| Private sources folder (WP8) | `.gitignore` ignores `docs/merge/unified-integration/sources/*` except its `README.md`. The README says what goes there (never committed, never quoted), how to fingerprint a file in PowerShell, Git Bash or Linux, and macOS, and to stop and ask the owner on a mismatch. | p00-01#6 (folder part); D-04 |
| Full S5 hash (lead) | `SOURCE_REGISTER.md` records `full_2026-12-04_297.json` with its full SHA-256 from `S5.md` line 193, marked expected, not yet supplied, and keeps a place for the BMP V3.3 backup. | p00-01#6 (hash part); gives RES-190-10 the value its importer needs to refuse a wrong file (the importer itself is Phase 09) |
| E2E guard and test build (WP8, lead) | R-05 and R-06 updated (§10): the guard checks seven settings, and test builds stay in `target/e2e-backend`. Details in PHASE_01 §11. | p00-01#4; XC-21 (guard part) |
| Baseline reproducibility (WP5) | Committed probe `e2e/perf/maint-probe.cjs` (refuses any port but 8738 and any database not named `*_e2e`; writes raw JSON and one trace per run), and `backend seed-scale` for synthetic data at Service 5 scale (scratch `_e2e` databases only). Measured in PHASE_03. | p00-01#13 (this PC only; NAS and devices wait for O-31); p00-01#14 |
| Risk register (this report) | R-05 and R-06 updated; R-19 to R-21 added (§10). | p00-01#12 (Phase 00 part) |
| Errata (this report) | §2, §3 and §7 corrected in place. | — |

### 15.2 Affected files

- `data/backups/pre-completion-phases00-06-20261206-0335/` (new; Git-ignored, never committed)
- `.gitignore` (two lines for `sources/`)
- `docs/merge/unified-integration/sources/README.md` (new)
- `docs/merge/unified-integration/SOURCE_REGISTER.md`
- `backend/src/main.rs` (the `verify-key` command) and `backend/src/services/vault.rs` (`load_existing`, `verify`), from WP6
- `e2e/perf/maint-probe.cjs` and `backend/src/seed_scale.rs` (both new), from WP5
- This report: §2, §3, §7, §9, §10, §13, §14 and this section
- Database `sitemonitor_restore_drill` (scratch only): migrated from `000021` to `000027` by the drill

### 15.3 Migration impact

- None from Phase 00's items: they add no migration, and the live database is untouched (still at `000021`; the live server still runs the pre-Phase-02 binary).
- The only database they changed is the scratch `sitemonitor_restore_drill`, migrated to `000027` on purpose by drill part 2.
- The round's two new migrations are `000026` (PHASE_01 §11.3, p00-01#3) and `000027` (maintenance and photo-lookup indexes, WP5 and the lead). Both are additive. They reach the live database only at the restart the owner approves, together with `000022`-`000025`.

### 15.4 Tests

| Change | Test or evidence |
|---|---|
| Restore drill part 2 | The two commands and their output (§9), recorded by the lead in the main tree. |
| `verify-key` | Rust tests `load_existing_never_creates_a_key` and `tally_counts_opened_failed_and_plain` (`backend/src/services/vault.rs`), and the drill run (§9). |
| Sources folder | `git check-ignore -v` names the `.gitignore` rule for any other file in `sources/`; its `README.md` is not ignored (checked while writing this section). |
| E2E guard (R-05, R-06) | `e2e/tests/00-guard.spec.ts`, 28 tests; titles in PHASE_01 §11.4. |
| `seed-scale` (WP5) | Rust test `only_scratch_databases` (`backend/src/seed_scale.rs`); spec 47 "every maintenance list answers within the read budget at Service 5 scale". |

Main-tree runs only. The packages' own runs used worktrees whose builds could reuse each other's artifacts (R-20), so none is counted here.

- **Unit tests.** First run after the merge: shared 41 passed, frontend 27 passed; backend 102 passed and 2 failed with "different data key" (portal `a_decision_saves_the_worker_the_request_and_the_log_together_or_nothing`, package `a_safety_copy_opens_with_its_passphrase`). The tests' throwaway key differed from the key that sealed the e2e database; `SITEMONITOR_TEST_DATA_KEY_FILE` (test builds only, D-41) fixes that. Rerun: <!-- LEAD: unit results -->
- **End-to-end.** The first full run after the merge stopped before any test: the test server refused to start, because `sitemonitor_e2e` held personnel data a worktree run had sealed with its own key (R-19). The lead rebuilt it with `backend reset-sample` and started the run again. Results: <!-- LEAD: e2e results -->

### 15.5 Behaviour changes the owner will notice

- None in the app, for any role: Phase 00's items are backups, documents and tooling.
- Files copied into `docs/merge/unified-integration/sources/` stay out of Git; only its README is tracked.
- Running the end-to-end tests now needs seven settings, and the old four-setting recipe is refused (PHASE_01 §11.5).
- At the next restart on the new code, the live database moves from `000021` to `000027`, as rehearsed in §9. That restart waits for the owner.

### 15.6 Decisions

- **D-04** (source data): the folder half is built; the files wait for the owner (O-26).
- **D-06** (restore drill): used again for part 2, on the drill copy only.
- **D-10** (e2e guard): same intent, wider scope; no new decision (PHASE_01 §11.6).
- **D-37** (built; proposed, awaiting owner confirmation): the budgets the tests enforce, including spec 47's, which can fail under host load (R-21).
- **D-41** (built; proposed, awaiting owner confirmation): the unit tests' own `_e2e` database, and `SITEMONITOR_TEST_DATA_KEY_FILE` when it holds e2e-sealed data (R-19).
- The checkpoint and the drill needed no new decision.

### 15.7 Still open

| Item | Why | Waits for |
|---|---|---|
| S5 JSON and BMP V3.3 backup (p00-01#17) | Not supplied; real imports in Phases 09 and 13-16 wait for them. | Owner (O-26, D-04) |
| BMP's 7 uncommitted files (p00-01#20, R-14) | We stay read-only in BMP. | Owner (O-24) |
| RPO / RTO and the NAS backup routine (p00-01#16) | Proposals only; no NAS access. | Owner (O-13); Phase 18 verifies the NAS backup and restore |
| NAS and device baseline (p00-01#13, part) | Only this PC was measured. | Owner (O-31) |
| Restart on the new code (p00-01#7, R-06) | The live installation runs the pre-Phase-02 backend and serves the Phase 02 test build of the web app; migrations `000022`-`000027` apply at that restart. No decision is logged for it yet. | Owner |
| Push and commit (p00-01#15) | `1a87246` and `790c80b` are not pushed and the round is not committed, so the code checkpoint exists only on this PC. | Owner |
| `bash.exe.stackdump`, `.vscode/` | Left untouched. | Owner (O-29) |
| Restore test of the pre-completion dump | Not done: drill part 2 used the Phase 00 copy. | The next drill (D-06) |

### 15.8 Rollback

- **(1) Code only.** `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar`, and delete the files the round added: the untracked files that `git-state.txt` in the checkpoint folder does not list (Phase 00's are `docs/merge/unified-integration/sources/README.md` and WP5's two files in §15.2). This undoes the whole round, every phase. For Phase 00's own documents alone: `git checkout -- .gitignore docs/merge/unified-integration/SOURCE_REGISTER.md` and delete `sources/README.md`, after moving any source file out of `sources/`, or Git will offer to commit it. `verify-key` cannot be taken out alone: `vault.rs` also carries other packages' changes.
- **(2) Database restore and (3) targeted** do not apply: Phase 00's items changed no live data and added no migration. To reset the drill copy, drop `sitemonitor_restore_drill` and restore a checkpoint dump into it (D-06).

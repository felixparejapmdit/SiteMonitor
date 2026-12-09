# Phase 03 report: performance baseline and fixes

**Date:** 2026-12-06 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes below are uncommitted)
**Status:** waiting for owner review. First delivered as "complete" with four parity rows deferred and no owner decision behind them (§7) (corrected in the completion round). The completion round (§10) built them, HOST-416-11 only in part. What is left waits on the owner (O-31, D-33, D-36, D-37) or on the lead's final test counts (§10.6). The first measurements were taken after Phases 02, 05 and 06 were in place, so the numbers include their cost.

## 1. Summary

- **No regression against Phase 00.** API reads take 1 to 4 ms at p50. A cold page load takes 875 ms at p50 (887 ms in Phase 00), and a warm reload 294 ms (298 ms).
- **In-app navigation is well inside the budgets** of `10_PERFORMANCE_REQUIREMENTS.md`, on the sample estate:
  - the address changes in 1 to 2 ms;
  - the new page is drawn in 22 to 36 ms at p50, and 70 ms at most at p95;
  - no long tasks.

  Phase 00's ~295 ms figure was the probe's own overhead (a full Playwright round trip per click), not the app.
- **One problem found at scale, and fixed.** With 1,016 workers, Personnel drew every row at once. That blocked the page for up to 202 ms, and the page settled at 201/239 ms (p50/p95).
  - Personnel now draws 200 rows, with a "Show more" button. It settles at 101/109 ms, and its longest task is 67 ms.
  - Search, filters and "Select all" still cover everyone.
- **R-06 fixed (Phase 00 risk register).** A test build had replaced the app the running installation serves, once, on this machine, at 00:54. Playwright now refuses to run unless the test app is built into its own folder.
- **Wasm grew 101 KB (+1.8%)**, or 35 KB gzipped, for the Phase 05/06 role code and the portal (§3.4).
- **Completion round (§10): maintenance at Service 5 scale.** With synthetic data at that scale, every maintenance list now answers within the 300 ms read budget (worst p95 181 ms, from up to 958 ms), and the dashboard p95 is 126 ms (from 285 ms). The steady alert sweep takes 48–56 ms (from 104–132 ms). Workforce list reads decrypt only the workers changed since the last read. WP5 measured this in its own copy of the code on this PC, not on the NAS (O-31).

## 2. How it was measured

| | |
|---|---|
| Host | Intel i9-10980HK (16 threads), 32 GB, Windows 11 (10.0.26300) |
| Browser | Headless Chromium (Playwright), 1440 × 900 |
| Server | Release build on port 8738 with database `sitemonitor_e2e`, in demo mode. The live installation (port 8737) was not used. |
| Web app | Release bundle in `target/e2e-backend/dx/...`, separate from the live folder (§5) |
| Network | Localhost. No NAS, LAN or device measurements yet (§7). |
| Data | The sample estate (`reset-sample` plus `POST /settings/sample-data`). The scale test adds 1,000 synthetic workers (`Load Test NNN`), 1,016 in all. |
| Samples | API: 30 per route. Page loads: 5. In-app navigation: 7 rounds on the sample estate and 5 at scale, each round visiting 9 routes. |

The in-page probe navigates inside the app, without a reload, and times each visit with the browser's Performance API:

| Measure | What it times |
|---|---|
| `url` | The address changing |
| `painted` | Two animation frames passing, so the new page is on screen |
| `settled` | The last DOM change before 400 ms of quiet. This catches rows that arrive after the first paint. |
| `longest_task` | The longest main-thread task (≥ 50 ms) during the visit |

The probe scripts are session tools and are not in the repository. They refuse every port except 8738 and read the demo password from `e2e/tests/helpers.ts`. No real account is used. The completion round added a maintenance probe to the repository tree, `e2e/perf/maint-probe.cjs`, with the same port guard plus an `_e2e` database guard (§10.1).

## 3. Results

### 3.1 API reads and page loads, compared with Phase 00 (sample estate)

| Measure | Phase 00 | Phase 03 |
|---|---:|---:|
| API reads, 13 routes: p50 range / worst p95 | 1–5 / 9 ms | 1–4 / 5 ms |
| Cold load to app ready, p50 / p95 | 887 / 896 ms | 875 / 910 ms |
| Warm reload to app ready, p50 / p95 | 298 / 311 ms | 294 / 298 ms |

The status codes match Phase 00:
- `/api/job-orders/requests` returns 405; it is a POST route.
- The four maintenance reads return 403 for this account in both runs.

### 3.2 In-app navigation, sample estate (7 rounds, ms)

| Route | url p50 | painted p50 / p95 | settled p50 / p95 | longest task |
|---|---:|---:|---:|---:|
| `/` | 1 | 32 / 67 | 32 / 70 | 0 |
| `/agenda` | 1 | 30 / 32 | 30 / 32 | 0 |
| `/people` | 1 | 22 / 27 | 22 / 27 | 0 |
| `/operations` | 2 | 36 / 40 | 36 / 40 | 0 |
| `/settings` | 1 | 29 / 33 | 29 / 33 | 0 |
| `/workforce` | 1 | 31 / 58 | 35 / 68 | 0 |
| `/personnel` | 1 | 33 / 47 | 33 / 47 | 0 |
| `/crew` | 1 | 26 / 32 | 26 / 32 | 0 |
| `/archive` | 1 | 29 / 34 | 29 / 34 | 0 |

Every route meets "navigation feedback ≤ 100 ms" and "cached display ≤ 200 ms".

### 3.3 Scale: 1,016 workers (5 rounds, ms)

| Route | Before: settled p50 / p95 | Before: longest task p50 / max | After: settled p50 / p95 | After: longest task p50 / max |
|---|---:|---:|---:|---:|
| `/personnel` | **201 / 239** | **154 / 202** | 101 / 109 | 56 / 67 |
| `/crew` | 124 / 132 | 62 / 77 | 72 / 97 | 0 |
| `/workforce` | 122 / 140 | 0 | 124 / 141 | 0 |
| `/` | 32 / 70 | 0 | 50 / 71 | 0 |
| other 5 routes | 21–31 / ≤ 36 | 0 | 21–30 / ≤ 35 | 0 |

- `GET /api/workers` returns 1,016 workers in 44 ms.
- **Personnel, before the fix:** it missed the 200 ms "cached display" budget at both p50 and p95, and input froze for up to 202 ms.
- **Personnel, after the fix:** it settles under 110 ms. Its longest task, 67 ms, is under the 100 ms feedback budget.
- **Crew** was not changed. Its long task in the "before" run was absent from the "after" run, so it is recorded as run-to-run variance, not as a fix.
- **Workforce** settles at about 125 ms with 1,016 workers. This is within budget and unchanged.

### 3.4 Wasm size

| | Phase 00 | Phase 03 | Change |
|---|---:|---:|---:|
| `frontend_bg-*.wasm` | 5,570 KB | 5,671 KB | +101 KB (+1.8%) |
| gzipped, as served (the server compresses responses) | 1,873 KB | 1,908 KB | +35 KB |

The growth comes from two changes: the portal view (new in Phase 06) and the two new roles in the shared access code (Phase 05). The release profile already optimizes for size (`opt-level = "z"`). The cold load did not get slower (§3.1).

## 4. Changes

| File | Change |
|---|---|
| `frontend/src/views/personnel.rs` | Draws `ROWS_AT_ONCE` (200) rows. A **Show N more (x of y shown)** button adds 200 at a time. Search and filters still apply to everyone. The checkbox label now reads **Select all N that match**, and it selects all N matching workers, not only the rows drawn. |
| `e2e/tests/40-performance.spec.ts` | New. Imports 250 synthetic workers, then checks four things: that 200 rows are drawn; the counts on the button and the "Select all" label; that "Show more" adds the next rows; and that a search finds a worker beyond row 200, with no button shown. |
| `e2e/playwright.config.ts` | Refuses to run when `STATIC_DIR` is unset or points at the live web folder (R-06). |
| `README.md` (Tests) | How to build the test app into its own folder (`CARGO_TARGET_DIR`) and point `STATIC_DIR` at it, and why. |

No server code, migration or data changed in the first delivery. The completion round changed server code and added migration 000027 (§10) (corrected in the completion round).

## 5. R-06: a test build replaced the live app

**What happened.** `dx bundle` writes to `target/dx/frontend/release/web/public`, and a running installation serves that folder by default.
- The Phase 02 test run at 00:54 rebuilt the app there, and the installation on port 8737 has served that build since.
- That build is the Phase 02 frontend. It works with the live backend, and nothing broke.
- It was never approved for the live installation. It stays in place until the owner decides; nothing was rolled back without approval.

**Fix.** Tests now build into their own folder:
- `CARGO_TARGET_DIR` is set before `dx bundle`, so the build goes to `target/e2e-backend/...`.
- The test server's `STATIC_DIR` points at that folder.
- Playwright refuses to start if `STATIC_DIR` is missing or points at the live folder.

**Verified.** The live `index.html` has kept the same SHA-256 (`0129f8c9…`) across every later run: the Phase 03 measurements, spec 39, and the final full run (§6). A copy of the live folder's unhashed files was kept outside the repository before the first isolated run.

**Completion round.** The lead found the same live hash (`0129f8c9af27f496…`); test builds used `CARGO_TARGET_DIR=target\e2e-backend` and a `STATIC_DIR` under it. The guard moved to `e2e/guard.ts` (WP8). It now compares real paths, follows links and ignores letter case on Windows, so another spelling of the live folder is refused too (spec 00, §10.6).

## 6. Tests

| Test | Result |
|---|---|
| `frontend` unit tests; `cargo check --target wasm32-unknown-unknown` | 24 passed; clean |
| e2e `40-performance.spec.ts` | Not recorded in Phase 03 (corrected in the completion round). The completion round's run is in §10.6. |
| Full e2e suite, isolated build | Not recorded in Phase 03 (corrected in the completion round). The completion round's run is in §10.6. |

## 7. Not done, and why

**Parity register rows for Phase 03.** A read-only count on the live database (no contents read) found 175 workers and zero rows in every maintenance table: work orders, inspections, concerns, equipment, occurrences and incidents.

| Row | Finding | Decision |
|---|---|---|
| HOST-444-11 | Per-row queries in three lists: up to 3 for each work order (list capped at 2,000), 1 for each inspection (capped at 1,000), and several for each equipment card | **Done in the completion round** (§10.1). It was first deferred because no maintenance records existed yet. That was neither an owner decision nor a later phase, and D-04 calls for synthetic fixtures meanwhile (corrected in the completion round). |
| HOST-444-12 | The concerns list has no limit | **Done in the completion round** (§10.1): every active concern, then the closed ones 200 at a time, in the server and in the page (corrected in the completion round). |
| HOST-444-13 | The 5-minute sweep reads whole tables | **Done in the completion round** (§10.1). It still checks every open condition on each run, to see which ones cleared (§10.9) (corrected in the completion round). |
| HOST-416-11 | Every read of the workforce decrypts every full profile, photo included | **Partly built in the completion round**, per D-33 (§10.1). This row first said "Measured (§3.5)", but there is no §3.5 and no decrypt time was measured. The only figure is the 44 ms `GET /api/workers` in §3.3, on synthetic workers this report doesn't say had photos (corrected in the completion round). Keeping photos out of the encrypted profile would change the stored data format; that needs an owner decision. |

- **Shared workers cache: done in the completion round** (p03#9, §10.1). Pages that use `use_workers()` now share one list and one request, and saves update it in place. Before, each page fetched `/api/workers` when it opened (44 ms with 1,016 workers), and no page reused another's copy (corrected in the completion round).
- **NAS, LAN, tablet and phone measurements.** These need the NAS build, which needs deployment approval, and real devices. Owner question O-31 now asks for them (§10.8).
- **Data at source scale.** D-04 calls for synthetic fixtures until the source files arrive; this report first said the scale test was waiting on it (corrected in the completion round). The completion round added `backend seed-scale`, which builds maintenance records at Service 5 scale in a scratch database (§10.1). Measure again with the real files when the residential and BMP data arrive (Phases 09 and 14).
- **Theme switching** (≤ 100 ms response, ≤ 200 ms transition) is measured on every run, not left out as this report first said (corrected in the completion round). Spec 36's "switching is instant and keeps everything: no reload, no remount, no data requests, nothing typed lost" asserts the first response and every switch under 100 ms and writes the timings to `switching.json`. The transition is 0.18 s (`frontend/styles/input.css:457-459`). This report doesn't copy the figures.
- **Old wasm builds in `target/dx`.** Earlier builds left hashed files behind. They use disk space but are not served.

## 8. Risk register

- **R-06 resolved** (§5). Parity register row `AUTH-016-10` (separate build output) is done.
- **R-12 mitigated** (Phase 00 risk register: data volume at source scale), in the completion round. The seeder, migration 000027, the batched lists, concerns paging, the incremental sweep and the scheduler's task refresh bring every maintenance list within budget on this PC: p95 ≤ 181 ms, dashboard p95 126 ms (§10.2). Residual: the NAS and devices are not measured (O-31), and the merged code, with lead row 14, was not measured again (§10.3).
- **New: spec 47's budget test is sensitive to host load.** It times the server from the same machine.
  - In WP5's runs, equipment (`assets`) p95 was about 178 ms on a quiet machine. It reached 352 and 374 ms while a screensaver loaded the host and made every endpoint 2–5× slower.
  - The test measures an over-budget endpoint once more before failing, but sustained load can still fail it. Run it on a quiet machine (D-37).
  - If it must survive load, WP5's next step is a LATERAL query for each machine's last three readings: 26–32 ms against 66–69 ms for the current query under the same load. Not made.
  - Spec 48's search test has a smaller timing risk: it types 25 ms apart and counts a second filter pass if the machine stalls over 150 ms between two keys.
- **Layout shift under load.** WP5's probe saw a 0.33 shift on Monitors in runs taken under load. Spec 36 fails a route at 0.1 (D-37).
- **Workforce cache key (low).** Cached profiles are matched by row version (`xmin`, `ctid`). A version can repeat only after transaction-id wraparound with the row back in the same slot. A `shortcut:` comment in `backend/src/services/workforce.rs` marks it.

## 9. Rollback

**First delivery:**

1. Delete `e2e/tests/40-performance.spec.ts`.
2. Revert only the Phase 03 edits in the other three files in §4. Don't restore whole files with `git checkout --`: the README, and possibly the other two files, also hold other phases' uncommitted changes.

No migration, setting or data is involved in the first delivery. The completion round adds migration 000027 (corrected in the completion round).

**Migration 000027 (completion round).** Needed only on a database where 000027 has run: today the scratch and drill databases, not the live one. Stop the server, then:

```sql
DROP INDEX IF EXISTS decision_alerts_photo_url_idx, site_photos_image_url_idx, maint_inspections_encoded_idx,
  maint_work_orders_created_idx, maint_verifications_order_idx, maint_work_materials_order_idx,
  maint_inspections_supersedes_idx, maint_inspections_occurrence_idx, maint_pm_occ_open_idx,
  maint_pm_occ_plan_idx, maint_readings_retest_idx;
DELETE FROM seaql_migrations WHERE version = 'm20261218_000027_maint_indexes';
```

- The first statement is the migration's own `down()`.
- Only speed is lost: the maintenance lists, the sweep and the `/uploads` photo lookups scan their tables again.
- While the new code stays, prefer a forward migration that drops just the index at fault.

The rollback of the whole completion round is in §10.10.

## 10. Completion round (2026-12-06)

The owner asked: "please continue, make sure phase 00 to phase 06 are 100% complete", then "proceed and complete". Nine work packages, each built in its own copy of the code, closed the open items of Phases 00-06 and were merged. The lead then made 15 more changes ("lead rows" below). For this phase:
- **WP5**, maintenance at Service 5 scale, did most of the work;
- **WP3A** added the decrypted-profile cache on the server, and **WP3B** the shared workers list and the long-list limits in the browser;
- **lead row 10** sends the incidents roster through that cache, and **lead row 14** draws the work-order and Equipment care tables 200 rows at a time;
- WP4, WP7 and WP8 closed smaller items: layout shift, full reloads, quick search and the build-folder guard.

Codes such as p03#0 are the audit's item codes. HOST- and AUTH- IDs are parity register rows, XC- IDs the audit's cross-cutting items, and R- IDs risks. Nothing is committed.

### 10.1 What changed

**HOST-444-11: batched maintenance lists** (p03#0, p04#9; WP5)
- Work orders: one query returns the list and each order's concerns, assignees and contributors. Every filter applies before the 2,000 cap, newest first: equipment, project, dates, the person's zones, area, status, `open=true`, person (lead, assignee or logger) and concern.
- Inspections: one query brings each form's serial, its item count and the answer and defect counts. Status and zones apply before the 1,000 cap. Paper forms: status and zones before the 2,000 cap.
- Equipment care: every card in four queries, instead of four for each card.
- Single-record reads and the row shapes are unchanged.

**HOST-444-12: concerns paging** (p03#4, p04#9; WP5)
- `GET /api/maintenance/concerns?active=true` returns every active concern, with no cap. `?active=false` returns closed and cancelled ones, newest first, 200 a page; `before=<created_at>,<id>` asks for the next page. A bad cursor, or `before` without `active=false`, gets 400. With no parameter the reply is unchanged.
- Suggestions (linking a concern, or a new work order): filtered in SQL, the newest 50.
- The Concerns page and the new work-order form ask for `active=true`. With **Active only** off, the page adds the first history page and a **Show older** button.

**HOST-444-13: incremental sweep, and no writes when reading** (p03#1, p04#9; WP5)
- One sweep runs at a time (an advisory lock). Only alerts that changed are written, with a new version. Unchanged ones get `last_seen_at` in one statement, new ones go in one insert, and resolutions in one update. Escalation still counts from the time first seen.
- Tonight's duty schedule is read by its id, so one record is decrypted; the old full read is the fallback.
- Reading the preventive task list writes nothing: Missed and Quiet Day flags are worked out for the reply. The scheduler stores them every 5 minutes, just before the sweep, and logs each sweep's summary and time.

**Indexes: migration 000027** (p03#5; WP5 and lead row 3)
- Nine maintenance indexes: retests, superseded inspections, a plan's tasks, open and missed tasks, a task's inspections by revision, a work order's materials and verifications, and the newest-first order of work orders and inspections.
- Two photo-lookup indexes for `/uploads` (lead row 3), reported in PHASE_02_REPORT.

**R-12, XC-15: data at Service 5 scale** (p03#3, p00-01#14, cross#14; WP5, lead rows 1 and 4)
- `backend seed-scale` adds 2,523 work orders, 7,571 preventive tasks, 916 live equipment records, 3,154 concerns, 8,664 inspections and 346 plans to the sample estate. The ratios are in the header of `backend/src/seed_scale.rs`. Every name is synthetic.
- It refuses any database whose name doesn't end in `_e2e`, and production refuses the command. It runs once, after `reset-sample` and the sample data.
- Spec 47 runs it through the test build of the backend (`TEST_BACKEND` in `e2e/tests/helpers.ts`, lead row 4), and the probe through `SITEMONITOR_TEST_BACKEND`.

**Probe, traces and frame times** (p00-01#13, p03#15, crit#5; WP5)
- `e2e/perf/maint-probe.cjs` records API p50/p95, the sweep, in-app navigation (plain and with CPU×4), layout shift, DOM commits, whether the sidebar is kept (no remount), frame times while scrolling and dragging the map, and one Chrome trace of the slowest page. Each run also records the host, browser, cache state, sample counts and dataset.
- It refuses any port but 8738 and any database whose name doesn't end in `_e2e`. From `e2e/`: `node perf/maint-probe.cjs <label> [--seed] [--workforce] [--no-browser]`. `--seed` wipes the scratch database and loads the sample data plus Service 5-scale records.
- It found one layout shift, now fixed: Alerts & reports drew its figures after the alert list and pushed the list about 400 px down (0.437). The figures' grid now draws with placeholders while loading (0.004).

**Lazy thumbnails** (p03#13; WP5)
- The six list thumbnails (live feed, decision pipeline, Map Studio's base-map history) have `loading="lazy"` and `decoding="async"`.

**Search and filter pauses** (p03#11; WP5, WP3B, WP7)
- Work orders: the date filters apply on change, not on each keystroke. **Open** asks the server (`open=true`) instead of loading 2,000 rows.
- Personnel search (WP3B) and quick search (WP7) apply 150 ms after typing pauses, using only the last text.

**HOST-416-11, in part: the decrypted-profile cache** (p03#2, crit#3, p04#10; WP3A and lead row 10)
- List reads (`services::workforce::list_people`) read every worker's row version (`xmin`, `ctid`) and decrypt only rows that are new or changed since the last read. Deleted workers are dropped from the cache.
- Cached copies have every data URL cut to its header, so no picture is kept. They are a read-only type that can't be saved back over the full record.
- Users: the workers list, zone checks, the summary, the family roster, groups, dependability, project history, the A# checks, the job-order board and print check, and the incidents roster (lead row 10).
- Full reads still decrypt every profile, photos included: profile detail, the photo, saves, Start New Day, export, import preview, snapshots, the Service 5 parity command and the portal.
- Older Service 5 records that keep the picture in `photo` now count as having a photo.
- WP3A's single-grant fixes (HOST-416-01 to -03) belong to Phase 05 and its report. The names-only family roster among them reads through the same cache.

**Shared workers list in the browser** (p03#9; WP3B)
- `use_workers()` keeps its signature but reads one shared list, with one request in flight. A failed load isn't kept.
- The list belongs to one account, role, set of permissions and zones, and one reload count, so another account or narrower access never reuses it. It is dropped when nobody is signed in.
- Personnel and Assignments use it too. Attendance, org-chart and visitation group saves put the saved person into the list instead of reloading everyone.

**Long lists, 200 rows at a time** (p03#12, p03#19; WP3B and lead row 14)
- The shared **Show N more (x of y shown)** button (`ShowMore`, 200 rows, `personnel::ROWS_AT_ONCE`) now also limits:
  - the project group dialog's members, and a visitation group's members and add-member pool (WP3B);
  - the work-order table and the Equipment care table (lead row 14).
- Search, filters and "Select all" still cover every row.
- Spec 48 now clicks "Select all N that match" and checks it ticks everyone, beyond the 200 drawn rows (p03#19).

**Smaller items**
- No full reloads (p03#10; WP7): switching the Clinic module on or off no longer reloads the app, and the workspace lists reload in parallel.
- Layout shift (p03#14; WP4): spec 36 measures it on every route load, in every look, and fails a route at 0.1 or more (D-37). The theme-switch test asserts it too.
- Build-folder guard (p03#8, AUTH-016-10, R-06; WP8): §5.
- README test instructions (p03#8, p00-01#11): the Tests section now explains the guard and builds the test app under `target\e2e-backend`, with `STATIC_DIR` pointing there (`README.md`, about lines 437-460). WP8 supplied the text. The garbled `STATIC_DIR` example the audit found is gone.

Other phases' items, closed in the same files, belong to their own phases' reports:
- WP5's CSV guard in `alerts.rs` and WP3B's visit-sheet CSV fix (HOST-401-11, XC-14): Phase 02.
- WP5's change to Alerts & reports, so Office Staff no longer ask for maintenance snapshots, which the server refuses (p05#13): Phase 05.
- The browser half of the job-order print check (HOST-306-06, D-34): Phase 06.

### 10.2 Measurements (WP5, before and after)

**How these were taken.**
- WP5 measured them **in its own copy of the code, on this PC**: Intel i9-10980HK (16 threads), 32 GB, Windows 11 (10.0.26300), with the server, PostgreSQL and the browser on the same machine (no LAN). Headless Chromium 158 (Playwright), Node 24.16.
- **Not on the NAS or the office devices** (O-31). CPU×4 is Chrome's CPU throttling standing in for a slow device, not a real one.
- Data: the sample estate plus `backend seed-scale`: 2,523 work orders; 7,571 preventive tasks (1,545 in the task list's default ±30 days); 916 live equipment records with 10,932 readings; 3,154 concerns (136 active); 8,664 inspections with 155,952 answers; 346 plans; 24 zones; 476–478 alert conditions.
- "Before" (`before2`) is the code as Phases 00-06 were first delivered, plus the seeder. "After" (`after2`) is WP5's code alone, before its last fix to Alerts & reports: without the other packages and without lead rows 10 and 14. Both ran on a quiet machine (CPU about 12%) between 05:13 and 05:24. Two earlier runs, taken while other agents were building, are not used.
- API: an Office Admin holding every maintenance grant; 3 warm-up requests discarded, then 30 timed requests per endpoint, one after another on one connection. Browser: in-app sidebar navigation after the app's first load, HTTP cache on, 3 rounds per page.
- These are measurements, not this round's test results (§10.6).

**API reads, p50 / p95 ms (rows)**

| Endpoint | Before | After |
|---|---:|---:|
| `dashboard` | 273.9 / 285.1 | 102.6 / 126.4 |
| `work-orders` (2,000) | 935.0 / 957.6 | 132.0 / 140.0 |
| `work-orders?open=true` | 927.2 / 951.6 (2,000: parameter ignored) | 8.3 / 9.2 (76) |
| `work-orders?status=Closed` | 892.7 / 921.4 (1,886: filtered after the cap) | 136.4 / 174.6 (2,000) |
| `inspections` (1,000) | 485.7 / 525.9 | 62.6 / 78.1 |
| `assets` (916 cards, 3.2 MB) | 699.8 / 711.5 | 150.3 / 178.2 |
| `concerns?active=true` | 152.8 / 159.0 (3,154: parameter ignored) | 10.2 / 13.0 (136) |
| `concerns?active=false`, first page | 151.4 / 161.1 (3,154) | 15.6 / 19.7 (200) |
| `concerns`, no parameter (unchanged reply) | 153.8 / 160.6 | 154.3 / 180.7 |
| `pm/occurrences` (1,545) | 45.1 / 49.7 | 36.3 / 39.3 |
| `forms` (2,000) | 104.0 / 110.5 | 104.0 / 111.2 |
| `alerts` (477 / 478) | 15.4 / 17.1 | 15.7 / 21.2 |
| 13 other maintenance lists | p95 ≤ 21 | p95 ≤ 21 |

- Before, the work-order, inspection and equipment lists missed the 300 ms read budget. After, every list meets it. The worst p95 is 180.7 ms, for concerns with no parameter, which the pages no longer ask for. The dashboard p95, 126 ms, is far inside its 2 s budget.
- A third quiet run (`after3`) agreed, at p95: dashboard 120.9, equipment 158.3, work orders 125.4, inspections 62.4 ms.

**Alert sweep, ms**

| | Before | After |
|---|---|---|
| Scheduler, steady state | 104–132 (0 new, 0–8 escalated). Every live alert was rewritten each time. | **48–56** (0 new; 7 escalated in one run, no change in the other). Only changed alerts are written. |
| Scheduler, first sweep after seeding (476 new, 70 escalated) | 164 | 173, logged only in a run taken under load |
| `POST /alerts/sweep`, six times | 145, 140, 146, 110, 153, 107 (no changes) | 64 (478 new, 71 escalated), then 75, 37, 37, 35, 36 |

**Query plans.** `EXPLAIN ANALYZE` at this scale, read-only on WP5's scratch database, showed the new indexes in use and no per-row sequential scan on an inner side:
- the sweep's readings check, 4.5 ms (index-only scan on the retest index);
- missed tasks, 0.9 ms;
- the dashboard's inspections due, 4.3 ms;
- the review queue, 1.4 ms;
- the work-order list's order and cap, 0.4 ms.

**In-app navigation, settled p50 ms, before → after**

| Page | Plain | CPU×4 |
|---|---:|---:|
| Work orders | 1,175 → 32 | 1,210 → 126 |
| Equipment care | 850 → 245 | 1,093 → 510 |
| Concerns | 240 → 28 | 402 → 66 |
| Inspections | 110 → 21 | 115 → 32 |
| Alerts & reports | 348 → 144 | 495 → 507 |
| Dashboard | 34 → 48 | 49 → 48 |
| Monitors | 22 → 27 | 72 → 70 |
| Forms | 20 → 26 | 44 → 40 |
| Emergency | 25 → 29 | 77 → 77 |

- First paint (painted p50) is about 35 ms at most, plain, on every page in both builds, and at most 99 ms at CPU×4.
- DOM commits p50 2–4. The sidebar was kept on every navigation (no remount).
- Longest task at CPU×4 (p50): work orders 119 → 52 ms, Equipment care 274 → 267 ms.
- Layout shift: Alerts & reports 0.437 plain and 0.222 at CPU×4, in both builds. After the fix (run `after4`, same probe) 0.004 and 0.004; `after4`'s timings were taken under load and are not used. Every other page showed 0, except Monitors: 0.046 once at CPU×4, and 0.33 in runs under load (§8).

**Scrolling, share of frames dropped (25 ms or more; 240 frames), before → after**

| List | Plain | CPU×4 |
|---|---:|---:|
| Equipment care (916 rows) | 0% → 0% | 0% → 0% |
| Work orders, status All (2,000 rows) | 0% → 0% | 40% → 41.7% (p95 frame 33.4 ms) |

**Workforce at 1,016 workers** (`after3 --workforce`: WP5's code, so without WP3A's cache, WP3B's browser changes or the lead's rows)

| Page | Settled p50, plain / CPU×4 | Notes |
|---|---:|---|
| Overview (estate map) | 32 / 162 ms (p95 90 / 490) | Dragging the map: 0% frames dropped plain, 0.3% at CPU×4 (max 50 ms) |
| Crew | 47 / 121 ms | Lists 5 jobs, not workers; nothing to scroll |
| Personnel | 80 / 337 ms | Longest task (p50) 50 / 287 ms. Scrolling its 200 rows: 0% dropped plain, 10.4% at CPU×4 (p95 33.4, max 66.7 ms) |

**WP3A and WP3B measured nothing:** they could not run the server or a database. Spec 43's last test logs `GET /api/workers` p50 and p95 over 20 calls when the suite runs; that is on the sample estate, not at scale. The cache has not been measured at 1,016 workers (§10.9).

**Raw results.** Each run wrote its JSON and one Chrome trace (`before2`: work orders; `after2`: Equipment care) to WP5's Git-ignored `data/e2e/perf`, outside this repository. They were not copied to `reports/perf/` (§10.9).

### 10.3 Residual problems

WP5's measurements left three problems that needed paging or virtualization, beyond its package:
1. **Equipment care drew all 916 cards at once.** It settled in 245 ms plain, over the 200 ms cached-display budget, and 510 ms at CPU×4, with a 267 ms long task.
2. **Scrolling the 2,000-row work-order table** (status All) at CPU×4 dropped about 40% of frames, unchanged by WP5.
3. **Personnel at CPU×4** (1,016 workers) had a 287 ms long task on navigation and dropped 10.4% of frames while scrolling. Measured before WP3A's and WP3B's changes.

**Lead row 14 caps the first two.**
- The work-order table and the Equipment care table now draw 200 rows at a time, with **Show N more**.
- The server still sends every row (up to 2,000 orders; all 916 cards), and the work-order filters still cover all of them.
- **Not measured again** after the change, and no test checks these two caps.

Personnel already drew 200 rows. Row 14 doesn't touch it, and its CPU×4 long task was not measured again with the merged code. At CPU×4, Alerts & reports (507 ms) and Overview's p95 (490 ms) are also over 200 ms; neither was changed.

WP5 also noted two smaller problems on Alerts & reports, both left as they are:
- When "Critical risk" shows, its banner appears above the figures once they load, a shift of about 44 px.
- The placeholder grid assumes the dashboard sends the incident row exactly when the page's `can_see_incidents()` is true, the same rule as the server's. If that rule changes on one side only, one row of the grid will shift.

### 10.4 Affected files

**Server**
- `backend/src/seed_scale.rs` (new). `backend/src/main.rs`: the `seed-scale` command, its refusal in production, and the header doc (lead row 1).
- `backend/src/migrations/m20261218_000027_maint_indexes.rs` (new) and `backend/src/migrations/mod.rs`.
- `backend/src/routes/maint/`: `mod.rs` (`Scope::sql`, `text_of`), `work.rs`, `inspections.rs`, `foundation.rs` (paper forms), `assets.rs`, `concerns.rs`, `alerts.rs`, `incidents.rs` (`schedule_for`; the roster through the cache, lead row 10).
- `backend/src/services/scheduler.rs`: the task refresh before the sweep, and the sweep's time in the log.
- `backend/src/services/workforce.rs` (the cache), with its callers in `backend/src/routes/workforce.rs` and `backend/src/routes/job_orders.rs`.

**Browser**
- `frontend/src/views/maint/`: `concerns.rs`, `work.rs` (also lead row 14), `assets.rs` (lead row 14), `overview.rs`.
- Lazy thumbnails: `frontend/src/components/live_feed.rs`, `frontend/src/views/staff/decision_pipeline.rs`, `frontend/src/views/admin_map_studio.rs`.
- `frontend/src/views/workforce_ops.rs` (shared list), `personnel.rs` (`ShowMore`, search pause), `assignments.rs`, `workforce_extra.rs` (group lists).
- WP7: `frontend/src/main.rs` (quick search), `frontend/src/views/access.rs` and `workspaces.rs` (no reload).

**Tests and tools**
- New: `e2e/tests/47-maintenance-scale.spec.ts`, `e2e/tests/48-workforce-ui.spec.ts`, `e2e/perf/maint-probe.cjs`. Spec 43 (`e2e/tests/43-workforce-grants.spec.ts`, mostly Phases 05 and 06) adds the workers timing test.
- Changed: `e2e/tests/36-design-system.spec.ts` (layout shift, WP4), `e2e/tests/16-access-modules.spec.ts` (no reload, WP7), `e2e/tests/helpers.ts` (`TEST_BACKEND`, lead row 4), `e2e/guard.ts` and `e2e/tests/00-guard.spec.ts` (R-06 guard, WP8).
- `e2e/tests/40-performance.spec.ts` is unchanged (compared with the checkpoint copy).

Several of these files also carry other phases' changes, for example `alerts.rs`, `services/workforce.rs`, `personnel.rs` and `main.rs`.

### 10.5 Migration impact

- **One new migration**, `m20261218_000027_maint_indexes`, registered after 000026. It runs eleven `CREATE INDEX IF NOT EXISTS` (listed in §9) and changes no table, column or row. Its `down()` drops all eleven.
- **Tried on real data.** In restore drill part 2 (D-06), `backend audit-data` applied 000022 to 000027 cleanly to `sitemonitor_restore_drill`, the restore of the Phase 00 checkpoint. How long the indexes took was not recorded.
- **Live database:** still at 000021. Migrations 000022 to 000027 apply at the next restart on the new code, which needs the owner's approval. Migrations run at start-up, before the server takes requests.
- **Packages:** `backend/src/services/package.rs` lists every schema from 000009 to 000026 as a restorable older one, so packages made before this round still restore on the new code. A package or safety copy made once 000027 has run is stamped with it, and older code refuses it.
- **Data:** the scheduler now stores the Missed and Quiet Day flags that reading the task list used to store. `seed-scale` writes only to `_e2e` databases.

### 10.6 Tests

**Results.** Only the lead's runs in the main tree count as this round's results. The packages ran their own checks in worktrees whose builds could share artifacts. Phase 03's specs are 40, 47 and 48, plus spec 43's timing test and spec 36's layout-shift checks.

<!-- LEAD: unit results -->

<!-- LEAD: e2e results -->

The lead's first runs after the merge:
- Compile: clean (`cargo check` of shared and backend with tests, and of frontend for wasm32).
- Unit tests: shared 41 passed; frontend 27 passed. The backend, against the scratch `sitemonitor_e2e`: 102 passed and 2 failed. Both failures are outside this phase (a portal test and a package test, "different data key"); lead row 15 fixes the cause.
- E2E: the first full run stopped before any test. The test server refused to start, as it should: the e2e database held personnel data that a package's worktree had sealed with its own key. The lead rebuilt `sitemonitor_e2e` with `backend reset-sample` and started the run again.

**What covers each change.** Rust tests are backend tests unless marked. "(database)" marks tests that need `SITEMONITOR_TEST_DATABASE_URL` and skip themselves without it; their packages could not run them.

| Change | Rust tests | E2E: spec, "test title" |
|---|---|---|
| Batched lists (HOST-444-11) | `routes::maint::work::tests::batched_list_matches_one_order_at_a_time` (database) | 47, "every maintenance list answers within the read budget at Service 5 scale": 916 equipment records, the newest 2,000 of 2,523 orders, a status filter before the cap, `open=true` with no closed order. Specs 27, 28 and 34 as regression. |
| Concerns paging (HOST-444-12) | `routes::maint::concerns::tests::a_history_cursor_is_the_last_concerns_time_and_id`; `routes::maint::concerns::tests::closed_concerns_page_by_time_then_id` (database) | 47, "concerns: every active one, then the closed ones a page at a time" (API and page). Specs 26, 31 and 32 call the list with no parameter, unchanged. |
| Sweep and task refresh (HOST-444-13) | `routes::maint::alerts::tests::a_second_sweep_with_nothing_new_changes_no_alert` (database) | Specs 28, 30 and 33 as regression. |
| Budgets at scale (R-12, D-37) | — | 47, "every maintenance list answers within the read budget at Service 5 scale": p95 ≤ 300 ms per list, dashboard ≤ 2 s. |
| `seed-scale` | `seed_scale::tests::only_scratch_databases`; `tests::production_refuses_demo_mode_and_sample_reset` in `main.rs` | Spec 47 runs it before its tests. |
| Migration 000027 | `services::package::tests::every_earlier_schema_since_usernames_still_restores` | None; applied in restore drill part 2 (§10.5). |
| Navigation at scale, no remount (crit#5) | — | 47, "the Maintenance pages open from the sidebar at scale without redrawing the app": median first paint ≤ 100 ms, sidebar kept, drawn with data within 2 s. |
| Layout shift (p03#14, the Alerts & reports fix) | — | 36: the three route sweeps ("every route in SiteMonitor Classic shows no Golden Gate styling" and the two Golden Gate ones) fail a route load at 0.1 or more; "switching is instant and keeps everything: no reload, no remount, no data requests, nothing typed lost". |
| Decrypted-profile cache (HOST-416-11) | `services::workforce::tests::list_copies_keep_has_photo_but_not_the_picture`; `services::workforce::tests::cached_copies_are_used_for_their_row_version_only_and_deleted_rows_are_forgotten`; `services::workforce::tests::list_reads_match_full_reads_and_follow_every_change` (database) | 29, "an incident belongs to the duty night it happened in, with who was rostered": rostered numbers resolve to names (lead row 10). 43, "GET /api/workers timings (logged for the report)": logs only. |
| Shared workers list (p03#9) | frontend `views::workforce_ops::tests::a_saved_person_is_patched_into_the_shared_list_or_everyone_reloads` | 48, "Personnel and then Crew share one workers list: one GET /api/workers". |
| Search pause (p03#11) | — | 48, "with 250 more people › Personnel search filters once typing pauses, keeps every letter and shows the right rows". Quick search: specs 08 and 20 type and press Enter at once; the pause itself isn't asserted. |
| 200 rows at a time (p03#12, p03#19) | — | 48, "with 250 more people › a long list draws 200 at a time: Show more reveals the rest, and search reaches everyone" and "with 250 more people › Select all N that match ticks everyone, beyond the 200 drawn rows". 40, "Personnel draws 200 people at a time, and search still finds everyone". **No test** covers the work-order and Equipment care caps (lead row 14). |
| No full reload (p03#10) | — | 16, "switching the clinic on from Access brings it back for admins; off again keeps the records". |
| Build-folder guard (AUTH-016-10) | — | 00, "refuses STATIC_DIR on the live web app" and "refuses STATIC_DIR on the live web app, absolute and in other case". |
| Lazy thumbnails; work-order date filters | — | No dedicated check; existing specs open these pages. |

### 10.7 Behaviour changes the owner will notice

**Maintenance**
- **Lists find old records.** Work orders, inspections and paper forms apply every filter, and the person's zones, before their caps (2,000, 1,000 and 2,000). Site Monitors and Office Staff now get up to the cap from their own zones; before, only those among the newest records of the whole estate. A status filter such as Closed now returns the newest 2,000 matches (before: 1,886, filtered after the cap).
- **Concerns page:** every active concern. With **Active only** off, closed and cancelled ones follow, newest first, 200 at a time, with **Show older**. Before, they all came at once, sorted by priority. Older pages opened with **Show older** go back to the first page on any live update or reload.
- **Concern suggestions:** at most 50, newest first. Before: every match.
- **Preventive tasks:** opening the task list no longer writes to the database. Missed and Quiet Day flags show as of today, and the scheduler stores them within 5 minutes. Counts that read the stored status, such as the dashboard's, can lag by up to 5 minutes. Deferring a task whose window has passed is refused.
- **Alerts:** an acknowledgment or snooze sent from an open page is no longer refused as out of date after a sweep. A sweep and an acknowledgment of the same alert now wait for each other.
- **Work orders page:** **Open** is filtered by the server. The date filters apply when a date is chosen. The table shows 200 rows at a time, with **Show N more**.
- **Equipment care:** 200 rows at a time, with **Show N more**.
- **Alerts & reports:** while the figures load, their grid shows the labels with "…" instead of a spinner, so the alert list no longer jumps.
- Work-order rows list their assignees and concerns sorted by id.
- List thumbnails load as they scroll into view.

**Workforce**
- Personnel search and quick search filter about 150 ms after typing pauses.
- Opening Personnel, then Crew, sends one request for the workers list. Attendance, org-chart and visitation group saves update the list in place.
- The project group dialog and the visitation group lists show 200 people at a time, with **Show N more**. Search, select-all and saving still cover everyone.
- People whose older Service 5 record keeps the picture in `photo` now show their photo.
- **Privacy:** the server keeps decrypted worker profiles in memory while it runs, with the pictures cut off. There is one copy per worker, replaced when the record changes and dropped when the worker is deleted. Nothing is written to disk (D-33).

**Elsewhere**
- Switching the Clinic module on or off no longer reloads the app.

### 10.8 Decisions and owner questions

| ID | Status | For this phase |
|---|---|---|
| D-33 | Partly built; proposed, awaiting owner confirmation | Workforce data stays encrypted at rest and is decrypted on read (HOST-416-11). List reads come from the decrypted-profile cache, keyed on `xmin`/`ctid` (WP3A), which the incidents roster also uses (lead row 10). Not built: the same bounded cache for the other collections. Revisit if Personnel or Crew p95 exceeds 300 ms on the NAS (O-31). |
| D-37 | Built; proposed, awaiting owner confirmation | The budgets the tests enforce: layout shift ≤ 0.1 per route load (spec 36; the audit suggested 0.01), and maintenance list reads p95 ≤ 300 ms at Service 5 scale (spec 47, which can fail under host load; it also holds the dashboard to 2 s). Long lists draw 200 rows at a time with **Show more** (lead row 14, WP3B). |
| D-36 | Not built; proposed, awaiting owner decision | Delete the unmounted `Dossier` (`frontend/src/views/workforce_extra.rs`) and `OtEncoder` (`frontend/src/views/workforce_pages.rs`), dead since 7be21fd. Two of the unbounded lists the audit named for p03#12 are in them, so they were left uncapped. |
| D-04 | Open | Synthetic fixtures until the source files arrive. `seed-scale` follows it. |
| O-31 | New owner question | May we take a performance baseline on the NAS and the office devices? Setup: a scratch `_e2e` database, port 8738, synthetic data (`reset-sample`, `seed-scale`), the probe `node e2e/perf/maint-probe.cjs nas --seed --workforce` from a laptop, and a tablet and phone through remote debugging. We need a date, the devices and a supervisor. |

### 10.9 Still open, and why

**Waiting on the owner**

| Item | Why | ID |
|---|---|---|
| NAS, LAN, tablet and phone baseline (p03#16; the device part of p00-01#13) | Needs approval, a date, the devices and a supervisor. Meanwhile CPU×4 stands in for a slow device; no LAN-like network profile was used. | O-31 |
| The rest of HOST-416-11 | Not built: the bounded cache for the other collections. Photos are still sealed inside each profile, so the first read after a restart, and every full read, decrypts them. Not measured: the workers read with and without photos at 1,016 workers with photos (crit#3). | D-33, O-31 |
| The budgets as built | Layout shift 0.1 instead of the audit's 0.01; spec 47's sensitivity to load (§8). | D-37 |
| Unbounded lists in dead code (p03#12) | `Dossier` and `OtEncoder` are never drawn. | D-36 |
| The live web app is the unapproved Phase 02 build (§5, R-06) | It stays until the owner approves it or asks for it to be rolled back. No decision covers it yet. | none yet |
| Committing Phase 03 on its own (p03#20) | Nothing is committed until the owner asks. | none |

**Waiting on the lead's runs in this round**
- The unit-test rerun and the full e2e run (§10.6).
- Spec 47 needs a quiet machine to give a fair result (§8).

**Later phase**
- WASM size (p03#18): the measuring command isn't recorded, the size wasn't measured again this round, and nothing fails a build that grows. The release gate is Phase 20 (`14_IMPLEMENTATION_PHASES.md:45`).
- Measuring with the real source files (D-04; Phases 09 and 14).

**Not done in this round** (no owner decision needed)
- **The merged code was not measured.** Every figure in §10.2 is WP5's code alone. WP3A's cache, WP3B's browser changes and lead rows 10 and 14 have no timings yet.
- **The sweep still checks every open condition on each run** (p04#9 asked it to read only what changed since the last run). It has to see which conditions cleared, to resolve their alerts. Its reads are indexed and its writes incremental.
- **Keystroke-to-paint** on Personnel at 1,016 workers was not measured (p03#11).
- **Superseded requests aren't cancelled** (p03#11). `frontend/src/api.rs` has no abort signal, so a superseded request still runs on the server. The searches now run in the browser after a pause, and the date filters once per chosen date.
- **Routes not timed at scale** (p03#12): `/assignments`, `/clinic`, `/decisions`, `/equipment`, `/access`, `/map-studio`.
- **Lists still drawn whole** (p03#12): the visitation Coverage table (`workforce_extra.rs`, near line 830) and `RosterModal` (`workforce_pages.rs`).
- **The probe's raw results** (p00-01#13, p03#15) are outside the repository, in WP5's Git-ignored folder. Not copied to `reports/perf/`.

### 10.10 Rollback

Paths 1 and 3 apply to this phase.

1. **Code only.** `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar` from the same folder, and delete the files the round added: every untracked file that `git-state.txt` in that folder doesn't list. For this phase they are `backend/src/seed_scale.rs`, `backend/src/migrations/m20261218_000027_maint_indexes.rs`, `e2e/perf/maint-probe.cjs`, `e2e/tests/47-maintenance-scale.spec.ts` and `e2e/tests/48-workforce-ui.spec.ts`.
   - This returns every phase's code to the checkpoint, not only this phase's. This phase's completion changes share files with other phases (`alerts.rs`, `services/workforce.rs`, `personnel.rs`, `main.rs` and others), so taking out only Phase 03 means reverting hunks by hand.
   - It also returns the documents to their checkpoint text, this report included: copy them aside first.
   - If the server has already run the new code, the checkpoint code stops at start-up, because SeaORM refuses applied migrations it doesn't know. Do path 3 first: here for 000027, and in its own phase's report for 000026.
2. **Database restore** (the checkpoint dump) is not needed for this phase. 000027 only adds indexes, and path 3 removes them without losing data.
3. **Targeted.** Drop 000027's eleven indexes and delete its `seaql_migrations` row; the SQL is in §9. This also drops the two photo-lookup indexes PHASE_02_REPORT reports. Prefer a forward corrective migration while the new code stays. No data is lost: the scheduler's stored task flags are the same writes the old code made when the task list was read, and `seed-scale` data lives only in `_e2e` databases.

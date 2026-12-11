# Phase 20 report: performance, security and regression validation

**Date:** 2026-12-08 (Asia/Singapore). **Status:** Phase 20 is closed.
- The budgets hold on this PC at scale.
- The security gaps it set out to close have tests.
- One defect was found and fixed: a NUL byte answered 500.
- The documentation matches the code.
- Every test passes: 538 of 541 in the full suite, and spec 47's three on their own, after a slow run.

D-114 to D-121 and O-43 to O-49 are logged as "Proposed, awaiting owner confirmation", after the Phase 19 checkpoint (`data/backups/close-phase19-20261208-1123/`). Changes are in the working tree; nothing is committed.

The user's instruction "after phase 19 completed, please proceed to phase 20-21 for the last phases" authorizes this phase.

## Scope

- The 14 register rows whose Phase is 20, plus the `new:P20-*` placeholders on other rows.
- **D-114:** the CSP exception stays; spec 41 asserts the exact policy, so it can't loosen unnoticed.
- **D-115:** `scripts/git_hygiene.py` checks what Git tracks and what `git add -A` would add.
- **D-116:** a size budget for the web app.
- **D-117:** performance at scale. `seed-scale financial` and `seed-scale residential` feed spec 65.
- **D-118:** a Residential journey (spec 66) and a Financial journey (spec 67).
- **D-119:** security tests. The login dummy hash, session expiry, the raw-SQL survey and an injection matrix (spec 68).
- **D-120:** regression tests for what exists (spec 69), and `py:route-inventory`.
- **D-121:** the docs match the code.
- Phase 20 validates; it fixes what it finds but builds no features.

## Result 20A (docs, lead)

- **`docs/FEATURES.md`:** 52 permissions in 12 groups, read from `shared/src/access.rs` (`Permission::ALL`).
- **The dated audit** (`docs/maintenance/FEATURES_BASELINE.md`) **and plan** (`docs/maintenance/PLAN.md`) say 27 was the count then.
- **Two claims removed** from the feature lists:
  - crew zone suggestions from the map: nothing in the code does it;
  - OT by pasting a list of names: `OtPaste` exists but nothing opens it (HOST-416-07, O-29).
- **README:** Daily Snapshot goes back to "any of the kept ones (the newest 14 of each kind by default)".
- **`docs/maintenance/WORKSPACE_ARCHITECTURE.md`** lists the Maintenance pages as built, and where the planned ones went:
  - preventive maintenance is Equipment care's Preventive plans tab;
  - the asset registry, pools, elevators and critical utilities are its Equipment tab, by kind, with forms SM-F08 to SM-F10;
  - reports are in Alerts & reports;
  - history is each record's own.
- **D-20's eval count** is corrected to 40 in the decision log and in `PHASE_02_REPORT.md`.
- **Each edited file was backed up first,** and its line endings kept.

## Result 20B (scripts and server tests, Sonnet implementer)

### `scripts/git_hygiene.py` (D-115)

- **What it checks:** paths and contents of tracked and addable files. It reports path, line and rule, never the value. The committer's email is read at run time and never written down.
- **Result:** `ok: 0 unknown findings, 17 known in 10 files` (455 files checked).
- **The `KNOWN` entries are:**
  - the two tracked stackdumps (O-44);
  - the development database password in `backend/src/main.rs`, `README.md`, `.env.example` and `scripts/scratch-windows.ps1` (O-47);
  - the CI jobs' throwaway databases (`nas-container.yml`, `e2e.yml`);
  - made-up URLs in `e2e/tests/00-guard.spec.ts` and `scripts/schema_inventory.py`.
- **The lead checked by count, without printing it, that none of the last four holds the development password.** It appears in exactly the four tracked files named.
- **Known limit:** the password rule recognises it only inside a `postgres://` URL. `README.md` mentions it 8 times, and the script counts 3. O-47 covers all of them.
- **Tests and wiring:** a self-test, a step in `nas-container.yml`, and citable as `py:git-hygiene`. The script is untracked, like `parity_check.py` and `wasm_size.py`, so the CI steps take effect only once they are committed; the evidence here is the local run.
- **`.gitignore`** gains `*.stackdump`, `.vscode/` and `/USER_ACCOUNT_AUDIT.md`.

### `scripts/wasm_size.py` (D-116)

- **Today:** 8,323,328 bytes raw and 2,693,162 bytes gzip, against 9,600,000 and 3,100,000. That is 47 % growth since Phase 03; shrinking it is O-48.
- **Tests and wiring:** a self-test, a step in `e2e.yml` after the web build (run locally on `target/e2e-backend/dx/frontend/release/web/public` exactly as CI calls it: within budget), and citable as `py:wasm-size`.

### `backend seed-scale financial` and `seed-scale residential` (D-117)

- **Scratch databases only** (a name ending in `_e2e`), refused in production like `seed-scale`, and refused on a second run.
- **One transaction each,** which rolls back if a count is wrong.
- **They run on top of `reset-sample`, through the routes' own functions** (Financial through the money engine, D-75; Residential through `order_create`, `transition_in` and the sweep).
- **Financial:** 200 projects × 25 BOQ items, 30 purchases and 5 incomes, at mixed stages; one project in twenty completed, one audited.
- **Residential:** 12 zones, 600 rooms, 1,800 pieces of equipment, 2,000 work orders with 3 tasks each, 60 replacement requests and 300 end-of-life alerts.
- **Unit tests** check the generators' shapes, counts and lifecycle rules.
- **Lead fix:** three items used only by the tests warned in the release build. They are now test-only (`#[cfg(test)]`, `cfg_attr`), and the release build has no warnings.

### Login, sessions and raw SQL (D-119)

- **The login dummy hash is the named const `DUMMY_HASH`, with the same value as before.** A test checks that its argon2id parameters equal a fresh `hash_password` output (m=19456, t=2, p=1, version 0x13). They matched, so there was no timing defect.
- **Two new unit tests:**
  - `the_dummy_hash_parses_and_costs_what_a_real_hash_does`;
  - `an_unknown_username_is_verified_and_refused`.
- **Session expiry:** the DB test `an_expired_session_is_refused_and_a_used_one_slides`.
- **Raw SQL survey:** all 90 `format!` sites that build SQL text were read.
  - Every value that isn't a bound parameter comes from one of:
    - a fixed constant;
    - a parsed UUID or typed id;
    - a literal match;
    - an enum's `.key()`;
    - a typed number or date;
    - code literals.
  - No sort or order-by key comes from a request.
  - The one filter checked by character class rather than a fixed set is the Residential review `rule` (ASCII letters only, `residential.rs:557`), which spec 68 attacks.
  - `WorkLifecycle::parse(..).key()` is now unit-tested with hostile input.

### Spec 41 and the PY map

- **Spec 41** asserts the exact `content-security-policy`, with a comment that it and `CSP` in `backend/src/net.rs` must change together (D-114).
- **`scripts/parity_check.py`'s PY map** gains `route-inventory`, `git-hygiene` and `wasm-size`.

## Result 20C (specs 65 to 69, Sonnet implementer)

- **Spec 65, performance at scale.** On this PC, after both seeds:

  | Measurement | p50 | p95 | Budget |
  |---|---|---|---|
  | Financial projects list (`status=all`) | 51 ms | 107 ms | p95 300 ms |
  | One project, its purchases, ledger, BOQ, incomes | 13–34 ms | 27–77 ms | p95 300 ms |
  | Project totals (the dashboard's read), review queue | 10–22 ms | 24–38 ms | p95 2 s |
  | Residential overview (today, 7 d, 30 d) | 46–52 ms | 63–71 ms | p95 2 s |
  | Financial tab switch, click to content (Ledger, BOQ, Purchases, Dashboard) | 28–91 ms | 38–103 ms | median 100 ms |

  Tab switching is close to its budget: the Ledger median is 91 ms. A slower moment on this PC could fail it; the budget is unchanged.
- **Spec 66, the Residential journey** (10 serial tests):
  - overview, zone and room;
  - a work order planned and assigned;
  - Start refused without access, then access asked and the guard's approval recorded;
  - the technician's tasks and submission;
  - QA;
  - an alert acknowledged and resolved;
  - the report and its CSV;
  - then the same order and state on the zone page, the work list, the API and the report counts.
- **Spec 67, the Financial journey** (9 serial tests):
  - project, three BOQ items, a purchase, payment in full, an income;
  - the ledger against the totals;
  - review, closeout, print;
  - then the same totals on the dashboard, ledger, costing page and API.
- **Spec 68, injection:**
  - SQL and markup payloads, a real NUL and a 5,000-character string go into every query value of 21 list endpoints (496 requests), and into 8 detail paths.
  - **Asserted:** no 5xx, never HTML, no database error text, and counts unchanged.
- **Spec 69, regressions:** one test each for coming-up cards, "In short", the phase lock, the handover schedule item, cancel and delete, the staff home and its setup checklist, the equipment log sheets, Monthly Attendance, and the handover equipment list. Every item exists in the code.

### Lead review and fixes after the first runs

1. **The first run never started:** building the test server took longer than the runner's 5-minute start-up limit. The release build is now done first, as in earlier phases.
2. **Defect fixed (spec 68): a NUL byte in a search or filter value answered 500.**
   - Seen at `/financial/search?q=` and five Residential equipment filters.
   - Postgres refuses it (SQLSTATE 22021). `error.rs` now answers 400 "Text can't contain a NUL character.", whatever the endpoint, saved text included. Every other database error still answers 500.
   - Test: `a_nul_byte_in_text_is_a_bad_request_and_other_database_errors_stay_500`.
3. **Spec 68 also flagged four endpoints that answer a `<script>` value with a 400 repeating it.** These are axum's own plain-text messages for a value they can't read.
   - Every reply carries `x-content-type-options: nosniff` (`net.rs:107`, asserted by spec 41), so plain text isn't rendered as markup.
   - The spec now accepts plain text with `nosniff`, and still fails on anything else.
4. **Spec 67's costing page heading is the project's name** (`financial_costing.rs:102`), not "Costing". The assertion was corrected.
5. **Spec 69's Quiet Day alert:** with workspaces on, the Office Admin's home counts the clashes of the workspace in view (Construction), and the sample's Deepwell descaling is a Maintenance item. The test now books the Quiet Day over an intrusive Construction item. **Observation for the owner:** no decision says the alert should be scoped this way. An owner's Quiet Day covers the whole estate, yet with workspaces on, the Office Admin's default home doesn't warn about a Maintenance job that clashes with it. Phase 21 adds this as an owner question.
6. **Spec 69's setup gaps:** the log-sheet test needed `ManagePlans`, and Monthly Attendance needed a workforce, since the sample estate has none. It now loads two synthetic people, as spec 09 does.

## Tests

- **Unit:** backend 282 with the database (281 plus the NUL test), frontend 107, shared 127, all passing, with no warnings in test or release builds.
- **Python:** `git_hygiene.py`, `wasm_size.py` and `parity_check.py` self-tests pass. `route_inventory.py --check` passes after regenerating `ROUTE_INVENTORY.md`: only line numbers had moved, and no route was added or removed.
- **Focused e2e:** specs 41 and 65 to 69 pass (11, 3, 10, 9, 2 and 10 tests).
- **Full suite** (`run-p20-full-1.log`, 2.0 h): 538 passed, 1 failed, 2 did not run. This is the first full run on Phase 19's fade-only entrance.
  - **The failure was spec 47's `assets` read: p95 372 ms against 300.** Every list in that test was about twice as slow as in Phase 19: dashboard 400 against 144, work orders 271 against 145, forms 246 against 127.
  - **Nothing in Phase 20 touches those reads,** and the whole run took 2.0 h against Phase 19's 1.1 h.
  - **Spec 47 on its own then passed all three tests** (`run-p20-s47-1.log`): assets 184 ms, dashboard 127 ms, work orders 155 ms.
  - So all 541 tests have passed; spec 47's three passed in a separate run. The slow run says these budgets have little headroom on a busy PC, which matters for the NAS measurement (O-31).

## Register

`register_20.py` rewrote 29 rows and kept 2 (HOST-015-12 and HOST-350-11, already verified by the full suite). The totals are now:

| Status | Count |
|---|---|
| Done | 629 |
| Implemented-verified | 248 |
| Pending | 239 |
| Partly done | 137 |
| Fixed | 109 |
| Preserved | 9 |
| Deferred | 5 |
| see <ID> | 1 |

`parity_check.py` reports no errors.
- **Done or Fixed:**
  - the five docs rows;
  - contracts (`py:route-inventory`);
  - the nine regression items;
  - login timing (two rows);
  - Git hygiene (HOST-333-10, AUTH-149-01);
  - the Residential journey;
  - BMP's scripts replaced by the two journeys;
  - Financial p95 (BMP-1024-M22).
- **Partly done, with what's left:**
  - HOST-504-04: the import body limit has no test.
  - HOST-434-08: nothing reads the handover equipment list (HOST-463-08 stays Pending).
  - RES-179-06: audit integrity (O-45); export redaction and cached data aren't tested here.
  - AUTH-189-03: the penetration test is external (O-46).
  - RES-059-02 and RES-190-04: a real label in a fixture isn't detectable.
  - RES-179-09: the NAS measurement (O-31).

## Fragility to know about

- **`ROUTE_INVENTORY.md` records handler line numbers,** so any backend edit that shifts lines makes `--check` fail until it is regenerated. Phase 21's merge checklist includes that step.
- **Tab switching (median 91 ms against 100) and spec 47's reads** have little headroom on a busy PC.

## Rollback and compatibility

- **No migration and no schema change.**
- **The one behaviour change is a NUL byte answering 400 instead of 500.**
- **The seeds are new commands for `_e2e` databases only.**
- **Backups:**
  - the main tree's files before 20B's merge are in the session scratchpad (`p17/merge20b-before/`, with `ROLLBACK.txt`);
  - the docs before 20A are in `p17/docs-before-20/`;
  - the specs before the lead's fixes are in `p17/specfix20/`;
  - the register before this phase is `p17/PARITY_REGISTER.before-20.md`.
- **The Phase 20 checkpoint** is `data/backups/close-phase20-20261208-1521/` (5.0 MB; checksums and reverse-apply verified). Its untracked-files archive adds the root `USER_ACCOUNT_AUDIT.md` and `.vscode/settings.json` explicitly, since `.gitignore` now excludes them and earlier checkpoints included them.

## Open questions for the owner

O-43 to O-49 (decision log):
- **O-43:** removing the CSP exception.
- **O-44:** removing the tracked stackdumps.
- **O-45:** append-only audit tables.
- **O-46:** an external penetration test.
- **O-47:** rotating the development database password, which is in Git history.
- **O-48:** shrinking the web bundle.
- **O-49:** the full suite on every push.

O-47 needs the most attention: the password is in four tracked files and in the history of a repository with a GitHub remote.

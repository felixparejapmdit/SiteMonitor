# Phase 21 report: pilot, reconciliation and approved deployment

**Date:** 2026-12-08 (Asia/Singapore). **Status:** Phase 21 is closed as **prepared and documented, awaiting owner approval**.
- Nothing was deployed to the NAS.
- Nothing touched production or real data.
- Nothing was committed.
- Nothing was signed off on the owner's behalf.

D-122 to D-126 and O-50 to O-55 are logged as "Proposed, awaiting owner confirmation", after the Phase 20 checkpoint (`data/backups/close-phase20-20261208-1521/`).

The user's instruction "after phase 19 completed, please proceed to phase 20-21 for the last phases" authorizes this phase.

## Scope

- The 14 register rows whose Phase is 21.
- **D-122:** an operator guide.
- **D-123:** Financial reconciliation on import.
- **D-124:** container hardening, asserted by tests.
- **D-125:** the rollback plan gets commands and targets.
- **D-126:** a release checklist with the evidence for each gate.

## Result 21A (docs, lead)

- **`docs/OPERATOR_GUIDE.md` (new, D-122).** It covers:
  - the first day;
  - the daily checks;
  - backup, restore and a monthly restore drill that records the real recovery time;
  - rollback;
  - imports and their reconciliation;
  - the pilot (one zone, two weeks, paper alongside, an exit checklist), the cut-over, and training per role with the specs that prove what each role sees;
  - what needs the owner.

  It links to `DEPLOYMENT_GUIDE.md` and `maintenance/RUNBOOK.md` rather than repeating them.
- **`13_ROLLBACK_PLAN.md` (D-125).** The original principles are kept. Added:
  - proposed targets, RPO 24 h and RTO 2 h (O-52);
  - who decides and who operates;
  - the triggers;
  - a table of recovery situations, each with what it doesn't do;
  - matched versions (`seaql_migrations`, additive migrations);
  - the evidence so far, and what isn't tested yet.
- **`RELEASE_CHECKLIST.md` (new, D-126).**
  - The nine steps before any release.
  - Each gate of `12_TESTING_CHECKLIST.md` with its evidence and state. Gate 3 (parity) is **not met**, gate 12 is the **owner's**, and the others are met or partly met on this PC with synthetic data.
  - The checklist's boxes stay unticked; ticking them is the owner's sign-off.
- **`README.md`:** the operator guide is in the file tree and linked from the NAS deployment section.
- **`DECISION_LOG.md`:** D-122 to D-126, and the section "Owner questions raised in Phase 21" with O-50 to O-55.

## Result 21B (code, Sonnet implementer, reviewed and merged by the lead)

### Financial reconciliation on import (D-123, BMP-1193-01)

- **`backend/src/services/financial_totals.rs` (new).**
  - `project_totals(db, id)` is the dashboard's figures read from the database, moved unchanged out of the route.
  - `routes/financial.rs` keeps its `ViewFinancial` check and calls it. The lead compared the moved body line by line with the original.
- **`financial_import::import_in`:** after the rows are written, and inside the same transaction, it compares each imported project's figures on two sides:
  - **the file:** `Plan::totals`, the money engine over the file's parsed rows;
  - **SiteMonitor:** `project_totals` for the new project id.
- **The figures compared** are budget, committed, paid, pending, pending by purchase, overpaid, committed balance, income, cash and variance. These are all the `money::Totals` fields that are amounts. `used_permille` is a ratio derived from them, so it is left out.
- **The report gains:**
  - `reconciliation`: per project, `source_id`, `name`, each figure as `{file, sitemonitor}`, `differences` (the names that differ) and `matches`;
  - `reconciled`: true only when every project matches.

  It runs on the dry run and on the commit. A difference is reported, never refused (O-54). The CLI `import-financial` prints the whole report, so the new fields appear in its output.
- **What it proves:** the file's V3.3 rows carry no totals of their own, so this catches rows dropped or mis-converted between the file and the database. It is not a comparison with BMP's own dashboard; that needs the real backups and BMP's figures (O-26). That is why BMP-1193-01 is **Partly done**, not Done as the plan first proposed.
- **Tests:**
  - `the_comparison_names_exactly_the_field_that_differs` (pure): two totals one centavo apart in `paid` report exactly `["paid"]`.
  - `the_import_reconciles_with_what_the_dashboard_reads_back` (database): imports the synthetic fixture and asserts that `reconciled` is true, every project matches, and at least one figure is non-zero.

### Container hardening asserted (D-124, HOST-350-01, RES-171-26)

- **`scripts/test_deploy_nas.py`** gains `ContainerHardeningTests` (5 tests; 27 in the file). It uses the standard library only, reading the compose file's `app:` and `db:` blocks by indentation. It asserts:
  - **the app service:**
    - `read_only: true`;
    - a `/tmp` tmpfs with `noexec`;
    - `cap_drop: ALL`, with exactly CHOWN, SETUID and SETGID added back;
    - `no-new-privileges:true`;
    - a healthcheck;
    - the port published on `${SITEMONITOR_BIND_IP:-127.0.0.1}`;
  - **the `db` service** publishes no port;
  - **the `Dockerfile`** has a `HEALTHCHECK` and the uid/gid 10001 `sitemonitor` user, and no `USER` line: the image starts as root only so the entrypoint can fix the data folder's owner;
  - **`docker/entrypoint.sh`** ends with `exec gosu sitemonitor "$@"`;
  - **negative tests:** a compose file without `read_only`, or with a published database port, is caught, and the failure names what is missing.
- **`.github/workflows/nas-container.yml`** gains the step "Check the running container is hardened". It runs `docker inspect` on the running app container and fails unless all of these hold:
  - `ReadonlyRootfs` is true;
  - `CapDrop` contains `ALL`;
  - `SecurityOpt` contains `no-new-privileges:true`.

  **This step has never run.** CI runs only from committed files, and the merge is uncommitted (O-53).

### Lead review

- **Files changed:** exactly six, with line endings unchanged (`routes/financial.rs` CRLF, the rest LF).
- **The merge:**
  - the main tree's files before it are in the session scratchpad (`p17/merge21b-before/`, with `ROLLBACK.txt`);
  - `ROUTE_INVENTORY.md` was regenerated after the merge, because `routes/financial.rs` lines moved, and `route_inventory.py --check` passes.

## Tests

| What | Result | Log (session scratchpad) |
|---|---|---|
| Backend unit tests against `sitemonitor_e2e` (DB tests included) | 284 passed, no compiler warnings | `p17/p21-dbtests-1.log` |
| Release build of the backend (`target/e2e-backend`) | no warnings | — |
| `python scripts/test_deploy_nas.py` | 27 passed | — |
| `parity_check.py`, `--rollup`, `--self-test` | no errors | — |
| `git_hygiene.py` | 0 unknown findings (17 known in 10 files) | — |
| `route_inventory.py --check` | matches the code | — |
| Focused e2e: spec 14 (privacy, backup) and spec 56 (Financial records, import) | 16 passed | `p17/run-p21-focused-1.log` |
| Full e2e suite (release-gate rehearsal) | **stopped at test 111 of 541 at the user's choice**, to save time; no failure as of test 69 (the last check); no log kept, as later runs overwrote it | — |
| In its place, every spec for what Phase 21 changed: 14 and 56–62, 65, 67 | 94 passed, 1 failed, 5 did not run (the rest of spec 60, a serial file) | `p17/run-p21-focused-2.log` |
| Spec 60 without its fourth test | 8 passed, including the costing page's cards equal to the dashboard | `p17/run-p21-s60-4.log` |

The frontend (107) and shared (127) unit tests are unchanged since Phase 20; no frontend or shared code changed in this phase. They were not re-run.

### Spec 60's fourth test fails in Phase 21's runs

"Leaving with pictures in the queue asks first… and is gone after sign-out" failed in all four Phase 21 runs that included it (the focused run and three runs of spec 60 alone). It passed in the Phase 19 and Phase 20 full suites, where it runs at about position 453. Why it passes there and not here isn't established.
- **What fails:** only the test's last check, that no API call failed. One `GET /api/notifications` answers 401 about 5 ms after the page's own logout. Every step before it passes: the leave and clear prompts, the tape surviving a reload, and the tape cleared at sign-out.
- **The cause, most likely:** on logout the server drops the person's live connections (`hub.drop_user`), and the page's live loop refreshes. Its notifications request then arrives after the session has ended, and the server refuses it, correctly. The trace shows the 401 whether the test's next sign-in lands before or after that logout, so a race between the two sessions is ruled out. The rest of the chain isn't read directly off the trace.
- **Phase 21 didn't touch this path:** it changed only the Financial totals and import. No auth, live-update, sync or notification code changed, and the web app bundle is the one the Phase 20 suite ran, matching the source.
- **The test is unchanged.** Two test-side fixes were tried and reverted: waiting for the logout reply, and retrying the storage read across the navigation. Ignoring the 401 would change what the test checks.
- **A likely fix, deferred to keep this phase's scope:** `SIGNING_OUT` (`frontend/src/main.rs`) stops only the 401 handler from reloading a second time; the live loop's refresh in `services/sync.rs` doesn't check it. Skipping refreshes once sign-out has started should remove the request.
- **Register rows that cite this test:** BMP-032-02, BMP-306-09, BMP-306-11, BMP-621-01 and BMP-928-H17. The behaviour they claim is checked by the steps that pass; only the no-failed-call check fails. Their statuses are left as they are.

## Register

`register_21.py` (session scratchpad) rewrote 10 rows and kept 4 (HOST-015-13, HOST-350-04, AUTH-016-17 and AUTH-149-05 were already verified by `py:deploy`). It was validated as a draft first.

| Row | Status now | Why |
|---|---|---|
| HOST-350-01 | Preserved (`py:deploy`) | the hardening is asserted; the CI inspect step waits for a commit (O-53) |
| RES-171-26 | Done (`py:deploy`) | loopback by default, no database port; the row's "binds a LAN address" predates that default |
| RES-171-04 | Partly done | the deployment is prepared and tested offline, not deployed (owner, RES-190-07); TLS is HOST-401-02 |
| BMP-1193-01 | Partly done (the two unit tests) | the file's rows against the dashboard, on synthetic data; BMP's own figures are O-26 |
| RES-190-09 | Partly done | all deliverables exist except a reconciliation report on real data (O-26) |
| RES-179-10 | Partly done | the gates and evidence are in `RELEASE_CHECKLIST.md`; a NAS restore, the zone mappings and the pending rows remain |
| RES-176-07 | Pending: owner | the pilot, training and cut-over are written up; running them is the owner's call |
| RES-176-08 | Pending: owner | no client metrics until the data review is signed off (O-05) |
| RES-190-07 | Pending: owner | the work stops here, before production |
| AUTH-016-03 | Pending: owner | Postgres 17 here, 16 on the NAS (O-50) |

The plan said the owner-gated rows would become "Prepared, awaiting owner". The register's vocabulary has no such status, so they stay **Pending**, and their text names the owner and the question.

**Totals now:** Done 630, Implemented-verified 248, Pending 233, Partly done 141, Fixed 109, Preserved 10, Deferred 5, see 1. Done-type rows: 997; no errors.

## What remains before a release

- **Gate 3:** 233 pending and 141 partly-done rows need work or an owner-approved exclusion.
- **On the NAS:** a restore drill, with the RTO measured (O-52), and a restore across Postgres 17 → 16, or one version chosen (O-50).
- **Commit the merge,** so that CI runs (O-53).
- **A full suite run on the release commit** (this phase's was stopped at the user's choice), and the fix for spec 60's fourth test.
- **Real data:** the Service 5 and BMP V3.3 backups, reconciled (O-26).
- **The owner's approval to deploy** (RES-190-07), and the sign-off of gate 12.

## Rollback and compatibility

- **No migration and no schema change.**
- **Behaviour change:** the Financial import's report gains two fields. Nothing that read the old fields changes. The dashboard's figures come from the same code, moved.
- **Backups:**
  - the main tree's files before 21B's merge: `p17/merge21b-before/` (with `ROLLBACK.txt`);
  - the docs before 21A: `p17/docs-before-21/`, which includes the register before this phase.
- **The Phase 21 checkpoint** is `data/backups/close-phase21-20261208-1651/` (git state, tracked patch, untracked files, checksums; verified with `sha256sum -c` and `git apply --check --reverse`). It supersedes `close-phase21-20261208-1649/`, taken before the report's last corrections and kept.

## Open questions for the owner

O-50 to O-55 (decision log):
- **O-50:** Postgres 16 or 17 on the NAS.
- **O-51:** the container's time zone, Asia/Singapore or Asia/Manila (both UTC+8).
- **O-52:** the recovery targets, RPO 24 h and RTO 2 h.
- **O-53:** committing the merge so that CI runs.
- **O-54:** whether a reconciliation difference should refuse the import.
- **O-55:** whether the Quiet Day alert should count clashes in every workspace a person can see.

The questions from earlier phases stay open, among them O-26 (the real data), O-05 (client metrics) and O-43 to O-49. **O-47** needs the most attention: the development database password is in the history of a repository with a GitHub remote.

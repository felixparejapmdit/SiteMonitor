# Release checklist (D-126)

[12_TESTING_CHECKLIST.md](12_TESTING_CHECKLIST.md) lists the release gates. This page gives the evidence for each gate as of Phase 21 (2026-12-08), and what's still open.

- **Its boxes stay unticked:** ticking them is the owner's sign-off (gate 12), not the operator's.
- **"Met here"** means met on this PC with synthetic data; nothing here was run on the NAS or with real data.
- **The numbers come from the Phase 20 and 21 reports,** which give the exact commands and logs.

## Before any release

Run all of these on the release commit, and keep the output with the release record:

1. `cargo test` for the backend (with `SITEMONITOR_TEST_DATABASE_URL` pointing at a scratch `_e2e` database), the frontend and shared crates: all pass, with no warnings.
2. The full Playwright suite through the isolated runner (`sitemonitor_e2e`, its own port and build folder): all pass.
   - A budget test that fails in a slow run is re-run on its own, and both results are recorded (Phase 20, spec 47).
   - `e2e.yml` stays manual until the owner decides otherwise (O-49).
3. `python scripts/git_hygiene.py`: no unknown findings.
4. `python scripts/wasm_size.py`: within budget.
5. `python scripts/route_inventory.py --check`: it matches the code (regenerate after any backend edit; it records line numbers).
6. `python scripts/parity_check.py`: no errors.
7. `python scripts/test_deploy_nas.py`: passes.
8. A checkpoint (`data/backups/close-*`), verified with `sha256sum -c` and `git apply --check --reverse`, plus a database package or dump taken just before.
9. **The owner's approval to deploy** (RES-190-07).

## The gates

| # | Gate (12_TESTING_CHECKLIST.md) | Evidence | State |
|---|---|---|---|
| 2 | Baseline host tests, route inventory; Construction, General Maintenance, Workforce and accounts regression suite passes | Phase 00 baseline; `ROUTE_INVENTORY.md` with `route_inventory.py --check`; the full suite (541 tests, Phase 20) | Met here |
| 3 | Every parity row has test evidence or an owner-approved exclusion; every source field mapped or archived | `PARITY_REGISTER.md`: 995 rows done with a cited test, 137 partly done, 239 pending, 5 deferred | **Not met:** the pending and partly-done rows need work or an owner-approved exclusion |
| 4 | Five roles, positive and negative; direct URL and API; IDOR; cross-zone, project and category; exports; attachments; search; WebSocket; offline cache | Specs 42 (role matrix), 41 (sessions, CSRF, WebSocket), 31 and 53 (zones), 68 (injection), 04 (offline), 38 (replays) | Partly met: no external penetration test (O-46); export redaction and cached data aren't tested as one sweep |
| 5 | Maytungkulin: own submission, profile approval, forbidden fields, no other records; VIP Financial writes denied even with an override | Specs 39 and 44 (portal), 42, 56 (Financial default denial) | Met here |
| 6 | Residential: exact import counts, repeat import, aliases, missing data, local midnight, 21 and 30-day boundaries, stale reminders, blocked access, QA rejection, replacement verification | Unit tests on `residential_import` with the synthetic fixture; specs 53–55 and 66 | Met here on synthetic data; real Service 5 data is O-26 |
| 7 | BMP: demo totals, per-project reconciliation, rounding, comma parsing, charges, partial delivery, paid gates, duplicates, undo, closeout, V3.3 round trip, malicious backup refused | Specs 56–62 and 67; money-engine unit tests; the import's reconciliation report (D-123) | Met here on synthetic data, except spec 60's fourth test (a 401 after sign-out, see PHASE_21_REPORT.md); real V3.3 backups and agreement with BMP's own figures are O-26 |
| 8 | Backup and restore including media; rollback; idempotency after a timeout; offline conflict and reconnect | Specs 14 and 32, Phase 18's restore tests, 38 and 46 (replays), 04 (offline); `test_deploy_nas.py` (rollback path); [13_ROLLBACK_PLAN.md](13_ROLLBACK_PLAN.md) | Partly met: no restore drill on the NAS, no restore across Postgres 17 → 16 (O-50), no measured RTO (O-52) |
| 9 | All routes in both designs; keyboard and focus; responsive; print; a theme switch keeps forms and triggers no refetch | Spec 36 (every route in three looks), 13 (phones), 60 (print), 36's keyboard test | Partly met: no test switches the look with a half-filled form open |
| 10 | Performance budgets measured; no critical security defects; no unexplained record loss | Specs 47, 44, 43 and 65 (Phase 20 report, with figures); spec 68 found one defect, fixed | Met here; the NAS and device measurement is O-31 |
| 11 | CI runs the unit tests and Playwright against a scratch database; no production tests or real-data fixtures | `nas-container.yml` (unit tests, deploy tests, hygiene, inventory); `e2e.yml` (manual) | Partly met: CI needs the merge committed (O-53); e2e on every push is O-49 |
| 12 | The owner signs off mappings, thresholds, permissions, corrected Financial rules, deployment and redaction | The decision log's proposed decisions and open owner questions | **Owner** |

## After a release

- Run the daily checks in [OPERATOR_GUIDE.md](../../OPERATOR_GUIDE.md) section 2, closely, for the first week.
- Do a restore drill within the first month, and record its time against the RTO.

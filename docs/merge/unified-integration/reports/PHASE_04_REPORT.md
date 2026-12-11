# Phase 04 report: atomic parity and compatibility mapping

**Date:** 2026-12-06 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes below are uncommitted)
**Status:** delivered, waiting for owner review. Not documentation only: the review also added access-log entries in `backend/src/routes/settings.rs`, with a spec 38 test (§5). No migration or data changed by this phase. One item is still not done: the matrix roll-up (§7.7). (corrected in the completion round)

## 1. Summary

- **`PARITY_REGISTER.md` (new) breaks the 138 seed rows of `02_FEATURE_PARITY_MATRIX.md` into 1,377 atomic rows.** Each row has:
  - its source line and requirement;
  - the existing behaviour;
  - a destination, a disposition, an owning phase and a test ID;
  - a status.
- `02_FEATURE_PARITY_MATRIX.md` keeps its 138 rows. Only their Status ("Expanded (N atomic rows)" or "Heading only") and Destination (the register section) changed. ID, Source, Section, Test evidence, the header and line endings are unchanged.
- The register records 25 contradictions between the sources (C-01 to C-25) and 30 owner questions (O-01 to O-30, none decided). The completion round adds O-31 to O-34 (§7.6), so there are 34. (corrected in the completion round)
- 21 rows wait for an owner's yes or no to an exclusion, and 11 port or fix rows have no phase yet (§4).

| Source | preserve | port | replace | fix | archive | excluded (approved) | excluded (needs owner) | Total | Verified | Pending |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| HOST (SiteMonitor today) | 268 | 1 | 0 | 68 | 1 | 0 | 1 | 339 | 211 | 128 |
| AUTH (accounts audit) | 65 | 6 | 2 | 22 | 0 | 0 | 2 | 97 | 45 | 52 |
| RES (Residential, S5) | 0 | 288 | 16 | 0 | 6 | 4 | 2 | 316 | 0 | 316 |
| BMP (Financial) | 0 | 298 | 67 | 125 | 29 | 90 | 16 | 625 | 0 | 625 |
| **All** | 333 | 593 | 85 | 215 | 36 | 94 | 21 | **1,377** | 256 | 1,121 |

These counts are as delivered. Later phases and the completion round changed many statuses, so the Verified and Pending columns are out of date; the counts after the completion round are in §7.4. (corrected in the completion round)

- **Coverage.** Every BMP §4.2 field (83 rows) and every observed S5 §9 key (114 rows) has its own row. The exception is the restricted room keys, which share one row described only by line range.
- **Defects.** Every BMP defect (C-1 to C-6, H-1 to H-17, M-1 to M-25, L-1 to L-12) has its own row and disposition.
- **"Verified".** Used only on HOST and AUTH rows that cite an existing test file. Those files passed at the Phase 00 baseline; they were not re-run for this phase.

## 2. How it was checked

- The register was built by a delegated agent, then reviewed here. Its own validation script checks:
  - all 1,377 rows have every column;
  - IDs are unique;
  - every seed row expands to at least one row;
  - the matrix's unchanged columns are byte-identical.
- That script was not kept in the repository, so these checks could not be repeated. The completion round adds `scripts/parity_check.py`, which repeats the first check (every row has every column) and adds others; it does not repeat the other three (§7.1). (corrected in the completion round)
- **Spot checks in this review:**
  - the matrix diff (138 lines changed, Status and Destination only);
  - the restricted sections (S5 zone inventory, room directory, historical zones), described by line range and kind only, with no names;
  - Maintenance gate row HOST-238-01 against `routes/maint/mod.rs`;
  - all 43 HOST/AUTH rows owned by Phase 02.
- **Privacy:** no room names, zone codes, people's names or per-room counts were copied. The agent matched the restricted S5 lines 43–102 against the register by script and found only generic words.

## 3. Brought up to date with Phase 02

The register was mapped at `790c80b` and did not know about Phase 02. There are 34 rows with disposition `fix` and phase 02, not 33. I updated the Status cell of 33 of them; nothing else in those rows changed. The 34th, BMP-804-23 (a strict content security policy), was missed and stayed "Pending"; the completion round proposes it as an owner exception (D-20). Several of the statuses below change again in the completion round (§7.1). (corrected in the completion round)
- **30 rows:** "Fixed in Phase 02 (uncommitted; PHASE_02_REPORT.md)".
- **AUTH-160-04:** "Partly fixed". Clear data, Load sample and package restore are now in the access log, added during this review with a test in spec 38. A server-side confirmation was not added then. The completion round adds it for all three actions and puts package downloads in the access log too (D-28, §7.1). (corrected in the completion round)
- **AUTH-080-07 and AUTH-160-09:** "Open". Expired sessions are deleted now, but a maximum session lifetime needs O-15.

## 4. What needs the owner

**Contradictions worth a decision soon** (the rest are recorded in the register and settled by D-01 to D-10):

| ID | What disagrees | Why it matters |
|---|---|---|
| C-12 | The plan uses Asia/Manila dates; the container sets `TZ=Asia/Singapore` | Same offset (UTC+8), so no visible effect today. Worth aligning the label. |
| C-13 | PostgreSQL 17 in development, 16 on the NAS | Dumps go from 16 to 17 freely. A 17 dump does not restore into 16: keep the NAS backups as the source of truth, or upgrade the NAS. |
| C-22 | The plan says no plaintext offline data; the host's offline queue stores queued writes in the browser | Relevant to Phase 06 cache cleanup and Phase 18. |
| C-25 | S5 wants short sessions; the host keeps 14-day sliding sessions | Same question as O-15. |

**Owner questions that block the next phases:**

| Question | Blocks |
|---|---|
| **O-15** Session lifetime | The remaining part of AUTH-080-07 |
| **O-06 / O-07** Staff phone numbers in `GET /api/users`; which Worker fields Site Monitors see | Phase 05/06 privacy rules |
| **O-28** Do existing accounts still use the demo password? | Read-only check of the live database, with no hashes printed |
| **O-30** Are the new permissions on by default for Office Admin? | Phase 05 defaults. Default here: **off**, so Office Admin gets nothing new without a grant |
| **O-01, O-02, O-16 to O-19** Money rules | Phase 13 (same as D-09) |
| **O-04, O-12, O-26** Residential zone mapping and source files | Phases 09–10 (same as D-04) |

**Rows with no phase** (11), listed in the register:
- HOST-434-01, -02, -06, -08 and HOST-463-08: Quiet Day, the scheduler, the handover equipment list. Proposed for Phase 20 (regression).
- AUTH-149-07: `.vscode/` is not in `.gitignore`. Not fixed here because it is the owner's editor folder; it is never committed in this work.
- BMP-781-02 to -05 and BMP-1156-05: these matter only if O-20 keeps legacy V1–V3.2 import.

## 5. Files

| File | Change |
|---|---|
| `reports/PARITY_REGISTER.md` | New, 1,820 lines |
| `02_FEATURE_PARITY_MATRIX.md` | Status and Destination of 138 rows |
| `reports/PHASE_04_REPORT.md` | This report |
| `backend/src/routes/settings.rs`, `e2e/tests/38-integrity-security.spec.ts` | Access-log entries for Load sample, Clear data and restore, found while reviewing AUTH-160-04 (reported with Phase 02's code) |

## 6. Migration impact, tests, rollback

- **Migrations:** none.
- **Tests:** documentation only. The audit lines are covered by spec 38 (see `PHASE_02_REPORT.md` §4.3).
- **Rollback:** `git checkout -- 02_FEATURE_PARITY_MATRIX.md` still undoes this phase's matrix columns; nothing has changed the matrix since. Don't delete `PARITY_REGISTER.md`: later phases and the completion round updated its rows, and deleting it would lose that work. To undo only the completion round, see §7.8. (corrected in the completion round)

## 7. Completion round (2026-12-06)

The owner asked: "please continue, make sure phase 00 to phase 06 are 100% complete". Nine work packages were merged, in this order: WP8, WP6, WP5, WP2, WP1, WP3A, WP3B, WP4, WP7. The lead then made 15 further changes. This section covers Phase 04's part: a checker for the register, the Phase 04 audit items and four new owner questions. A separate pass in this round updates the register's rows; this report doesn't repeat them.

### 7.1 What changed

**A checker for the register (WP8).** `scripts/parity_check.py` is new. It reads `reports/PARITY_REGISTER.md`, prints a summary and exits 1 on any error. It checks that:
- every row has as many cells as its table's header (an unescaped `|` in a cell shows up here);
- every Status starts with a term the register's legend quotes, or is "see <ID>" naming a row that exists;
- every done row (Implemented-verified, Done, Fixed, Preserved) cites a test that exists: `e2e:NN` and each quoted title found in that spec, `unit:<crate>` with a `file.rs:line` or test name found in that crate, `py:deploy`, or a backticked `*.spec.ts` or `test_*.py` path;
- no done row still carries a planned `new:PNN-…` test ID;
- every Phase is "—" or phases from `14_IMPLEMENTATION_PHASES.md` (lists and ranges).

It doesn't check that IDs are unique, that every seed row expands, or the matrix. It finds a Rust test by searching for its name in the crate's source, so a name that appears only in a comment would pass.

**Corrections to this report (p04#17).** Line 4, the owner-question count in §1, a note under §1's table, §2's script, §3's count and its AUTH-160-04 bullet, and §6's rollback. Each is marked "(corrected in the completion round)".

**Phase 04 audit items closed in code by the packages.** The code and tests are in the tree. Their register rows are updated by this round's register pass (§7.7).

| Audit item | Register rows | Package | What the code does now |
|---|---|---|---|
| p04#1 | HOST-401-01, HOST-401-02, AUTH-016-16, AUTH-160-10, HOST-401-04, HOST-085-08, AUTH-080-15, AUTH-160-08, HOST-401-08 | WP1 | The missing tests: security headers, Secure cookie and HSTS (`net.rs`); the sign-in throttle (`auth.rs`); live updates refused while a new password is pending (`ws.rs`, spec 41) |
| p04#3 | HOST-350-05, HOST-382-10 | WP8 | CI's new `database-tests` job runs the backend tests against a disposable database. `.github/workflows/e2e.yml` runs Playwright, started by hand only (D-40), so both rows are to read "Partly done" |
| p04#4 | HOST-401-04, HOST-085-08, AUTH-080-15, AUTH-160-08 | WP1 | The sign-in throttle counts failures per name and address, per name and per address. Still in memory (D-22) |
| p04#5 | BMP-804-23, HOST-401-01 | WP1 | `connect-src` is `'self'` only. `'unsafe-inline'` and `'unsafe-eval'` stay until Phase 20, as a proposed owner exception (D-20) |
| p04#6 | AUTH-160-04 | WP6 | Clear data, Load sample data and restore need a confirmation the server checks; in production a safety copy is saved first. Package downloads are in the access log (D-28) |
| p04#7 | HOST-416-01, HOST-416-02, HOST-416-03, HOST-434-03 | WP3A | Single workforce grants open their pages; the crew-save reply holds only the workspaces the person can see (PHASE_05 §10) |
| p04#8 | HOST-306-06 | WP3A, WP3B | Job orders print only after the server confirms the exact batch (D-34; PHASE_06 §9) |
| p04#9 | HOST-444-11, HOST-444-12, HOST-444-13 | WP5 | The work-order, inspection and equipment lists are batched; the closed concerns are paged; the alert sweep writes only what changed but still reads every open condition (Phase 03 report) |
| p04#10 | HOST-416-11 | WP3A | Worker lists come from a cache of decrypted profiles. The stored format is unchanged (D-33, O-31) |
| p04#14 | HOST-085-14 | WP1 | A role change, relink, deactivation or password reset ends the person's sessions and closes their live connection (PHASE_05 §10) |

### 7.2 Files

| File | Change |
|---|---|
| `scripts/parity_check.py` | New (WP8) |
| `.github/workflows/nas-container.yml` | The new `database-tests` job also runs `parity_check.py --self-test` (WP8) |
| `reports/PHASE_04_REPORT.md` | Corrections in place, and this section |

The code behind the audit items in §7.1 is listed in the reports of the phases that own it. This report doesn't edit `PARITY_REGISTER.md` or `02_FEATURE_PARITY_MATRIX.md`.

### 7.3 Migration impact

None. Phase 04's part changes no schema and no data.

### 7.4 Tests

- `python scripts/parity_check.py --self-test` tests the checker on built-in examples. CI's `database-tests` job runs only this self-test (`.github/workflows/nas-container.yml:133`), not the check of the real register. WP8 proposes switching to the real check once the register has no errors.
- Before this round's register pass, the real check found 1,376 rows, 297 of them done, and 41 errors. The register has 1,377 rows (§1): the checker reports the one with 11 cells (BMP-1073-02) instead of counting it. The errors were 34 planned `new:P0x-…` IDs on done rows, 5 statuses outside the legend, 2 done rows that cite no test, and that 11-cell row. One row can have more than one error, so the parts add up to more than 41.
- Register counts after this round: <!-- LEAD: register counts -->

### 7.5 What the owner will notice

Nothing in the app; the checker is a developer tool. The register's statuses change in this round's register pass.

### 7.6 Decisions and owner questions

The items in §7.1 rest on D-20 (two content security policy exceptions until Phase 20), D-22 (sign-in throttle), D-28 (server-confirmed destructive actions), D-33 (decrypted-profile cache), D-34 (server-confirmed job order printing) and D-40 (Playwright in CI, started by hand). All are proposed and wait for the owner (`DECISION_LOG.md`).

New owner questions, added to the register after O-30. None is decided.

| ID | Question | Links |
|---|---|---|
| O-31 | May we take a performance baseline on the NAS and the office devices? It needs a scratch `_e2e` database on port 8738, synthetic data (`reset-sample`, `seed-scale`), the probe `e2e/perf/maint-probe.cjs` run from a laptop, and a tablet and a phone through remote debugging. We need a date, the devices and a supervisor. | D-33, HOST-416-11, Phase 03 |
| O-32 | HTTPS only, or keep plain HTTP on the LAN (`SITEMONITOR_BIND_IP=0.0.0.0`)? | D-18, D-19, p02#18 |
| O-33 | How long are the safety copies that Clear data and Load sample data write in production kept, and who deletes them? | D-28 |
| O-34 | D-16 item 7: do workforce record writes and job-order requests stay estate-wide for zone-limited staff (Office Staff, Site Monitor), or get zone checks? | D-16, PHASE_05 §10.7 |

### 7.7 Still open

**Not done:**
- **p04#0, the matrix roll-up.** `02_FEATURE_PARITY_MATRIX.md` is unchanged since Phase 04. Its rows still say only "Expanded (N atomic rows)" or "Heading only", with no per-phase status, test or evidence.
- No script repeats three of §2's checks: unique IDs, every seed row expanding, and the matrix's unchanged columns.

**Left to this round's register pass, not verified here** (the register was being edited while this was written):
- p04#11 (RES-190-06, the traceability matrix);
- p04#12 (the rows with no phase, §4);
- p04#13 (five statuses that don't match the code);
- p04#15 (Financial and Residential rows the register gives to Phase 05);
- p04#16 (done rows waiting for a recorded passing run);
- p04#18 (Phase 02 fixes that deviate from their destination);
- the real test IDs for the items in §7.1, and O-31 to O-34 themselves.

**Waiting for the owner:**
- p04#19, a maximum session lifetime (AUTH-080-07, AUTH-160-09, RES-171-22): O-15.
- p04#20, who sees staff phone numbers and which Worker fields a Site Monitor sees (AUTH-160-07, HOST-416-04): O-06 and O-07.
- p04#21, Office Staff limited by workspace (AUTH-175-15, RES-141-05, RES-171-13). The completion round built the workspace and zone checks (PHASE_05 §10), but D-16 still needs the owner's yes, and its item 7 is O-34. Category and project limits wait for Phases 09–13 (D-16).
- p04#22, fixes to the legacy BMP import (BMP-781-02 to -05, BMP-1156-05): O-20.
- O-31 to O-34 (§7.6).

**Later phases:** p04#23. AUTH-116-08 (a CHECK on `last_workspace`) belongs to Phase 07, RES-059-03 (rooms by permission and zone) to Phase 10, and RES-179-06 (Residential security tests) to Phases 09–12 and 20. The register pass moves them out of Phase 05; not verified here.

### 7.8 Rollback

Phase 04's part adds no migration and changes no data, so only the code path applies. The round changed the same files for every phase, so this brings back the code and documents of the whole round, not Phase 04's alone.

1. **Code only.** `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar` from the same folder, and delete the files the round added: `.github/workflows/e2e.yml`, `backend/src/routes/uploads.rs`, `backend/src/seed_scale.rs`, the migrations `m20261217_000026_job_order_status.rs` and `m20261218_000027_maint_indexes.rs`, `docs/merge/unified-integration/sources/README.md`, `e2e/guard.ts`, `e2e/perf/maint-probe.cjs`, `e2e/tests/00-guard.spec.ts`, specs 41 to 48, `scripts/parity_check.py` and `scripts/schema_inventory.py`. The tar holds `PARITY_REGISTER.md` and this report as they were before the round. A database that has already run migration 000026 or 000027 also needs the steps in the Phase 02 report (§10.8); the live database hasn't.

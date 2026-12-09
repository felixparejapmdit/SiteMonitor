# IDM implementation progress
Status: **22–24 built and validated; the owner answered O-56 to O-60 on 2026-12-09 and approved the update of 8737.** Nothing is committed or pushed; the NAS isn't touched.

Started 2026-12-08 18:57 (Asia/Manila). The owner's mid-run requests (the sidebar workspace switcher, and the workforce Dashboard moved under Overview) were done inside this clock, 19:05–19:38; the duration report separates them.

## Baseline
- **Phases 00–21:** complete (`reports/PHASE_21_REPORT.md`). Phase 21 ended prepared and awaiting the owner; no NAS deployment.
- **Recoverable checkpoint:** `data/backups/pre-idm-20261208-1857/` (git state, tracked patch, untracked files, checksums; `sha256sum -c` and `git apply --check --reverse` verified). The live database was dumped before the 8737 update: `data/backups/pre-live-update-20261208-1741/`.
- **Test baseline (same code as Phase 21):** backend 284 passed (DB tests on `sitemonitor_e2e`), shared 127, frontend 107, no warnings. Running `cargo test -p shared -p frontend` together reused a stale test binary from a removed worktree (its path baked in) and failed 2 design checks; each crate on its own passes. Use one target dir per worktree.
- **Hardware:** this Windows 11 PC, PostgreSQL 17 on port 54329. The NAS isn't measured here.

## Reuse map (verified)
- **Personnel:** table `workers`. A tag keeps a sealed copy of the person (no foreign key, so restore and Clear data never break a case; D-132).
- **Permissions:** `shared/src/access.rs`; 10 IDM permissions in the group "Infractions & discipline". Checked with `CurrentUser::require`.
- **Migrations:** raw SQL `m20261226_000035_infractions` (13 `idm_*` tables), registered in `backend/src/migrations/mod.rs`; registered for backup in `backend/src/tables.rs` and the vault lists.
- **Protected files:** `<UPLOAD_DIR>/infractions/<sha256>`, served only by `GET /api/infractions/attachments/{id}`. `/uploads` refuses `infractions/` (tests in `routes/uploads.rs`).
- **Audit:** `idm_audit_events`, `idm_findings` and `idm_transcription_revisions` are append-only (trigger on UPDATE and DELETE; TRUNCATE for restore still works).
- **Live updates:** `DataScope::Infractions`, with an explicit `hears()` branch (View infractions); `frontend/src/services/sync.rs` `INFRACTIONS_EPOCH`. The service worker never caches `/api/`.
- **UI:** `frontend/src/views/infractions/` (cases, detail, people, statements, workspace, history, settings, print), `PageTabs`, `Modal`, `EmptyState`, the print CSS, `api::upload`.

## Checkpoints
- [x] 22: contracts, migration, permissions, backend and targeted tests
- [x] 23: UI, documents, transcription, reports and both designs
- [x] 24: merge, route inventory, e2e, restore drill, full regression, security and performance checks, documentation
- [ ] Owner: deployment to 8737 (pg_dump first) or the NAS; O-56 to O-60; Phase 21 pilot and cut-over

## Requirement evidence
| ID | Status | Implementation / test evidence |
|---|---|---|
| IDM-01 | Done | `services/infractions.rs` (create, list with search and filters, edit with version, archive); Rust `people_search_the_case_list_and_the_catalogs`, `the_case_lifecycle_and_its_preconditions`; spec 70 |
| IDM-02 | Done | Settings tab; categories, action types, thresholds (deactivate, never delete); spec 70 "settings" |
| IDM-03 | Done | Partial unique index on live tags; roles; Rust `tagging_roles_and_removal`; spec 70 (three respondents and a witness) |
| IDM-04 | Done | Per-person findings with append-only history; Rust `one_persons_finding_never_moves_another`; spec 70 (each card keeps its own finding) |
| IDM-05 | Done | Actions need a Confirmed finding; approval by someone other than the proposer; Rust `actions_follow_the_finding`; spec 70 (maker proposes, checker approves) |
| IDM-06 | Done | One aggregate query, equal to `shared::infractions::repeat_count`; Rust `repeat_counts_match_the_shared_rule_in_every_window`; spec 70 (count 2 and drill-down) |
| IDM-07 | Done | Person history (paged), threshold marks notify once with no name; Rust `a_threshold_marks_and_notifies_once_and_never_names_anyone`; profile link; spec 70 |
| IDM-08 | Done | Byte-sniffed PDF/JPEG/PNG/WebP ≤ 25 MB, filed under a statement, stored by hash, on-demand preview (browser PDF viewer with its page controls; zoom for pictures); Rust `originals_are_checked_by_their_bytes_and_stored_by_their_hash`, `only_a_hex_digest_names_a_file_and_a_client_name_never_does`; spec 70 (HTML named .pdf and .exe refused) |
| IDM-09 | Done | Side-by-side workspace, revisions kept, stale base 409, second-person verify, edit makes a draft, [unreadable] marks; Rust `transcription_revisions_verification_and_the_append_only_trail`; spec 70 |
| IDM-10 | Done | Case, person and statement print pages (Confidential, printed by and on, NOT VERIFIED on drafts), logged; Rust `printing_is_logged_and_each_view_needs_its_own_grant`; spec 70 |
| IDM-11 | Done | Lifecycle enforced on the server with reasons and blockers; audit trail on the case; Rust `the_case_lifecycle_and_its_preconditions`; spec 70 |
| IDM-12 | Done | 35 routes × 5 roles: no grant → 403, exact grants → allowed, any grant missing → 403, VIP blocked on writes, Maytungkulin everywhere; Rust `every_route_needs_exactly_its_grants_for_every_role`, `infraction_refreshes_follow_the_reading_grant`, the two `/uploads` tests; spec 71 |
| IDM-13 | Done | Both designs at 375 px and 1280 px with no sideways scroll (spec 71); spec 36 covers `/infractions`, `?tab=Repeat`, `?tab=Settings` and `/workforce/dashboard`; design guard passes |
| IDM-14 | Done | Additive migration; spec 70 last test: encrypted package, Clear data, restore, then the case, findings, transcription, audit trail and original bytes are identical; Rust `the_idm_tables_and_their_files_survive_a_package_round_trip`; full regression below |

## Timing and test log
| Task / command | Duration | Result / evidence |
|---|---|---|
| Baseline checkpoint | < 1 min | verified |
| Owner request: sidebar switcher and Dashboard move (2 web bundles) | 33 min, of which `dx bundle` 6 min each | frontend 107 passed; live on 8737 |
| Contracts, `cargo check` of all crates | 78–87 s per check | shared 132 passed |
| Backend agent (worktree, parallel) | 43 min | 302 passed (284 + 18 new), no warnings |
| Frontend agent with e2e specs (worktree, parallel) | 22 min | frontend 107 passed, no warnings |
| Merge, originals-need-a-statement fix, targeted tests | 25 min | backend 302, shared 132, frontend 107; `route_inventory.py --check` matches (44 IDM routes listed) |
| Release backend and web bundle for e2e | 28 min (8 min backend, the rest `dx bundle`) | built into `target/e2e-backend` |
| IDM and updated specs (70, 71, 36, 19, 20, 43) | 17 min | 44 passed, 1 failed (verify button hidden from a verifier who can't type: fixed) |
| Fix rounds (verify button, editor key, refusal test, restore drill test) | 3 runs, 12–17 min each | spec 70 8/8, spec 71 passed |
| Full regression (all specs) | 2 h 34 min | 534 passed, 9 failed, 12 did not run (see below) |
| Re-run of the failures | 1 h 37 min | 54 passed, 3 failed (spec 15 found a real tab bug; 47 and 65 timing) |
| Final re-run (15, 20, 43, 47, 65) after the tab fix | 11 min (8 min of it `dx bundle`) | 27 passed: spec 47 within budget (work-orders p95 160 ms, assets 172 ms, budget 300); spec 65 within budget (Ledger median 39 ms, budget 100) |
| Last run on the final bundle: the specs that drive the Workforce tabs (09, 10, 12, 15, 17, 19, 20, 21, 24, 48) and spec 60 without its known test 4 | 4 min (idle PC) | 88 passed; spec 60's five later tests, which the full run never reached, pass |
| Query timing, 5,000 cases and 15,000 tags (rolled back) | — | case list 0.6 ms, search count 2.7 ms, Repeat page 365 days 20.7 ms, drill-down 0.9 ms (EXPLAIN ANALYZE) |

### The full regression's failures
- **Dashboard move (specs 10, 13, 15, 17, 21):** they opened `/workforce` and expected the dashboard; now `/workforce/dashboard`. Specs 10, 13, 17 and 21 then passed.
- **Spec 15 found a real bug from the move:** `/workforce` now opens on Assignments, and Archived Personnel is the same view, so switching kept the "active" filter. Each arm now has its own key (`views/workforce_ops.rs`), so Archived Personnel mounts afresh.
- **Spec 05 (control sweep):** a timeout in the full run; passed on re-run.
- **Specs 47 and 65 (timing budgets):** over budget on this PC under load (screensaver and other apps using about half the CPU; R-21 since Phase 00). Neither path changed: spec 47 times Maintenance list reads and spec 65 Financial tab paints. Not weakened: on the final re-run both passed well inside their budgets.
- **Spec 60 test 4:** the known Phase 21 failure (a 401 from `/api/notifications` after sign-out), unchanged. The full run's 12 tests that did not run were the serial followers of these failures; all were re-run and pass (spec 60's five in the last run).

## Security and privacy checks
- Every route checked per role (above); default deny; VIP and Maytungkulin ceilings from `shared::access`.
- Originals: checked by their first bytes, never served from `/uploads`, `content-disposition: inline`, `nosniff`, `cache-control: private, no-store`, opening logged.
- Free text (descriptions, remarks, reasons, transcriptions, audit summaries) sealed with the personnel key; the audit trail never holds statement text (Rust test); the package holds nothing readable (spec 70).
- Threshold notifications carry no name or case detail (Rust test).
- **PDF preview, seen in a headed Chromium:** a same-origin `<iframe>` showing a PDF served with the app's exact headers (CSP with `object-src 'none'`, `SAMEORIGIN`, `nosniff`, `inline`, `no-store`) renders in the browser's viewer with page controls and zoom. Firefox and Safari not checked.
- **The restore drill proves the files travel:** a restore replaces the whole upload folder with the package's files (`package.rs` `swap_in`), so spec 70's identical bytes come from the package.
- No AI, OCR or outside service: Rust `the_idm_code_has_no_ai_or_ocr_in_it`; every `Cargo.toml`, `Cargo.lock`, `package.json` and `package-lock.json` is unchanged since the pre-IDM checkpoint.

## Owner answers (2026-12-09) and what changed
- **Second person (O-57):** `pcd` records and proposes; a new Office Staff account (created by the owner in Access) approves and verifies.
- **Encryption at rest (O-56):** originals are sealed with the personnel key on write and checked against their SHA-256 on read (`vault::seal_bytes`/`open_bytes`; Rust `files_seal_open_refuse_tampering_and_pass_old_files_through`, and the upload and round-trip tests assert the file on disk and in the package is unreadable).
- **Nightly re-check (O-58):** `infractions::recheck_marks` runs at the roster reset time; Rust test ages a person's cases out and the mark goes with no notice.
- **People search (O-59):** estate-wide, as built.
- **Severity (O-60):** Light, Less grave, Grave, Very grave (stored `Light`, `LessGrave`, `Grave`, `VeryGrave`; the migration's checks changed before it ever ran on the live database).
- Tests after the changes: backend 303, shared 132, frontend 107.

## Decisions, blockers and deviations
Recorded as D-127 to D-133 and O-56 to O-60 in `reports/DECISION_LOG.md`. In short:
- **A second person** approves actions and verifies transcriptions (O-57: the owner names that account).
- **Originals** belong to a statement; stored as uploaded outside the served folder (O-56: encryption at rest).
- **Repeat window:** N local days including today; archived cases count, dismissed don't; marks re-checked on writes, not nightly (O-58).
- **People search** for tagging is estate-wide (O-59). **Severity names** proposed (O-60).
- **Rollback:** the Phase 21 server drops all of a person's custom grants if their stored list holds an IDM permission (`convert.rs`). Rolling back after IDM grants needs the pre-IDM database dump.
- **Not built:** a case-level list of originals (originals belong to statements); department on person history and last incident on the Repeat list (not in the contract).
- **Clear data** removes the `photos/` and `maps/` files but, as for Financial, leaves `infractions/` files on disk (unreachable without their rows; the next restore replaces the folder). Changing that is a small follow-up if the owner wants it.
- **The live app (8737)** still runs the Phase 21 build with the two sidebar changes; IDM isn't on it.

## Resume checkpoint
- **Done:** everything above.
- **Next (owner):** create the second account in Access and give out the Infractions permissions; approve a commit when ready.

## Final acceptance
Built and validated on this PC: backend 302, shared 132, frontend 107 tests; e2e: every spec passes on this PC except the known spec 60 test 4 (Phase 21), counting the full run and the re-runs of its failures. Checkpoint: `data/backups/post-idm-20261209-0225/` (verified; taken before the last run and these notes, which changed no code). The owner answered O-56 to O-60 and approved going live (see below). NAS and device performance remain unmeasured (O-31).

## Live deployment (2026-12-09)
- **Backup first:** `data/backups/pre-idm-live-20261209-1016/` holds the database dump, the old server exe, the old web bundle and their SHA256SUMS.
- **Deployed:** the tested build (backend 303 tests; specs 70, 71 and 36 green after the owner-answer changes) was copied over the live exe and web bundle, and the server was restarted with `scripts\start-windows.ps1`.
- **Verified:**
  - port 8737 is listening;
  - `seaql_migrations` has `m20261226_000035_infractions`, and the 13 `idm_*` tables exist;
  - 4 accounts and 175 personnel records are unchanged;
  - `/`, `/api/ready` and `/infractions` return 200.
- **Rollback:**
  1. Stop the server.
  2. Put `backend.exe.pre-idm` back as `target\release\backend.exe`.
  3. Extract `static-pre-idm.tar` into `target\dx\frontend\release\web\`.
  4. Run `pg_restore --clean` on the dump. This is needed once anyone holds an Infractions permission.
  5. Start the server with `scripts\start-windows.ps1`.

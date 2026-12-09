# Phase 02 report: critical security and integrity remediation

**Date:** 2026-12-06 (Asia/Manila) · **Branch:** `feature/user-accounts` · **Base commit:** `790c80b` (changes below are uncommitted)
**Status:** complete, waiting for owner review. Two additive migrations; nothing has run against the live database, and the live server has not been restarted. The completion round (§10, 2026-12-06) closed the audit's open items for this phase and adds migration 000026 and two photo indexes in 000027; the live database is still at migration 000021.

## 1. Summary

All eight items proposed in `PHASE_01_REPORT.md` §10 are done (D-08). Each defect has a test (§4, §10.4). The tests in §4.1 failed on the code before this phase and pass now. The security headers, the Secure cookie and HSTS, the sign-in throttle and the WebSocket's forced-password check had no test until the completion round, so theirs never ran against the old code (corrected in the completion round).

| # | Item | Result |
|---|---|---|
| 1 | Enum columns | CHECK on all 15 enum columns the server parses (migration 22). Start-up and `audit-data` list any older bad rows. |
| 2 | Cross-record checks | Breakdown reports, field reports and schedule items can no longer reach a project outside the person's zones or workspace. |
| 3 | Offline double-save | Every queued write carries an idempotency key; a repeat returns the first reply instead of saving again (migration 23). |
| 4 | One table registry | `backend/src/tables.rs` lists every table once, with a test against the live schema. Backup, restore, reset and Clear data all use it. Restore is now all-or-nothing. Clear data keeps workforce snapshots and takes one first. |
| 5 | Live updates | One `DataScope::ALL`. Reconnect, the offline flush and reset/restore now refresh Workforce, Maintenance and Job Orders too. |
| 6 | Security | Security headers, Secure cookies over HTTPS, trusted-proxy setting, per-address sign-in throttle, expired-session cleanup, WebSocket origin check, per-permission routing and forced-password-change check, real image validation, CSV formula guard. |
| 7 | §3.2 decisions | Recorded as D-11 to D-13 (§6). No code change needed. |
| 8 | CI | Runs the `shared` and `frontend` unit tests. `shared` now compiles its tests on its own. |

## 2. Checkpoint before changes

`data/backups/pre-integration-phase02-20261206-0004.dump`: 3,959,541 bytes, 58 tables, SHA-256 `311eb968edb915f4e29422e859f3cd2ee19dfa070ca92b3b04ea7a78fa52906d`, taken at `790c80b`. It was restored into `sitemonitor_restore_drill` (D-06) and every one of the 58 tables matched live. The dump stays in `data/` and is not in Git.

## 3. What changed

### 3.1 Enum CHECKs (item 1)

- `backend/src/enum_checks.rs` (new) lists the 15 columns and the spellings each one accepts. The lists are built from the Rust enums through an exhaustive `match`, so a new variant cannot be forgotten.
- Migration `m20261213_000022_enum_checks` adds `<table>_<column>_valid` as `NOT VALID`, then validates it. When old rows break it, the migration logs a warning instead of failing; new writes are refused either way.
- When old bad rows exist, `serve` logs each one at start-up and `backend audit-data` prints them.
- **Live check before the constraint exists:** 0 rows would break any of the 15 constraints (§5.3).

### 3.2 Cross-record checks (item 2)

| Route | Before | Now |
|---|---|---|
| `POST /api/assets/{id}/report-issue` with `work_item_id` | Any project, so the report could halt or delay a project in another zone | `require_job` on the linked project |
| `POST /api/decisions` | Zone checked, workspace not | `require_job`: workspace and zone |
| `PUT /api/decisions/{id}` | Could move the report to any project | `require_job` on the new project |
| `PUT /api/agenda/{id}`, editing, rescheduling | Could link any project | `require_job` on the linked project |

### 3.3 Offline double-save (item 3)

- `backend/src/idempotency.rs` (new) sits inside the sign-in guard on every private write. The client may send `x-idempotency-key` (1 to 100 characters), and the server handles the key as follows:

  | When the key arrives | What the server does |
  |---|---|
  | First time | Claims the key and runs the write |
  | Again, after a successful first write | Returns the stored reply, marked `x-idempotent-replay: 1` |
  | Again, while the first write is still running | Answers 503; the client keeps the write queued |
  | With a different method or path | Refuses with 400 |
  | After a failed first write | The key is free again, so the retry runs normally |

- Table `idempotency_keys` (migration `m20261214_000023`) is keyed by `(user_id, key)` and removed with the user. Replies are kept for 7 days.
- Front end: `sync::mutate` creates the key once and stores it with the queued write (`OfflineMutation.idempotency_key`). Every retry sends the same key. Writes queued before this version have no key and replay as before.

### 3.4 One table registry, atomic restore, Clear data (item 4)

- `backend/src/tables.rs` (new) replaces three hand-kept lists (`package::TABLES`, `seed::ESTATE_TABLES`, `seed::WORKFORCE_TABLES`). Every table has a kind: estate, workforce table, workforce, snapshot, or kept.
  - Test `every_table_is_listed_once` checks the registry itself.
  - Test `registry_matches_the_database` checks it against `information_schema`, so a new migration that forgets the registry fails the tests.
- Restore is now all-or-nothing:
  1. Every uploaded file is decoded into a staging folder first. A damaged file stops the restore with 400 and leaves no change.
  2. A workforce snapshot is taken.
  3. Accounts, estate tables, settings, workspaces and workforce are replaced in **one transaction**.
  4. Upload folders are swapped in last. If the swap itself fails, the error names the staging folder and the `.previous` folder, and a later restore refuses while `.previous` still holds files, so nothing is lost. Before, the next restore deleted `.previous` first (corrected in the completion round, p02#14).
- `RESTORABLE_OLDER` now includes migrations 21 and 22. Test `every_earlier_schema_since_usernames_still_restores` fails if a future migration is not added to it.
- **Clear data** takes a workforce snapshot ("before Clear data") and no longer deletes snapshots.
- **Access log.** Load sample, Clear data and restoring a package are now written to the access log ("Replaced the estate with the sample estate", "Cleared the estate data (workforce snapshot taken first)", "Restored a database package"). Found while reviewing AUTH-160-04 in Phase 04; spec 38's Clear data test checks it.

### 3.5 Live updates (item 5)

- `DataScope::ALL` in `shared/src/ws.rs`, with a test (an exhaustive `match`) that every variant is listed.
- The front end's `ALL_SCOPES` (reconnect, offline flush, settings restore) and the server's reset/restore broadcasts use `DataScope::ALL`. They previously missed Workforce and Maintenance (front end) and Maintenance and Job Orders (server).

### 3.6 Security (item 6)

| Area | Change |
|---|---|
| Headers (`backend/src/net.rs`) | `X-Content-Type-Options: nosniff`, `X-Frame-Options: SAMEORIGIN`, `Referrer-Policy: same-origin`, `Content-Security-Policy` on every reply; `Strict-Transport-Security` (180 days) when the request arrived over HTTPS |
| Proxy trust | `X-Forwarded-For` / `X-Forwarded-Proto` are believed only from a trusted proxy: `SITEMONITOR_TRUSTED_PROXIES` (addresses or CIDR ranges). Unset or empty means loopback only; `docker-compose.yml` sets `127.0.0.0/8,172.16.0.0/12` for Docker's bridge; never the LAN by default (corrected in the completion round: the code's own default also trusted 172.16.0.0/12, and an empty value trusted nothing, p02#4) |
| Cookies | `; Secure` is added to every cookie set over HTTPS (or always with `SITEMONITOR_SECURE_COOKIES=1`); still `HttpOnly; SameSite=Lax` |
| First-time setup | "HTTPS only in production" now uses the same trusted-proxy rule (it previously trusted any `X-Forwarded-Proto`) |
| Sign-in throttle | 5 failures for one name from one address lock that name from that address; 20 for one name from all addresses lock it everywhere; 30 from one address (any names) lock the address, except loopback. 15 minutes; counters in memory (D-22; corrected in the completion round: before, 5 failures from anywhere locked the name everywhere) |
| Sessions | Expired sessions are deleted at start-up and hourly (`scheduler::housekeeping`) |
| WebSocket | Refused (403) when `Origin` is another site (`SITEMONITOR_ALLOWED_ORIGINS` for extra names) or while the password must be changed. Refresh notices follow permissions: Maintenance to people with a maintenance permission (never VIP), Job Orders to people who can print, manage or approve them, Workforce to people who can read it; staff with no workspace hear only notices. Staff content events go only to people who can open that workspace; a new photo note and a project sign-off reach zone-limited staff only for their own zones (D-24). A person's open connections close when their role, active state, link, zones, access or password changes; an inactive account gets 401 (corrected in the completion round) |
| Uploads | A picture must really be the JPEG/PNG/WebP it claims and have a readable header; HTML labelled `image/png` was accepted before |
| CSV | A cell starting with `=`, `+`, `-`, `@`, tab or CR is written with a leading `'` in all four CSV exports (corrected in the completion round: until then the maintenance alerts CSV did not guard a leading tab or CR, and the visitation group's monthly sheet wrote each member's visitation role unguarded, p02#15) |

### 3.7 CI (item 8)

`.github/workflows/nas-container.yml` now also runs `cargo test --locked -p shared` and `cargo test --locked -p frontend`. Running `shared`'s tests on their own failed before: they need `uuid/v4`, which they only got through workspace feature unification. That feature is now a dev-dependency in `shared/Cargo.toml`. The e2e suite needed PostgreSQL in CI and was left as a proposed separate job. The completion round added a `database-tests` job that runs the backend's database tests on pushes that change the code and on pull requests, and `.github/workflows/e2e.yml`, which runs the Playwright suite on manual dispatch only (D-40). HOST-350-05 and HOST-382-10 therefore read "Partly done" (corrected in the completion round).

## 4. Tests

### 4.1 Fails before, passes after

New spec `e2e/tests/38-integrity-security.spec.ts`. Each test was run on its own against the binary built before this phase (`target/e2e-backend/release/backend.exe`, built 2026-12-05 18:31), on `sitemonitor_e2e` / port 8738:

| Test | Before (old binary) | After |
|---|---|---|
| A breakdown report can't halt a project outside the reporter's zones | **failed:** 200, project halted | see §4.3 |
| A field report can't be moved to an outside project | **failed:** 200 | |
| A field report needs the project's workspace | **failed:** 200 | |
| A replayed write is saved once | **failed:** two records with different ids | |
| A schedule item can't be linked to an outside project | **failed:** 200 | |
| A damaged package changes nothing | **failed:** the restore stopped on the bad file **after** writing "Changed by the package" | |
| Clear data keeps snapshots and takes one first | **failed:** 0 snapshots left | |

Unit tests that failed before their fix:
- `media::rejects_non_images` (HTML labelled as PNG was accepted);
- `enum_checks::database_refuses_unknown_enum_values` (before: no constraint, and `UPDATE work_items SET status='Bogus'` succeeded).

### 4.2 Unit tests

| Suite | Result |
|---|---|
| `cargo test -p backend --bin backend` with `SITEMONITOR_TEST_DATABASE_URL` → `sitemonitor_e2e` | 55 passed, 0 failed. Includes the database tests: the registry matches the schema, unknown enum values are refused, housekeeping removes only expired sessions. Without the variable (CI), those tests skip. |
| `cargo test -p shared` | 35 passed |
| `cargo test -p frontend` | 24 passed (new: `csv_tests::formulas_are_written_as_text`) |
| `cargo check -p frontend --target wasm32-unknown-unknown` | clean, no warnings |

New database unit tests connect only to a database whose name ends in `_e2e` (`backend/src/testdb.rs` asserts it). They run inside transactions that are rolled back.

### 4.3 Full e2e suite (after)

Full run on `sitemonitor_e2e` / port 8738, 2026-12-06 00:54 to 01:43, 248 tests in 38 files: **245 passed, 1 failed, 2 did not run** (48.6 min). Log kept at `data/e2e/run-phase02-full.log` (not committed).

- **The failure was an out-of-date test.** `07-estate-data.spec.ts` "clear data leaves an empty estate…" still expected Clear data to delete the workforce snapshots, which this phase changed on purpose (item 4). The test now expects the snapshots to stay with a "before Clear data" one on top. The 2 tests that did not run are the rest of that serial file; they are re-run with the final build (`PHASE_06_REPORT.md` §4).
- **What the run covered.** The backend was built at 00:56, before the three access-log lines (§3.4) were added. Spec 38 ran in its earlier form, without the access-log check. Both are covered by the re-run of specs 07, 38 and 39 on the final build.
- **One disturbance during the run.** Around test 38 the backend unit tests were started against the same database and applied migrations 24 and 25 (Phases 05/06) to it. The run went on with the Phase 02 server; nothing failed because of it, but it is recorded here. Unit tests are no longer run while an e2e run uses the database.

## 5. Behaviour changes, deviations and migration impact

### 5.1 Behaviour changes the owner will notice

- People get 403/404 where they used to be able to link a report or schedule item to a project outside their zones or workspace.
- Uploading a file that isn't really a picture is refused with "That file isn't a readable JPEG, WebP or PNG picture."
- A CSV cell such as `+63 912 …` or `-5` opens in a spreadsheet as `'+63 912 …` / `'-5` (text, not a formula).
- After 30 failed sign-ins from one address in 15 minutes, that address waits 15 minutes. The server's own machine is exempt. Since the completion round, 5 wrong passwords for one name lock that name only from that address, and 20 from all addresses together lock it everywhere (D-22; corrected in the completion round).
- Clear data keeps workforce snapshots, so it no longer frees their space.
- Behind the NAS's HTTPS proxy, cookies become `Secure` and HSTS is sent; over plain HTTP neither is (per request, not by default: D-18, amending D-08). **On the NAS, keep port 8737 bound to the NAS itself** (`SITEMONITOR_BIND_IP=127.0.0.1`, as in CI, and now the templates' default, D-19) so only DSM's proxy reaches it. Existing `.env` files keep their value; plain HTTP on the LAN needs `0.0.0.0` (owner question O-32). Without `SITEMONITOR_TRUSTED_PROXIES` only loopback is trusted; the Docker template sets `127.0.0.0/8,172.16.0.0/12`. If DSM's proxy is elsewhere, list it there (corrected in the completion round).

### 5.2 Deviations from the Phase 01 proposal

1. **`convert::dec` still panics on an unknown value**; the proposal asked for a non-panicking path. With CHECKs on all 15 columns a bad value can no longer be written, and start-up plus `audit-data` name any older row. Making every conversion fallible would touch every read path for a case the database now prevents.
2. **Secure cookies per request, not by default** (D-08 said "Secure cookies by default"). A global default would break plain-HTTP sign-in on the LAN (`http://<nas>:8737`), which is in use today. Cookies set over HTTPS are always `Secure`; `SITEMONITOR_SECURE_COOKIES=1` forces it everywhere. Recorded as D-18 (proposed, amends D-08), with tests since the completion round (§10.4).
3. **CSP still allows inline script and `eval`**: the boot scripts in `index.html`, Dioxus `document::eval` (11 uses when written; 40 by Phase 20, D-114) and the print templates need them. Upgrade path: hash the inline scripts, move the print pages' handlers to `addEventListener`, replace `document::eval`, then drop `'unsafe-inline'` and `'unsafe-eval'`. Since the completion round `connect-src` is `'self'` only (no `ws:` or `wss:` to other hosts), and the remaining exception is proposed as D-20, until Phase 20 (R-18, BMP-804-23) (corrected in the completion round).
4. **Two content events are zone-scoped** (D-24, amending this item): a new photo note (CallOutCreated) and a project sign-off (ProjectSignedOff) reach zone-limited staff only for their own zones and the zones inside them. QuietDayActivated (estate-wide), StaffNotice (mirrors a role-wide notice) and DecisionResponded (Office Admin only) are unchanged, and the notification list stays workspace-wide, matching reads: Site Monitors read all zones of a workspace they can open (D-07). Before, every content event was domain-scoped only (corrected in the completion round).

### 5.3 Migration impact

| Migration | Effect | Live data |
|---|---|---|
| `m20261213_000022_enum_checks` | 15 CHECK constraints (`NOT VALID`, then `VALIDATE`) | **0 violating rows.** Checked read-only (`default_transaction_read_only=on`) with the exact constraint expressions from the migrated e2e database. The live estate tables are empty today; `notifications` has 1 valid row. |
| `m20261214_000023_idempotency_keys` | New table `idempotency_keys` | Empty; not in backups (kept per installation) |

Both are additive. They run at the next start of the live server, which needs the owner's go-ahead. The completion round adds migration 000026 and two photo indexes in 000027 (§10.3).

## 6. Decisions taken in this phase (§3.2), for owner confirmation

Recorded in `DECISION_LOG.md` as D-11 to D-13. The user said to continue, so each keeps today's behaviour, and each can be reversed.

- **D-11 `GET /api/assets` stays unscoped.** Equipment is estate-wide: a breakdown in one zone affects work in others, and the VIP's project document lists the equipment involved. Site Monitors already read every zone of a workspace they can open (§5.2-4). Writes are zone-checked (`report_issue`, item 2).
- **D-12 `GET /api/settings` needs no redaction.** `maint_alert_targets` holds the acknowledgement targets per priority (5, 30, 1,440 and 4,320 minutes), not who receives alerts. Phase 01 read the name as a recipient list; nothing in the settings is private to admins.
- **D-13 Dismissing a role-wide notice dismisses it for that role.** Notices are addressed to a role (`notifications.audience`), not a person; per-person dismissal would need a new table and is not a defect. Revisit if Phase 05's Office Staff or Maytungkulin need personal notices.

### Completion round decisions

Proposed in the completion round (§10) and recorded in `DECISION_LOG.md`, each awaiting owner confirmation. All are built except D-29.

- **D-18** Secure cookies per request, not by default (amends D-08): HTTPS through a trusted proxy adds `; Secure` and HSTS (`max-age=15552000`); plain HTTP gets neither; `SITEMONITOR_SECURE_COOKIES=1` forces Secure.
- **D-19** New installations listen on 127.0.0.1 (`SITEMONITOR_BIND_IP` in `docker-compose.yml`, `.env.nas.example`, `deploy-to-nas.py --bind-ip`); existing `.env` files are never rewritten; LAN HTTP needs `0.0.0.0` (O-32).
- **D-20** The CSP keeps `'unsafe-inline' 'unsafe-eval'` as an owner exception to R-18 / BMP-804-23 until Phase 20; everything else is same-origin.
- **D-21** CSRF: POST, PUT, PATCH and DELETE whose `Origin` names another site, or that the browser marks cross-site, get 403; requests without `Origin` pass; no token.
- **D-22** The sign-in throttle stays in memory, reset by a restart: 5 per name per address, 20 per name across addresses, 30 per address, 15 minutes; a correct password clears only that address's count.
- **D-23** Managing a Maytungkulin account needs "Add people & reset passwords" plus "Change access" or "Assignments, personnel & project groups"; the worker link is checked only when it changes; the People page hides and locks the same (extends D-02).
- **D-24** CallOutCreated and ProjectSignedOff go to staff who can open the workspace and, for zone-scoped roles, only when their zones hold the area; the other staff events are unchanged; the notification list stays workspace-wide (D-07). Amends §5.2 item 4.
- **D-25** Photo files under `/uploads` follow the lists that show them: project and field-report photos open for the project's workspace in every zone (D-07); maintenance-concern photos keep their zone check.
- **D-26** Workspace gate: `require_workspace` answers 403 on creates and on agenda event-type checks; `/ws` still connects (101) for Maytungkulin and for staff with no workspace, whose refetches are filtered or refused; the full `GET /users` directory needs ManagePeople or ManageAccess.
- **D-27** Zone-scoped editing: bookings already on a schedule item stay and new ones are zone-checked; base-map pictures and top-level zones are office-only; ManageMap holders edit zones only inside their own; project-group links check the project joined and the one left; the machine picker offers machines in the person's zones.
- **D-28** Restore needs `x-confirm: restore`; Clear data and Load sample data need `{"confirm":"clear-data"}` or `{"confirm":"sample-data"}`. In production both resets first save an encrypted whole-installation package to `<data>/backups/` (passphrase: the personnel key's hex) and refuse if that fails. Retention: O-33.
- **D-29** Not built: refuse Clear data and Load sample data to zone-scoped roles holding ManageSettings, as packages are refused. Left out because it changes existing access (D-07).
- **D-30** Every kept write reply is sealed with the personnel key, JSON or not; one the current key can't open gets 503 and the key is released, accepting one possible double save after a key change.
- **D-40** `.github/workflows/e2e.yml` runs only on manual dispatch until the owner approves push, pull request or nightly runs; HOST-350-05 and HOST-382-10 read "Partly done".
- **D-41** The unit tests' database is its own `_e2e` database (CI: `sitemonitor_unit_e2e`), never the one Playwright is using; set `SITEMONITOR_TEST_DATA_KEY_FILE` when it holds e2e-sealed data.

## 7. Risk register changes

- **R-04 resolved**, except the CSP upgrade (§5.2-3), which is now **new R-18**: low, upgrade path recorded. In the completion round R-18 became a proposed owner exception until Phase 20 (D-20), with `connect-src` narrowed to `'self'`.
- **R-13 resolved:** one registry with a schema test; atomic restore. The completion round closed two gaps the audit found: a failed swap could lose the files set aside, and a refused record answered 500 (p02#14).
- **R-16 closed** by D-11 and D-12.
- **R-06 carried forward:** the live server still runs the binary from before this phase, so none of these protections reach users until the owner approves a restart on the new code (§10.3).
- **New in the completion round** (no register IDs; all low unless stated):
  - Migration 000026's purge loses the repeat window once: a write still queued on a phone during the upgrade may be saved twice.
  - After a change of personnel key, kept replies can't be opened: the repeat gets 503 and the next attempt runs the write again, which can save it twice once (D-30).
  - Behind a proxy that rewrites `Host` and sends no `X-Forwarded-Host`, every browser write gets 403 (D-21). `SITEMONITOR_ALLOWED_ORIGINS` is the way out.
  - The trusted-proxy default is loopback only: a native Windows server behind a proxy on another machine must set `SITEMONITOR_TRUSTED_PROXIES`, or setup refuses and cookies lose `Secure`. With `SITEMONITOR_BIND_IP=0.0.0.0` on a LAN that itself uses 172.16.0.0/12, the Docker template's range would trust LAN clients.
  - The throttle allows up to 20 guesses per 15 minutes per account from many addresses (it was 5), and a restart clears it (D-22).
  - Safety copies hold the whole installation, are never removed automatically (O-33), and open only with the personnel key.
  - Keyed writes are read whole into memory before the handler, up to the 90 MB limit, so parallel uploads use more memory.
  - Every role, link, zone, access or password change closes that person's live connections; each reconnect reloads that role's data.
  - Browsers that don't match `ws:` under `'self'` (Safari before 16) lose live updates; the app already needs Safari 16.
  - Neither CI workflow has run on GitHub yet; the first runs may need fixes.

## 8. Rollback

- **Code:** `git checkout --` on the changed files, and delete the new files (`backend/src/{enum_checks,idempotency,net,tables,testdb}.rs`, the two migration files, `e2e/tests/38-integrity-security.spec.ts`). Phases 03 to 06 and the completion round changed the same files, so this now undoes them too; to undo only the completion round, see §10.8 (corrected in the completion round).
- **Database, once the new server has run:** a pre-phase binary refuses to start, because SeaORM stops on applied migrations it does not know. Two options:
  1. Restore the checkpoint in §2.
  2. Drop the 15 `*_valid` constraints and the `idempotency_keys` table, then delete the two `seaql_migrations` rows.

  Option 1 loses everything written since the checkpoint. Option 2 loses only the stored idempotency replies. Later migrations come off first, newest first (corrected in the completion round).
- **Completion round migrations, before option 2** (§10.8):
  - `m20261218_000027_maint_indexes`: drop its indexes, the photo ones `site_photos_image_url_idx` and `decision_alerts_photo_url_idx` (lead row 3) together with its nine maintenance indexes (its `down()` lists all eleven), then delete its `seaql_migrations` row.
  - `m20261217_000026_job_order_status`: drop the constraint `job_order_requests_status_valid`, then delete its row. The kept replies it purged stay gone; they were only repeat copies.

## 9. Open items

- D-04 (source files) and D-09 (two money rules) are still open. Neither blocks Phases 03 to 06.
- Commits 1a87246 and 790c80b are still unpushed; this phase and the completion round are uncommitted.
- From the completion round (§10.7), waiting on the owner: O-32 (HTTPS only, or plain HTTP on the LAN), O-33 (how long the production safety copies are kept, and who deletes them), O-34 (zone checks on workforce record writes and job-order requests, D-16 item 7) and D-29 (not built: refuse Clear data and Load sample data to zone-limited roles holding ManageSettings). Also still open: O-15 (maximum session lifetime, AUTH-080-07) and the live restart (R-06).

## 10. Completion round (2026-12-06)

The owner asked: "please continue, make sure phase 00 to phase 06 are 100% complete", then "proceed and complete". A read-only audit of Phases 00-06 listed what was still open. Nine work packages closed those items in separate worktrees and were merged in this order: WP8, WP6, WP5, WP2, WP1, WP3A, WP3B, WP4, WP7. The lead then made 15 more changes ("lead rows" below). This section is Phase 02's share. Item codes such as p02#4 are the audit's. HOST-, AUTH-, BMP- and RES- IDs are rows of `PARITY_REGISTER.md`; XC- IDs are the audit's cross-phase items. Nothing is committed.

**Checkpoint before the round:** `data/backups/pre-completion-phases00-06-20261206-0335/` (Git-ignored, never committed) holds `code-tracked.patch` (the working-tree diff against `790c80b`), `code-untracked.tar` (the untracked files), `git-state.txt`, and `sitemonitor.dump`: a `pg_dump -Fc` of the live database, 58 tables with data, at migration `m20261212_000021_job_order_requests`, SHA-256 `fa0d22962d00e2e2e04c220eaf9b0ba6d8f6cd48a6f0d5d8728e3dd0e323f7ca`.

### 10.1 What changed

**Security and sessions (WP1)**

| Item | Closes | Change |
|---|---|---|
| Security headers, Secure cookies, HSTS | p02#10, p04#1: HOST-401-01, HOST-401-02, AUTH-016-16, AUTH-160-10 | The header code is now `net::harden`, with a unit test and an e2e test. Behaviour is unchanged: `; Secure` and HSTS (`max-age=15552000`, 180 days) only over HTTPS from a trusted proxy (D-18). |
| No caching of API replies | p06#5 (server part) | `/api` replies without their own `Cache-Control` get `no-store`. The worker photo route keeps `private, max-age=300`. |
| CSP | p02#9, p04#5: HOST-401-01; BMP-804-23 in part | `connect-src 'self'`: live updates go to this site only. `'unsafe-inline' 'unsafe-eval'` stay, proposed as an owner exception until Phase 20 (D-20). |
| CSRF | p02#1, cross#1: XC-02 | `net::layer` answers 403 "Changes can only be made from this site's own pages." to POST, PUT, PATCH and DELETE whose `Origin` names another site (`null` included) or whose `Sec-Fetch-Site` is `cross-site`. Requests without `Origin` pass. No token (D-21). |
| Sign-in throttle | p02#5, p04#4: HOST-401-04, HOST-085-08, AUTH-080-15, AUTH-160-08 | Three counters: 5 failures per name per address, 20 per name across addresses, 30 per address (loopback exempt). `::ffff:a.b.c.d` counts as `a.b.c.d`. A correct password clears only that address's count. Still in memory (D-22). |
| Trusted proxies | p02#4: HOST-401-03, HOST-085-03 | Unset or empty `SITEMONITOR_TRUSTED_PROXIES` now means loopback only (before: loopback and 172.16.0.0/12, and empty trusted nothing). `docker-compose.yml` sets `127.0.0.0/8,172.16.0.0/12` and passes `SITEMONITOR_ALLOWED_ORIGINS` through. |
| NAS binding | p02#18 (templates) | `docker-compose.yml`, `.env.nas.example` and `deploy-to-nas.py --bind-ip` default to `127.0.0.1`. The deploy wizard never rewrites an existing `.env`, so current installations keep their value (D-19, O-32). |
| Sessions end | p05#3, p04#14: HOST-085-14, AUTH-100-11; p06#4 | Every role change now ends the person's sessions (before: only a change to or from Maytungkulin), as do a new or changed worker link, deactivation and a password reset. The access log's role line ends "; signed out". |
| Live connections close | p05#1, p02#3, cross#4: XC-05 | `Hub::drop_user` sends a last data-free notice refresh, then closes the person's connections. It runs after a change of role, active state, link or zones; after an access save (the session stays, and the page reconnects with the new access); after a password reset; and after someone changes their own password. |
| WebSocket gate | p02#11, p04#1: HOST-401-08 | `ws::may_connect`: 401 for an inactive account; 403 for another site's page or while a new password is pending. |
| WebSocket routing | p02#3: HOST-401-07, HOST-136-01, HOST-567-12 | `Hub::to_staff_in`: a new photo note (CallOutCreated) and a project sign-off go only to staff who can open the workspace and, for zone-limited roles, whose zones hold the area. Staff with no workspace hear only notice refreshes (D-24). |
| Maytungkulin accounts | p05#0: HOST-085-12; cross#10: XC-11 | Adding, editing, (de)activating, relinking or resetting one needs "Add people & reset passwords" plus "Change access" or "Assignments, personnel & project groups"; otherwise 403 (D-23). The worker link is checked only when it changes, so an account whose worker record was removed can still be edited and deactivated. |

**Workspace and zone access (WP2; lead rows 2, 3, 9, 13)**

| Item | Closes | Change |
|---|---|---|
| No workspace, no access | p02#7, p05#4: AUTH-175-15 | `CurrentUser::require_workspace`: staff with no workspace get 403 on `GET /api/estate/map`, `GET /api/assets` and every `/uploads` file. Creating a project or schedule item needs its workspace (any workspace for an unclassified repair). Their lists were already empty. |
| Files under `/uploads` | p05#5: AUTH-175-15 (attachments) | New `backend/src/routes/uploads.rs`, inside the sign-in guard, finds the record each file belongs to. Project photos open for the project's workspace in every zone, like the lists that show them (lead row 2, D-25). Field-report photos also need `can_see_report`. Maintenance-concern photos keep their zone check. Base maps and tiles need any workspace. Any other path, or a file no record points to, answers 404. |
| Photo lookups indexed | lead row 3 | Migration 000027 adds `site_photos_image_url_idx` and the partial `decision_alerts_photo_url_idx` for the lookup `/uploads` makes per photo. |
| Zone checks on writes | p02#7; p05#2: AUTH-175-15, RES-171-13 | For zone-limited roles: a project's zone is checked on create and on a move; equipment's current and new zone; a new or moved zone needs a parent in their zones. Top-level zones and base-map pictures (upload, update, activate) are office-only. A schedule item takes its project's workspace, otherwise its event type's. New machine bookings must be kept in the person's zones; bookings already on the item stay (D-26, D-27). |
| Project-group links | p05#2 (point 6); lead row 9 | `PUT /api/workforce/groups` runs `require_job` on the project a group joins and on the one it leaves; a removed project is tolerated (D-27). |
| Machine picker | lead row 13 | The schedule's add form offers only machinery kept in the person's zones, plus any already booked on the item. |
| Role matrix | p05#14 (no register row) | New spec 42 checks six accounts against records in another zone or workspace, the lists, the live-updates socket, zone-limited writes and the VIP clinic strip. |

**Integrity (WP6; lead rows 5, 7, 8, 11)**

| Item | Closes | Change |
|---|---|---|
| Kept replies sealed | p02#0: HOST-382-06; crit#2 | Every successful keyed reply is stored sealed with the personnel key, JSON or not. A reply this key can't open is deleted and the repeat gets 503, so the next attempt runs the write (D-30). Kept replies are a table kind of their own, never in a package, and Clear data empties them. `backend audit-data` also counts profile requests and kept replies, and how many are plain. Migration 000026 deletes the plain replies kept so far. |
| Claim window | p02#6: HOST-382-06 | The body is read before the key is claimed (within the 90 MB limit). An unfinished claim counts as abandoned after 600 s, not 120 s. A successful reply over 1 MB is kept as its status alone, so a repeat no longer runs the write again. |
| Frozen CHECK lists | p02#13; cross#18: XC-19 | Migration 22 runs its own frozen list of the 15 Phase 02 columns and drops exactly those. Migration 24 adds only `users.role` and the five-role audience, and its `down()` puts the three-role one back. A test folds the frozen lists and compares them with the registry. The `notification.rs` comment now names migration 24 (lead row 7). |
| Job order status CHECK | p00-01#3 | `job_order_requests.status` joins the CHECK registry (17 columns), through migration 000026 (§10.3). `RESTORABLE_OLDER` gains 000025 and 000026. |
| Restore, all or nothing | p02#14: HOST-401-12 | `swap_in` never deletes a `.previous` folder that still holds files, and its errors name both folders. A restore refuses before staging while `.previous` holds files. A package whose records break a rule (SQLSTATE class 22 or 23) gets 400 "This package holds records this installation refuses, so nothing was restored." instead of 500. |
| Confirmation and safety copies | p02#2: AUTH-160-04, HOST-401-13; p04#6: AUTH-160-04 | Clear data and Load sample data need `{"confirm":"clear-data"}` or `{"confirm":"sample-data"}`; restore needs the header `x-confirm: restore`. Without it: 400, nothing changed (after the 403 permission check). In production both resets first save an encrypted package of the whole installation to `<data>/backups/before-clear-data-<time>.smpkg` (or `before-sample-data-…`), with the personnel key's hex as passphrase, and refuse if that fails (D-28). A package export writes "Downloaded a database package" to the access log. The Settings page sends the confirmations and waits up to 300 s for a reset (lead row 8). Specs 39, 43, 44 and 47 and the performance probe send them too (lead row 5). After both resets and a restore, open Maytungkulin portals reload (lead row 11). |
| Picture size | p02#16: HOST-401-10 | A photo over 40 megapixels or a base map over 120 megapixels (by declared size) is refused before anything is written. |
| Photo rules | p02#17: HOST-196-01 | No code change. Spec 46 now covers the before photo and who may delete it. |
| Key check | p00-01#5 (D-06) | New `backend verify-key`: with the existing key only (it never creates one), inside a read-only transaction, it opens every sealed value and prints counts. |
| Packages office-only | p05#6 (package part): AUTH-175-15 | Backup and restore refuse zone-limited roles (403), whatever they were granted. |

**CSV (WP3B, WP5)**

| Item | Closes | Change |
|---|---|---|
| Formula guard | p02#15: HOST-401-11; cross#13: XC-14 | The maintenance alerts CSV (`maint/alerts.rs`, `cell`) now also guards a leading tab or CR and quotes CR. The visitation group's monthly sheet (`workforce_extra.rs`, `visit_sheet_row`) writes every cell through `csv_cell`. |

**CI (WP8; lead row 15)**

| Item | Closes | Change |
|---|---|---|
| Database tests and e2e in CI | p02#8, p04#3: HOST-350-05, HOST-382-10; cross#12: XC-13 | `nas-container.yml` gains a `database-tests` job with a disposable PostgreSQL (`sitemonitor_unit_e2e`): the backend tests with their database part, `route_inventory.py --check`, and the self-tests of `schema_inventory.py` and `parity_check.py`. New `.github/workflows/e2e.yml` runs the Playwright suite on manual dispatch only. Both rows read "Partly done" (D-40). |
| Unit-test database | lead row 15; cross#20 (part) | The unit tests use their own `_e2e` database. In test builds only, `SITEMONITOR_TEST_DATA_KEY_FILE` names the key that opens data an e2e run sealed there (D-41). |

### 10.2 Affected files

- **Server:** `backend/src/net.rs`, `auth.rs`, `ws.rs`, `state.rs`, `idempotency.rs`, `enum_checks.rs`, `tables.rs`, `seed.rs`, `testdb.rs`, `main.rs` (the `/uploads` layer, `audit-data`, `verify-key`); `routes/uploads.rs` (new), `users.rs`, `photos.rs`, `work_items.rs`, `assets.rs`, `estate.rs`, `agenda.rs`, `workforce.rs` (`link_group`), `settings.rs`, `maint/alerts.rs` (`cell`); `services/progress.rs`, `media.rs`, `package.rs`, `vault.rs`; `entities/notification.rs` (comment); migrations 000022 and 000024 (frozen lists), 000026 (new), 000027 (photo indexes) and `migrations/mod.rs`.
- **Shared:** `shared/src/api.rs` (`ConfirmRequest`).
- **Front end:** `frontend/src/api.rs`, `views/settings.rs`, `views/people.rs` (D-23), `views/agenda_view.rs`, `views/workforce_extra.rs`.
- **Deployment:** `docker-compose.yml`, `.env.nas.example`, `deploy-to-nas.py`.
- **CI:** `.github/workflows/nas-container.yml`, `.github/workflows/e2e.yml` (new).
- **Tests:** new specs 41, 42 and 46; `e2e/tests/helpers.ts` (`CONFIRM`); specs 07, 14, 15, 25-30, 32-35, 37 and 38 (confirmations), 39 (assertions and confirmation), 43, 44 and 47 and `e2e/perf/maint-probe.cjs` (confirmation).

### 10.3 Migration impact

| Migration | What it does | Data |
|---|---|---|
| `m20261217_000026_job_order_status` (new, WP6) | Adds the CHECK `job_order_requests_status_valid` (`Pending`, `Approved`, `Rejected`) as `NOT VALID`, then validates it only if every stored row passes. Otherwise it logs a warning and the CHECK stays `NOT VALID`; new writes are refused either way. Then, once, `DELETE FROM idempotency_keys`. `down()` drops the CHECK. | The purge removes the plain-text kept replies and loses the repeat window once: a write still queued on a phone during the upgrade may be saved twice. |
| `m20261218_000027_maint_indexes`, photo part (lead row 3) | `site_photos_image_url_idx`, and `decision_alerts_photo_url_idx` `WHERE photo_url IS NOT NULL`. `down()` drops them with the rest of 000027, whose maintenance indexes are reported in `PHASE_03_REPORT.md`. | Index builds only. |
| `m20261213_000022`, `m20261215_000024` (edited) | Frozen lists: same constraints, same names. | None. A database that already applied them stays consistent. |

All are additive.

- **Restore drill, part 2 (D-06), 2026-12-06.** Target: `sitemonitor_restore_drill`, the Phase 00 checkpoint restored at migration 000021, never the live or e2e database. `backend audit-data` applied migrations 000022-000027 cleanly to this copy of real data. It reported 175 workers; `workers_plain`, `records_plain`, `snapshots_plain`, `profile_requests_plain` and `replies_plain` all 0; and "unreadable enum values: none". `backend verify-key` with the live key, read-only: `workers.profile` 175 opened, 0 failed, 0 plain; `idempotency_keys.body` and `profile_change_requests.data` were empty. This is the path the live database takes at its next restart.
- **Live installation: untouched.** Its database is still at migration 000021, and the server still runs the binary from 2026-12-05 19:00, from before this phase (R-06). Migrations 000022-000027 run at the next restart on the new code, which needs the owner's approval. The drill's data is older than the live data, so a status stored since then is checked only at that restart: if one breaks the list, the CHECK stays `NOT VALID` and `audit-data` names it.

### 10.4 Tests

The packages wrote the tests below; only the lead's runs in the main tree count as this round's results.

<!-- LEAD: unit results -->

<!-- LEAD: e2e results -->

The lead's first runs after the merge:
- Unit tests: shared 41 passed, frontend 27 passed. The backend, against the scratch `sitemonitor_e2e`, had 102 passed and 2 failed with "different data key", one of them `services::package::tests::a_safety_copy_opens_with_its_passphrase`: the tests' throwaway key was not the key that sealed that database's rows. Lead row 15 fixes this (D-41).
- E2E: the test server refused to start, because the e2e database held personnel data a package's worktree run had sealed with its own key. That refusal is intended. The lead rebuilt `sitemonitor_e2e` with `backend reset-sample` (the suite's own reset) and started the full run again.

| Item | Unit tests (Rust) | E2E (spec: test title) |
|---|---|---|
| Headers, Secure cookie, HSTS, `no-store`, CSP | `net::tests::replies_carry_the_security_headers_and_https_adds_hsts_and_secure_cookies` | 41: "API replies carry the security headers; HTTPS through a trusted proxy adds HSTS and Secure cookies" |
| CSRF | `net::tests::writes_from_another_sites_page_are_refused` | 41: "a write from another site's page is refused and changes nothing"; "the same clear-data request without another site's Origin goes through" |
| Sign-in throttle | `auth::throttle_tests::five_misses_lock_a_username_from_that_address_only`, `the_right_password_clears_that_addresss_misses`, `misses_from_many_addresses_lock_the_account_everywhere`, `thirty_misses_lock_an_address_but_never_this_machine` | none |
| Trusted proxies, templates | `net::tests::forwarded_headers_count_only_from_a_trusted_proxy`; `scripts/test_deploy_nas.py` `test_existing_environment_is_never_replaced_or_regenerated` (existing `.env` files stay). The new template defaults have no test of their own. | none |
| Sessions end, connections close | `ws::tests::dropping_a_person_closes_only_their_connections` | 41: "deactivating someone closes their live connection and sends their open page to sign-in"; "a role change signs the person out and starts them from the new role's defaults"; "relinking a Maytungkulin sends their open portal back to sign-in"; "an admin password reset signs a Maytungkulin out" |
| WebSocket gate | `ws::tests::live_updates_need_an_active_account_this_site_and_no_pending_password` | 41: "live updates are refused while a new password is pending, and to another site's page"; 42: "the live-updates socket: signed-in accounts connect; no session or a pending password change doesn't" |
| WebSocket routing | `ws::tests::staff_events_follow_workspaces_and_zones`, `ws::tests::refreshes_follow_permissions` | none |
| Maytungkulin accounts | `routes::users::tests::worker_accounts_need_change_access_or_the_workforce_permission` | 41: "Add people alone can't create, relink, edit or reset a Maytungkulin account"; "a Maytungkulin whose worker record was removed can still be edited and deactivated" |
| No workspace, no access | `state::tests::staff_need_a_workspace_and_new_records_need_theirs`, `routes::agenda::tests::schedule_items_need_their_workspace` | 39: "Office Staff starts with nothing, gets only what is granted, and stays in its zones"; 42: "each role gets exactly its answer for records in another zone or workspace" (the account with no workspace) |
| Files under `/uploads` | `routes::uploads::tests::each_path_maps_to_the_record_that_owns_the_file` | 42: "each role gets exactly its answer for records in another zone or workspace" (the photo files of another zone's project and of a project in the zone, and a report's draft photo); 39: "Office Staff starts with nothing, …" (a base map, its preview and a tile) |
| Zone checks on writes, group links | `routes::estate::tests::zone_limited_staff_keep_to_their_zones_on_the_map`, `routes::agenda::tests::schedule_items_need_their_workspace` | 42: "zone-limited staff write only in their zones and workspaces, whatever they are granted" |
| Machine picker | none | none |
| Kept replies, claim window | `idempotency::tests::kept_replies_are_sealed_and_open_byte_for_byte`, `keys_are_1_to_100_characters`; with a database: `a_saved_reply_is_stored_sealed_and_replays`, `first_busy_other_request_and_release`, `an_abandoned_claim_is_taken_over_a_recent_one_is_not`, `services::vault::tests::plain_counts_spot_unsealed_requests_and_replies` | 46: "a write's kept reply is sealed at rest and still replays"; 38: "a write replayed with the same key is saved once (offline queue after a timeout)" |
| Frozen lists, job order CHECK | `migrations::m20261213_000022_enum_checks::tests::phase_02_shipped_these_15_columns`, `the_frozen_lists_add_up_to_the_registry`; `enum_checks::tests::listed_values_are_the_stored_spellings`, `check_sql_names_each_constraint_and_lists_the_values`, `database_refuses_unknown_enum_values` (with a database); `services::package::tests::every_earlier_schema_since_usernames_still_restores` | none |
| Restore | `services::package::tests::swap_in_replaces_the_files_and_tidies_up`, `swap_in_never_overwrites_files_left_aside`, `refused_records_are_told_apart` (with a database) | 38: "a sealed package whose records break a rule changes nothing: records and files stay" |
| Confirmation, safety copies, access log | `routes::settings::tests::resets_and_restores_name_what_they_confirm`; `services::package::tests::a_safety_copy_that_cannot_be_saved_refuses`, `a_safety_copy_opens_with_its_passphrase` (with a database) | 38: "Clear data, Load sample data and restore refuse without their confirmation, and change nothing"; "downloading or restoring a package and loading the sample estate are in the access log" |
| Picture size | `services::media::tests::refuses_pictures_too_big_to_show` | none |
| Photo rules | none | 46: "a project's first photo becomes its before photo; only its taker or the office removes it" |
| Key check | `services::vault::tests::load_existing_never_creates_a_key`, `tally_counts_opened_failed_and_plain` | none; the drill run is in §10.3 |
| Packages office-only | none | 46: "zone-limited roles never handle database packages, whatever they were granted" |
| CSV | `routes::maint::alerts::tests::csv_cells_keep_formulas_as_text_and_quote_line_breaks`; frontend `views::workforce_extra::tests::visit_sheet_rows_write_every_cell_as_text` | none |
| CI | Neither workflow has run on GitHub yet. | |

Tests marked "with a database" run only when `SITEMONITOR_TEST_DATABASE_URL` names an `_e2e` database; otherwise they skip.

### 10.5 Behaviour changes the owner will notice

- **Changes from another site's page are refused.** A form or script on another site, another app or port on the NAS, or a sandboxed page gets 403 "Changes can only be made from this site's own pages." This site's own pages, and tools that send no `Origin` (curl, scripts), are unaffected. Behind a reverse proxy, the original `Host` or `X-Forwarded-Host` must reach the app; `SITEMONITOR_ALLOWED_ORIGINS` lists other names.
- **Sign-in lockouts.** 5 wrong passwords for one name lock that name from that address only, so the person's other devices still work. 20 from all addresses together lock the name everywhere for 15 minutes. 30 failures from one address lock that address, except on the server's own machine. A restart clears the counters.
- **Account changes sign people out.** Any role change (not only to or from Maytungkulin), a new or changed worker link, deactivation and a password reset sign the person out everywhere, and their open pages go to sign-in. Saving someone's access or zones keeps their session: their pages reconnect and reload with the new access.
- **Live pop-ups by zone.** Site Monitors and Office Staff get the "new photo note" and project sign-off pop-ups only for their own zones. The notice list still shows a call-out to every Site Monitor in the workspace (D-24, D-07). Staff with no workspace get only notice refreshes.
- **Maytungkulin account management needs the right permissions.** Someone with "Add people & reset passwords" but neither "Change access" nor "Assignments, personnel & project groups" gets 403 when adding, editing, (de)activating, relinking or resetting a Maytungkulin account, and the People page hides and locks those controls. The Office Admin's defaults hold both, so nothing changes for the Office Admin.
- **Clear data, Load sample data and restore need a confirmation.** The Settings page sends it. A script or API client that doesn't gets 400, and nothing changes.
- **Production safety copies.** On a production installation, Clear data and Load sample data first save an encrypted copy of the whole installation in `<data>/backups/` and refuse if that fails (no key loaded, folder not writable, disk full). They take longer, so the page waits up to 5 minutes. The copies are never deleted automatically (O-33); restoring one takes the personnel key's hex as the passphrase.
- **Database packages are office-only.** A Site Monitor or Office Staff gets 403 on backup and restore even when granted both permissions. Only custom grants change.
- **Zone-limited staff can't link project groups to other zones' projects.** With "Assignments, personnel & project groups" granted, a Site Monitor or Office Staff gets 403 linking a group to a project outside their zones, or unlinking a group the office linked to one.
- **Zone-limited staff write only in their zones.** Creating or moving a project, adding or moving equipment, booking a machine kept elsewhere, or drawing a zone outside their zones gets 403. Adding a top-level zone and changing the map picture are for the office. Bookings already on a schedule item stay, and the machine picker shows only machines in their zones (plus those already booked).
- **Photo files follow the project's workspace (D-25).** Anyone who can open a project's workspace sees its photos in every zone, as the lists show them. Field-report photos follow who may see the report: the VIP once it is sent, a Site Monitor their own drafts. Maintenance-concern photos stay zone-limited. A file no record points to answers 404. Staff with no workspace open no files, and get 403 on the estate map and the equipment list.
- **Very large pictures are refused:** over 40 megapixels for a photo or 120 for a base map. Photos taken in the app are at most 1920 px wide, so they are not affected.
- **Repeated writes.** A repeat of a write whose reply was over 1 MB gets the status with an empty body instead of saving again. A repeat whose kept reply can't be opened (after a key change) gets 503, then runs again. A claim counts as abandoned after 10 minutes instead of 2. Clear data also empties the kept replies.
- **Access log:** each package export adds "Downloaded a database package".
- **New NAS installations** from the templates listen on 127.0.0.1, so they are reached only through DSM's HTTPS proxy unless `SITEMONITOR_BIND_IP=0.0.0.0` (O-32). Existing installations keep their setting.
- **Open portals reload** after Load sample data, Clear data or a restore.

### 10.6 Decisions

§6 lists them, one line each: D-18 to D-30, D-40 and D-41. All await the owner's confirmation; D-29 is not built. Each item in §10.1 names its decision.

### 10.7 Still open, and why

**Waiting on the owner**
- O-32: HTTPS only, or keep plain HTTP on the LAN (`SITEMONITOR_BIND_IP=0.0.0.0`)? (D-18, D-19, p02#18.)
- O-33: how long the production safety copies are kept, and who deletes them (D-28).
- O-34: D-16 item 7. Do workforce record writes and job-order requests stay estate-wide for zone-scoped staff (Office Staff, Site Monitor), or get zone checks? (p05#2 point 7.)
- D-29 (not built): refuse Clear data and Load sample data to zone-scoped roles holding ManageSettings, as packages are refused. Left out because it changes existing access (D-07).
- D-40: running the e2e workflow on push, pull request or nightly. Until then HOST-350-05 and HOST-382-10 stay "Partly done".
- O-15: maximum session lifetime (AUTH-080-07; AUTH-160-09 is partly done).
- R-06: the live restart on the new code.

**Later phases**
- A CSP without `'unsafe-inline'` and `'unsafe-eval'`: Phase 20 (D-20, R-18, BMP-804-23).
- Category scoping of live events waits for D-16 (Phases 09-13).

**Kept as they are, by decision**
- The throttle counters stay in memory (D-22).
- QuietDayActivated, StaffNotice and DecisionResponded are not zone-routed, and the notice list stays workspace-wide (D-24, D-07).

**Known gaps**
- A refused restore still leaves its "before restoring a database package" workforce snapshot: the snapshot commits before the restore's transaction starts. Records and files are unchanged.
- p02#18's documentation part (the README env table and security notes, `docs/DEPLOYMENT_GUIDE.md`) is not verified here. When this section was written, `README.md` still described only the per-name sign-in limit.
- Test results: see §10.4.

### 10.8 Rollback

The round changed the same files for every phase, so code comes back for the whole round, not for Phase 02 alone.

1. **Code only.** `git checkout -- .`, then `git apply data/backups/pre-completion-phases00-06-20261206-0335/code-tracked.patch`, extract `code-untracked.tar` from the same folder, and delete the files the round added: `.github/workflows/e2e.yml`, `backend/src/routes/uploads.rs`, `backend/src/seed_scale.rs`, the migrations `m20261217_000026_job_order_status.rs` and `m20261218_000027_maint_indexes.rs`, `docs/merge/unified-integration/sources/README.md`, `e2e/guard.ts`, `e2e/perf/maint-probe.cjs`, `e2e/tests/00-guard.spec.ts`, specs 41 to 48, `scripts/parity_check.py` and `scripts/schema_inventory.py`. This is enough for a database that never ran 000026 or 000027, such as the live one. Otherwise the older binary refuses to start; use path 2 or 3 as well. The scratch databases (`sitemonitor_e2e`, `sitemonitor_restore_drill`) are rebuilt rather than rolled back.
2. **Database restore.** `pg_restore` `data/backups/pre-completion-phases00-06-20261206-0335/sitemonitor.dump` (migration 000021). It loses every write made since the checkpoint and needs the owner's approval.
3. **Targeted.** Newest first. For 000027: drop its indexes as its `down()` does (the two photo indexes and the nine maintenance ones), then delete its `seaql_migrations` row. For 000026: `ALTER TABLE job_order_requests DROP CONSTRAINT job_order_requests_status_valid`, then delete its row; the replies it purged don't come back. Prefer a forward corrective migration to changing the schema by hand.

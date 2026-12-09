# Phase 18 report: backup, restore and offline synchronization

**Date:** 2026-12-08 (Asia/Singapore). **Status:** **Phase 18 is closed, with one check left for a charged laptop.** 18A to 18D are merged and verified, and the final audit's fixes are in. On the final code every spec that failed or was touched passes, except spec 05's OfficeAdmin control sweep, which twice ran out of its 40-minute limit on a slowed machine with no finding (see Tests). Decisions D-99 to D-106 stay proposed, awaiting owner confirmation.

D-99 to D-106 are logged as "Proposed, awaiting owner confirmation", with open question O-42. They were logged after the Phase 17 checkpoint (`data/backups/close-phase17-20261208-0130/`). Changes are in the working tree; nothing is committed.
The user's instruction "after phase 16 completed, proceed to 17–19 phases" authorizes this phase.

## Scope

The 45 register rows whose Phase column names 18 (`MAP17-19.md` §3), plus the risks:
- **R-18-1:** a restore had no whole-installation copy first.
- **R-18-2:** a lost key was replaced silently.
- **R-18-3:** the offline queue was kept unencrypted on plain HTTP and survived sign-out.

Three sub-phases:
- **18A, the server:** restore safety, the key, the daily package, the health status and retention.
- **18B, the client:** the offline queue.
- **18C, the pages:** Settings → Backup and the administrators' banner.

## Decisions (proposed, awaiting owner confirmation)

- **D-99:** in production, a restore first saves a `before-restore` safety copy, and refuses if that fails.
- **D-100:** `serve` and `parity-check` never create a key for a database that holds accounts. `backend new-key` is the deliberate way out.
- **D-101:** only the staff writes that already queue keep queuing. Maintenance, Residential and Financial writes, approvals and grants need a connection.
- **D-102:** nothing is queued without WebCrypto. Sign-out clears the queue, asking first. No record version (O-42).
- **D-103:** a refused replay is kept in a "Couldn't send" list, never retried silently. A 403 is discarded.
- **D-104:**
  - a daily encrypted package, on by default only in production;
  - `/api/ready` unchanged (it is the container healthcheck);
  - the scheduler, free-space and freshness checks for administrators;
  - a banner only while the daily job is on.
- **D-105:** retention per kind. Only `daily-*` packages are pruned, and safety copies never (O-33).
- **D-106:** BMP's Ctrl+Shift+E backup is dropped.

## Result 18A

- **Restore (D-99):** `backup_import` calls the existing `safety_copy_first(&state, "before-restore")` after the package decrypts and before `package::restore`. A wrong passphrase fails first and writes nothing; a failed copy refuses the restore with nothing changed.
- **The key (D-100):**
  - `vault::init_checked` is used by `serve` and `parity-check`. When no key is present (no file, no `SITEMONITOR_DATA_KEY`) and the `users` table has a row, start-up stops. The message names the file, says to restore it, and points to `backend new-key`.
  - The database is read only when no key is present.
  - `reset` and `reset-sample` still create a key.
  - `backend new-key` refuses while a key file exists or the variable is set.
- **Daily package (D-104):**
  - **Settings:** `EstateSettings` gains `daily_backup` (`None` means on only in production), `daily_backup_time` (default 01:30) and `daily_backup_keep` (default 14, 1 to 60). The settings `PUT` refuses a bad time or count in words.
  - **The job:**
    - The scheduler starts a background build at that minute, guarded so two never overlap, and catches up at start when the newest daily package is over 24 h old.
    - The package uses the D-28 safety copy's format and passphrase, then the job prunes.
  - **Status:** the scheduler records each tick, so `alive()` means a tick in the last 3 minutes.
- **`GET /api/settings/backup-status`:**
  - **Rights:** the same as package export.
  - **Reply:** whether the job is on, its time, the count kept, the next run, the scheduler state, free and total bytes, and the newest package of each label. No path and no OS error text.
  - **Free space** is measured with `statvfs` on Unix (the NAS) and not measured elsewhere, marked as a shortcut. It adds `libc` for Unix, already in `Cargo.lock`, so no new package.
- **Retention (D-105):**
  - Workforce snapshots are pruned per kind, with every "before deleting …" counted as one kind.
  - Packages: `prune_daily` deletes only regular files named exactly `daily-YYYYMMDD-HHMMSS.smpkg`, oldest first, past the count kept. The owner's `.dump` files, `before-*` copies, `.part` files and the checkpoint folders in `data/backups` are never touched (unit test).
- **Unchanged:** `/api/ready` and every Construction report, print, export or handover file.

### Lead review before merging 18A

- **The daily job's guard:** the implementer cleared the "running" flag at the end of the build task. A panic in the build would have left it set, so daily packages would stop until a restart. A drop guard now clears it on every path.
- **Line endings:** cargo rewrote `Cargo.lock` as LF. It was restored to CRLF, and its only change is `libc` in the backend's dependency list.
- **Implementer stopped:** it finished with background work still listed, and its report pointed at PID 34320 as a possible leftover. That is the owner's live server, which was not touched.

### Kept as built

- A file name with an impossible date (for example `daily-20261301-…`) is never pruned or listed.
- `scheduler_alive` is true from start-up, not only after the first minute.
- **D-99 has no test of its own.** It runs only in production, and `SITEMONITOR_PRODUCTION` is never set in tests (it also gates first-time setup's HTTPS rule). It reuses a helper whose refusal is tested (`a_safety_copy_that_cannot_be_saved_refuses`), and the order was checked by review.
- The test of the checked loader covers the refusal. The "create when there are no accounts" side is covered by the pure decision test, because the process-wide key can be loaded only once.

## Result 18B and 18C

- **D-101 needed no code.** Maintenance, Residential, Financial and Access pages write directly, so offline they already fail with "No connection right now. Please try again when you have signal.", and nothing is stored. Spec 63 checks this for an Access grant (RES-171-20).
- **No queue without WebCrypto (D-102):** on a plain-HTTP address the queue's sealing now refuses instead of storing plain text. The save says "Saving without signal needs the secure (https) address. Nothing was saved; try again when you have signal." Plain entries left by an older version still read and send.
- **A refused replay is kept (D-103):**
  - **The queue:** each queued entry gains `refused` (read as empty for older entries).
  - **Replay** stops on 401 or a network failure. On 403 it drops the entry with "“…” wasn't sent: you no longer have access." On any other answer (400, 404, 409, 422, 5xx) it keeps the entry with the server's words and never retries it on its own.
  - **The counts:** the offline banner and the replay loop count waiting entries only.
  - **The list:** a "N couldn't be sent" line (staff, who are the only ones who queue) opens "Couldn't send", which lists each entry with its time and the server's words, with Try again and Discard.
- **Sign-out (D-102):**
  - When the device holds entries not yet sent (anyone's, since the final audit), the Sign out buttons ask "N changes saved on this device haven't been sent. Signing out deletes them. Sign out anyway?", with "Stay signed in" or "Sign out and delete".
  - A sign-out clears the whole queue with the private files.
  - A session ended elsewhere doesn't clear it; the same-user rule still guards it.
- **Settings → Backup DB, "Daily database package":**
  - **Shown:** on or off, the time and count, the newest package of each kind with its time and size, free space where measured, the scheduler, and the next run.
  - **Controls:** on/off, time and keep, saved through the settings `PUT`. The save also refreshes the General tab's copy, so a later General save can't write the old values back.
  - **A hint** says the package is useless without the key file, which must be kept elsewhere.
- **The administrators' banner:** fetched once when the app loads. It shows only while the daily job is on and the newest daily package is over 48 h old (or there is none), or free space is under 15 %, with "Open Settings". With the job off nothing renders, so development and e2e layouts are unchanged.
- **Untouched:** no new route (spec 36's list is unchanged), no server change, and no Golden Gate-specific CSS was needed.

### Lead review before merging 18B and 18C

- **Who asks for the backup status:** the pages' check was `BackupWorkforce` and not zone-limited. The server also requires `ManageSettings`, and `BackupWorkforce` can be granted on its own through Access, so such a person's app would have asked on every load and got a 403. The pages now use the server's exact rule.
- **A refused entry that can't be marked:** marking re-seals the entry. On a plain-HTTP address an old plain entry can't be sealed again, so it would have stayed "waiting" and been replayed on every pass. It is now dropped with the server's words, as before Phase 18.

### Kept as built

- **Spec 63 refuses the replay with a Playwright route** (409 or 500 with words), not a real server conflict, so the test doesn't depend on seed data. The same route counts the tries, which proves the refused entry is sent once. The 403 path is covered by the unit test only.
- **The plain-HTTP refusal can't run in e2e,** because `localhost` counts as secure. It is covered by the unit test `saving_without_webcrypto_says_why`.

## Result 18D

New spec `64-backup-drills.spec.ts`, three tests, on the isolated e2e database:
- **The drill for the new modules (HOST-504-08, HOST-333-05):**
  - It makes a Financial project with a purchase, links a Construction work item to the project, and links a Residential replacement request to the purchase.
  - It exports the encrypted package (no record text readable in the file) and runs Clear data, which empties Financial.
  - It restores, and the same projects, requests and both links come back.
- **Same-user replay (HOST-136-05):**
  - Jun saves a change offline, and an administrator ends Jun's session by deactivating and reactivating the account.
  - Back online, the app lands on sign-in with the entry still on the device.
  - Ana signs in on the same browser: nothing is sent and the work item is unchanged.
  - Jun signs in again: the entry is sent and the change arrives.
- **Health (HOST-350-02, RES-171-25):**
  - With the daily job turned on and no daily package, `/api/ready` stays 200.
  - The backup status says the job is on, the scheduler is alive and there is no daily package, with no path in the reply.
  - A Site Monitor gets 403. The settings are put back afterwards.
  - A stopped scheduler can't be staged in e2e; `alive()` is covered by review.

### Lead review of 18D

- **A race in the replay test:** going back online, the app meets the ended session (401) and reloads itself to sign-in. That reload could abort the test's own `page.reload()`, which failed the first focused run. The test now accepts that abort and only then checks the sign-in page. No app change was needed.

## Final audit (advisor) and what it changed

- **Sign-out counted only the signer's entries but deleted everyone's.** On a shared device, Ana's Sign out would have deleted Jun's unsent change without asking. `request_sign_out` now counts every entry on the device, which is what `clear()` deletes, and spec 64's replay test checks that Ana is asked and that "Stay signed in" keeps Jun's change.
- **`package.rs` read in full:**
  - Pruning lists regular files only (`symlink_metadata`, so no directory or symlink), rebuilds each exact name from its parsed time, and keeps the newest.
  - `.part` files fail the suffix check.
  - Names are written and read in UTC, so the 24 h catch-up and the 48 h banner aren't shifted.
- **The Unix free-space code had never been compiled here** (every check ran on Windows). It was compiled alone for `x86_64-unknown-linux-gnu`, the NAS image's target, with the same `libc` 0.2.191, and it compiles. Clippy notes three casts that are redundant on 64-bit Linux, and CI runs no clippy. The Linux target was removed again afterwards.
- **Sign-out's new wait widened a gap (found by the full suite, spec 60).** `sign_out` cleared the queue after the logout request, so the app had longer to poll with an ended session, and spec 60 caught a 401 from `/api/notifications`. The queue is now cleared before the logout request, which keeps Phase 17's gap. The queue is deleted either way, even if the logout request fails.
- **D-100 and the owner's own workflow:**
  - The live installation's key file exists at the default `data/keys/personnel.key` (existence checked, never read), so the next restart into Phase 18 code passes the check.
  - The NAS sets `SITEMONITOR_DATA_KEY` in Compose, so it is not affected.
  - The README and the deployment guide still said the key is "created on first start", and the README said a restore makes no safety copy. Both were brought up to date: the key refusal, `new-key`, the restore copy, the daily package, its disk use, and the offline rules.

## Verification

### Tests

| Check | Result |
|---|---|
| 18A worktree, `cargo test -p backend` with the test database, three runs (`db18a-1` to `-3`) | 269 of 269 each time, no deadlock; the new DB tests (checked loader, snapshots per kind) ran |
| Main tree after merging 18A: `cargo check` with `--tests`, the wasm check, `route_inventory.py --check` | Compile with no warnings; the inventory matches the code |
| Focused e2e after 18A (`run-p18a-focused-1.log`): specs 14, 32, 35 and 42 | 18 of 18 passed (both backup and restore specs, first-time setup, and the role matrix with the new route) |

| 18B and 18C worktree and main tree after the merge: `cargo test -p shared -p frontend` | frontend 103 and shared 127 passed, including the three new frontend tests |
| Focused e2e after 18B and 18C (`run-p18bc-focused-1.log`): specs 04, 14, 36, 41 and 63 | 38 of 38 passed |
| Focused e2e, 18D run 1 (`run-p18d-focused-1.log`): specs 06, 32 and 64 | 6 passed, 1 failed (spec 64's replay test: the reload race above), 1 not run (serial) |
| Focused e2e, 18D run 2 (`run-p18d-focused-2.log`): spec 64 after the fix | 3 of 3 passed |
| Full e2e suite, run 1 (`run-p18-full-1.log`), before the final audit's two frontend fixes | 483 passed, 4 failed, 12 not run, in 1.8 h against Phase 17's 1.0 h. Spec 36 (a design switch took 101 ms against 100) and spec 47 (two lists at p95 322 and 344 ms against 300) missed timing budgets. Spec 05's OfficeAdmin sweep hit its 40-minute limit at about 481 of its 532 controls, and its later roles didn't run. Spec 60 saw a 401 from the notifications poll after sign-out (see below). The likely cause is a slow machine. Seen: the run took 1.8 h against 1.0 h, and the laptop's battery stood at 2 to 3 % on the charger and was not charging. Spec 05 printed no findings for the controls it reached, and Phase 18 added no control to the pages it sweeps. |
| After the two audit fixes: `cargo test -p shared -p frontend` | frontend 103 and shared 127 passed |
| Rerun on the final code (`run-p18-full-2-failed-and-fixed.log`): specs 05, 36, 47, 60, 63 and 64 | 32 passed. Specs 36, 47 and 60 now pass; 63 and 64 pass with the sign-out changes. Spec 05's OfficeAdmin sweep again hit its 40-minute limit, at about 486 of 532 controls, with no findings; the battery was still at 3 % and not charging. |
| The other specs that sign out (`run-p18-signout-1.log`): 06, 35 and 39 | 19 of 19 passed |
| Spec 05's SiteMonitor sweep alone (`run-p18-sweep-sitemonitor-1.log`), which hadn't run behind the OfficeAdmin timeout | Passed: 154 controls clicked, no findings |

**Not verified in Phase 18: spec 05's OfficeAdmin control sweep to the end.** It reached about 481 and then 486 of its 532 controls with no finding, and Phase 18 added no control to the pages it sweeps. It should be run once more (`-g "for OfficeAdmin"`) when the laptop is charging normally. It is not counted as passed.

All e2e runs used the isolated `sitemonitor_e2e` database on port 8738, never the live installation.

### Register

Written by `register_18.py`, which refuses to write unless every test it cites exists in the code, and run only after those tests passed. Each row keeps its existing citations, loses its `new:P18-…` placeholders, and ends "(Phase 18, 2026-12-08; report)". Forty-two rows changed; HOST-136-07, HOST-326-01 and HOST-333-04 were verified before and are unchanged.

| Status | Rows |
|---|---|
| Fixed (3) | HOST-333-02 and AUTH-016-12 (the key, D-100); HOST-416-08 (retention per kind, D-105) |
| Done (19) | HOST-105-07, HOST-136-04, HOST-136-05, HOST-136-08, HOST-333-05, HOST-333-06, HOST-333-08, HOST-350-02, HOST-504-08, AUTH-080-10, AUTH-080-16, RES-171-18, RES-171-19, RES-171-20, RES-171-21, RES-171-25, RES-179-05, BMP-473-01; HOST-504-10 (staff writes only, D-101) |
| Done by decision D-101 (3) | HOST-136-06, HOST-444-08, BMP-473-07 (Maintenance, Residential and Financial writes never queue) |
| Done: replaced (8) | RES-018-06 and BMP-452-05 (the offline banner); BMP-295-05, BMP-348-03, BMP-589-04, BMP-790-02 and BMP-790-03 (the administrators' backup banner); BMP-383-18 (Settings → Backup DB, D-106) |
| Partly done (7) | HOST-416-09 (Encoder and legacy pages still need a connection); HOST-416-12 (no version check, O-42); RES-171-16 (managed devices are policy); RES-171-17 (no record version); RES-171-23 (the off-machine copy is the owner's NAS job); RES-171-24 (RTO not measured, O-13); BMP-473-02 (no test loads a page offline) |
| Deferred (2) | RES-141-10 (device policy); BMP-348-01 (per-project export, O-23) |

- `parity_check.py`: 1377 rows, no errors. The section matrix was refreshed (`--rollup`), and the self-test passed.
- **Totals:** Done 593, Pending 286, Implemented-verified 250, Partly done 132, Fixed 102, Preserved 9, Deferred 4, see <ID> 1. Against Phase 17: Pending down 33, as the plan counted; Implemented-verified down 8, because rows verified before now name what Phase 18 added.

## Rollback and compatibility

- **Restoring a dump on another PC now needs the key file too.** Without it, and with accounts in the database, the server refuses to start (D-100) instead of making a new key. Copy the key kept with the dump into `data/keys/`.
- **No migration.** The new settings fields have defaults, so a Phase 17 settings row reads unchanged. Phase 17 code ignores the fields.
- **Rolling back the code:** packages in `data/backups/daily-*` stay where they are, and Phase 17 code never prunes them.
- **Code before Phase 18:** the Phase 17 checkpoint.
- **Code after Phase 18:** `data/backups/close-phase18-20261208-0612/` (code only, no database dump)

## Open questions for the owner

- **O-42:** should offline-queued workforce writes carry a version that the server checks? Today they are last write wins, with same-user replay.
- **Disk use of the daily package (with O-14 and O-33):**
  - Each package holds the whole database and every upload, and 14 are kept by default.
  - On this PC the uploads folder is empty, so a package is about the size of the database records. On the NAS it grows with the photos, to about 14 times the uploads' size.
  - The job doesn't skip when the disk is low, and the database may share that disk.
  - The default stays at 14 until the owner decides.
- **O-13** (RPO and RTO), **O-14** (retention), **O-32** (HTTPS or plain HTTP on the LAN; plain HTTP now means no offline saving) and **O-33** (how long safety copies are kept) bind D-102, D-104 and D-105.

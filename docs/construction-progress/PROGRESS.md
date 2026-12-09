# Construction Progress: progress log

One resumable log for Phases 25–31. The governing documents are [POST_AUDIT_DIRECTIVE.md](POST_AUDIT_DIRECTIVE.md), which overrides the original proposal where they conflict, and the [audit](audit/).

## Status

**Phase 25 / B0: checkpoint prepared, waiting for owner approval.**
- Nothing is committed, rotated or backed up yet.
- No source code has changed.

## Phase 25 / B0: verified state (2026-12-09)

| Check | Result |
|---|---|
| Branch / HEAD | `feature/user-accounts` at `790c80b` (phases 00–01). Remote `origin` is a **public** GitHub repository. |
| Working tree | 156 tracked files modified (+10,822 / −2,102 lines); 185 untracked files, 4.5 MB; largest is `docs/merge/unified-integration/reports/PARITY_REGISTER.md` (593 KB, text) |
| Hygiene (`python scripts/git_hygiene.py`) | 498 files checked; **0 unknown findings**; 17 known findings in 10 files (below). Nothing from `data/`, keys, dumps, uploads or `.env` is staged or untracked-visible (`.gitignore` covers them). |
| Untracked content | Phases 02–24 source, migrations 022–035, e2e specs, `docs/construction-progress/` (proposal, audit, references), `.claude/settings.json` (model routing only, no secrets), `.github/workflows/e2e.yml`, `AGENTS.md`, scripts |
| Tracked by mistake (O-44) | `bash.exe.stackdump`, `e2e/bash.exe.stackdump`: remove from the index in the checkpoint (`git rm --cached`), keep them ignored |
| Live database | Latest migration `m20261226_000035_infractions`; 0 projects, 0 phases, 4 accounts. Read-only baseline in `data/baselines/phase25-20261209/` (`projects.csv`, `access.csv`, `SHA256SUMS`; git-ignored). |
| Legacy progress parity | 0 capital projects live. Stored progress vs legacy formula: 0 mismatches. The B1 backfill cannot change a live percentage; parity is still tested on `sitemonitor_e2e`. |

### Credential exposure (O-47); the value is never displayed

- **Where it is.** The local development database password is the default URL in:
  - `backend/src/main.rs:54`;
  - the setup text in `README.md` (3 places);
  - `.env.example`;
  - `scripts/scratch-windows.ps1`.
- **Exposure.** It is present in 4 files on `HEAD`, `origin/main` and `origin/feature/user-accounts`, introduced by 3 commits. The repository is public, so **treat it as disclosed**.
- **Live use.** The live PC server has no `.env` and the start script sets no `DATABASE_URL`, so the live database uses this default password (fingerprint match only).
- **Mitigation already in place.** PostgreSQL on 54329 listens on `127.0.0.1` and `::1` only.
- **NAS.** Unaffected: it uses its own required `POSTGRES_PASSWORD` from the deployment `.env` (`docker-compose.yml:10,36`).
- **CI.** The workflow passwords belong to disposable CI databases and are fine.
- **Remediation (needs approval):**
  1. Rotate the role's password on the local cluster.
  2. Put `DATABASE_URL` in a git-ignored `.env`, which `dotenvy` loads at startup (`backend/src/main.rs:73,82`).
  3. Restart the live server.
  4. Replace the literal in the 4 files with a placeholder, so that development requires `.env`.
  5. Update `KNOWN` in `scripts/git_hygiene.py`.
- **History.** It is not rewritten (standing rule). Once the password is rotated, the value in history is useless.
- **Before any remote push:** the rotation must be done and this assessment confirmed.

### Carried-forward known issues (not fixed in B0)

- Spec 60 test 4 fails: a notifications request after sign-out.
- Gate 3 parity rows are pending.
- NAS restore drill (O-52).
- Real-data reconciliation (O-26).
- CI commit (O-53): this checkpoint provides it locally.
- Job-order self-approval.
- No HTTP rate limiter.

### Regression baseline

- **Recorded on 2026-12-09 (before this phase):**
  - backend 303, shared 132 and frontend 107 tests passed;
  - IDM full e2e: every spec passes except spec 60 test 4;
  - specs 11/13/24/36/45/49: 61 tests passed after the sidebar fix.
- **Planned after the checkpoint commit:**
  - `cargo test` for shared, backend (DB tests on `sitemonitor_e2e`) and frontend;
  - the hygiene check.
  - The full e2e suite is not repeated: no code changes between the recorded run and the commit, except the credential placeholder, which is covered by the unit run and one focused e2e smoke run.

### Proposed checkpoint (needs approval)

1. Fresh `pg_dump` of the live database to `data/backups/phase25-checkpoint/` with SHA256SUMS. This only reads the live database.
2. Restore rehearsal into a temporary database (`sitemonitor_restore_check`): compare table row counts, then drop it.
3. Credential remediation (above), including a short restart of the live server.
4. Local commit on `feature/user-accounts`: everything except the files ignored by hygiene; `git rm --cached` the two stackdumps; hygiene check passes first. Tag `checkpoint/phase-24`. **No push.**
5. Baseline test run (above). Record the results here.

## Decisions D1–D9

These are the POST_AUDIT_DIRECTIVE recommendations. **Status: awaiting owner confirmation.**

## Next action

Owner approves D1–D9 and checkpoint steps 1–5. Then execute B0, record the results, and start Phase 26 / B1.

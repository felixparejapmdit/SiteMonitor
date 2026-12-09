# Rollback

## Principles

Before each phase capture git status, branch/commit, working-tree diff, database and media backup, migration version and restore test. Preserve uncommitted work; no reset --hard, force push or destructive cleanup. Use feature flags for new workspaces where compatible; disable affected module on failure. Stop writes, snapshot failed state, restore matched application/database/media versions in isolated environment, reconcile post-checkpoint writes before cutover. Prefer forward corrective migrations; never run destructive down migration on live data. Document owner, trigger, recovery commands verified against actual deployment, RPO/RTO and evidence. Production rollback requires owner authorization.

## Targets (D-125, proposed, awaiting owner confirmation, O-52)

- **RPO: 24 hours.**
  - The daily encrypted package (01:30, newest 14 kept) is the floor.
  - Every risky action (Clear data, Load sample data, a restore) first saves a safety copy in production.
  - Imports are dry runs until committed.
- **RTO: 2 hours** to a working installation from the newest package or dump.
- **Neither target has been measured on the NAS.** The restore drill in [OPERATOR_GUIDE.md](../../OPERATOR_GUIDE.md) section 3 records the real time.

## Who and when

- **Owner of the decision:** the estate owner, or the person the owner names. A production rollback needs their go-ahead.
- **Operator:** the Office Admin, with whoever looks after the NAS. They prepare, run and record the rollback.
- **Triggers:**
  - a release that fails `/api/ready` or the post-deploy checks (DEPLOYMENT_GUIDE.md, "Deployment checks");
  - data lost, exposed or wrong after a release or an import;
  - a defect that blocks the daily work of a workspace, with no safe workaround.

## Recovery commands

All commands are in [DEPLOYMENT_GUIDE.md](../../DEPLOYMENT_GUIDE.md); they are not repeated here.

| Situation | What to do | What it doesn't do |
|---|---|---|
| A new release misbehaves, schema unchanged | `deploy-to-nas.py --rollback` (DEPLOYMENT_GUIDE.md, "Update and rollback") restores the previous image | It doesn't revert the database. Check migration compatibility first. |
| One workspace misbehaves | Switch **Access → Modules → Workspaces** off, or revoke that workspace's access; records are kept | It doesn't fix the cause |
| Records damaged, application fine | Restore the newest good package (**Settings → Restore DB**, its passphrase); a safety copy is taken first | It doesn't bring back sign-in rights for restored accounts, which are reviewed first |
| Database or volume lost | Full restore: an empty database, `pg_restore` of the dump, then `data/`, then the matching `.env` and image (DEPLOYMENT_GUIDE.md, "Backups and restoring data") | It needs the original `SITEMONITOR_DATA_KEY`; without it personnel records can't be read |
| A bad import | Restore the safety copy or the package taken before the import | It loses writes made after the copy; reconcile them by hand |

**Matched versions.** Restore an application image, a database and a `data/` folder that belong together.
- The database's migration version is the last row of `seaql_migrations`; the image must know every migration in it.
- Migrations are additive only. A newer database with an older image works only if the older image tolerates the extra columns and tables; check before rolling back the image.

## Evidence so far

- **Package restore**, records and uploads, including Maintenance, Financial and Residential: specs 14 and 32, and Phase 18's restore tests.
- **The deployment script's rollback path:** `scripts/test_deploy_nas.py` (offline tests).
- **Each phase's checkpoint** (`data/backups/close-phaseNN-*`, git state, tracked patch, untracked files, checksums) is verified with `sha256sum -c` and `git apply --check --reverse`.
- **Not yet:**
  - a restore drill on the NAS;
  - a restore across Postgres major versions (this PC runs 17, the NAS image 16; O-50);
  - a measured RTO.

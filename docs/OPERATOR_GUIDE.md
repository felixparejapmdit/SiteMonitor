# SiteMonitor operator guide

For the person who runs SiteMonitor day to day: usually the Office Admin, with whoever looks after the NAS.

This guide doesn't repeat the other documents; it points to them:
- installing, updating and the HTTPS proxy: [DEPLOYMENT_GUIDE.md](DEPLOYMENT_GUIDE.md);
- the Maintenance workspace in detail: [maintenance/RUNBOOK.md](maintenance/RUNBOOK.md);
- what the app does: [FEATURES.md](FEATURES.md);
- before a release: [the release checklist](merge/unified-integration/RELEASE_CHECKLIST.md).

Anything marked **owner** needs the estate owner's decision or sign-off; the operator doesn't decide it alone.

## 1. The first day

1. **Install** with the deployment guide.
2. **Create the first administrator** on the setup screen, with the one-time code from `data/setup-code.txt` on the server (DEPLOYMENT_GUIDE.md, "First-time setup"). A fresh installation has no accounts and no data.
3. **Make the other accounts** in **People**. Give each person the role that fits:
   - Office Admin;
   - Office Staff;
   - Site Monitor;
   - Maytungkulin;
   - VIP Client (the owner).
4. **Check each person's permissions** in **Access**. Every Maintenance, Residential and Financial permission is off by default.
5. **Workspaces:** switch on **Access → Modules → Workspaces** only when Maintenance, Residential or Financial work starts. While it's off, everyone sees the Construction app as before.
6. **Take a first backup** (section 3) before anyone enters real data.

## 2. Daily checks (five minutes)

- **The backup banner.** Administrators see a banner when there is no daily package yet, the newest is over 48 hours old, or the data volume has under 15 % free. Act on it the same day.
- **The off-site copy.** The NAS copies `data/backups/` and the `.env` somewhere else (Hyper Backup or a DSM task). This is the owner's NAS job (D-104); check that it ran.
- **Alerts & reports** (Maintenance) and the Residential alerts. Sweeps run every five minutes, and the reports come out at 06:00, 18:00, Monday 07:00 and the 1st of the month at 08:00.
- **Quiet Days.** With workspaces on, each home page warns about clashes in the workspace in view only (O-55). Check the **Schedule** in each workspace you can see.

## 3. Backup, restore and the restore drill

- **What is saved automatically:**
  - **The daily package:** an encrypted copy of the whole installation, records and uploads, every day at 01:30 (container time). The newest 14 are kept in `data/backups/`.
  - **Safety copies:** in production, Clear data, Load sample data and a restore first save a package.
  - **Workforce snapshots:** nightly and before each import or restore, the newest 14 of each kind.
- **Saving by hand:** **Settings → Backup DB → Download encrypted package**, with a passphrase. Keep the passphrase apart from the file, and never send either through GitHub.
- **Disaster recovery** needs three things kept together: a `pg_dump` of the database, the NAS `.env` (with `SITEMONITOR_DATA_KEY`), and `data/` (uploads and keys). The commands are in DEPLOYMENT_GUIDE.md, "Backups and restoring data".
- **The restore drill.** Once a month, and before any upgrade:
  1. Restore the newest package into a separate scratch installation, never the live one. Use its own project name, port and storage (DEPLOYMENT_GUIDE.md).
  2. Sign in, and open a restored photo, a personnel record, a Financial project and a Residential work order.
  3. Write down the date, how long it took and what you checked. That time is the real recovery time (RTO) to compare with the plan.
- **Never** commit a dump, a package, `data/`, `.env` or keys to Git. Never run `backend reset`, `reset-sample` or the test suite against the live database.

## 4. Rollback

The full plan is [13_ROLLBACK_PLAN.md](merge/unified-integration/13_ROLLBACK_PLAN.md). In short:
- **A bad release:** `deploy-to-nas.py --rollback` brings back the previous image. It doesn't change the database.
- **Bad data:** restore the newest good package (application records and uploads), or the full dump with `.env` and `data/`.
- **Production rollback needs the owner's go-ahead** (owner).

## 5. Importing existing records

Every import is a **dry run unless `--commit` is given**. A committed import needs the file's approved SHA-256. The files themselves stay private, outside Git (D-04).

- **Workforce (Service 5):** **Workforce → Import** (merge or replace), or the preview first. `backend parity-check <file>` compares a Service 5 file with the database.
- **Residential:** `backend import-residential <file> [--commit] [--approved-sha256 <hash>]`.
- **Financial (BMP V3.3):** `backend import-financial <file> [--commit] [--approved-sha256 <hash>]`, or **Financial → Import**.
  - **Reconciliation:** the report lists, per project, the file's rows recomputed next to what the dashboard shows after the import, and says whether they agree (`reconciled`) (D-123).
  - A difference is reported, not refused (O-54). Look into every one before the cut-over. Agreement with BMP's own figures still needs the owner's numbers (O-26).

## 6. The pilot, cut-over and training

**The pilot** (owner approves the start):
1. **One zone, two weeks,** paper alongside the app. Use the Maintenance paper pilot in RUNBOOK.md section 6, and the same pattern for Residential work orders.
2. **Daily:** the checks in section 2, and the encoder's paper against the app's register.
3. **Exit checklist:**
   - every paper serial is accounted for;
   - no open defect that loses or exposes data;
   - the restore drill done once during the pilot;
   - Financial imports reconciled;
   - comments from monitors and encoders collected;
   - **the owner signs off** (owner).

**Cut-over** (owner):
1. Pick a quiet day.
2. Take a package and a full backup.
3. Make the last imports, with dry run first, and check the reconciliation.
4. Stop the paper process for that zone.
5. Watch the first week's daily checks closely. Roll back with section 4 if needed.

**Training per role.** Each person sees only what their role and permissions allow. The tests that prove it are named for reference:

| Role | Learns | Proven by |
|---|---|---|
| VIP Client (owner) | Overview, Agenda, booking a Quiet Day, the handover report, answering notes | specs 02, 42, 69 |
| Office Admin | People, Access (the review step), Settings, Backup DB, imports, the Operations overview | specs 01, 14, 41, 42 |
| Office Staff | the pages granted to them; nothing else shows | spec 42 |
| Site Monitor | Today, Report, Schedule, Equipment, Crew, their zones only | specs 03, 42, 53 |
| Maytungkulin | their own portal: the profile and the submission | specs 39, 44 |
| Encoder, verifier, technician, QA | Maintenance and Residential work: two people for every check | specs 25–33, 53–55, 66 |
| Financial editor and approver | projects, BOQ, purchases, payments, review, closeout, print | specs 56–62, 67 |

## 7. What needs the owner

- **The production deployment, the pilot's start and end, and the cut-over** (RES-190-07, RES-176-07).
- **Real data:** supplying and reconciling the Service 5 and BMP backups (O-26).
- **The open questions in the decision log,** in particular:
  - the development database password in Git history (O-47);
  - Postgres 16 or 17 on the NAS (O-50);
  - the container's time zone (O-51);
  - the recovery targets (O-52);
  - committing the merge so that CI runs (O-53).
- **Client metrics** wait for O-05.

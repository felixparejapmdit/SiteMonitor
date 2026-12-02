# Maintenance Workspace: Readiness Runbook

For the office administrator and whoever installs updates. It covers turning the Maintenance workspace on, who gets which permission, upgrading and rolling back, backups, a paper pilot, and the decisions still open for the owner. The NAS steps themselves are in [DEPLOYMENT_GUIDE.md](../DEPLOYMENT_GUIDE.md); nothing here deploys anything on its own.

## 1. What the Maintenance workspace adds

| Page (Maintenance workspace) | What it does | Paper form |
|---|---|---|
| Monitor assignments | Who monitors which zone or sub-zone, from which date; gaps and overlaps by day | |
| Paper forms | Plan inspections, issue numbered forms, track every form until it is encoded; zone consolidation per period | SM-F01, F03 |
| Inspections | Encode returned checklists exactly as written; review by someone else | SM-F01 |
| Concerns | One registry with Construction issues; slips, triage, history, optional send to the owner's queue | SM-F02 |
| Work orders | Who was assigned, who actually worked, independent verification | SM-F04, F05, F06 |
| Equipment care | Pools, elevators, UPS, gensets, water purification: profiles, approved limits, readings, service, preventive plans | SM-F08, F09, F10, F11 |
| Emergency response | Night incidents tied to Overnight Duty; morning turnover | SM-F07, F12 |
| Alerts & reports | What needs attention now; 06:00, 18:00, weekly and monthly snapshots, approved by a second office person, with CSV export | |

The owner's portal is unchanged. Construction pages, reports and scheduled jobs (00:00, 07:00, 07:30, 17:00) are unchanged.

## 2. Turning it on

1. Back up first (section 5).
2. **Access > Modules**: switch the Workspaces module on. While it is off, everyone sees the app exactly as before.
3. **Access**: grant maintenance permissions person by person. Every maintenance permission is off by default for every role and can never be given to the owner.
4. Ask each person to sign out and back in. Their sidebar shows only the pages they may use.

Everyone has "Maintenance workspace" access by default. Revoking it for one person closes every maintenance page and endpoint to them, whatever else they were granted.

### Suggested grants

| Person | Permissions |
|---|---|
| Office administrator (maintenance) | View maintenance, Assign monitors, Manage checklists, Issue forms, Encode inspections, Manage concerns, Assign work, Preventive plans, Record readings, Manage incidents |
| Encoder | View maintenance, Encode inspections, Log work, Record readings |
| Zone monitor (Site Monitor) | View maintenance, Review inspections, Verify work. Sees only their zones. |
| Duty officer | View maintenance, Manage incidents |
| Verifier | View maintenance, Verify work. Must not be the person who did or led the work. |

Two people are needed for the checks to mean anything: nobody reviews their own encoding, the person who completes work can't record its verification, and the writer of a turnover can't acknowledge it.

## 3. Upgrading an installation

1. Announce a short maintenance window.
2. Take both backups in section 5 and keep them with the date.
3. Install the new build (on the NAS: the deployment wizard in DEPLOYMENT_GUIDE.md, only with approval).
4. Start it. These additive migrations run once, in order: `000011` workspaces, `000012` maintenance foundation, `000013` inspections and concerns, `000014` work orders, `000015` preventive and assets, `000016` incidents, `000017` alerts and snapshots, `000018` maintenance fixes.
5. Check: sign in as the office, open Construction pages (unchanged), switch the module on in a test window if it was off, open each maintenance page once.

Packages exported by older builds (`000009` and later) restore into this one.

## 4. Rolling back

An older build refuses to start on a database migrated by a newer one, so rolling back the program alone is not enough. Either:

- **Preferred:** restore the database dump taken in step 3.2, then start the older build; or
- **Per migration:** stop the app, run that migration's `down()` statements in reverse order (newest first), delete its row from `seaql_migrations`, start the older build. `000016`'s `down()` turns incident-origin concerns back into paper-origin ones before it restores the older check. `000018`'s `down()` deletes report revisions after the first before it restores the one-report-per-period key.

`down()` removes the maintenance records created after the upgrade. Export a package first if they matter.

Rehearsed on 2026-12-02, and again after `000018` was added, on a scratch copy of the 28 November data (174 people, 13,686 workforce records): up to `000018`, every `down()` back to `000011` in one transaction, and up again. After the rollback every table matched the restored copy exactly, row counts and content checksums alike. None of the personnel data was readable without the key at any step. The scratch database was dropped afterwards.

## 5. Backups

| What | How | Where to keep it |
|---|---|---|
| Encrypted package (records and uploads) | **Settings > Backup DB > Download encrypted package**, with a passphrase | Off the server, with the passphrase stored separately |
| Database dump | `pg_dump --format=custom` (see DEPLOYMENT_GUIDE.md, "Backups and restoring data") | Off the server, with the encryption key (`SITEMONITOR_DATA_KEY`) |

Never commit a dump, a package or personnel data to Git. Restore drills use a scratch database, never the live one.

## 6. Paper pilot (suggested)

1. One zone, two weeks, one zone monitor, one encoder.
2. Publish the SM-F01 checklist after the owner's representative approves its lines.
3. Daily: issue forms in the morning, return and encode in the afternoon, review the next morning.
4. Watch the Alerts & reports page each morning; take the weekly snapshot on Monday.
5. At the end: compare the paper register with the app's register (every serial accounted for), and collect the monitors' comments on the form wording.

## 7. Decisions still open for the owner

| Decision | Current setting |
|---|---|
| Overnight coverage before 21:00 (18:00 to 21:00) | Incidents in that window are recorded and flagged "outside rostered hours" |
| Night end time | 06:00 |
| Acknowledgment targets | P1 5 min, P2 30 min, P3 1 day, P4 3 days (stored in the estate settings) |
| SM-F01 checklist lines | Seeded as a draft; publish after approval |
| Pool, elevator and utility limits | None built in. A named qualified operator approves each set |
| Who may send a concern to the owner's queue | People with both Manage concerns and Publish decisions |

## 8. Known limits

- Alerts are shown on the Alerts & reports page and refresh live; critical ones also show as a banner on every page for maintenance staff, in either workspace. They are not sent to phones or the role-wide notification centre (that would show them to Construction-only staff).
- Snapshots are estate-wide and shown to the office only, not to zone-limited monitors.
- Reports missed while the server was off are taken late, with a note: today's, and the previous scheduled one of each kind. After a longer outage, take the older ones by hand on Alerts & reports ("Take now" for a missed day).
- The app records emergencies; it never sends rescue instructions and is not the alarm. Use DECT, security and emergency services.
- When a dialog opened on top of another one closes, keyboard focus doesn't return to the one underneath, so Escape needs a click first.
- The NAS deployment of this branch has not been done; it needs the owner's approval.

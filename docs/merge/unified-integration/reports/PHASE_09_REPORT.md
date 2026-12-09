# Phase 09 report: Residential schema and importer

**Date:** 2026-12-06 (Asia/Singapore). **Status:** implementation delivered and tested on the synthetic fixture (Results below). The real source file `full_2026-12-04_297.json` is not on this machine (D-04), so no real import or reconciliation has been run. Decisions D-63 to D-67 await owner confirmation. Changes are in the working tree; nothing is committed.
The user's instruction "after the phase 08, proceed to phase 09 to phase 12" authorizes this phase.
No production restart, deployment, production migration or live import was performed.

## Result

- **Schema.** The additive migration `m20261221_000030_residential` creates 20 `res_*` tables:
  - import and review: `res_import_batches`, `res_raw_records`, `res_review_items`, and `res_audit_events`, which is append-only (a trigger refuses UPDATE and DELETE);
  - places and people: `res_zones`, `res_rooms`, `res_room_aliases`, `res_people`;
  - catalogs: `res_activity_types`, `res_task_presets`;
  - equipment, work and access: `res_equipment`, `res_work_orders`, `res_work_order_rooms`, `res_work_order_tasks`, `res_access_requests`, `res_reminders`;
  - plans and replacements: `res_planned_tasks`, `res_planned_task_rooms`, `res_replacement_requests`, `res_replacement_followups`.
  - Every link that resolves is a foreign key. An unresolved link is NULL plus a review item, never a dangling value.
  - `down()` drops only these tables and the trigger function.
- **Zones (D-63, O-04).** `res_zones` is a separate registry with an optional `spatial_area_id`, unlinked by default.
  - A zone id that orders, plans or equipment reference but `zones` doesn't list becomes a historical placeholder (`historical = true`) with an `UnmappedZone` review item.
  - Nothing is reassigned.
- **Sealing (D-64, O-08).** Personal and free text is sealed with the personnel key: 21 `*_sealed` columns (room labels and aliases, names, notes, the raw archive).
  - `vault::RES_SEALED` lists them.
  - `backend verify-key` opens every one.
  - `backend audit-data` counts any value that isn't sealed (`residential_sealed_plain`).
- **Rosters (D-65, O-09).** `res_people` holds technicians and guards as one table with a `kind`. `worker_id` is unlinked and has no foreign key, because Clear data and restore empty `workers`.
- **Importer (D-66).** `backend import-residential <file> [--commit] [--approved-sha256 <hex>]`, in `services/residential_import.rs`.
  - **Checks first:**
    - the file's SHA-256 must equal the registered hash (`SOURCE_REGISTER.md`) or the explicitly approved one;
    - `_meta.version` must be 2;
    - the command never creates a personnel key (`vault::load_existing`).
  - **One transaction.** A dry run is the default and rolls back. `--commit` also writes the batch and one `import` audit event.
  - **Raw archive.** Every record's exact JSON text is archived byte for byte, so null vs absent, key order and unknown keys survive. Unknown top-level keys are archived and reported, never dropped.
  - **Dates.** Date-only values are read as Asia/Manila. A timestamp without an offset is Manila local time, and an unparseable one is NULL plus a `BadTimestamp` item. Raw strings are kept. Shortcut: a fixed +08:00 offset, because Manila has no DST.
  - **Idempotent.** Typed rows are upserted by source id. A second commit of the same file inserts and updates nothing.
  - **Report.** Counts per collection, status and zone, field coverage (present / null / absent / unknown keys), and review items by rule. The baseline counts are printed beside the actual ones as a reconciliation; they are never asserted.
  - **Review rules:** UnmappedZone, UnmappedRoom, UnresolvedAsset, UnresolvedActivity, OrphanTask, IncompleteTaskUnderCompleted, NameMatch, MissingSupervisor, StaleReminder, DefectNote, UnknownKey, UnknownCollection, BadTimestamp, Duplicate.
  - **Never** closes a plan, marks anything verified, or invents parts, readings or assignments. An order completed in the source is `historical_completed`.
- **Registry and packages.**
  - The 20 tables are in `tables::ALL` as `Estate` before `job_order_requests`, so packages, Clear data and restore include them.
  - `RESTORABLE_OLDER` gains `m20261220_000029_general_maintenance`, so packages from migration 29 still restore.
- **No pages, API or permissions in Phase 09 (D-67).** Phase 10 adds them.

## Deviations from the spec

- Imported `status` values are stored as written, without a CHECK, because they are the source's values. The register's "status with CHECK" rows are recorded as such.
- `equipment_action` and `equipment_action_custom` stay on `res_work_order_tasks`. Asset events (`res_asset_events`) are Phase 12.

## Affected files

| File | Change |
|---|---|
| `backend/src/migrations/m20261221_000030_residential.rs` | New: the 20 tables, indexes, CHECKs and the append-only trigger |
| `backend/src/services/residential_import.rs` | New: the importer and its tests |
| `backend/tests/fixtures/residential_synthetic.json` | New: synthetic fixture, one case per review rule; no real names or rooms |
| `backend/src/migrations/mod.rs`, `backend/src/services/mod.rs` | Register the migration and the module |
| `backend/src/tables.rs` | The 20 tables in the registry |
| `backend/src/services/package.rs` | `RESTORABLE_OLDER` gains migration 29 |
| `backend/src/services/vault.rs` | `RES_SEALED`; `verify` and `plain_counts` cover it |
| `backend/src/main.rs` | The `import-residential` command |
| `Cargo.toml` | `serde_json` gains the `raw_value` feature |

## Verification

All run on 2026-12-07 against `sitemonitor_e2e` (never the live database), with the e2e key.

- **Unit tests (no DB):**
  - hash refusal and approved override;
  - only version 2, checked before anything else is read;
  - dates and timestamps with and without an offset, and a bad value;
  - coverage counts for present, null, absent and unknown keys;
  - raw record text survives byte for byte;
  - every table in the migration SQL is listed for `down()` and in the registry.
- **DB tests:**
  - `a_dry_run_writes_nothing`: every `res_*` row count unchanged;
  - `a_commit_is_exact_and_a_second_commit_changes_nothing`:
    - exact typed counts;
    - every raw record opens to the fixture's exact text;
    - unknown keys kept and listed;
    - every review rule raised;
    - the historical zone placeholder;
    - `historical_completed`;
    - no synthetic name in plain text;
    - the audit trail refuses DELETE;
    - a second commit inserts, updates and raises nothing;
  - `a_refused_file_leaves_no_batch_behind`;
  - `registry_matches_the_database` and `every_earlier_schema_since_usernames_still_restores` pass with the 20 new tables.
- **Totals:** backend 149, shared 51, frontend 36, all passing, with 0 skipped and 0 warnings.
- **End to end:** Phase 09 has no pages. Every e2e reset now runs the importer on the fixture (Phase 10 sample data). The focused run passed 64 of 64; see `PHASE_10_REPORT.md`.
- **Register:** the 175 Phase 09 rows cite these tests. Rows whose acceptance needs the real file read "Partly done … the real file awaits D-04". `parity_check.py` reports 0 errors.
- **Not covered:**
  - a dry run of the real file (D-04);
  - `down()` on a database holding data;
  - a restore drill with migration 30 on a copy of live data. It is planned once, after Phase 12, for every new migration.

## Rollback and compatibility

- **Code checkpoint after Phases 09 and 10:** `data/backups/close-phase0910-20261207-0026/` (git state, tracked patch and untracked files; SHA256SUMS verified). The previous one is `close-fixround-0708-20261206-2300/`.
- Migration 30 is additive. An older binary ignores the `res_*` tables.
- Before a rollback, export the package and keep the pre-change code checkpoint. `down()` drops the residential tables and loses any imported data and review decisions. Prefer a forward fix on a live system.
- Packages through migration 29 still restore; the residential tables start empty.
- A residential import can be repeated: a dry run changes nothing, and a second commit of the same file changes nothing.

## Open questions for the owner

- D-04: the real file `full_2026-12-04_297.json` is needed for the real dry run and the count reconciliation (RES-007-03, -08, RES-040-05).
- D-63 to D-67 (O-04, O-08, O-09, O-12): proposed defaults, listed in `DECISION_LOG.md`.

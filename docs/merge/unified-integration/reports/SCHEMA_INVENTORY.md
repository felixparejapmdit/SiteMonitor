# Schema inventory (generated)

Read from the live database's catalog (structure only, no rows; read-only session) at commit `cf40f26`, migration `m20261212_000021_job_order_requests`: **58 tables, 606 columns**. Enum-parsed columns come from `backend/src/convert.rs` (`dec(&m.column)`) and the entity `table_name`s.

## Columns parsed into Rust enums by `convert::dec` (panics on an unknown value)

| Table | Column | CHECK in the database |
|---|---|---|
| `assets` | `health` | **none** |
| `assets` | `impact_level` | **none** |
| `assets` | `mobility` | **none** |
| `decision_alerts` | `category` | **none** |
| `decision_alerts` | `status` | **none** |
| `decision_alerts` | `urgency` | **none** |
| `estate_agenda_items` | `event_type` | **none** |
| `estate_agenda_items` | `intrusion_level` | **none** |
| `notifications` | `audience` | **none** |
| `notifications` | `kind` | **none** |
| `photo_call_outs` | `status` | **none** |
| `spatial_areas` | `zone_class` | **none** |
| `timeline_event_records` | `delay_category` | **none** |
| `users` | `role` | yes: `CHECK ((role = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text])))` |
| `work_items` | `status` | **none** |
| `work_items` | `stream` | **none** |

15 of 16 enum-parsed columns have no CHECK: one unexpected value in any of them (from an import, a restore or a merge) makes every read that converts the row panic. Phase 02 adds the missing CHECKs (D-08).

## Workspace-limited CHECKs

- `decision_alerts`: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- `domain_reviews`: `CHECK ((decided_domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- `estate_agenda_items`: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- `notifications`: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- `users`: `CHECK ((last_workspace = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- `work_items`: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`

## Tables

| Table | Columns | Primary key | Foreign keys | Unique | CHECKs | Indexes |
|---|---:|---|---:|---:|---:|---:|
| `access_audit` | 5 | (id) | 2 | 0 | 0 | 2 |
| `asset_transfer_logs` | 6 | (id) | 4 | 0 | 0 | 1 |
| `assets` | 10 | (id) | 2 | 0 | 0 | 2 |
| `base_map_versions` | 6 | (id) | 0 | 0 | 0 | 2 |
| `decision_alerts` | 18 | (id) | 3 | 0 | 2 | 3 |
| `domain_changes` | 8 | (id) | 0 | 0 | 0 | 2 |
| `domain_reviews` | 9 | (table_name, record_id) | 0 | 0 | 2 | 1 |
| `equipment_reservations` | 3 | (id) | 2 | 1 | 0 | 2 |
| `estate_agenda_items` | 11 | (id) | 2 | 0 | 2 | 3 |
| `estate_settings` | 2 | (id) | 0 | 0 | 1 | 1 |
| `executive_handover_reports` | 10 | (id) | 1 | 1 | 0 | 2 |
| `installation_setup` | 3 | (id) | 0 | 0 | 1 | 1 |
| `job_order_requests` | 8 | (id) | 0 | 0 | 0 | 2 |
| `maint_alerts` | 20 | (id) | 0 | 1 | 2 | 3 |
| `maint_asset_profiles` | 13 | (asset_id) | 0 | 0 | 1 | 1 |
| `maint_concern_details` | 26 | (issue_id) | 1 | 0 | 2 | 3 |
| `maint_concern_events` | 7 | (id) | 1 | 0 | 0 | 2 |
| `maint_consolidations` | 16 | (id) | 0 | 0 | 1 | 2 |
| `maint_form_events` | 6 | (id) | 1 | 0 | 0 | 2 |
| `maint_forms` | 16 | (id) | 2 | 1 | 1 | 4 |
| `maint_incident_events` | 7 | (id) | 1 | 0 | 0 | 2 |
| `maint_incident_responders` | 2 | (incident_id, worker_id) | 1 | 0 | 0 | 1 |
| `maint_incidents` | 31 | (id) | 1 | 1 | 2 | 4 |
| `maint_inspection_answers` | 10 | (inspection_id, item_key) | 2 | 0 | 2 | 2 |
| `maint_inspections` | 23 | (id) | 4 | 1 | 3 | 2 |
| `maint_monitor_assignments` | 12 | (id) | 0 | 0 | 2 | 3 |
| `maint_occurrences` | 11 | (id) | 2 | 1 | 1 | 3 |
| `maint_pm_occurrences` | 14 | (id) | 1 | 1 | 1 | 3 |
| `maint_pm_plans` | 14 | (id) | 0 | 0 | 2 | 1 |
| `maint_reading_limits` | 10 | (id) | 0 | 1 | 2 | 2 |
| `maint_readings` | 14 | (id) | 1 | 0 | 0 | 2 |
| `maint_report_snapshots` | 13 | (id) | 0 | 1 | 1 | 2 |
| `maint_schedules` | 12 | (id) | 0 | 0 | 4 | 1 |
| `maint_serials` | 2 | (scope) | 0 | 0 | 0 | 1 |
| `maint_service_records` | 12 | (id) | 0 | 0 | 1 | 2 |
| `maint_templates` | 11 | (id) | 0 | 1 | 2 | 2 |
| `maint_turnovers` | 16 | (id) | 0 | 0 | 0 | 2 |
| `maint_verifications` | 10 | (id) | 1 | 0 | 0 | 1 |
| `maint_work_assignees` | 2 | (work_order_id, worker_id) | 1 | 0 | 0 | 1 |
| `maint_work_events` | 7 | (id) | 1 | 0 | 0 | 2 |
| `maint_work_logs` | 9 | (id) | 1 | 0 | 1 | 3 |
| `maint_work_materials` | 8 | (id) | 1 | 0 | 1 | 1 |
| `maint_work_order_issues` | 2 | (work_order_id, issue_id) | 2 | 0 | 0 | 2 |
| `maint_work_orders` | 27 | (id) | 0 | 1 | 2 | 4 |
| `manpower_ledger_entries` | 8 | (id) | 3 | 0 | 1 | 2 |
| `notifications` | 12 | (id) | 1 | 1 | 1 | 4 |
| `photo_call_outs` | 9 | (id) | 1 | 0 | 2 | 1 |
| `project_phases` | 8 | (id) | 1 | 0 | 1 | 2 |
| `seaql_migrations` | 2 | (version) | 0 | 0 | 0 | 1 |
| `sessions` | 7 | (id) | 1 | 1 | 0 | 3 |
| `site_photos` | 8 | (id) | 3 | 0 | 0 | 2 |
| `spatial_areas` | 7 | (id) | 2 | 0 | 0 | 2 |
| `timeline_event_records` | 8 | (id) | 1 | 0 | 1 | 2 |
| `users` | 13 | (id) | 0 | 1 | 2 | 3 |
| `work_items` | 19 | (id) | 1 | 0 | 3 | 3 |
| `workers` | 14 | (id) | 0 | 0 | 0 | 2 |
| `workforce_records` | 4 | (collection, id) | 0 | 0 | 0 | 1 |
| `workforce_snapshots` | 5 | (id) | 0 | 0 | 0 | 1 |

## Columns and constraints per table

### `access_audit`

`id` uuid, `at` timestamp with time zone, `actor_id` uuid (null), `target_id` uuid (null), `summary` text

- foreign key: `FOREIGN KEY (actor_id) REFERENCES users(id) ON DELETE SET NULL`
- foreign key: `FOREIGN KEY (target_id) REFERENCES users(id) ON DELETE SET NULL`
- primary key: `PRIMARY KEY (id)`

### `asset_transfer_logs`

`id` uuid, `asset_id` uuid, `from_area_id` uuid (null), `to_area_id` uuid, `moved_by` uuid, `timestamp` timestamp with time zone

- foreign key: `FOREIGN KEY (asset_id) REFERENCES assets(id) ON DELETE CASCADE`
- foreign key: `FOREIGN KEY (from_area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (moved_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (to_area_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`

### `assets`

`id` uuid, `name` text, `mobility` text, `current_area_id` uuid, `parent_asset_id` uuid (null), `health` text, `active_issue_report` text (null), `impact_level` text, `repair_eta` timestamp with time zone (null), `is_retired` boolean

- foreign key: `FOREIGN KEY (current_area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (parent_asset_id) REFERENCES assets(id)`
- primary key: `PRIMARY KEY (id)`

### `base_map_versions`

`id` uuid, `version_name` text, `orthographic_image_url` text, `is_active` boolean, `created_at` timestamp with time zone, `tiles` jsonb (null)

- primary key: `PRIMARY KEY (id)`

### `decision_alerts`

`id` uuid, `work_item_id` uuid (null), `area_id` uuid, `urgency` text, `category` text, `title` text, `issue_description` text, `mitigation_action_taken` text, `option_a_label` text (null), `option_b_label` text (null), `status` text, `created_at` timestamp with time zone, `resolved_at` timestamp with time zone (null), `photo_url` text (null), `reported_by` uuid (null), `office_note` text (null), `domain` text (null), `origin` text (null)

- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((origin = ANY (ARRAY['Photo'::text, 'Paper'::text, 'Incident'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (reported_by) REFERENCES users(id) ON DELETE SET NULL`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `domain_changes`

`id` uuid, `table_name` text, `record_id` uuid, `from_domain` text (null), `to_domain` text, `reason` text, `changed_by` uuid (null), `changed_at` timestamp with time zone

- primary key: `PRIMARY KEY (id)`

### `domain_reviews`

`table_name` text, `record_id` uuid, `title` text, `reason` text, `status` text, `decided_domain` text (null), `decided_by` uuid (null), `decided_at` timestamp with time zone (null), `created_at` timestamp with time zone

- check: `CHECK ((decided_domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Pending'::text, 'Decided'::text])))`
- primary key: `PRIMARY KEY (table_name, record_id)`

### `equipment_reservations`

`id` uuid, `asset_id` uuid, `agenda_item_id` uuid

- foreign key: `FOREIGN KEY (agenda_item_id) REFERENCES estate_agenda_items(id) ON DELETE CASCADE`
- foreign key: `FOREIGN KEY (asset_id) REFERENCES assets(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (asset_id, agenda_item_id)`

### `estate_agenda_items`

`id` uuid, `area_id` uuid (null), `work_item_id` uuid (null), `title` text, `description` text, `event_type` text, `intrusion_level` text, `start_time` timestamp with time zone, `end_time` timestamp with time zone, `is_flagged_conflict` boolean, `domain` text (null)

- check: `CHECK ((end_time >= start_time))`
- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `estate_settings`

`id` integer, `data` jsonb

- check: `CHECK ((id = 1))`
- primary key: `PRIMARY KEY (id)`

### `executive_handover_reports`

`id` uuid, `work_item_id` uuid, `before_photo_url` text, `after_photo_url` text, `original_deadline` timestamp with time zone, `actual_completion_date` timestamp with time zone, `total_delay_days` integer, `delay_audit_summary` jsonb, `handed_over_assets` jsonb, `client_signed_off` boolean

- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (work_item_id)`

### `installation_setup`

`id` smallint, `completed_at` timestamp with time zone, `first_admin_id` uuid (null)

- check: `CHECK ((id = 1))`
- primary key: `PRIMARY KEY (id)`

### `job_order_requests`

`id` uuid, `batch` jsonb, `requested_by` uuid, `requested_by_name` text, `requested_at` timestamp with time zone, `status` text, `decided_by_name` text (null), `decided_at` timestamp with time zone (null)

- primary key: `PRIMARY KEY (id)`

### `maint_alerts`

`id` uuid, `rule` text, `record_id` uuid, `dedupe_key` text, `priority` text, `title` text, `body` text, `area_id` uuid (null), `link` text, `first_seen_at` timestamp with time zone, `last_seen_at` timestamp with time zone, `escalation_level` integer, `escalated_at` timestamp with time zone (null), `acknowledged_by` uuid (null), `acknowledged_at` timestamp with time zone (null), `snoozed_until` timestamp with time zone (null), `snooze_reason` text, `resolved_at` timestamp with time zone (null), `version` integer, `snoozed_by` uuid (null)

- check: `CHECK (((snoozed_until IS NULL) OR (snooze_reason <> ''::text)))`
- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (dedupe_key)`

### `maint_asset_profiles`

`asset_id` uuid, `kind` text, `indoor` boolean, `model` text, `serial_no` text, `contractor` text, `certificate_no` text, `certificate_expiry` date (null), `next_service_due` date (null), `out_of_service` boolean, `out_of_service_reason` text, `notes` text, `version` integer

- check: `CHECK ((kind = ANY (ARRAY['Pool'::text, 'Elevator'::text, 'Ups'::text, 'Genset'::text, 'WaterPurification'::text, 'Other'::text])))`
- primary key: `PRIMARY KEY (asset_id)`

### `maint_concern_details`

`issue_id` uuid, `priority` text, `category` text, `location_detail` text, `asset_id` uuid (null), `reporter_worker_id` uuid (null), `reporter_name` text, `discovered_at` timestamp with time zone (null), `immediate_action` text, `notified` text, `notified_at` timestamp with time zone (null), `f02_serial` text, `source_inspection_id` uuid (null), `received_at` timestamp with time zone (null), `encoded_by` uuid (null), `encoded_at` timestamp with time zone, `status` text, `owner_worker_id` uuid (null), `owner_department` text, `target_date` date (null), `closed_at` timestamp with time zone (null), `version` integer, `related_f01_serial` text, `reviewer_name` text, `disposition` text, `disposition_reason` text

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Open'::text, 'Assigned'::text, 'InProgress'::text, 'AwaitingMaterials'::text, 'Mitigated'::text, 'AwaitingVerification'::text, 'Closed'::text, 'Cancelled'::text])))`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (issue_id)`

### `maint_concern_events`

`id` uuid, `issue_id` uuid, `kind` text, `detail` jsonb, `reason` text, `actor` uuid (null), `at` timestamp with time zone

- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_consolidations`

`id` uuid, `area_id` uuid, `period_from` date, `period_to` date, `zone_monitor_name` text, `zone_monitor_worker_id` uuid (null), `expected` integer, `received` integer, `missing` integer, `forms` jsonb, `defect_refs` jsonb, `unresolved_risks` text, `endorsement` text, `submitted_at` timestamp with time zone, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- check: `CHECK ((period_to >= period_from))`
- primary key: `PRIMARY KEY (id)`

### `maint_form_events`

`id` uuid, `form_id` uuid, `kind` text, `reason` text, `actor` uuid (null), `at` timestamp with time zone

- foreign key: `FOREIGN KEY (form_id) REFERENCES maint_forms(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_forms`

`id` uuid, `serial` text, `form_code` text, `template_id` uuid, `occurrence_id` uuid (null), `area_id` uuid, `assignee_worker_id` uuid (null), `due_on` date (null), `status` text, `issued_at` timestamp with time zone, `issued_by` uuid (null), `returned_at` timestamp with time zone (null), `received_by` text, `reason` text, `print_count` integer, `last_printed_at` timestamp with time zone (null)

- check: `CHECK ((status = ANY (ARRAY['Issued'::text, 'Returned'::text, 'Encoded'::text, 'Void'::text, 'Missing'::text])))`
- foreign key: `FOREIGN KEY (occurrence_id) REFERENCES maint_occurrences(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (serial)`

### `maint_incident_events`

`id` uuid, `incident_id` uuid, `kind` text, `detail` jsonb, `note` text, `actor` uuid (null), `at` timestamp with time zone

- foreign key: `FOREIGN KEY (incident_id) REFERENCES maint_incidents(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_incident_responders`

`incident_id` uuid, `worker_id` uuid

- foreign key: `FOREIGN KEY (incident_id) REFERENCES maint_incidents(id)`
- primary key: `PRIMARY KEY (incident_id, worker_id)`

### `maint_incidents`

`id` uuid, `number` text, `occurred_at` timestamp with time zone, `area_id` uuid, `location_detail` text, `category` text, `description` text, `priority` text, `reporter_name` text, `reporter_worker_id` uuid (null), `form_serial` text, `duty_date` date, `on_duty` jsonb, `outside_duty_hours` boolean, `duty_officer_worker_id` uuid (null), `duty_officer_name` text, `dispatched_at` timestamp with time zone (null), `acknowledged_at` timestamp with time zone (null), `arrived_at` timestamp with time zone (null), `mitigated_at` timestamp with time zone (null), `closed_at` timestamp with time zone (null), `external_contact` text, `external_at` timestamp with time zone (null), `actions` text, `mitigation` text, `handover_notes` text, `status` text, `issue_id` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone, `version` integer

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Open'::text, 'Responding'::text, 'Mitigated'::text, 'Closed'::text])))`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (number)`

### `maint_inspection_answers`

`inspection_id` uuid, `item_key` text, `result` text, `reason` text, `observation` text, `location_detail` text, `asset_id` uuid (null), `f02_ref` text, `issue_id` uuid (null), `new_priority` text (null)

- check: `CHECK ((new_priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((result = ANY (ARRAY['Ok'::text, 'Defect'::text, 'NotApplicable'::text, 'NotInspected'::text])))`
- foreign key: `FOREIGN KEY (inspection_id) REFERENCES maint_inspections(id)`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (inspection_id, item_key)`

### `maint_inspections`

`id` uuid, `form_id` uuid, `occurrence_id` uuid (null), `area_id` uuid, `template_id` uuid, `revision` integer, `supersedes` uuid (null), `status` text, `inspector_worker_id` uuid (null), `inspector_name` text, `reviewer_name` text, `started_at` timestamp with time zone (null), `ended_at` timestamp with time zone (null), `received_at` timestamp with time zone (null), `late` boolean, `encoded_by` uuid (null), `encoded_at` timestamp with time zone, `submitted_at` timestamp with time zone (null), `reviewed_by` uuid (null), `reviewed_at` timestamp with time zone (null), `correction_reason` text, `version` integer, `encoders` jsonb

- check: `CHECK (((ended_at IS NULL) OR (started_at IS NULL) OR (ended_at >= started_at)))`
- check: `CHECK ((revision > 0))`
- check: `CHECK ((status = ANY (ARRAY['Draft'::text, 'Submitted'::text, 'ReturnedForCorrection'::text, 'Accepted'::text])))`
- foreign key: `FOREIGN KEY (form_id) REFERENCES maint_forms(id)`
- foreign key: `FOREIGN KEY (occurrence_id) REFERENCES maint_occurrences(id)`
- foreign key: `FOREIGN KEY (supersedes) REFERENCES maint_inspections(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (form_id, revision)`

### `maint_monitor_assignments`

`id` uuid, `worker_id` uuid, `area_id` uuid, `role` text, `effective_from` date, `effective_to` date (null), `coverage` text, `notes` text, `ended_reason` text, `approved_by` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone

- check: `CHECK (((effective_to IS NULL) OR (effective_to >= effective_from)))`
- check: `CHECK ((role = ANY (ARRAY['ZoneMonitor'::text, 'SubZoneMonitor'::text, 'BackupMonitor'::text])))`
- primary key: `PRIMARY KEY (id)`

### `maint_occurrences`

`id` uuid, `schedule_id` uuid, `occurrence_key` text, `area_id` uuid, `template_id` uuid, `due_on` date, `due_time` text, `assignee_worker_id` uuid (null), `status` text, `reason` text, `created_at` timestamp with time zone

- check: `CHECK ((status = ANY (ARRAY['Scheduled'::text, 'Issued'::text, 'Returned'::text, 'Encoded'::text, 'Missing'::text, 'Excepted'::text])))`
- foreign key: `FOREIGN KEY (schedule_id) REFERENCES maint_schedules(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (occurrence_key)`

### `maint_pm_occurrences`

`id` uuid, `plan_id` uuid, `occurrence_key` text, `due_on` date, `window_end` date, `status` text, `quiet_day_conflict` boolean, `done_at` timestamp with time zone (null), `done_by_worker_id` uuid (null), `notes` text, `recorded_by` uuid (null), `tasks` text, `exceptions` text, `verified_by_name` text

- check: `CHECK ((status = ANY (ARRAY['Due'::text, 'Done'::text, 'Missed'::text, 'Deferred'::text])))`
- foreign key: `FOREIGN KEY (plan_id) REFERENCES maint_pm_plans(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (occurrence_key)`

### `maint_pm_plans`

`id` uuid, `title` text, `area_id` uuid, `asset_id` uuid (null), `every_days` integer, `window_days` integer, `qualified_role` text, `instructions` text, `disruptive` boolean, `starts_on` date, `ended_on` date (null), `approved_by` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone

- check: `CHECK ((every_days > 0))`
- check: `CHECK ((window_days >= 0))`
- primary key: `PRIMARY KEY (id)`

### `maint_reading_limits`

`id` uuid, `asset_id` uuid, `parameter` text, `unit` text, `min` double precision (null), `max` double precision (null), `version` integer, `approved_by_name` text, `approved_at` timestamp with time zone, `recorded_by` uuid (null)

- check: `CHECK (((min IS NULL) OR (max IS NULL) OR (min <= max)))`
- check: `CHECK ((version > 0))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (asset_id, parameter, version)`

### `maint_readings`

`id` uuid, `asset_id` uuid, `taken_at` timestamp with time zone, `operator_name` text, `operator_worker_id` uuid (null), `form_serial` text, `values` jsonb, `observations` text, `chemical_additions` text, `retest_of` uuid (null), `out_of_limit` jsonb, `limits_version` integer, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- foreign key: `FOREIGN KEY (retest_of) REFERENCES maint_readings(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_report_snapshots`

`id` uuid, `kind` text, `period_key` text, `period_start` date, `taken_at` timestamp with time zone, `stats` jsonb, `taken_by` uuid (null), `revision` integer, `revision_reason` text, `period_end` date (null), `confidentiality` text, `approved_by` uuid (null), `approved_at` timestamp with time zone (null)

- check: `CHECK ((kind = ANY (ARRAY['Morning'::text, 'Evening'::text, 'Weekly'::text, 'Monthly'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (kind, period_key, revision)`

### `maint_schedules`

`id` uuid, `template_slug` text, `area_id` uuid, `frequency` text, `weekday` smallint (null), `due_time` text, `assignee_worker_id` uuid (null), `starts_on` date, `ended_on` date (null), `notes` text, `created_by` uuid (null), `created_at` timestamp with time zone

- check: `CHECK (((ended_on IS NULL) OR (ended_on >= starts_on)))`
- check: `CHECK (((frequency = 'Daily'::text) OR (weekday IS NOT NULL)))`
- check: `CHECK ((frequency = ANY (ARRAY['Daily'::text, 'Weekly'::text])))`
- check: `CHECK (((weekday IS NULL) OR ((weekday >= 0) AND (weekday <= 6))))`
- primary key: `PRIMARY KEY (id)`

### `maint_serials`

`scope` text, `last` bigint

- primary key: `PRIMARY KEY (scope)`

### `maint_service_records`

`id` uuid, `asset_id` uuid, `kind` text, `on_date` date, `provider` text, `description` text, `certificate_no` text, `certificate_expiry` date (null), `next_service_due` date (null), `authorized_by_name` text, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- check: `CHECK ((kind = ANY (ARRAY['Service'::text, 'Inspection'::text, 'Breakdown'::text, 'ReturnToService'::text, 'Certificate'::text])))`
- primary key: `PRIMARY KEY (id)`

### `maint_templates`

`id` uuid, `slug` text, `form_code` text, `name` text, `version` integer, `status` text, `items` jsonb, `created_at` timestamp with time zone, `created_by` uuid (null), `published_at` timestamp with time zone (null), `published_by` uuid (null)

- check: `CHECK ((status = ANY (ARRAY['Draft'::text, 'Published'::text, 'Retired'::text])))`
- check: `CHECK ((version > 0))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (slug, version)`

### `maint_turnovers`

`id` uuid, `duty_date` date, `outgoing_name` text, `outgoing_worker_id` uuid (null), `incoming_name` text, `incoming_worker_id` uuid (null), `unresolved` text, `restricted_areas` text, `pending_actions` text, `responsible` text, `open_incidents` jsonb, `created_by` uuid (null), `created_at` timestamp with time zone, `acknowledged_by` uuid (null), `acknowledged_at` timestamp with time zone (null), `version` integer

- primary key: `PRIMARY KEY (id)`

### `maint_verifications`

`id` uuid, `work_order_id` uuid, `verifier_worker_id` uuid, `criteria` text, `tests` text, `passed` boolean, `remaining_defects` text, `follow_up` text, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_work_assignees`

`work_order_id` uuid, `worker_id` uuid

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (work_order_id, worker_id)`

### `maint_work_events`

`id` uuid, `work_order_id` uuid, `kind` text, `detail` jsonb, `reason` text, `actor` uuid (null), `at` timestamp with time zone

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_work_logs`

`id` uuid, `work_order_id` uuid, `worker_id` uuid, `task` text, `started_at` timestamp with time zone, `ended_at` timestamp with time zone, `notes` text, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- check: `CHECK ((ended_at >= started_at))`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_work_materials`

`id` uuid, `work_order_id` uuid, `item` text, `quantity` double precision, `unit` text, `batch` text, `recorded_by` uuid (null), `recorded_at` timestamp with time zone

- check: `CHECK ((quantity > (0)::double precision))`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`

### `maint_work_order_issues`

`work_order_id` uuid, `issue_id` uuid

- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (work_order_id, issue_id)`

### `maint_work_orders`

`id` uuid, `wo_number` text, `title` text, `scope` text, `priority` text, `status` text, `status_reason` text, `area_id` uuid, `asset_id` uuid (null), `work_item_id` uuid (null), `lead_worker_id` uuid (null), `supervisor_name` text, `contractor` text, `safety_notes` text, `materials_estimate` text, `target_date` date (null), `warranty_until` date (null), `created_by` uuid (null), `created_at` timestamp with time zone, `completed_at` timestamp with time zone (null), `completed_by` uuid (null), `closed_at` timestamp with time zone (null), `cancel_reason` text, `cancel_approved_by` uuid (null), `reopen_count` integer, `version` integer, `completion_results` text

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['AwaitingAssessment'::text, 'Assigned'::text, 'InProgress'::text, 'AwaitingMaterials'::text, 'AwaitingApproval'::text, 'AwaitingContractor'::text, 'Mitigated'::text, 'AwaitingVerification'::text, 'FailedVerification'::text, 'Closed'::text, 'Cancelled'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (wo_number)`

### `manpower_ledger_entries`

`id` uuid, `work_item_id` uuid, `source_work_item_id` uuid (null), `headcount_delta` integer, `resulting_headcount` integer, `reason` text, `logged_by` uuid, `timestamp` timestamp with time zone

- check: `CHECK ((resulting_headcount >= 0))`
- foreign key: `FOREIGN KEY (logged_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (source_work_item_id) REFERENCES work_items(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `notifications`

`id` uuid, `audience` text, `kind` text, `work_item_id` uuid (null), `title` text, `body` text, `lines` jsonb, `visible_from` timestamp with time zone, `created_at` timestamp with time zone, `dismissed` boolean, `dedupe_key` text (null), `domain` text (null)

- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (dedupe_key)`

### `photo_call_outs`

`id` uuid, `photo_id` uuid, `x_percent` real, `y_percent` real, `client_comment` text, `staff_reply` text (null), `status` text, `created_at` timestamp with time zone, `resolved_at` timestamp with time zone (null)

- check: `CHECK (((x_percent >= (0)::double precision) AND (x_percent <= (100)::double precision)))`
- check: `CHECK (((y_percent >= (0)::double precision) AND (y_percent <= (100)::double precision)))`
- foreign key: `FOREIGN KEY (photo_id) REFERENCES site_photos(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `project_phases`

`id` uuid, `work_item_id` uuid, `phase_name` text, `order_index` integer, `weight_percentage` integer, `is_completed` boolean, `completed_at` timestamp with time zone (null), `proof_photo_url` text (null)

- check: `CHECK (((weight_percentage >= 0) AND (weight_percentage <= 100)))`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `seaql_migrations`

`version` character varying, `applied_at` bigint

- primary key: `PRIMARY KEY (version)`

### `sessions`

`id` uuid, `user_id` uuid, `token_hash` text, `created_at` timestamp with time zone, `last_seen_at` timestamp with time zone, `expires_at` timestamp with time zone, `user_agent` text

- foreign key: `FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (token_hash)`

### `site_photos`

`id` uuid, `work_item_id` uuid, `area_id` uuid, `image_url` text, `caption` text, `uploaded_by` uuid, `uploaded_at` timestamp with time zone, `client_acknowledged` boolean

- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (uploaded_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `spatial_areas`

`id` uuid, `base_map_id` uuid, `parent_id` uuid (null), `name` text, `zone_class` text, `polygon_points` jsonb, `is_archived` boolean

- foreign key: `FOREIGN KEY (base_map_id) REFERENCES base_map_versions(id)`
- foreign key: `FOREIGN KEY (parent_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`

### `timeline_event_records`

`id` uuid, `work_item_id` uuid, `title` text, `description` text, `is_milestone` boolean, `delay_category` text, `days_delayed` integer, `timestamp` timestamp with time zone

- check: `CHECK ((days_delayed >= 0))`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `users`

`id` uuid, `name` text, `role` text, `phone` text, `username` text, `assigned_area_ids` jsonb, `is_active` boolean, `password_hash` text (null), `must_change_password` boolean, `permission_overrides` jsonb, `last_sign_in_at` timestamp with time zone (null), `last_workspace` text (null), `appearance` jsonb

- check: `CHECK ((last_workspace = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((role = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (username)`

### `work_items`

`id` uuid, `area_id` uuid, `stream` text, `title` text, `description` text, `status` text, `calculated_progress` integer, `original_deadline` timestamp with time zone, `current_target_deadline` timestamp with time zone, `group_leader_name` text, `group_leader_phone` text, `site_qc_officer_name` text, `site_qc_officer_phone` text, `admin_coordinator_name` text, `admin_coordinator_phone` text, `active_worker_count` integer, `before_photo_url` text (null), `after_photo_url` text (null), `domain` text (null)

- check: `CHECK ((active_worker_count >= 0))`
- check: `CHECK (((calculated_progress >= 0) AND (calculated_progress <= 100)))`
- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`

### `workers`

`id` uuid, `a_number` text, `name` text, `phone` text, `trade` text, `department` text, `area` text, `project_group` text, `group_role` text, `daily_status` text, `archived` boolean, `profile` jsonb, `updated_at` timestamp with time zone, `profile_schema_version` smallint

- primary key: `PRIMARY KEY (id)`

### `workforce_records`

`collection` text, `id` text, `data` jsonb, `updated_at` timestamp with time zone

- primary key: `PRIMARY KEY (collection, id)`

### `workforce_snapshots`

`id` uuid, `taken_at` timestamp with time zone, `reason` text, `workers` integer, `data` jsonb

- primary key: `PRIMARY KEY (id)`


# Schema inventory (generated)

Read by `scripts/schema_inventory.py` from the catalog of a scratch database the code migrated (structure only, no rows; read-only session) at commit `790c80b`, migration `m20261218_000027_maint_indexes`: **60 tables, 628 columns**. This is the schema the code builds; a running installation has it once it restarts on this code. Enum-stored columns come from `backend/src/enum_checks.rs` (`columns()`, the list the CHECKs are built from).

## Columns stored as Rust enum names (`convert::try_dec`: a list skips a row with an unknown value, a single read answers 500)

| Table | Column | CHECK in the database |
|---|---|---|
| `assets` | `health` | yes: `CHECK ((health = ANY (ARRAY['Operational'::text, 'NeedsMaintenance'::text, 'BrokenDown'::text])))` |
| `assets` | `impact_level` | yes: `CHECK ((impact_level = ANY (ARRAY['NoImpact'::text, 'MinorDelay'::text, 'FullWorkStoppage'::text])))` |
| `assets` | `mobility` | yes: `CHECK ((mobility = ANY (ARRAY['MobileMachinery'::text, 'FixedInfrastructure'::text, 'ModularComponent'::text])))` |
| `decision_alerts` | `category` | yes: `CHECK ((category = ANY (ARRAY['MaterialDelay'::text, 'DesignDecision'::text, 'ScheduleChange'::text, 'EquipmentBreakdown'::text, 'RoutineUpdate'::text])))` |
| `decision_alerts` | `status` | yes: `CHECK ((status = ANY (ARRAY['DraftInAdminQueue'::text, 'PublishedPendingClient'::text, 'ApprovedOptionA'::text, 'ApprovedOptionB'::text, 'AcknowledgedReceipt'::text, 'OnHold'::text, 'NeedsDetails'::text, 'OfficeApproved'::text, 'OfficeDeclined'::text])))` |
| `decision_alerts` | `urgency` | yes: `CHECK ((urgency = ANY (ARRAY['Standard'::text, 'High'::text, 'Urgent'::text])))` |
| `estate_agenda_items` | `event_type` | yes: `CHECK ((event_type = ANY (ARRAY['TargetDeadline'::text, 'IntrusiveMaintenance'::text, 'RoutineMaintenance'::text, 'VipSpecialOccasion'::text])))` |
| `estate_agenda_items` | `intrusion_level` | yes: `CHECK ((intrusion_level = ANY (ARRAY['Silent'::text, 'VisualDisturbance'::text, 'NoiseHeavy'::text, 'UtilityCut'::text])))` |
| `job_order_requests` | `status` | yes: `CHECK ((status = ANY (ARRAY['Pending'::text, 'Approved'::text, 'Rejected'::text])))` |
| `notifications` | `audience` | yes: `CHECK ((audience = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text, 'OfficeStaff'::text, 'Maytungkulin'::text])))` |
| `notifications` | `kind` | yes: `CHECK ((kind = ANY (ARRAY['MorningRosterPrompt'::text, 'DeadlineWarning'::text, 'AnticipationCard'::text, 'DailyDigest'::text, 'General'::text])))` |
| `photo_call_outs` | `status` | yes: `CHECK ((status = ANY (ARRAY['Open'::text, 'InReview'::text, 'Resolved'::text])))` |
| `spatial_areas` | `zone_class` | yes: `CHECK ((zone_class = ANY (ARRAY['MajorResidential'::text, 'MinorResidential'::text, 'MultiPurposeFacility'::text, 'Recreational'::text, 'UtilityInfrastructure'::text, 'ContractorOperations'::text])))` |
| `timeline_event_records` | `delay_category` | yes: `CHECK ((delay_category = ANY (ARRAY['None'::text, 'Weather'::text, 'EquipmentFailure'::text, 'MaterialShortage'::text, 'ClientDecision'::text, 'SiteInstability'::text])))` |
| `users` | `role` | yes: `CHECK ((role = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text, 'OfficeStaff'::text, 'Maytungkulin'::text])))` |
| `work_items` | `status` | yes: `CHECK ((status = ANY (ARRAY['Planning'::text, 'InProgress'::text, 'Halted'::text, 'PendingSignOff'::text, 'CompletedAndArchived'::text, 'Cancelled'::text])))` |
| `work_items` | `stream` | yes: `CHECK ((stream = ANY (ARRAY['CapitalProject'::text, 'RoutineMaintenance'::text, 'ReactiveRepair'::text])))` |

All 17 enum-stored columns have a CHECK.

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
| `assets` | 10 | (id) | 2 | 0 | 3 | 2 |
| `base_map_versions` | 6 | (id) | 0 | 0 | 0 | 2 |
| `decision_alerts` | 18 | (id) | 3 | 0 | 5 | 4 |
| `domain_changes` | 8 | (id) | 0 | 0 | 0 | 2 |
| `domain_reviews` | 9 | (table_name, record_id) | 0 | 0 | 2 | 1 |
| `equipment_reservations` | 3 | (id) | 2 | 1 | 0 | 2 |
| `estate_agenda_items` | 11 | (id) | 2 | 0 | 4 | 3 |
| `estate_settings` | 2 | (id) | 0 | 0 | 1 | 1 |
| `executive_handover_reports` | 10 | (id) | 1 | 1 | 0 | 2 |
| `idempotency_keys` | 8 | (user_id, key) | 1 | 0 | 1 | 2 |
| `installation_setup` | 3 | (id) | 0 | 0 | 1 | 1 |
| `job_order_requests` | 8 | (id) | 0 | 0 | 1 | 2 |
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
| `maint_inspections` | 23 | (id) | 4 | 1 | 3 | 5 |
| `maint_monitor_assignments` | 12 | (id) | 0 | 0 | 2 | 3 |
| `maint_occurrences` | 11 | (id) | 2 | 1 | 1 | 3 |
| `maint_pm_occurrences` | 14 | (id) | 1 | 1 | 1 | 5 |
| `maint_pm_plans` | 14 | (id) | 0 | 0 | 2 | 1 |
| `maint_reading_limits` | 10 | (id) | 0 | 1 | 2 | 2 |
| `maint_readings` | 14 | (id) | 1 | 0 | 0 | 3 |
| `maint_report_snapshots` | 13 | (id) | 0 | 1 | 1 | 2 |
| `maint_schedules` | 12 | (id) | 0 | 0 | 4 | 1 |
| `maint_serials` | 2 | (scope) | 0 | 0 | 0 | 1 |
| `maint_service_records` | 12 | (id) | 0 | 0 | 1 | 2 |
| `maint_templates` | 11 | (id) | 0 | 1 | 2 | 2 |
| `maint_turnovers` | 16 | (id) | 0 | 0 | 0 | 2 |
| `maint_verifications` | 10 | (id) | 1 | 0 | 0 | 2 |
| `maint_work_assignees` | 2 | (work_order_id, worker_id) | 1 | 0 | 0 | 1 |
| `maint_work_events` | 7 | (id) | 1 | 0 | 0 | 2 |
| `maint_work_logs` | 9 | (id) | 1 | 0 | 1 | 3 |
| `maint_work_materials` | 8 | (id) | 1 | 0 | 1 | 2 |
| `maint_work_order_issues` | 2 | (work_order_id, issue_id) | 2 | 0 | 0 | 2 |
| `maint_work_orders` | 27 | (id) | 0 | 1 | 2 | 5 |
| `manpower_ledger_entries` | 8 | (id) | 3 | 0 | 1 | 2 |
| `notifications` | 13 | (id) | 2 | 1 | 3 | 5 |
| `photo_call_outs` | 9 | (id) | 1 | 0 | 3 | 1 |
| `profile_change_requests` | 12 | (id) | 2 | 0 | 2 | 3 |
| `project_phases` | 8 | (id) | 1 | 0 | 1 | 2 |
| `seaql_migrations` | 2 | (version) | 0 | 0 | 0 | 1 |
| `sessions` | 7 | (id) | 1 | 1 | 0 | 3 |
| `site_photos` | 8 | (id) | 3 | 0 | 0 | 3 |
| `spatial_areas` | 7 | (id) | 2 | 0 | 1 | 2 |
| `timeline_event_records` | 8 | (id) | 1 | 0 | 2 | 2 |
| `users` | 14 | (id) | 0 | 1 | 2 | 4 |
| `work_items` | 19 | (id) | 1 | 0 | 5 | 3 |
| `workers` | 14 | (id) | 0 | 0 | 0 | 2 |
| `workforce_records` | 4 | (collection, id) | 0 | 0 | 0 | 1 |
| `workforce_snapshots` | 5 | (id) | 0 | 0 | 0 | 1 |

## TEXT columns without a CHECK (189)

Free text by design, or a list of values the database does not enforce: review before relying on what they hold.

- `access_audit`: `summary`
- `assets`: `name`, `active_issue_report`
- `base_map_versions`: `version_name`, `orthographic_image_url`
- `decision_alerts`: `title`, `issue_description`, `mitigation_action_taken`, `option_a_label`, `option_b_label`, `photo_url`, `office_note`
- `domain_changes`: `table_name`, `from_domain`, `to_domain`, `reason`
- `domain_reviews`: `table_name`, `title`, `reason`
- `estate_agenda_items`: `title`, `description`
- `executive_handover_reports`: `before_photo_url`, `after_photo_url`
- `idempotency_keys`: `method`, `path`, `content_type`
- `job_order_requests`: `requested_by_name`, `decided_by_name`
- `maint_alerts`: `rule`, `dedupe_key`, `title`, `body`, `link`
- `maint_asset_profiles`: `model`, `serial_no`, `contractor`, `certificate_no`, `out_of_service_reason`, `notes`
- `maint_concern_details`: `category`, `location_detail`, `reporter_name`, `immediate_action`, `notified`, `f02_serial`, `owner_department`, `related_f01_serial`, `reviewer_name`, `disposition`, `disposition_reason`
- `maint_concern_events`: `kind`, `reason`
- `maint_consolidations`: `zone_monitor_name`, `unresolved_risks`, `endorsement`
- `maint_form_events`: `kind`, `reason`
- `maint_forms`: `serial`, `form_code`, `received_by`, `reason`
- `maint_incident_events`: `kind`, `note`
- `maint_incidents`: `number`, `location_detail`, `category`, `description`, `reporter_name`, `form_serial`, `duty_officer_name`, `external_contact`, `actions`, `mitigation`, `handover_notes`
- `maint_inspection_answers`: `item_key`, `reason`, `observation`, `location_detail`, `f02_ref`
- `maint_inspections`: `inspector_name`, `reviewer_name`, `correction_reason`
- `maint_monitor_assignments`: `coverage`, `notes`, `ended_reason`
- `maint_occurrences`: `occurrence_key`, `due_time`, `reason`
- `maint_pm_occurrences`: `occurrence_key`, `notes`, `tasks`, `exceptions`, `verified_by_name`
- `maint_pm_plans`: `title`, `qualified_role`, `instructions`
- `maint_reading_limits`: `parameter`, `unit`, `approved_by_name`
- `maint_readings`: `operator_name`, `form_serial`, `observations`, `chemical_additions`
- `maint_report_snapshots`: `period_key`, `revision_reason`, `confidentiality`
- `maint_schedules`: `template_slug`, `due_time`, `notes`
- `maint_serials`: `scope`
- `maint_service_records`: `provider`, `description`, `certificate_no`, `authorized_by_name`
- `maint_templates`: `slug`, `form_code`, `name`
- `maint_turnovers`: `outgoing_name`, `incoming_name`, `unresolved`, `restricted_areas`, `pending_actions`, `responsible`
- `maint_verifications`: `criteria`, `tests`, `remaining_defects`, `follow_up`
- `maint_work_events`: `kind`, `reason`
- `maint_work_logs`: `task`, `notes`
- `maint_work_materials`: `item`, `unit`, `batch`
- `maint_work_orders`: `wo_number`, `title`, `scope`, `status_reason`, `supervisor_name`, `contractor`, `safety_notes`, `materials_estimate`, `cancel_reason`, `completion_results`
- `manpower_ledger_entries`: `reason`
- `notifications`: `title`, `body`, `dedupe_key`
- `photo_call_outs`: `client_comment`, `staff_reply`
- `profile_change_requests`: `requested_by_name`, `fields`, `reviewer_name`, `decision_note`
- `project_phases`: `phase_name`, `proof_photo_url`
- `sessions`: `token_hash`, `user_agent`
- `site_photos`: `image_url`, `caption`
- `spatial_areas`: `name`
- `timeline_event_records`: `title`, `description`
- `users`: `name`, `phone`, `username`, `password_hash`
- `work_items`: `title`, `description`, `group_leader_name`, `group_leader_phone`, `site_qc_officer_name`, `site_qc_officer_phone`, `admin_coordinator_name`, `admin_coordinator_phone`, `before_photo_url`, `after_photo_url`
- `workers`: `a_number`, `name`, `phone`, `trade`, `department`, `area`, `project_group`, `group_role`, `daily_status`
- `workforce_records`: `collection`, `id`
- `workforce_snapshots`: `reason`

## Columns and constraints per table

### `access_audit`

`id` uuid, `at` timestamp with time zone, `actor_id` uuid (null), `target_id` uuid (null), `summary` text

- foreign key: `FOREIGN KEY (actor_id) REFERENCES users(id) ON DELETE SET NULL`
- foreign key: `FOREIGN KEY (target_id) REFERENCES users(id) ON DELETE SET NULL`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX access_audit_at_idx ON public.access_audit USING btree (at DESC)`

### `asset_transfer_logs`

`id` uuid, `asset_id` uuid, `from_area_id` uuid (null), `to_area_id` uuid, `moved_by` uuid, `timestamp` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (asset_id) REFERENCES assets(id) ON DELETE CASCADE`
- foreign key: `FOREIGN KEY (from_area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (moved_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (to_area_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`

### `assets`

`id` uuid, `name` text, `mobility` text, `current_area_id` uuid, `parent_asset_id` uuid (null), `health` text, `active_issue_report` text (null), `impact_level` text, `repair_eta` timestamp with time zone (null), `is_retired` boolean default `false`

- check: `CHECK ((health = ANY (ARRAY['Operational'::text, 'NeedsMaintenance'::text, 'BrokenDown'::text])))`
- check: `CHECK ((impact_level = ANY (ARRAY['NoImpact'::text, 'MinorDelay'::text, 'FullWorkStoppage'::text])))`
- check: `CHECK ((mobility = ANY (ARRAY['MobileMachinery'::text, 'FixedInfrastructure'::text, 'ModularComponent'::text])))`
- foreign key: `FOREIGN KEY (current_area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (parent_asset_id) REFERENCES assets(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX assets_area ON public.assets USING btree (current_area_id)`

### `base_map_versions`

`id` uuid, `version_name` text, `orthographic_image_url` text, `is_active` boolean default `false`, `created_at` timestamp with time zone default `now()`, `tiles` jsonb (null)

- primary key: `PRIMARY KEY (id)`
- index: `CREATE UNIQUE INDEX base_map_one_active ON public.base_map_versions USING btree (is_active) WHERE is_active`

### `decision_alerts`

`id` uuid, `work_item_id` uuid (null), `area_id` uuid, `urgency` text, `category` text, `title` text, `issue_description` text, `mitigation_action_taken` text, `option_a_label` text (null), `option_b_label` text (null), `status` text, `created_at` timestamp with time zone default `now()`, `resolved_at` timestamp with time zone (null), `photo_url` text (null), `reported_by` uuid (null), `office_note` text (null), `domain` text (null), `origin` text (null)

- check: `CHECK ((category = ANY (ARRAY['MaterialDelay'::text, 'DesignDecision'::text, 'ScheduleChange'::text, 'EquipmentBreakdown'::text, 'RoutineUpdate'::text])))`
- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((origin = ANY (ARRAY['Photo'::text, 'Paper'::text, 'Incident'::text])))`
- check: `CHECK ((status = ANY (ARRAY['DraftInAdminQueue'::text, 'PublishedPendingClient'::text, 'ApprovedOptionA'::text, 'ApprovedOptionB'::text, 'AcknowledgedReceipt'::text, 'OnHold'::text, 'NeedsDetails'::text, 'OfficeApproved'::text, 'OfficeDeclined'::text])))`
- check: `CHECK ((urgency = ANY (ARRAY['Standard'::text, 'High'::text, 'Urgent'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (reported_by) REFERENCES users(id) ON DELETE SET NULL`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX decision_alerts_domain_idx ON public.decision_alerts USING btree (domain)`
- index: `CREATE INDEX decision_alerts_photo_url_idx ON public.decision_alerts USING btree (photo_url) WHERE (photo_url IS NOT NULL)`
- index: `CREATE INDEX decision_alerts_status ON public.decision_alerts USING btree (status)`

### `domain_changes`

`id` uuid, `table_name` text, `record_id` uuid, `from_domain` text (null), `to_domain` text, `reason` text, `changed_by` uuid (null), `changed_at` timestamp with time zone default `now()`

- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX domain_changes_record_idx ON public.domain_changes USING btree (table_name, record_id)`

### `domain_reviews`

`table_name` text, `record_id` uuid, `title` text default `''::text`, `reason` text, `status` text default `'Pending'::text`, `decided_domain` text (null), `decided_by` uuid (null), `decided_at` timestamp with time zone (null), `created_at` timestamp with time zone default `now()`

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

`id` uuid, `area_id` uuid (null), `work_item_id` uuid (null), `title` text, `description` text, `event_type` text, `intrusion_level` text, `start_time` timestamp with time zone, `end_time` timestamp with time zone, `is_flagged_conflict` boolean default `false`, `domain` text (null)

- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((end_time >= start_time))`
- check: `CHECK ((event_type = ANY (ARRAY['TargetDeadline'::text, 'IntrusiveMaintenance'::text, 'RoutineMaintenance'::text, 'VipSpecialOccasion'::text])))`
- check: `CHECK ((intrusion_level = ANY (ARRAY['Silent'::text, 'VisualDisturbance'::text, 'NoiseHeavy'::text, 'UtilityCut'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX agenda_range ON public.estate_agenda_items USING btree (start_time, end_time)`
- index: `CREATE INDEX estate_agenda_items_domain_idx ON public.estate_agenda_items USING btree (domain)`

### `estate_settings`

`id` integer, `data` jsonb

- check: `CHECK ((id = 1))`
- primary key: `PRIMARY KEY (id)`

### `executive_handover_reports`

`id` uuid, `work_item_id` uuid, `before_photo_url` text, `after_photo_url` text, `original_deadline` timestamp with time zone, `actual_completion_date` timestamp with time zone, `total_delay_days` integer default `0`, `delay_audit_summary` jsonb default `'[]'::jsonb`, `handed_over_assets` jsonb default `'[]'::jsonb`, `client_signed_off` boolean default `false`

- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (work_item_id)`

### `idempotency_keys`

`user_id` uuid, `key` text, `method` text, `path` text, `status` smallint (null), `content_type` text (null), `body` bytea (null), `created_at` timestamp with time zone default `now()`

- check: `CHECK (((length(key) >= 1) AND (length(key) <= 100)))`
- foreign key: `FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (user_id, key)`
- index: `CREATE INDEX idempotency_keys_created_idx ON public.idempotency_keys USING btree (created_at)`

### `installation_setup`

`id` smallint default `1`, `completed_at` timestamp with time zone default `now()`, `first_admin_id` uuid (null)

- check: `CHECK ((id = 1))`
- primary key: `PRIMARY KEY (id)`

### `job_order_requests`

`id` uuid, `batch` jsonb, `requested_by` uuid, `requested_by_name` text default `''::text`, `requested_at` timestamp with time zone default `now()`, `status` text default `'Pending'::text`, `decided_by_name` text (null), `decided_at` timestamp with time zone (null)

- check: `CHECK ((status = ANY (ARRAY['Pending'::text, 'Approved'::text, 'Rejected'::text])))`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX job_order_requests_status_idx ON public.job_order_requests USING btree (status, requested_at DESC)`

### `maint_alerts`

`id` uuid, `rule` text, `record_id` uuid, `dedupe_key` text, `priority` text, `title` text, `body` text default `''::text`, `area_id` uuid (null), `link` text default `''::text`, `first_seen_at` timestamp with time zone, `last_seen_at` timestamp with time zone, `escalation_level` integer default `0`, `escalated_at` timestamp with time zone (null), `acknowledged_by` uuid (null), `acknowledged_at` timestamp with time zone (null), `snoozed_until` timestamp with time zone (null), `snooze_reason` text default `''::text`, `resolved_at` timestamp with time zone (null), `version` integer default `0`, `snoozed_by` uuid (null)

- check: `CHECK (((snoozed_until IS NULL) OR (snooze_reason <> ''::text)))`
- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (dedupe_key)`
- index: `CREATE INDEX maint_alerts_live_idx ON public.maint_alerts USING btree (resolved_at, priority)`

### `maint_asset_profiles`

`asset_id` uuid, `kind` text, `indoor` boolean default `false`, `model` text default `''::text`, `serial_no` text default `''::text`, `contractor` text default `''::text`, `certificate_no` text default `''::text`, `certificate_expiry` date (null), `next_service_due` date (null), `out_of_service` boolean default `false`, `out_of_service_reason` text default `''::text`, `notes` text default `''::text`, `version` integer default `0`

- check: `CHECK ((kind = ANY (ARRAY['Pool'::text, 'Elevator'::text, 'Ups'::text, 'Genset'::text, 'WaterPurification'::text, 'Other'::text])))`
- primary key: `PRIMARY KEY (asset_id)`

### `maint_concern_details`

`issue_id` uuid, `priority` text, `category` text default `''::text`, `location_detail` text default `''::text`, `asset_id` uuid (null), `reporter_worker_id` uuid (null), `reporter_name` text default `''::text`, `discovered_at` timestamp with time zone (null), `immediate_action` text default `''::text`, `notified` text default `''::text`, `notified_at` timestamp with time zone (null), `f02_serial` text default `''::text`, `source_inspection_id` uuid (null), `received_at` timestamp with time zone (null), `encoded_by` uuid (null), `encoded_at` timestamp with time zone default `now()`, `status` text, `owner_worker_id` uuid (null), `owner_department` text default `''::text`, `target_date` date (null), `closed_at` timestamp with time zone (null), `version` integer default `0`, `related_f01_serial` text default `''::text`, `reviewer_name` text default `''::text`, `disposition` text default `''::text`, `disposition_reason` text default `''::text`

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Open'::text, 'Assigned'::text, 'InProgress'::text, 'AwaitingMaterials'::text, 'Mitigated'::text, 'AwaitingVerification'::text, 'Closed'::text, 'Cancelled'::text])))`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (issue_id)`
- index: `CREATE UNIQUE INDEX maint_concern_f02_idx ON public.maint_concern_details USING btree (f02_serial) WHERE (f02_serial <> ''::text)`
- index: `CREATE INDEX maint_concern_status_idx ON public.maint_concern_details USING btree (status, priority)`

### `maint_concern_events`

`id` uuid, `issue_id` uuid, `kind` text, `detail` jsonb default `'{}'::jsonb`, `reason` text default `''::text`, `actor` uuid (null), `at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_concern_events_issue_idx ON public.maint_concern_events USING btree (issue_id, at)`

### `maint_consolidations`

`id` uuid, `area_id` uuid, `period_from` date, `period_to` date, `zone_monitor_name` text, `zone_monitor_worker_id` uuid (null), `expected` integer default `0`, `received` integer default `0`, `missing` integer default `0`, `forms` jsonb default `'[]'::jsonb`, `defect_refs` jsonb default `'[]'::jsonb`, `unresolved_risks` text default `''::text`, `endorsement` text default `''::text`, `submitted_at` timestamp with time zone, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- check: `CHECK ((period_to >= period_from))`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_consolidations_area_idx ON public.maint_consolidations USING btree (area_id, period_from)`

### `maint_form_events`

`id` uuid, `form_id` uuid, `kind` text, `reason` text default `''::text`, `actor` uuid (null), `at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (form_id) REFERENCES maint_forms(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_form_events_form_idx ON public.maint_form_events USING btree (form_id, at)`

### `maint_forms`

`id` uuid, `serial` text, `form_code` text, `template_id` uuid, `occurrence_id` uuid (null), `area_id` uuid, `assignee_worker_id` uuid (null), `due_on` date (null), `status` text, `issued_at` timestamp with time zone, `issued_by` uuid (null), `returned_at` timestamp with time zone (null), `received_by` text default `''::text`, `reason` text default `''::text`, `print_count` integer default `1`, `last_printed_at` timestamp with time zone (null)

- check: `CHECK ((status = ANY (ARRAY['Issued'::text, 'Returned'::text, 'Encoded'::text, 'Void'::text, 'Missing'::text])))`
- foreign key: `FOREIGN KEY (occurrence_id) REFERENCES maint_occurrences(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (serial)`
- index: `CREATE UNIQUE INDEX maint_forms_live_occurrence_idx ON public.maint_forms USING btree (occurrence_id) WHERE ((occurrence_id IS NOT NULL) AND (status <> 'Void'::text))`
- index: `CREATE INDEX maint_forms_status_idx ON public.maint_forms USING btree (status, due_on)`

### `maint_incident_events`

`id` uuid, `incident_id` uuid, `kind` text, `detail` jsonb default `'{}'::jsonb`, `note` text default `''::text`, `actor` uuid (null), `at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (incident_id) REFERENCES maint_incidents(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_incident_events_idx ON public.maint_incident_events USING btree (incident_id, at)`

### `maint_incident_responders`

`incident_id` uuid, `worker_id` uuid

- foreign key: `FOREIGN KEY (incident_id) REFERENCES maint_incidents(id)`
- primary key: `PRIMARY KEY (incident_id, worker_id)`

### `maint_incidents`

`id` uuid, `number` text, `occurred_at` timestamp with time zone, `area_id` uuid, `location_detail` text default `''::text`, `category` text default `''::text`, `description` text, `priority` text, `reporter_name` text, `reporter_worker_id` uuid (null), `form_serial` text default `''::text`, `duty_date` date, `on_duty` jsonb default `'[]'::jsonb`, `outside_duty_hours` boolean default `false`, `duty_officer_worker_id` uuid (null), `duty_officer_name` text default `''::text`, `dispatched_at` timestamp with time zone (null), `acknowledged_at` timestamp with time zone (null), `arrived_at` timestamp with time zone (null), `mitigated_at` timestamp with time zone (null), `closed_at` timestamp with time zone (null), `external_contact` text default `''::text`, `external_at` timestamp with time zone (null), `actions` text default `''::text`, `mitigation` text default `''::text`, `handover_notes` text default `''::text`, `status` text, `issue_id` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone default `now()`, `version` integer default `0`

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Open'::text, 'Responding'::text, 'Mitigated'::text, 'Closed'::text])))`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (number)`
- index: `CREATE UNIQUE INDEX maint_incidents_f07_uq ON public.maint_incidents USING btree (form_serial) WHERE (form_serial <> ''::text)`
- index: `CREATE INDEX maint_incidents_night_idx ON public.maint_incidents USING btree (duty_date)`

### `maint_inspection_answers`

`inspection_id` uuid, `item_key` text, `result` text, `reason` text default `''::text`, `observation` text default `''::text`, `location_detail` text default `''::text`, `asset_id` uuid (null), `f02_ref` text default `''::text`, `issue_id` uuid (null), `new_priority` text (null)

- check: `CHECK ((new_priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((result = ANY (ARRAY['Ok'::text, 'Defect'::text, 'NotApplicable'::text, 'NotInspected'::text])))`
- foreign key: `FOREIGN KEY (inspection_id) REFERENCES maint_inspections(id)`
- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- primary key: `PRIMARY KEY (inspection_id, item_key)`
- index: `CREATE INDEX maint_answers_issue_idx ON public.maint_inspection_answers USING btree (issue_id)`

### `maint_inspections`

`id` uuid, `form_id` uuid, `occurrence_id` uuid (null), `area_id` uuid, `template_id` uuid, `revision` integer, `supersedes` uuid (null), `status` text, `inspector_worker_id` uuid (null), `inspector_name` text default `''::text`, `reviewer_name` text default `''::text`, `started_at` timestamp with time zone (null), `ended_at` timestamp with time zone (null), `received_at` timestamp with time zone (null), `late` boolean default `false`, `encoded_by` uuid (null), `encoded_at` timestamp with time zone default `now()`, `submitted_at` timestamp with time zone (null), `reviewed_by` uuid (null), `reviewed_at` timestamp with time zone (null), `correction_reason` text default `''::text`, `version` integer default `0`, `encoders` jsonb default `'[]'::jsonb`

- check: `CHECK (((ended_at IS NULL) OR (started_at IS NULL) OR (ended_at >= started_at)))`
- check: `CHECK ((revision > 0))`
- check: `CHECK ((status = ANY (ARRAY['Draft'::text, 'Submitted'::text, 'ReturnedForCorrection'::text, 'Accepted'::text])))`
- foreign key: `FOREIGN KEY (form_id) REFERENCES maint_forms(id)`
- foreign key: `FOREIGN KEY (occurrence_id) REFERENCES maint_occurrences(id)`
- foreign key: `FOREIGN KEY (supersedes) REFERENCES maint_inspections(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (form_id, revision)`
- index: `CREATE INDEX maint_inspections_encoded_idx ON public.maint_inspections USING btree (encoded_at DESC, id DESC)`
- index: `CREATE INDEX maint_inspections_occurrence_idx ON public.maint_inspections USING btree (occurrence_id, revision DESC)`
- index: `CREATE INDEX maint_inspections_supersedes_idx ON public.maint_inspections USING btree (supersedes) WHERE (supersedes IS NOT NULL)`

### `maint_monitor_assignments`

`id` uuid, `worker_id` uuid, `area_id` uuid, `role` text, `effective_from` date, `effective_to` date (null), `coverage` text default `''::text`, `notes` text default `''::text`, `ended_reason` text default `''::text`, `approved_by` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone default `now()`

- check: `CHECK (((effective_to IS NULL) OR (effective_to >= effective_from)))`
- check: `CHECK ((role = ANY (ARRAY['ZoneMonitor'::text, 'SubZoneMonitor'::text, 'BackupMonitor'::text])))`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_monitor_area_idx ON public.maint_monitor_assignments USING btree (area_id, effective_from)`
- index: `CREATE INDEX maint_monitor_worker_idx ON public.maint_monitor_assignments USING btree (worker_id)`

### `maint_occurrences`

`id` uuid, `schedule_id` uuid, `occurrence_key` text, `area_id` uuid, `template_id` uuid, `due_on` date, `due_time` text, `assignee_worker_id` uuid (null), `status` text, `reason` text default `''::text`, `created_at` timestamp with time zone default `now()`

- check: `CHECK ((status = ANY (ARRAY['Scheduled'::text, 'Issued'::text, 'Returned'::text, 'Encoded'::text, 'Missing'::text, 'Excepted'::text])))`
- foreign key: `FOREIGN KEY (schedule_id) REFERENCES maint_schedules(id)`
- foreign key: `FOREIGN KEY (template_id) REFERENCES maint_templates(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (occurrence_key)`
- index: `CREATE INDEX maint_occurrences_due_idx ON public.maint_occurrences USING btree (due_on, area_id)`

### `maint_pm_occurrences`

`id` uuid, `plan_id` uuid, `occurrence_key` text, `due_on` date, `window_end` date, `status` text, `quiet_day_conflict` boolean default `false`, `done_at` timestamp with time zone (null), `done_by_worker_id` uuid (null), `notes` text default `''::text`, `recorded_by` uuid (null), `tasks` text default `''::text`, `exceptions` text default `''::text`, `verified_by_name` text default `''::text`

- check: `CHECK ((status = ANY (ARRAY['Due'::text, 'Done'::text, 'Missed'::text, 'Deferred'::text])))`
- foreign key: `FOREIGN KEY (plan_id) REFERENCES maint_pm_plans(id)`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (occurrence_key)`
- index: `CREATE INDEX maint_pm_occ_due_idx ON public.maint_pm_occurrences USING btree (due_on)`
- index: `CREATE INDEX maint_pm_occ_open_idx ON public.maint_pm_occurrences USING btree (due_on) WHERE (status = ANY (ARRAY['Due'::text, 'Deferred'::text, 'Missed'::text]))`
- index: `CREATE INDEX maint_pm_occ_plan_idx ON public.maint_pm_occurrences USING btree (plan_id)`

### `maint_pm_plans`

`id` uuid, `title` text, `area_id` uuid, `asset_id` uuid (null), `every_days` integer, `window_days` integer, `qualified_role` text default `''::text`, `instructions` text default `''::text`, `disruptive` boolean default `false`, `starts_on` date, `ended_on` date (null), `approved_by` uuid (null), `created_by` uuid (null), `created_at` timestamp with time zone default `now()`

- check: `CHECK ((every_days > 0))`
- check: `CHECK ((window_days >= 0))`
- primary key: `PRIMARY KEY (id)`

### `maint_reading_limits`

`id` uuid, `asset_id` uuid, `parameter` text, `unit` text default `''::text`, `min` double precision (null), `max` double precision (null), `version` integer, `approved_by_name` text, `approved_at` timestamp with time zone, `recorded_by` uuid (null)

- check: `CHECK (((min IS NULL) OR (max IS NULL) OR (min <= max)))`
- check: `CHECK ((version > 0))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (asset_id, parameter, version)`

### `maint_readings`

`id` uuid, `asset_id` uuid, `taken_at` timestamp with time zone, `operator_name` text, `operator_worker_id` uuid (null), `form_serial` text default `''::text`, `values` jsonb default `'{}'::jsonb`, `observations` text default `''::text`, `chemical_additions` text default `''::text`, `retest_of` uuid (null), `out_of_limit` jsonb default `'[]'::jsonb`, `limits_version` integer default `0`, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (retest_of) REFERENCES maint_readings(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_readings_asset_idx ON public.maint_readings USING btree (asset_id, taken_at)`
- index: `CREATE INDEX maint_readings_retest_idx ON public.maint_readings USING btree (retest_of) WHERE (retest_of IS NOT NULL)`

### `maint_report_snapshots`

`id` uuid, `kind` text, `period_key` text, `period_start` date, `taken_at` timestamp with time zone, `stats` jsonb, `taken_by` uuid (null), `revision` integer default `1`, `revision_reason` text default `''::text`, `period_end` date (null), `confidentiality` text default `'Internal: maintenance office only'::text`, `approved_by` uuid (null), `approved_at` timestamp with time zone (null)

- check: `CHECK ((kind = ANY (ARRAY['Morning'::text, 'Evening'::text, 'Weekly'::text, 'Monthly'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (kind, period_key, revision)`

### `maint_schedules`

`id` uuid, `template_slug` text, `area_id` uuid, `frequency` text, `weekday` smallint (null), `due_time` text, `assignee_worker_id` uuid (null), `starts_on` date, `ended_on` date (null), `notes` text default `''::text`, `created_by` uuid (null), `created_at` timestamp with time zone default `now()`

- check: `CHECK (((ended_on IS NULL) OR (ended_on >= starts_on)))`
- check: `CHECK (((frequency = 'Daily'::text) OR (weekday IS NOT NULL)))`
- check: `CHECK (((weekday IS NULL) OR ((weekday >= 0) AND (weekday <= 6))))`
- check: `CHECK ((frequency = ANY (ARRAY['Daily'::text, 'Weekly'::text])))`
- primary key: `PRIMARY KEY (id)`

### `maint_serials`

`scope` text, `last` bigint

- primary key: `PRIMARY KEY (scope)`

### `maint_service_records`

`id` uuid, `asset_id` uuid, `kind` text, `on_date` date, `provider` text default `''::text`, `description` text, `certificate_no` text default `''::text`, `certificate_expiry` date (null), `next_service_due` date (null), `authorized_by_name` text default `''::text`, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- check: `CHECK ((kind = ANY (ARRAY['Service'::text, 'Inspection'::text, 'Breakdown'::text, 'ReturnToService'::text, 'Certificate'::text])))`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_service_asset_idx ON public.maint_service_records USING btree (asset_id, on_date)`

### `maint_templates`

`id` uuid, `slug` text, `form_code` text, `name` text, `version` integer, `status` text, `items` jsonb default `'[]'::jsonb`, `created_at` timestamp with time zone default `now()`, `created_by` uuid (null), `published_at` timestamp with time zone (null), `published_by` uuid (null)

- check: `CHECK ((status = ANY (ARRAY['Draft'::text, 'Published'::text, 'Retired'::text])))`
- check: `CHECK ((version > 0))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (slug, version)`

### `maint_turnovers`

`id` uuid, `duty_date` date, `outgoing_name` text, `outgoing_worker_id` uuid (null), `incoming_name` text, `incoming_worker_id` uuid (null), `unresolved` text default `''::text`, `restricted_areas` text default `''::text`, `pending_actions` text default `''::text`, `responsible` text default `''::text`, `open_incidents` jsonb default `'[]'::jsonb`, `created_by` uuid (null), `created_at` timestamp with time zone default `now()`, `acknowledged_by` uuid (null), `acknowledged_at` timestamp with time zone (null), `version` integer default `0`

- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_turnovers_night_idx ON public.maint_turnovers USING btree (duty_date)`

### `maint_verifications`

`id` uuid, `work_order_id` uuid, `verifier_worker_id` uuid, `criteria` text default `''::text`, `tests` text default `''::text`, `passed` boolean, `remaining_defects` text default `''::text`, `follow_up` text default `''::text`, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_verifications_order_idx ON public.maint_verifications USING btree (work_order_id)`

### `maint_work_assignees`

`work_order_id` uuid, `worker_id` uuid

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (work_order_id, worker_id)`

### `maint_work_events`

`id` uuid, `work_order_id` uuid, `kind` text, `detail` jsonb default `'{}'::jsonb`, `reason` text default `''::text`, `actor` uuid (null), `at` timestamp with time zone default `now()`

- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_work_events_order_idx ON public.maint_work_events USING btree (work_order_id, at)`

### `maint_work_logs`

`id` uuid, `work_order_id` uuid, `worker_id` uuid, `task` text, `started_at` timestamp with time zone, `ended_at` timestamp with time zone, `notes` text default `''::text`, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- check: `CHECK ((ended_at >= started_at))`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_work_logs_order_idx ON public.maint_work_logs USING btree (work_order_id)`
- index: `CREATE INDEX maint_work_logs_worker_idx ON public.maint_work_logs USING btree (worker_id, started_at)`

### `maint_work_materials`

`id` uuid, `work_order_id` uuid, `item` text, `quantity` double precision, `unit` text, `batch` text default `''::text`, `recorded_by` uuid (null), `recorded_at` timestamp with time zone default `now()`

- check: `CHECK ((quantity > (0)::double precision))`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX maint_work_materials_order_idx ON public.maint_work_materials USING btree (work_order_id)`

### `maint_work_order_issues`

`work_order_id` uuid, `issue_id` uuid

- foreign key: `FOREIGN KEY (issue_id) REFERENCES decision_alerts(id)`
- foreign key: `FOREIGN KEY (work_order_id) REFERENCES maint_work_orders(id)`
- primary key: `PRIMARY KEY (work_order_id, issue_id)`
- index: `CREATE INDEX maint_wo_issues_issue_idx ON public.maint_work_order_issues USING btree (issue_id)`

### `maint_work_orders`

`id` uuid, `wo_number` text, `title` text, `scope` text default `''::text`, `priority` text, `status` text, `status_reason` text default `''::text`, `area_id` uuid, `asset_id` uuid (null), `work_item_id` uuid (null), `lead_worker_id` uuid (null), `supervisor_name` text default `''::text`, `contractor` text default `''::text`, `safety_notes` text default `''::text`, `materials_estimate` text default `''::text`, `target_date` date (null), `warranty_until` date (null), `created_by` uuid (null), `created_at` timestamp with time zone default `now()`, `completed_at` timestamp with time zone (null), `completed_by` uuid (null), `closed_at` timestamp with time zone (null), `cancel_reason` text default `''::text`, `cancel_approved_by` uuid (null), `reopen_count` integer default `0`, `version` integer default `0`, `completion_results` text default `''::text`

- check: `CHECK ((priority = ANY (ARRAY['P1'::text, 'P2'::text, 'P3'::text, 'P4'::text])))`
- check: `CHECK ((status = ANY (ARRAY['AwaitingAssessment'::text, 'Assigned'::text, 'InProgress'::text, 'AwaitingMaterials'::text, 'AwaitingApproval'::text, 'AwaitingContractor'::text, 'Mitigated'::text, 'AwaitingVerification'::text, 'FailedVerification'::text, 'Closed'::text, 'Cancelled'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (wo_number)`
- index: `CREATE INDEX maint_work_orders_area_idx ON public.maint_work_orders USING btree (area_id)`
- index: `CREATE INDEX maint_work_orders_created_idx ON public.maint_work_orders USING btree (created_at DESC, id DESC)`
- index: `CREATE INDEX maint_work_orders_status_idx ON public.maint_work_orders USING btree (status, priority)`

### `manpower_ledger_entries`

`id` uuid, `work_item_id` uuid, `source_work_item_id` uuid (null), `headcount_delta` integer, `resulting_headcount` integer, `reason` text, `logged_by` uuid, `timestamp` timestamp with time zone default `now()`

- check: `CHECK ((resulting_headcount >= 0))`
- foreign key: `FOREIGN KEY (logged_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (source_work_item_id) REFERENCES work_items(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX manpower_ledger_item ON public.manpower_ledger_entries USING btree (work_item_id, "timestamp")`

### `notifications`

`id` uuid, `audience` text, `kind` text, `work_item_id` uuid (null), `title` text, `body` text, `lines` jsonb default `'[]'::jsonb`, `visible_from` timestamp with time zone default `now()`, `created_at` timestamp with time zone default `now()`, `dismissed` boolean default `false`, `dedupe_key` text (null), `domain` text (null), `recipient_id` uuid (null)

- check: `CHECK ((audience = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text, 'OfficeStaff'::text, 'Maytungkulin'::text])))`
- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((kind = ANY (ARRAY['MorningRosterPrompt'::text, 'DeadlineWarning'::text, 'AnticipationCard'::text, 'DailyDigest'::text, 'General'::text])))`
- foreign key: `FOREIGN KEY (recipient_id) REFERENCES users(id) ON DELETE CASCADE`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (dedupe_key)`
- index: `CREATE INDEX notifications_audience ON public.notifications USING btree (audience, dismissed)`
- index: `CREATE INDEX notifications_domain_idx ON public.notifications USING btree (domain)`
- index: `CREATE INDEX notifications_recipient_idx ON public.notifications USING btree (recipient_id) WHERE (recipient_id IS NOT NULL)`

### `photo_call_outs`

`id` uuid, `photo_id` uuid, `x_percent` real, `y_percent` real, `client_comment` text, `staff_reply` text (null), `status` text, `created_at` timestamp with time zone default `now()`, `resolved_at` timestamp with time zone (null)

- check: `CHECK (((x_percent >= (0)::double precision) AND (x_percent <= (100)::double precision)))`
- check: `CHECK (((y_percent >= (0)::double precision) AND (y_percent <= (100)::double precision)))`
- check: `CHECK ((status = ANY (ARRAY['Open'::text, 'InReview'::text, 'Resolved'::text])))`
- foreign key: `FOREIGN KEY (photo_id) REFERENCES site_photos(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`

### `profile_change_requests`

`id` uuid, `worker_id` uuid, `requested_by` uuid (null), `requested_by_name` text, `requested_at` timestamp with time zone default `now()`, `data` jsonb, `fields` text, `status` text default `'Pending'::text`, `reviewed_by` uuid (null), `reviewer_name` text (null), `decided_at` timestamp with time zone (null), `decision_note` text default `''::text`

- check: `CHECK (((status = 'Pending'::text) = (decided_at IS NULL)))`
- check: `CHECK ((status = ANY (ARRAY['Pending'::text, 'Approved'::text, 'Rejected'::text])))`
- foreign key: `FOREIGN KEY (requested_by) REFERENCES users(id) ON DELETE SET NULL`
- foreign key: `FOREIGN KEY (reviewed_by) REFERENCES users(id) ON DELETE SET NULL`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX profile_change_requests_by_idx ON public.profile_change_requests USING btree (requested_by, requested_at DESC)`
- index: `CREATE UNIQUE INDEX profile_change_requests_one_pending ON public.profile_change_requests USING btree (worker_id) WHERE (status = 'Pending'::text)`

### `project_phases`

`id` uuid, `work_item_id` uuid, `phase_name` text, `order_index` integer, `weight_percentage` integer, `is_completed` boolean default `false`, `completed_at` timestamp with time zone (null), `proof_photo_url` text (null)

- check: `CHECK (((weight_percentage >= 0) AND (weight_percentage <= 100)))`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX project_phases_item ON public.project_phases USING btree (work_item_id, order_index)`

### `seaql_migrations`

`version` character varying, `applied_at` bigint

- primary key: `PRIMARY KEY (version)`

### `sessions`

`id` uuid, `user_id` uuid, `token_hash` text, `created_at` timestamp with time zone, `last_seen_at` timestamp with time zone, `expires_at` timestamp with time zone, `user_agent` text default `''::text`

- foreign key: `FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (token_hash)`
- index: `CREATE INDEX sessions_user_idx ON public.sessions USING btree (user_id)`

### `site_photos`

`id` uuid, `work_item_id` uuid, `area_id` uuid, `image_url` text, `caption` text, `uploaded_by` uuid, `uploaded_at` timestamp with time zone default `now()`, `client_acknowledged` boolean default `false`

- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- foreign key: `FOREIGN KEY (uploaded_by) REFERENCES users(id)`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX site_photos_image_url_idx ON public.site_photos USING btree (image_url)`
- index: `CREATE INDEX site_photos_item ON public.site_photos USING btree (work_item_id, uploaded_at)`

### `spatial_areas`

`id` uuid, `base_map_id` uuid, `parent_id` uuid (null), `name` text, `zone_class` text, `polygon_points` jsonb default `'[]'::jsonb`, `is_archived` boolean default `false`

- check: `CHECK ((zone_class = ANY (ARRAY['MajorResidential'::text, 'MinorResidential'::text, 'MultiPurposeFacility'::text, 'Recreational'::text, 'UtilityInfrastructure'::text, 'ContractorOperations'::text])))`
- foreign key: `FOREIGN KEY (base_map_id) REFERENCES base_map_versions(id)`
- foreign key: `FOREIGN KEY (parent_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX spatial_areas_parent ON public.spatial_areas USING btree (parent_id)`

### `timeline_event_records`

`id` uuid, `work_item_id` uuid, `title` text, `description` text, `is_milestone` boolean default `false`, `delay_category` text, `days_delayed` integer default `0`, `timestamp` timestamp with time zone default `now()`

- check: `CHECK ((days_delayed >= 0))`
- check: `CHECK ((delay_category = ANY (ARRAY['None'::text, 'Weather'::text, 'EquipmentFailure'::text, 'MaterialShortage'::text, 'ClientDecision'::text, 'SiteInstability'::text])))`
- foreign key: `FOREIGN KEY (work_item_id) REFERENCES work_items(id) ON DELETE CASCADE`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX timeline_item ON public.timeline_event_records USING btree (work_item_id, "timestamp")`

### `users`

`id` uuid, `name` text, `role` text, `phone` text, `username` text, `assigned_area_ids` jsonb default `'[]'::jsonb`, `is_active` boolean default `true`, `password_hash` text (null), `must_change_password` boolean default `false`, `permission_overrides` jsonb default `'{}'::jsonb`, `last_sign_in_at` timestamp with time zone (null), `last_workspace` text (null), `appearance` jsonb default `'{}'::jsonb`, `worker_id` uuid (null)

- check: `CHECK ((last_workspace = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((role = ANY (ARRAY['VipClient'::text, 'OfficeAdmin'::text, 'SiteMonitor'::text, 'OfficeStaff'::text, 'Maytungkulin'::text])))`
- primary key: `PRIMARY KEY (id)`
- unique: `UNIQUE (username)`
- index: `CREATE UNIQUE INDEX users_username_lower_idx ON public.users USING btree (lower(username))`
- index: `CREATE UNIQUE INDEX users_worker_id_key ON public.users USING btree (worker_id) WHERE (worker_id IS NOT NULL)`

### `work_items`

`id` uuid, `area_id` uuid, `stream` text, `title` text, `description` text, `status` text, `calculated_progress` integer default `0`, `original_deadline` timestamp with time zone, `current_target_deadline` timestamp with time zone, `group_leader_name` text, `group_leader_phone` text, `site_qc_officer_name` text, `site_qc_officer_phone` text, `admin_coordinator_name` text, `admin_coordinator_phone` text, `active_worker_count` integer default `0`, `before_photo_url` text (null), `after_photo_url` text (null), `domain` text (null)

- check: `CHECK (((calculated_progress >= 0) AND (calculated_progress <= 100)))`
- check: `CHECK ((active_worker_count >= 0))`
- check: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`
- check: `CHECK ((status = ANY (ARRAY['Planning'::text, 'InProgress'::text, 'Halted'::text, 'PendingSignOff'::text, 'CompletedAndArchived'::text, 'Cancelled'::text])))`
- check: `CHECK ((stream = ANY (ARRAY['CapitalProject'::text, 'RoutineMaintenance'::text, 'ReactiveRepair'::text])))`
- foreign key: `FOREIGN KEY (area_id) REFERENCES spatial_areas(id)`
- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX work_items_area ON public.work_items USING btree (area_id)`
- index: `CREATE INDEX work_items_domain_idx ON public.work_items USING btree (domain)`

### `workers`

`id` uuid, `a_number` text default `''::text`, `name` text, `phone` text default `''::text`, `trade` text default `''::text`, `department` text default `''::text`, `area` text default `''::text`, `project_group` text default `''::text`, `group_role` text default `''::text`, `daily_status` text default `'Present'::text`, `archived` boolean default `false`, `profile` jsonb default `'{}'::jsonb`, `updated_at` timestamp with time zone default `now()`, `profile_schema_version` smallint default `1`

- primary key: `PRIMARY KEY (id)`
- index: `CREATE INDEX workers_a_number_idx ON public.workers USING btree (a_number)`

### `workforce_records`

`collection` text, `id` text, `data` jsonb, `updated_at` timestamp with time zone default `now()`

- primary key: `PRIMARY KEY (collection, id)`

### `workforce_snapshots`

`id` uuid, `taken_at` timestamp with time zone default `now()`, `reason` text, `workers` integer default `0`, `data` jsonb

- primary key: `PRIMARY KEY (id)`

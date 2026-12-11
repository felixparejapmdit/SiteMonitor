//! Infraction & disciplinary management (IDM, Phase 22). Additive; `down` drops the tables.
//!
//! - Free text that can name people (descriptions, remarks, reasons, transcriptions, audit summaries) is stored in
//!   `*_sealed` columns (`services::vault`). Reference lists and thresholds are plain.
//! - Nothing cascades onto evidence or history (`ON DELETE RESTRICT`); findings, revisions and the audit trail are append-only.
//! - `idm_case_people.worker_id` has no foreign key on purpose, like `res_people`: Clear data and package restore
//!   empty or replace `workers` (`TRUNCATE` / `DELETE`), which a reference would block. A sealed copy of the person's
//!   name and A-number is kept on the row so the record stays readable if the worker is later deleted.

use sea_orm_migration::prelude::*;

/// Every table this migration creates, children first (the order `down` removes them).
pub const TABLES: &[&str] = &[
    "idm_audit_events", "idm_alert_marks", "idm_attachments", "idm_transcription_revisions", "idm_statements", "idm_actions", "idm_findings",
    "idm_case_people", "idm_cases", "idm_reference_counters", "idm_thresholds", "idm_action_types", "idm_categories",
];

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str { "m20261226_000035_infractions" }
}

pub const UP: &str = r#"
CREATE TABLE IF NOT EXISTS idm_categories (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    default_severity TEXT NOT NULL CHECK (default_severity IN ('Light','LessGrave','Grave','VeryGrave')),
    active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS idm_categories_name ON idm_categories (lower(name));
CREATE TABLE IF NOT EXISTS idm_action_types (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS idm_action_types_name ON idm_action_types (lower(name));
CREATE TABLE IF NOT EXISTS idm_thresholds (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    label TEXT NOT NULL,
    window_days INT NOT NULL CHECK (window_days IN (30, 90, 180, 365)),
    min_cases INT NOT NULL CHECK (min_cases >= 1),
    active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (window_days, min_cases)
);
CREATE TABLE IF NOT EXISTS idm_reference_counters (
    year INT PRIMARY KEY,
    last INT NOT NULL
);
CREATE TABLE IF NOT EXISTS idm_cases (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    reference TEXT NOT NULL UNIQUE,
    incident_date DATE NOT NULL,
    reported_date DATE NOT NULL,
    location TEXT NOT NULL DEFAULT '',
    category_id UUID NOT NULL REFERENCES idm_categories(id) ON DELETE RESTRICT,
    severity TEXT NOT NULL CHECK (severity IN ('Light','LessGrave','Grave','VeryGrave')),
    reporter TEXT NOT NULL DEFAULT '',
    description_sealed JSONB NOT NULL,
    remarks_sealed JSONB NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('Reported','Investigation','Findings','ActionApproval','Implementation','Closed','Dismissed')),
    archived BOOLEAN NOT NULL DEFAULT false,
    archived_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (reported_date >= incident_date)
);
CREATE INDEX IF NOT EXISTS idm_cases_incident ON idm_cases (incident_date);
CREATE INDEX IF NOT EXISTS idm_cases_status ON idm_cases (status);
CREATE INDEX IF NOT EXISTS idm_cases_category ON idm_cases (category_id);
CREATE INDEX IF NOT EXISTS idm_cases_archived ON idm_cases (archived, incident_date DESC);
CREATE TABLE IF NOT EXISTS idm_case_people (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    case_id UUID NOT NULL REFERENCES idm_cases(id) ON DELETE RESTRICT,
    worker_id UUID NOT NULL,
    person_sealed JSONB NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('Respondent','Witness','Reporter','Other')),
    finding_status TEXT CHECK (finding_status IN ('Pending','Confirmed','Cleared','Dismissed','Overturned')),
    finding_at TIMESTAMPTZ,
    removed_at TIMESTAMPTZ,
    removed_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    removed_reason_sealed JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE UNIQUE INDEX IF NOT EXISTS idm_case_people_live ON idm_case_people (case_id, worker_id) WHERE removed_at IS NULL;
CREATE INDEX IF NOT EXISTS idm_case_people_worker ON idm_case_people (worker_id, role, finding_status);
CREATE TABLE IF NOT EXISTS idm_findings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    seq BIGINT GENERATED BY DEFAULT AS IDENTITY,
    case_person_id UUID NOT NULL REFERENCES idm_case_people(id) ON DELETE RESTRICT,
    status TEXT NOT NULL CHECK (status IN ('Pending','Confirmed','Cleared','Dismissed','Overturned')),
    reason_sealed JSONB NOT NULL,
    decided_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    decided_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX IF NOT EXISTS idm_findings_person ON idm_findings (case_person_id, seq);
CREATE TABLE IF NOT EXISTS idm_actions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    case_person_id UUID NOT NULL REFERENCES idm_case_people(id) ON DELETE RESTRICT,
    action_type_id UUID NOT NULL REFERENCES idm_action_types(id) ON DELETE RESTRICT,
    status TEXT NOT NULL CHECK (status IN ('Proposed','Approved','Rejected','Implemented','Completed','Cancelled')),
    reason_sealed JSONB NOT NULL,
    effective_from DATE,
    effective_to DATE,
    proposed_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    proposed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    decided_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    decided_at TIMESTAMPTZ,
    step_reason_sealed JSONB,
    implemented_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    version INT NOT NULL DEFAULT 1,
    CHECK (effective_to IS NULL OR effective_from IS NULL OR effective_to >= effective_from)
);
CREATE INDEX IF NOT EXISTS idm_actions_person ON idm_actions (case_person_id);
CREATE TABLE IF NOT EXISTS idm_statements (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    case_id UUID NOT NULL REFERENCES idm_cases(id) ON DELETE RESTRICT,
    case_person_id UUID REFERENCES idm_case_people(id) ON DELETE RESTRICT,
    title TEXT NOT NULL DEFAULT '',
    statement_date DATE NOT NULL,
    status TEXT CHECK (status IN ('Draft','Verified')),
    current_revision INT NOT NULL DEFAULT 0,
    verified_revision INT,
    verified_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    verified_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX IF NOT EXISTS idm_statements_case ON idm_statements (case_id);
CREATE TABLE IF NOT EXISTS idm_transcription_revisions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    statement_id UUID NOT NULL REFERENCES idm_statements(id) ON DELETE RESTRICT,
    revision INT NOT NULL,
    text_sealed JSONB NOT NULL,
    text_len INT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    edited_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    edited_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (statement_id, revision)
);
CREATE TABLE IF NOT EXISTS idm_attachments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    case_id UUID NOT NULL REFERENCES idm_cases(id) ON DELETE RESTRICT,
    statement_id UUID REFERENCES idm_statements(id) ON DELETE RESTRICT,
    file_name TEXT NOT NULL,
    mime TEXT NOT NULL CHECK (mime IN ('application/pdf','image/jpeg','image/png','image/webp')),
    size_bytes BIGINT NOT NULL,
    sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
    uploaded_by UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    uploaded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    removed_at TIMESTAMPTZ,
    removed_by UUID REFERENCES users(id) ON DELETE RESTRICT,
    removed_reason_sealed JSONB
);
CREATE UNIQUE INDEX IF NOT EXISTS idm_attachments_live ON idm_attachments (case_id, sha256) WHERE removed_at IS NULL;
CREATE INDEX IF NOT EXISTS idm_attachments_statement ON idm_attachments (statement_id);
CREATE TABLE IF NOT EXISTS idm_alert_marks (
    worker_id UUID NOT NULL,
    threshold_id UUID NOT NULL REFERENCES idm_thresholds(id) ON DELETE RESTRICT,
    reached_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    count INT NOT NULL,
    PRIMARY KEY (worker_id, threshold_id)
);
CREATE TABLE IF NOT EXISTS idm_audit_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    seq BIGINT GENERATED BY DEFAULT AS IDENTITY,
    at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    actor UUID,
    case_id UUID,
    entity_type TEXT NOT NULL,
    entity_id UUID,
    action TEXT NOT NULL,
    summary_sealed JSONB NOT NULL,
    reason_sealed JSONB NOT NULL
);
CREATE INDEX IF NOT EXISTS idm_audit_case ON idm_audit_events (case_id, seq DESC);
CREATE OR REPLACE FUNCTION idm_append_only() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION '% is append-only', TG_TABLE_NAME;
END;
$$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS idm_audit_events_append_only ON idm_audit_events;
CREATE TRIGGER idm_audit_events_append_only BEFORE UPDATE OR DELETE ON idm_audit_events
    FOR EACH ROW EXECUTE FUNCTION idm_append_only();
DROP TRIGGER IF EXISTS idm_findings_append_only ON idm_findings;
CREATE TRIGGER idm_findings_append_only BEFORE UPDATE OR DELETE ON idm_findings
    FOR EACH ROW EXECUTE FUNCTION idm_append_only();
DROP TRIGGER IF EXISTS idm_revisions_append_only ON idm_transcription_revisions;
CREATE TRIGGER idm_revisions_append_only BEFORE UPDATE OR DELETE ON idm_transcription_revisions
    FOR EACH ROW EXECUTE FUNCTION idm_append_only();
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let drops: String = TABLES.iter().map(|t| format!("DROP TABLE IF EXISTS {t};")).collect();
        manager.get_connection().execute_unprepared(&format!("{drops} DROP FUNCTION IF EXISTS idm_append_only();")).await?;
        Ok(())
    }
}

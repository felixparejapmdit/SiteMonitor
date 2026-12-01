//! Phase 3: maintenance work orders and individual accountability. Additive
//! only. A work order covers one or more concerns (many-to-many); assignment
//! is kept apart from actual participation (each contribution is its own
//! row); verification is a separate record by an independent person.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261205_000014_work_orders"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
CREATE TABLE IF NOT EXISTS maint_work_orders (
    id                 UUID PRIMARY KEY,
    wo_number          TEXT NOT NULL UNIQUE,
    title              TEXT NOT NULL,
    scope              TEXT NOT NULL DEFAULT '',
    priority           TEXT NOT NULL CHECK (priority IN ('P1', 'P2', 'P3', 'P4')),
    status             TEXT NOT NULL CHECK (status IN ('AwaitingAssessment', 'Assigned', 'InProgress', 'AwaitingMaterials', 'AwaitingApproval',
                                                       'AwaitingContractor', 'Mitigated', 'AwaitingVerification', 'FailedVerification', 'Closed', 'Cancelled')),
    status_reason      TEXT NOT NULL DEFAULT '',
    area_id            UUID NOT NULL,
    asset_id           UUID,
    work_item_id       UUID,
    lead_worker_id     UUID,
    supervisor_name    TEXT NOT NULL DEFAULT '',
    contractor         TEXT NOT NULL DEFAULT '',
    safety_notes       TEXT NOT NULL DEFAULT '',
    materials_estimate TEXT NOT NULL DEFAULT '',
    target_date        DATE,
    warranty_until     DATE,
    created_by         UUID,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at       TIMESTAMPTZ,
    completed_by       UUID,
    closed_at          TIMESTAMPTZ,
    cancel_reason      TEXT NOT NULL DEFAULT '',
    cancel_approved_by UUID,
    reopen_count       INTEGER NOT NULL DEFAULT 0,
    version            INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS maint_work_orders_status_idx ON maint_work_orders (status, priority);
CREATE INDEX IF NOT EXISTS maint_work_orders_area_idx ON maint_work_orders (area_id);

CREATE TABLE IF NOT EXISTS maint_work_order_issues (
    work_order_id UUID NOT NULL REFERENCES maint_work_orders(id),
    issue_id      UUID NOT NULL REFERENCES decision_alerts(id),
    PRIMARY KEY (work_order_id, issue_id)
);
CREATE INDEX IF NOT EXISTS maint_wo_issues_issue_idx ON maint_work_order_issues (issue_id);

-- Who the work was assigned to (not proof that they did it).
CREATE TABLE IF NOT EXISTS maint_work_assignees (
    work_order_id UUID NOT NULL REFERENCES maint_work_orders(id),
    worker_id     UUID NOT NULL,
    PRIMARY KEY (work_order_id, worker_id)
);

-- What each person actually did (SM-F05).
CREATE TABLE IF NOT EXISTS maint_work_logs (
    id            UUID PRIMARY KEY,
    work_order_id UUID NOT NULL REFERENCES maint_work_orders(id),
    worker_id     UUID NOT NULL,
    task          TEXT NOT NULL,
    started_at    TIMESTAMPTZ NOT NULL,
    ended_at      TIMESTAMPTZ NOT NULL,
    notes         TEXT NOT NULL DEFAULT '',
    recorded_by   UUID,
    recorded_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (ended_at >= started_at)
);
CREATE INDEX IF NOT EXISTS maint_work_logs_worker_idx ON maint_work_logs (worker_id, started_at);
CREATE INDEX IF NOT EXISTS maint_work_logs_order_idx ON maint_work_logs (work_order_id);

CREATE TABLE IF NOT EXISTS maint_work_materials (
    id            UUID PRIMARY KEY,
    work_order_id UUID NOT NULL REFERENCES maint_work_orders(id),
    item          TEXT NOT NULL,
    quantity      DOUBLE PRECISION NOT NULL CHECK (quantity > 0),
    unit          TEXT NOT NULL,
    batch         TEXT NOT NULL DEFAULT '',
    recorded_by   UUID,
    recorded_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- SM-F06: independent verification results.
CREATE TABLE IF NOT EXISTS maint_verifications (
    id                 UUID PRIMARY KEY,
    work_order_id      UUID NOT NULL REFERENCES maint_work_orders(id),
    verifier_worker_id UUID NOT NULL,
    criteria           TEXT NOT NULL DEFAULT '',
    tests              TEXT NOT NULL DEFAULT '',
    passed             BOOLEAN NOT NULL,
    remaining_defects  TEXT NOT NULL DEFAULT '',
    follow_up          TEXT NOT NULL DEFAULT '',
    recorded_by        UUID,
    recorded_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS maint_work_events (
    id            UUID PRIMARY KEY,
    work_order_id UUID NOT NULL REFERENCES maint_work_orders(id),
    kind          TEXT NOT NULL,
    detail        JSONB NOT NULL DEFAULT '{}'::jsonb,
    reason        TEXT NOT NULL DEFAULT '',
    actor         UUID,
    at            TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS maint_work_events_order_idx ON maint_work_events (work_order_id, at);
"#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP TABLE IF EXISTS maint_work_events, maint_verifications, maint_work_materials, maint_work_logs, maint_work_assignees, \
                 maint_work_order_issues, maint_work_orders;",
            )
            .await?;
        Ok(())
    }
}

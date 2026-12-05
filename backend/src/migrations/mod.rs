//! Versioned SQL migrations, applied automatically at start-up.

use sea_orm_migration::prelude::*;

mod m20261107_000001_create_estate_schema;
mod m20261115_000002_user_active_flag;
mod m20261115_000003_settings_and_retired_assets;
mod m20261116_000004_auth_and_access;
mod m20261116_000005_map_tiles;
mod m20261116_000006_report_photo_and_author;
mod m20261116_000007_report_office_note;
mod m20261119_000008_workforce;
mod m20261120_000009_username;
mod m20261126_000010_worker_deployment;
mod m20261202_000011_workspaces;
mod m20261203_000012_maintenance_foundation;
mod m20261204_000013_inspections_concerns;
mod m20261205_000014_work_orders;
mod m20261206_000015_preventive_assets;
mod m20261207_000016_incidents;
mod m20261208_000017_alerts_snapshots;
mod m20261209_000018_maintenance_fixes;
mod m20261210_000019_first_time_setup;
mod m20261211_000020_appearance;
mod m20261212_000021_job_order_requests;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261107_000001_create_estate_schema::Migration),
            Box::new(m20261115_000002_user_active_flag::Migration),
            Box::new(m20261115_000003_settings_and_retired_assets::Migration),
            Box::new(m20261116_000004_auth_and_access::Migration),
            Box::new(m20261116_000005_map_tiles::Migration),
            Box::new(m20261116_000006_report_photo_and_author::Migration),
            Box::new(m20261116_000007_report_office_note::Migration),
            Box::new(m20261119_000008_workforce::Migration),
            Box::new(m20261120_000009_username::Migration),
            Box::new(m20261126_000010_worker_deployment::Migration),
            Box::new(m20261202_000011_workspaces::Migration),
            Box::new(m20261203_000012_maintenance_foundation::Migration),
            Box::new(m20261204_000013_inspections_concerns::Migration),
            Box::new(m20261205_000014_work_orders::Migration),
            Box::new(m20261206_000015_preventive_assets::Migration),
            Box::new(m20261207_000016_incidents::Migration),
            Box::new(m20261208_000017_alerts_snapshots::Migration),
            Box::new(m20261209_000018_maintenance_fixes::Migration),
            Box::new(m20261210_000019_first_time_setup::Migration),
            Box::new(m20261211_000020_appearance::Migration),
            Box::new(m20261212_000021_job_order_requests::Migration),
        ]
    }
}

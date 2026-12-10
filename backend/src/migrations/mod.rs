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
mod m20261213_000022_enum_checks;
mod m20261214_000023_idempotency_keys;
mod m20261215_000024_roles_worker_link;
mod m20261216_000025_profile_requests;
mod m20261217_000026_job_order_status;
mod m20261218_000027_maint_indexes;
mod m20261219_000028_financial_workspace;
mod m20261220_000029_general_maintenance;
mod m20261221_000030_residential;
mod m20261222_000031_residential_work;
mod m20261223_000032_residential_assets;
mod m20261224_000033_financial;
mod m20261225_000034_financial_links;
mod m20261226_000035_infractions;
pub mod m20261227_000036_construction_foundation;
pub mod m20261228_000037_portfolio_prefs;
pub mod m20261229_000038_construction_reporting;
pub mod m20261230_000039_construction_materials;
pub mod m20261231_000040_construction_schedule;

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
            Box::new(m20261213_000022_enum_checks::Migration),
            Box::new(m20261214_000023_idempotency_keys::Migration),
            Box::new(m20261215_000024_roles_worker_link::Migration),
            Box::new(m20261216_000025_profile_requests::Migration),
            Box::new(m20261217_000026_job_order_status::Migration),
            Box::new(m20261218_000027_maint_indexes::Migration),
            Box::new(m20261219_000028_financial_workspace::Migration),
            Box::new(m20261220_000029_general_maintenance::Migration),
            Box::new(m20261221_000030_residential::Migration),
            Box::new(m20261222_000031_residential_work::Migration),
            Box::new(m20261223_000032_residential_assets::Migration),
            Box::new(m20261224_000033_financial::Migration),
            Box::new(m20261225_000034_financial_links::Migration),
            Box::new(m20261226_000035_infractions::Migration),
            Box::new(m20261227_000036_construction_foundation::Migration),
            Box::new(m20261228_000037_portfolio_prefs::Migration),
            Box::new(m20261229_000038_construction_reporting::Migration),
            Box::new(m20261230_000039_construction_materials::Migration),
            Box::new(m20261231_000040_construction_schedule::Migration),
        ]
    }
}

//! PostgreSQL for unit tests that need a real database.
//!
//! Set `SITEMONITOR_TEST_DATABASE_URL` to a scratch database whose name ends in
//! `_e2e` (the same rule as the Playwright guard); unset, these tests skip.
//! Tests work inside a transaction they roll back. When that database holds
//! personnel data an e2e run sealed, also set `SITEMONITOR_TEST_DATA_KEY_FILE`
//! to that run's key (`data/e2e/keys/personnel.key`) so it opens.

use sea_orm::{Database, DatabaseConnection};
use sea_orm_migration::MigratorTrait;
use tokio::sync::OnceCell;

static MIGRATED: OnceCell<()> = OnceCell::const_new();

pub async fn connect() -> Option<DatabaseConnection> {
    let Ok(url) = std::env::var("SITEMONITOR_TEST_DATABASE_URL") else {
        eprintln!("skipped: SITEMONITOR_TEST_DATABASE_URL not set");
        return None;
    };
    let name = url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    assert!(name.ends_with("_e2e"), "refused: SITEMONITOR_TEST_DATABASE_URL must name a database ending in _e2e");
    let db = Database::connect(url).await.expect("connect to the test database");
    MIGRATED.get_or_init(|| async { crate::migrations::Migrator::up(&db, None).await.expect("migrate the test database") }).await;
    Some(db)
}

/// One lock for every test that empties or fills Residential, Financial or link tables (`res_`, `bmp_`, `fin_`).
/// The link tables (Phase 17) reference both groups, so two such tests side by side can deadlock in their bodies.
/// Take it as the first statement of the test's transaction; it ends with that transaction, a panic included.
pub async fn estate_lock(txn: &impl sea_orm::ConnectionTrait) {
    txn.execute_unprepared("SELECT pg_advisory_xact_lock(917017)").await.expect("take the estate test lock");
}

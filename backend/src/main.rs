//! SiteMonitor API server.
//!
//! ```text
//! backend            # migrate, seed if empty, start crons, serve on PORT
//! backend reset      # drop everything, re-create the schema and re-seed
//! backend reset-sample   # the demo accounts and sample estate (tests and demos; refused in production)
//! backend seed-scale     # Service 5-scale maintenance records (scratch `_e2e` databases only)
//! backend set-password <username> <password>   # recover an account
//! backend audit-data     # counts of personnel data, profile requests and kept replies readable without the key
//! backend new-key       # only when the key file is lost: makes a new one (refused if a key file exists); old sealed data and packages stay unreadable
//! backend verify-key     # does DATA_KEY_FILE open every sealed value? (counts only, read-only)
//! backend parity-check <service5.db>             # is everything in it held here?
//! backend import-residential <file> [--commit] [--approved-sha256 <hex>]   # Residential export: dry run unless --commit
//! backend import-financial <file> [--commit] [--approved-sha256 <hex>]     # BMP V3.3 backup: dry run unless --commit
//! ```

mod auth;
mod convert;
mod entities;
mod enum_checks;
mod error;
mod idempotency;
mod migrations;
mod net;
mod routes;
mod seed;
mod seed_financial;
mod seed_residential;
mod seed_scale;
mod services;
mod setup;
mod state;
mod tables;
#[cfg(test)]
mod testdb;
mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::http::{header, HeaderValue};
use axum::routing::get;
use axum::Router;
use sea_orm::{ConnectOptions, Database};
use sea_orm_migration::MigratorTrait;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::migrations::Migrator;
use crate::state::AppState;

const DEFAULT_PORT: u16 = 8737;

/// Validate production settings before connecting to or changing the database.
/// Production never seeds accounts: the first administrator is created on the
/// first-time setup screen, over HTTPS.
fn check_production(production: bool, demo: bool, database_url: Option<&str>, command: &str) -> anyhow::Result<()> {
    if !production {
        return Ok(());
    }
    anyhow::ensure!(!demo, "SITEMONITOR_DEMO must be off in production");
    anyhow::ensure!(command != "reset-sample", "reset-sample is unavailable in production");
    anyhow::ensure!(command != "seed-scale", "seed-scale is unavailable in production");
    anyhow::ensure!(database_url.is_some_and(|url| !url.trim().is_empty()), "DATABASE_URL must be set in production");
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "backend=info,tower_http=warn,sea_orm=warn,sqlx=warn".into()),
        )
        .init();

    let command = std::env::args().nth(1).unwrap_or_default();
    let configured_database_url = std::env::var("DATABASE_URL").ok();
    check_production(auth::production(), auth::demo_mode(), configured_database_url.as_deref(), &command)?;
    if std::env::var_os("SITEMONITOR_ADMIN_PASSWORD").is_some() {
        tracing::warn!(
            "SITEMONITOR_ADMIN_PASSWORD is no longer used and was ignored: the first administrator is created on the first-time setup screen. Remove it from the environment."
        );
    }
    // No built-in address: the password lives only in the environment or the git-ignored .env (O-47).
    let database_url = configured_database_url
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is not set: copy .env.example to .env and put the database address and password there"))?;
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
    let static_dir = PathBuf::from(std::env::var("STATIC_DIR").unwrap_or_else(|_| "target/dx/frontend/release/web/public".into()));
    let upload_dir = PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| "data/uploads".into()));
    tokio::fs::create_dir_all(&upload_dir).await?;

    let mut opts = ConnectOptions::new(database_url);
    opts.max_connections(20).sqlx_logging(false);
    let db = Database::connect(opts).await?;

    match command.as_str() {
        // A fresh install: an empty estate and no accounts (first-time setup opens next).
        "reset" => {
            Migrator::fresh(&db).await?;
            seed::seed_empty(&db).await?;
            tracing::info!("database reset: an empty estate and no accounts; first-time setup opens at the next start");
            return Ok(());
        }
        // The demo accounts plus the sample estate (demos and the test suite).
        "reset-sample" => {
            // The sample Residential import seals its text: with the server's key, or the server can't open it.
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            services::vault::init(&key_file)?;
            Migrator::fresh(&db).await?;
            seed::seed(&db).await?;
            services::domains::reconcile(&db).await?;
            routes::maint::classification::reconcile(&db).await?;
            tracing::info!("database reset with the sample estate");
            return Ok(());
        }
        // Synthetic maintenance records at Service 5 scale, after reset-sample and the
        // sample data (scratch `_e2e` databases only; measurements and spec 47). `financial` and
        // `residential` seed those workspaces instead (Phase 20); check_production refuses all three.
        "seed-scale" => {
            let kind = std::env::args().nth(2);
            anyhow::ensure!(matches!(kind.as_deref(), None | Some("financial" | "residential")), "usage: backend seed-scale [financial|residential]");
            // Before migrating, so a refused run leaves a kept database's schema as it was.
            use sea_orm::ConnectionTrait;
            let name = db.query_one(routes::maint::st("SELECT current_database()::text AS n", vec![])).await?.map(|r| r.try_get::<String>("", "n")).transpose()?.unwrap_or_default();
            anyhow::ensure!(seed_scale::scratch(&name), "refused: seed-scale writes synthetic records only into a scratch database whose name ends in _e2e");
            Migrator::up(&db, None).await?;
            // Both new modes seal text, so they open the server's key as reset-sample does.
            let vault_key = || services::vault::init(&PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into())));
            match kind.as_deref() {
                Some("financial") => {
                    vault_key()?;
                    println!("{}", seed_financial::run(&db).await?);
                }
                Some("residential") => {
                    vault_key()?;
                    println!("{}", seed_residential::run(&db).await?);
                }
                _ => println!("{}", seed_scale::run(&db).await?),
            }
            return Ok(());
        }
        "set-password" => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let [username, password] = args.as_slice() else { anyhow::bail!("usage: backend set-password <username> <password>") };
            Migrator::up(&db, None).await?;
            auth::set_password_cli(&db, username, password).await?;
            println!("Password set for {username}.");
            return Ok(());
        }
        "audit-data" => {
            // Counts personnel data readable without the key (the `_plain` counts should all be 0):
            // the workforce, profile change requests and kept write replies, on one JSON line.
            Migrator::up(&db, None).await?;
            let mut counts = services::workforce::plain_counts(&db).await?;
            if let Some(all) = counts.as_object_mut() {
                all.extend(services::vault::plain_counts(&db).await?);
            }
            println!("{counts}");
            // Stored enum values the server cannot read (should be none).
            let bad = enum_checks::report(&db).await?;
            println!("unreadable enum values: {}", if bad.is_empty() { "none".to_string() } else { bad.join("; ") });
            return Ok(());
        }
        "verify-key" => {
            // Does this key open what the database holds? Counts only, read-only, never makes a key
            // (a restore drill: run it against the restored database with the key kept aside).
            use sea_orm::TransactionTrait;
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            services::vault::load_existing(&key_file)?;
            let txn = db.begin_with_config(None, Some(sea_orm::AccessMode::ReadOnly)).await?;
            let counts = services::vault::verify(&txn).await?;
            txn.rollback().await?;
            let failed: u64 = counts.values().filter_map(|c| c["failed"].as_u64()).sum();
            println!("{}", serde_json::Value::Object(counts));
            anyhow::ensure!(failed == 0, "{failed} sealed values did not open: this is not the key they were sealed with, or they are damaged");
            return Ok(());
        }
        "new-key" => {
            // The deliberate way out when the key file is lost (serve refuses to make one for a database with accounts).
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            services::vault::new_key(&key_file)?;
            println!("Wrote a new personnel data key to {}. Sealed personnel data and database packages made with the old key can no longer be read. Back this key up somewhere safe (not in Git).", key_file.display());
            return Ok(());
        }
        "import-residential" => {
            // A dry run by default (everything is rolled back); --commit needs the file's registered hash.
            let args: Vec<String> = std::env::args().skip(2).collect();
            let file = args.iter().find(|a| !a.starts_with("--") && args.iter().position(|b| b == *a).is_none_or(|i| i == 0 || args[i - 1] != "--approved-sha256"));
            let file = file.ok_or_else(|| anyhow::anyhow!("usage: backend import-residential <file> [--commit] [--approved-sha256 <hex>]"))?;
            let approved = args.iter().position(|a| a == "--approved-sha256").and_then(|i| args.get(i + 1)).cloned();
            Migrator::up(&db, None).await?;
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            // Never mint a key here: data sealed with a stray key would not open on the server.
            services::vault::load_existing(&key_file)?;
            let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let opts = services::residential_import::Options { commit: args.iter().any(|a| a == "--commit"), approved_sha256: approved };
            let report = services::residential_import::run(&db, &std::fs::read(file)?, &name, &opts).await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        "import-financial" => {
            // A dry run by default (everything is rolled back); --commit needs --approved-sha256 <the file's own hash>
            // until a V3.3 export is registered. Only version 3.3 is accepted.
            let args: Vec<String> = std::env::args().skip(2).collect();
            let file = args.iter().find(|a| !a.starts_with("--") && args.iter().position(|b| b == *a).is_none_or(|i| i == 0 || args[i - 1] != "--approved-sha256"));
            let file = file.ok_or_else(|| anyhow::anyhow!("usage: backend import-financial <file> [--commit] [--approved-sha256 <hex>]"))?;
            let approved = args.iter().position(|a| a == "--approved-sha256").and_then(|i| args.get(i + 1)).cloned();
            Migrator::up(&db, None).await?;
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            services::vault::load_existing(&key_file)?;
            let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let opts = services::financial_import::Options { commit: args.iter().any(|a| a == "--commit"), approved_sha256: approved, upload_dir: Some(upload_dir.clone()), actor: None };
            let report = services::financial_import::run(&db, &std::fs::read(file)?, &name, &opts).await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        "parity-check" => {
            // Compares a Service 5 file with this database (names and counts only).
            let file = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("usage: backend parity-check <service5.db or backup.json>"))?;
            Migrator::up(&db, None).await?;
            let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
            services::vault::init_checked(&db, &key_file).await?;
            print!("{}", services::workforce::parity(&db, &std::fs::read(file)?).await?);
            return Ok(());
        }
        "" | "serve" => {}
        other => anyhow::bail!("unknown command `{other}` (use `serve`, `reset`, `new-key` or one of the commands listed at the top of main.rs)"),
    }

    Migrator::up(&db, None).await?;
    // Their CHECKs refuse new ones; these are older rows that would fail every read listing them.
    for line in enum_checks::report(&db).await? {
        tracing::error!("unreadable enum value in the database (fix or remove the row): {line}");
    }
    // Personnel data is encrypted at rest; the key lives outside the database (and outside Git).
    let key_file = PathBuf::from(std::env::var("DATA_KEY_FILE").unwrap_or_else(|_| "data/keys/personnel.key".into()));
    services::vault::init_checked(&db, &key_file).await?;
    let upgraded = services::workforce::upgrade_profiles(&db).await?;
    if upgraded > 0 {
        tracing::info!(records = upgraded, "upgraded encrypted personnel deployment profiles");
    }
    let linked = services::workforce_zones::backfill(&db).await?;
    if linked > 0 {
        tracing::info!(records = linked, "linked workforce assignments to canonical map zones");
    }
    let sealed = services::workforce::seal_existing(&db).await?;
    if sealed > 0 {
        tracing::info!(records = sealed, "encrypted personnel data stored before encryption was on");
    }
    if seed::seed_if_empty(&db).await? {
        tracing::info!("created an empty estate for a fresh installation (no accounts)");
    }
    // Construction / Maintenance: classify by rule, queue the rest for an admin.
    services::domains::reconcile(&db).await?;
    routes::maint::classification::reconcile(&db).await?;
    // Modules switched off in settings (e.g. the clinic) take their permissions with them.
    convert::CLINIC_ON.store(services::load_settings(&db).await?.clinic_enabled, std::sync::atomic::Ordering::Relaxed);
    auth::ensure_passwords(&db).await?;
    services::scheduler::housekeeping(&db).await?;

    let state = AppState {
        db,
        hub: ws::Hub::default(),
        upload_dir: upload_dir.clone(),
        throttle: Default::default(),
        setup: setup::SetupGate::new(&upload_dir),
    };
    if !setup::is_done(&state.db).await? {
        state.setup.ensure()?;
    }
    let _scheduler = services::scheduler::start(state.clone()).await?;
    tokio::spawn(routes::estate::backfill_tiles(state.clone()));

    let index = static_dir.join("index.html");
    let spa = ServeDir::new(&static_dir).fallback(ServeFile::new(&index));

    let app = Router::new()
        .nest("/api", routes::api(state.clone()))
        .route("/ws", get(ws::handler))
        .nest_service(
            "/uploads",
            Router::new()
                .fallback_service(ServeDir::new(&upload_dir))
                // Each file opens only for those who may see the record it belongs to.
                .layer(axum::middleware::from_fn_with_state(state.clone(), routes::uploads::authorize))
                // Never reused without asking the server, so after sign-out the
                // browser's HTTP cache can't show them (the service worker keeps
                // its own offline copies, cleared at sign-out).
                .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache")))
                // Site photos and maps are private to signed-in people.
                .layer(axum::middleware::from_fn_with_state(state.clone(), auth::guard)),
        )
        // Browsers must re-check the app shell after every update instead of
        // guessing it's fresh; hashed bundles are cached by the service worker.
        .fallback_service(
            Router::new()
                .fallback_service(spa)
                .layer(SetResponseHeaderLayer::if_not_present(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"))),
        )
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        // Outermost: who is asking (behind a trusted proxy) and the security headers.
        .layer(axum::middleware::from_fn(net::layer))
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Service 5 Management is running at http://localhost:{port}");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATABASE: &str = "postgres://app:password@database/sitemonitor";

    #[test]
    fn production_requires_an_explicit_database_and_no_admin_password() {
        assert!(check_production(true, false, None, "serve").is_err());
        assert!(check_production(true, false, Some("  "), "serve").is_err());
        // No bootstrap password any more: the first administrator comes from first-time setup.
        assert!(check_production(true, false, Some(DATABASE), "serve").is_ok());
    }

    #[test]
    fn production_refuses_demo_mode_and_sample_reset() {
        assert!(check_production(true, true, Some(DATABASE), "serve").is_err());
        assert!(check_production(true, false, Some(DATABASE), "reset-sample").is_err());
        assert!(check_production(true, false, Some(DATABASE), "seed-scale").is_err());
        // `seed-scale financial` and `seed-scale residential` are the same command to this guard (the mode is a second argument).
    }

    #[test]
    fn local_development_keeps_the_explicit_demo_fixture() {
        assert!(check_production(false, true, None, "reset-sample").is_ok());
        assert!(check_production(false, false, Some(DATABASE), "serve").is_ok());
    }
}

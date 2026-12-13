//! Estate settings: name, automation times and the editable pick lists.

use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::NaiveTime;
use sea_orm::{ActiveModelTrait, EntityTrait, Set, TransactionTrait};
use shared::api::ConfirmRequest;
use shared::ws::DataScope;
use shared::*;

use crate::entities::estate_setting;
use crate::error::{AppError, AppResult};
use crate::services::load_settings;
use crate::state::{AppState, CurrentUser};

/// `GET /api/settings`
pub async fn get(State(state): State<AppState>) -> AppResult<Json<EstateSettings>> {
    Ok(Json(load_settings(&state.db).await?))
}

/// Trims and checks the form; returns the cleaned settings.
pub fn clean(mut s: EstateSettings) -> Result<EstateSettings, AppError> {
    s.estate_name = s.estate_name.trim().to_string();
    if s.estate_name.is_empty() || s.estate_name.chars().count() > 80 {
        return Err(AppError::bad("Please enter the estate's name (up to 80 characters)."));
    }
    for (label, t) in [
        ("crew reset", &mut s.roster_reset_time),
        ("crew reminder", &mut s.roster_prompt_time),
        ("deadline check", &mut s.deadline_check_time),
        ("owner summary", &mut s.digest_time),
    ] {
        let parsed = NaiveTime::parse_from_str(t.trim(), "%H:%M")
            .map_err(|_| AppError::bad(format!("The {label} time must look like 07:00.")))?;
        *t = parsed.format("%H:%M").to_string();
    }
    let parsed = NaiveTime::parse_from_str(s.daily_backup_time.trim(), "%H:%M")
        .map_err(|_| AppError::bad("The daily database package time must look like 01:30."))?;
    s.daily_backup_time = parsed.format("%H:%M").to_string();
    if !(1..=60).contains(&s.daily_backup_keep) {
        return Err(AppError::bad("Keep between 1 and 60 daily database packages."));
    }
    let mut reasons: Vec<String> = Vec::new();
    for r in s.crew_move_reasons.iter().map(|r| r.trim()).filter(|r| !r.is_empty()) {
        if r.chars().count() > 80 {
            return Err(AppError::bad("Each crew move reason must be 80 characters or fewer."));
        }
        if !reasons.iter().any(|x| x.eq_ignore_ascii_case(r)) {
            reasons.push(r.to_string());
        }
    }
    if reasons.len() > 12 {
        return Err(AppError::bad("Keep the crew move reasons to 12 or fewer."));
    }
    s.crew_move_reasons = reasons;
    s.category_labels = s.category_labels.into_iter().map(|(k, v)| (k, v.trim().to_string())).filter(|(_, v)| !v.is_empty()).collect();
    s.event_type_labels = s.event_type_labels.into_iter().map(|(k, v)| (k, v.trim().to_string())).filter(|(_, v)| !v.is_empty()).collect();
    if s.category_labels.values().chain(s.event_type_labels.values()).any(|v| v.chars().count() > 40) {
        return Err(AppError::bad("Custom names must be 40 characters or fewer."));
    }
    Ok(s)
}

/// `PUT /api/settings` (Office Admin)
pub async fn update(State(state): State<AppState>, me: CurrentUser, Json(req): Json<EstateSettings>) -> AppResult<Json<EstateSettings>> {
    me.require(Permission::ManageSettings)?;
    let s = clean(req)?;
    let data = serde_json::to_value(&s).map_err(|e| AppError::bad(e.to_string()))?;
    let exists = estate_setting::Entity::find_by_id(1).one(&state.db).await?.is_some();
    let row = estate_setting::ActiveModel { id: Set(1), data: Set(data) };
    if exists {
        row.update(&state.db).await?;
    } else {
        row.insert(&state.db).await?;
    }
    // Switching a module on or off changes everyone's effective permissions.
    let was = crate::convert::CLINIC_ON.swap(s.clinic_enabled, std::sync::atomic::Ordering::Relaxed);
    if was != s.clinic_enabled {
        tracing::info!(by = %me.0.name, on = s.clinic_enabled, "clinic module switched");
        state.hub.changed(&[DataScope::Settings, DataScope::Users]).await;
    } else {
        state.hub.changed(&[DataScope::Settings]).await;
    }
    Ok(Json(s))
}

/// Clear data and Load sample data name what they confirm in the body
/// (`{"confirm":"clear-data"}`), so a stray or forged request changes nothing.
fn confirmed(body: Result<Json<ConfirmRequest>, JsonRejection>, action: &str) -> AppResult<()> {
    match body {
        Ok(Json(c)) if c.confirm == action => Ok(()),
        _ => Err(AppError::bad(format!("Confirm this first: send {{\"confirm\":\"{action}\"}}. Nothing was changed."))),
    }
}

/// In production, both resets and a restore first save the whole installation to
/// the backups folder, and refuse if that fails (`services::package::safety_copy`).
async fn safety_copy_first(state: &AppState, label: &str) -> AppResult<()> {
    if crate::auth::production() {
        let file = crate::services::package::safety_copy(&state.db, &state.upload_dir, label).await?;
        tracing::info!(file = %file.display(), "safety copy saved");
    }
    Ok(())
}

/// `POST /api/settings/sample-data` (Office Admin) — the sample estate replaces
/// the current one. People, sign-ins and settings stay.
pub async fn load_sample(State(state): State<AppState>, me: CurrentUser, body: Result<Json<ConfirmRequest>, JsonRejection>) -> AppResult<StatusCode> {
    me.require(Permission::ManageSettings)?;
    confirmed(body, "sample-data")?;
    safety_copy_first(&state, "before-sample-data").await?;
    crate::seed::load_sample(&state.db, me.0.id).await?;
    crate::services::domains::reconcile(&state.db).await?;
    crate::routes::maint::classification::reconcile(&state.db).await?;
    // The workforce sample comes with it, linked to the sample zones and jobs.
    crate::services::workforce_sample::load(&state.db).await?;
    // Then the Infractions sample, filed against those sample workers.
    let txn = state.db.begin().await?;
    crate::services::infractions_sample::load(&txn, &me.0).await?;
    txn.commit().await?;
    crate::auth::audit(&state.db, me.0.id, me.0.id, "Replaced the estate with the sample estate").await?;
    after_reset(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/settings/clear-data` (Office Admin) — an empty estate on a blank
/// map. People, sign-ins and settings stay.
pub async fn clear_data(State(state): State<AppState>, me: CurrentUser, body: Result<Json<ConfirmRequest>, JsonRejection>) -> AppResult<StatusCode> {
    me.require(Permission::ManageSettings)?;
    confirmed(body, "clear-data")?;
    safety_copy_first(&state, "before-clear-data").await?;
    crate::seed::clear(&state.db).await?;
    crate::auth::audit(&state.db, me.0.id, me.0.id, "Cleared the estate data (workforce snapshot taken first)").await?;
    after_reset(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Drops the uploads that belonged to the old estate and refreshes every open screen.
async fn after_reset(state: &AppState) {
    for folder in ["photos", "maps"] {
        if let Err(e) = tokio::fs::remove_dir_all(state.upload_dir.join(folder)).await {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, folder, "could not remove old uploads");
            }
        }
    }
    state.hub.changed(&DataScope::ALL).await;
    // Open portals hear only signals sent to them.
    crate::routes::workforce::refresh_portals(state, None).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_normalises_and_rejects() {
        let mut s = EstateSettings::default();
        s.roster_reset_time = "7:05".into();
        s.crew_move_reasons = vec!["  Rain ".into(), "rain".into(), "".into()];
        s.category_labels.insert(AlertCategory::MaterialDelay, "  ".into());
        let c = clean(s).unwrap();
        assert_eq!(c.roster_reset_time, "07:05");
        assert_eq!(c.crew_move_reasons, vec!["Rain".to_string()]);
        assert!(c.category_labels.is_empty());

        let mut bad = EstateSettings::default();
        bad.digest_time = "5pm".into();
        assert!(clean(bad).is_err());
    }

    #[tokio::test]
    async fn resets_and_restores_name_what_they_confirm() {
        use axum::extract::{FromRequest, Request};
        let ask = |c: &str| Ok(Json(ConfirmRequest { confirm: c.into() }));
        assert!(confirmed(ask("clear-data"), "clear-data").is_ok());
        assert!(confirmed(ask("sample-data"), "sample-data").is_ok());
        assert!(confirmed(ask("sample-data"), "clear-data").is_err());
        assert!(confirmed(ask(""), "clear-data").is_err());
        // A bare POST (no JSON body) is refused too.
        let bare = Json::<ConfirmRequest>::from_request(Request::new(axum::body::Body::empty()), &()).await;
        assert!(matches!(confirmed(bare, "clear-data"), Err(AppError::BadRequest(_))));

        let mut headers = HeaderMap::new();
        assert!(restore_confirmed(&headers).is_err());
        headers.insert("x-confirm", "yes".parse().unwrap());
        assert!(restore_confirmed(&headers).is_err());
        headers.insert("x-confirm", "restore".parse().unwrap());
        assert!(restore_confirmed(&headers).is_ok());
    }

    #[test]
    fn settings_round_trip_with_enum_keys() {
        let mut s = EstateSettings::default();
        s.category_labels.insert(AlertCategory::MaterialDelay, "Late delivery".into());
        let back: EstateSettings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(back.category_label(AlertCategory::MaterialDelay), "Late delivery");
        assert_eq!(back.category_label(AlertCategory::DesignDecision), "Design choice");
    }
}

/// Creating or restoring a database package needs settings and backup access
/// (in practice, the Office Admin). Clinic records go along even while the
/// Clinic module is off, so a restore never loses them. A package holds every
/// zone, so zone-limited roles never handle one, whatever they were granted.
fn require_package(me: &CurrentUser) -> AppResult<()> {
    me.require(Permission::ManageSettings)?;
    me.require(Permission::BackupWorkforce)?;
    if me.0.role.zone_scoped() {
        return Err(AppError::forbidden("Database packages hold the whole estate, so they are for the office."));
    }
    Ok(())
}

/// A restore names itself in `x-confirm: restore`; without it nothing is read.
fn restore_confirmed(headers: &HeaderMap) -> AppResult<()> {
    match headers.get("x-confirm").and_then(|v| v.to_str().ok()) {
        Some("restore") => Ok(()),
        _ => Err(AppError::bad("Confirm the restore first (send x-confirm: restore). Nothing was changed.")),
    }
}

/// `POST /api/settings/backup` — the whole database (estate, workforce, uploaded
/// files) as one package encrypted with the passphrase in `x-backup-passphrase`.
pub async fn backup_export(State(state): State<AppState>, me: CurrentUser, headers: HeaderMap) -> AppResult<Json<serde_json::Value>> {
    require_package(&me)?;
    let pass = crate::routes::workforce::passphrase(&headers).ok_or_else(|| AppError::bad("Choose a passphrase to protect the package."))?;
    let pkg = crate::services::package::build(&state.db, &state.upload_dir).await?;
    let sealed = tokio::task::spawn_blocking(move || crate::services::workforce::encrypt_agwcz(&pkg, &pass))
        .await
        .map_err(|e| AppError::bad(format!("The package stopped unexpectedly: {e}")))??;
    crate::auth::audit(&state.db, me.0.id, me.0.id, "Downloaded a database package").await?;
    tracing::info!(by = %me.0.name, "database package created");
    Ok(Json(sealed))
}

/// `GET /api/settings/backup-status` — whether the daily package is on, whether the
/// scheduler is running, the free space and the newest package of each kind.
/// Never a path or an OS error text.
pub async fn backup_status(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<shared::api::BackupStatus>> {
    require_package(&me)?;
    let s = load_settings(&state.db).await?;
    let on = crate::services::scheduler::daily_on(&s);
    let (free_bytes, total_bytes) = crate::services::package::disk_space(&state.upload_dir);
    Ok(Json(shared::api::BackupStatus {
        daily_on: on,
        daily_time: s.daily_backup_time.clone(),
        keep: s.daily_backup_keep,
        next_run: if on { crate::services::scheduler::next_run(&s.daily_backup_time, chrono::Local::now()) } else { None },
        scheduler_alive: crate::services::scheduler::alive(),
        free_bytes,
        total_bytes,
        latest: crate::services::package::latest_packages(&state.upload_dir),
    }))
}

/// `POST /api/settings/restore` — puts a package back (the raw file is the body,
/// with `x-confirm: restore`). Local login accounts are kept; a workforce
/// snapshot is taken first.
pub async fn backup_import(State(state): State<AppState>, me: CurrentUser, headers: HeaderMap, body: axum::body::Bytes) -> AppResult<Json<crate::services::package::Restored>> {
    require_package(&me)?;
    restore_confirmed(&headers)?;
    let pass = crate::routes::workforce::passphrase(&headers).ok_or_else(|| AppError::bad("Enter the passphrase the package was made with."))?;
    let env: serde_json::Value = serde_json::from_slice(&body).map_err(|_| AppError::bad("This file isn't a Service 5 Management database package."))?;
    if env.get("_isAgwcEncrypted").and_then(|v| v.as_bool()) != Some(true) {
        return Err(AppError::bad("Only encrypted packages can be restored."));
    }
    let pkg = tokio::task::spawn_blocking(move || crate::services::workforce::decrypt_agwcz(&env, &pass))
        .await
        .map_err(|e| AppError::bad(format!("The restore stopped unexpectedly: {e}")))??;
    // After the passphrase proved right (a wrong one fails above, writing nothing) and before anything changes.
    safety_copy_first(&state, "before-restore").await?;
    let report = crate::services::package::restore(&state.db, &state.upload_dir, pkg).await?;
    crate::auth::audit(&state.db, me.0.id, me.0.id, "Restored a database package").await?;
    state.hub.changed(&DataScope::ALL).await;
    crate::routes::workforce::refresh_portals(&state, None).await;
    tracing::info!(by = %me.0.name, workers = report.workers, files = report.files, "database package restored");
    Ok(Json(report))
}

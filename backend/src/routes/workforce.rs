//! Workforce (merged from Service 5 DB): the people directory, legacy backup
//! import, backup download and snapshots.
//!
//! Personnel records are encrypted at rest (`services::vault`), so every
//! filter, count and lookup here works on the decrypted records in Rust.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use sea_orm::{ConnectionTrait, DatabaseBackend, EntityTrait, Statement};
use serde_json::{json, Map, Value};
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::workforce::{self, ListPerson, Person};
use crate::state::{AppState, CurrentUser};

/// Health details stay with the clinic: the Medical column is blank without "Clinic ledger".
fn for_user(mut w: Worker, user: &CurrentUser) -> Worker {
    if !user.0.can(Permission::ManageClinic) {
        w.medical.clear();
    }
    w
}

fn text(p: &Value, k: &str) -> String {
    match p.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// People who see every worker: anyone not zone-scoped, and whoever manages the workforce.
fn unscoped(user: &CurrentUser) -> bool {
    !user.0.role.zone_scoped() || user.0.can(Permission::ManageWorkforce)
}

/// Which workers a Site Monitor may see and update: those whose Service 5 area
/// is mapped to one of their zones, or whose project group works on a job in
/// those zones. Everyone else sees everyone. `None` = no limit.
async fn visible_ids(state: &AppState, user: &CurrentUser, people: &[ListPerson]) -> AppResult<Option<HashSet<Uuid>>> {
    if unscoped(user) {
        return Ok(None);
    }
    let parents: HashMap<Uuid, Option<Uuid>> = crate::entities::spatial_area::Entity::find().all(&state.db).await?.into_iter().map(|a| (a.id, a.parent_id)).collect();
    let mine = |zone: Uuid| shared::access::works_in(&user.0, zone, |z| parents.get(&z).copied().flatten());
    let zone_of = |v: &Value, k: &str| v[k].as_str().and_then(|s| Uuid::parse_str(s).ok());
    let areas: HashSet<String> =
        workforce::list_records(&state.db, "area_zones").await?.into_iter().filter(|v| zone_of(v, "zone_id").is_some_and(mine)).filter_map(|v| v["id"].as_str().map(str::to_string)).collect();
    let job_zone: HashMap<Uuid, Uuid> = crate::entities::work_item::Entity::find().all(&state.db).await?.into_iter().map(|w| (w.id, w.area_id)).collect();
    let groups: HashSet<String> = workforce::list_records(&state.db, "group_links")
        .await?
        .into_iter()
        .filter(|v| zone_of(v, "work_item_id").and_then(|j| job_zone.get(&j).copied()).is_some_and(mine))
        .filter_map(|v| v["id"].as_str().map(str::to_string))
        .collect();
    Ok(Some(people.iter().filter(|x| {
        let p = x.profile();
        zone_of(p, "workAreaId").is_some_and(mine)
            || (p["deployableToJobsites"].as_bool() == Some(false) && zone_of(p, "assignedZoneId").is_some_and(mine))
            || areas.contains(&text(p, "area")) || groups.contains(&text(p, "projectGroup"))
    }).map(ListPerson::id).collect()))
}

/// Everyone this person may see, and whether that is limited to their zones (`visible_ids`).
pub(super) async fn visible_people(state: &AppState, user: &CurrentUser) -> AppResult<(Vec<ListPerson>, bool)> {
    let people = workforce::list_people(&state.db).await?;
    Ok(match visible_ids(state, user, &people).await? {
        Some(ids) => (people.into_iter().filter(|x| ids.contains(&x.id())).collect(), true),
        None => (people, false),
    })
}

/// Refuses a zone-scoped person a worker outside their zones (only that worker is read).
async fn require_visible(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<()> {
    if unscoped(user) {
        return Ok(());
    }
    let target: Vec<ListPerson> = workforce::list_person(&state.db, id).await?.into_iter().collect();
    match visible_ids(state, user, &target).await? {
        Some(ids) if !ids.contains(&id) => Err(AppError::forbidden("That person isn't in your zones. Ask the Office Admin to map their area to a zone.")),
        _ => Ok(()),
    }
}

/// Personal details fields the profile editor may change. Health ones need "Clinic ledger".
const PROFILE_FIELDS: &[&str] = &[
    "birthday", "civilStatus", "address", "residence", "workResidence", "language", "fatherName", "motherName", "spouseName",
    "spouseBirthday", "spouseContact", "spouseChurchDuty", "weddingDate", "children", "emergencyContact", "emergencyPhone",
    "emergencyRelationship", "skillLevel", "hourlyRate", "subDepartment", "specificTask", "tomorrowAssignment", "assignment",
    "visitationGroup", "visitationHousing", "visitationRole", "photoUrl", "project", "absentReason", "archiveCategory", "archiveReason",
    "jOrder", "trades", "tradeGroup", "assignedUnit", "disableStaleAlerts",
    // Service 5's personnel modal also edits these (Personal, Residence and Trade tabs).
    "name", "aNumber", "phone", "trade", "department", "projectGroup", "projectRole", "tradeRole", "caEligible",
    "spouseKasalSaIglesia", "spouseNagsasama", "deployableToJobsites", "assignedZoneId", "workAreaId", "area",
];
/// Clinic details inside attendance history entries (kept for the clinic only).
const HEALTH_ENTRY_FIELDS: &[&str] = &["chiefComplaint", "diagnosis", "medicalLogId", "vitals"];
const HEALTH_FIELDS: &[&str] = &["bloodType", "medicalNotes", "maintenanceMeds", "healthClearance", "medical", "healthAndClearance"];
/// All that "Visitations" may change in a profile without "Manage workforce": group membership.
const VISITATION_FIELDS: &[&str] = &["visitationGroup", "visitationRole"];

/// The first field a visitations-only save names beyond the group and role, if any. Never
/// compared with the stored value, so a refusal can't confirm a guess at a hidden field.
fn beyond_visitations(body: &Value) -> Option<&str> {
    body.as_object()?.keys().map(String::as_str).find(|k| !VISITATION_FIELDS.contains(k))
}

async fn person(state: &AppState, id: Uuid) -> AppResult<Person> {
    workforce::person(&state.db, id).await?.ok_or_else(|| AppError::not_found("worker"))
}

async fn one(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<Worker> {
    Ok(for_user(workforce::worker_of(&person(state, id).await?), user))
}

/// Merges fields into a stored person (`profile || patch`) and saves it encrypted.
/// Profile edits read the whole (encrypted) record and write it back, so two at
/// once would lose one of them; they take turns.
pub(super) static PATCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn patch(state: &AppState, id: Uuid, patch: &Value) -> AppResult<Person> {
    let _turn = PATCH_LOCK.lock().await;
    patch_locked(state, id, patch).await
}

/// `patch` for a caller that already holds `PATCH_LOCK`.
pub(super) async fn patch_locked(state: &AppState, id: Uuid, patch: &Value) -> AppResult<Person> {
    let mut x = person(state, id).await?;
    let mut patch = patch.clone();
    if let Some(fields) = patch.as_object_mut() {
        crate::services::workforce_zones::normalize_assignment(&state.db, fields, &x.p).await?;
        validate_deployment(state, fields, &x.p).await?;
    }
    if let (Some(p), Some(add)) = (x.p.as_object_mut(), patch.as_object()) {
        for (k, v) in add {
            p.insert(k.clone(), v.clone());
        }
    }
    workforce::save_person(&state.db, id, &x.p).await?;
    refresh_portals(state, Some(id)).await;
    Ok(x)
}

/// Live refresh for the portals of the active accounts linked to `worker`, or of every
/// active Maytungkulin after a change to many workers (None). Never fails the edit.
pub(super) async fn refresh_portals(state: &AppState, worker: Option<Uuid>) {
    use crate::entities::user;
    use sea_orm::{ColumnTrait, QueryFilter};
    let whose = match worker {
        Some(w) => user::Column::WorkerId.eq(w),
        None => user::Column::Role.eq(crate::convert::enc(&UserRole::Maytungkulin)),
    };
    match user::Entity::find().filter(whose).filter(user::Column::IsActive.eq(true)).all(&state.db).await {
        Ok(accounts) => {
            for a in accounts {
                state.hub.changed_for(a.id, &[DataScope::Workforce]).await;
            }
        }
        Err(e) => tracing::warn!(error = %e, "portal refresh skipped"),
    }
}

/// Canonical zone IDs are checked at the write boundary; the whole deployment
/// remains in the encrypted personnel profile alongside the other personal data.
async fn validate_deployment(state: &AppState, fields: &mut Map<String, Value>, current: &Value) -> AppResult<()> {
    if !fields.contains_key("deployableToJobsites") && !fields.contains_key("assignedZoneId") {
        return Ok(());
    }
    if fields.get("deployableToJobsites").is_some_and(|v| !v.is_boolean()) {
        return Err(AppError::bad("Deployable to jobsites must be Yes or No."));
    }
    let deployable = fields.get("deployableToJobsites").and_then(Value::as_bool)
        .or_else(|| current["deployableToJobsites"].as_bool())
        .unwrap_or_else(|| text(current, "department") == "Job-site Construction");
    if deployable {
        fields.insert("assignedZoneId".into(), Value::Null);
        return Ok(());
    }
    let value = fields.get("assignedZoneId").unwrap_or(&current["assignedZoneId"]);
    if value.is_null() || value.as_str() == Some("") {
        fields.insert("assignedZoneId".into(), Value::Null);
        return Ok(());
    }
    let id = value.as_str().and_then(|v| Uuid::parse_str(v).ok())
        .ok_or_else(|| AppError::bad("Choose an existing zone or sub-zone for this volunteer."))?;
    let zones = crate::entities::spatial_area::Entity::find().all(&state.db).await?;
    let mut cursor = Some(id);
    let mut seen = HashSet::new();
    let unchanged = current["assignedZoneId"].as_str().and_then(|v| Uuid::parse_str(v).ok()) == Some(id);
    while let Some(zone_id) = cursor {
        let zone = zones.iter().find(|a| a.id == zone_id)
            .ok_or_else(|| AppError::bad("That zone no longer exists. Choose an existing zone or sub-zone."))?;
        if !seen.insert(zone_id) || (zone.is_archived && !unchanged) {
            return Err(AppError::bad("Choose an active zone or sub-zone for this volunteer."));
        }
        cursor = zone.parent_id;
    }
    fields.insert("assignedZoneId".into(), json!(id));
    Ok(())
}

/// `GET /api/workers/{id}/photo` — the photo kept in the worker's record.
pub async fn photo(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<axum::response::Response> {
    use axum::response::IntoResponse;
    can_read_workforce(&user)?;
    require_visible(&state, &user, id).await?;
    let p = person(&state, id).await?.p;
    // Older Service 5 records keep the picture in `photo`.
    let url = ["photoUrl", "photo"].iter().map(|k| text(&p, k)).find(|u| u.starts_with("data:image/")).unwrap_or_default();
    let (head, data) = url.split_once(',').ok_or_else(|| AppError::not_found("photo"))?;
    let mime = head.strip_prefix("data:").and_then(|h| h.strip_suffix(";base64")).filter(|m| m.starts_with("image/")).ok_or_else(|| AppError::not_found("photo"))?;
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| AppError::not_found("photo"))?;
    Ok(([(axum::http::header::CONTENT_TYPE, mime.to_string()), (axum::http::header::CACHE_CONTROL, "private, max-age=300".to_string())], bytes).into_response())
}

/// `GET /api/workers/{id}/profile` — the personal details (health ones only with "Clinic ledger").
pub async fn profile(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<Value>> {
    user.require(Permission::ManageWorkforce)?;
    let mut p = person(&state, id).await?.p;
    let clinic = user.0.can(Permission::ManageClinic);
    if let Some(m) = p.as_object_mut() {
        m.remove("assignmentHistory");
        // The profile's Attendance tab shows the history; its clinic details stay with the clinic.
        if let Some(Value::Array(h)) = m.get_mut("attendanceHistory") {
            for e in h.iter_mut().filter_map(Value::as_object_mut).filter(|_| !clinic) {
                for k in HEALTH_ENTRY_FIELDS {
                    e.remove(*k);
                }
            }
        }
        if !clinic {
            for k in HEALTH_FIELDS {
                m.remove(*k);
            }
        }
    }
    Ok(Json(p))
}

/// `PUT /api/workers/{id}/profile` — saves personal details; other fields are ignored.
/// "Visitations" alone changes only someone's visitation group and role.
pub async fn save_profile(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(body): Json<Value>) -> AppResult<Json<Worker>> {
    require_any(&user, &[Permission::ManageWorkforce, Permission::ManageVisitations])?;
    if !user.0.can(Permission::ManageWorkforce) {
        require_visible(&state, &user, id).await?;
        if let Some(k) = beyond_visitations(&body) {
            return Err(AppError::forbidden(format!("Changing \u{201c}{k}\u{201d} needs \u{201c}Manage workforce\u{201d}. Visitations change only the visitation group and role.")));
        }
    }
    let clinic = user.0.can(Permission::ManageClinic);
    let mut fields = Map::new();
    for (k, v) in body.as_object().into_iter().flatten() {
        if PROFILE_FIELDS.contains(&k.as_str()) || (clinic && HEALTH_FIELDS.contains(&k.as_str())) {
            fields.insert(k.clone(), v.clone());
        }
    }
    if let Some(name) = fields.get("name") {
        let name = name.as_str().unwrap_or_default().trim().to_string();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(AppError::bad("Please enter the person's name (up to 120 characters)."));
        }
        fields.insert("name".into(), json!(name));
    }
    if let Some(a) = fields.get("aNumber").map(|a| a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string())) {
        let a = a.trim().trim_matches('"').to_string();
        if !a.is_empty() {
            if let Some(other) = workforce::list_people(&state.db).await?.into_iter().find(|x| x.id() != id && text(x.profile(), "aNumber") == a) {
                return Err(AppError::bad(format!("A# {a} already belongs to {}.", text(other.profile(), "name"))));
            }
        }
        fields.insert("aNumber".into(), json!(a));
    }
    if let Some(p) = fields.get("photoUrl").and_then(Value::as_str) {
        if !p.is_empty() && (!p.starts_with("data:image/") || p.len() > 3_000_000) {
            return Err(AppError::bad("The photo must be a picture under 2 MB."));
        }
    }
    // Health details changed through a profile are kept in the clinic audit trail too.
    let health: Vec<String> = fields.keys().filter(|k| HEALTH_FIELDS.contains(&k.as_str())).cloned().collect();
    let x = patch(&state, id, &Value::Object(fields)).await?;
    if !health.is_empty() {
        workforce::append(
            &state.db,
            "medical_audit_logs",
            json!({ "action": "saved", "recordId": id, "details": format!("profile: {}", health.join(", ")), "editedBy": user.0.name, "timestamp": chrono::Utc::now().to_rfc3339() }),
        )
        .await?;
    }
    announce(&state, None).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

#[derive(serde::Deserialize)]
pub struct AssignmentRequest {
    area: Option<String>,
    project: Option<String>,
    specific_task: Option<String>,
}

/// `PUT /api/workers/{id}/assignment` — the encoder's today edits (Service 5's
/// `updateWorkerAssignment`): each changed field is kept on the person and in their
/// `assignment`, they count as assigned today, the task clock restarts when the area
/// or task changes, and every change goes in the assignment log.
pub async fn set_assignment(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, headers: HeaderMap, Json(req): Json<AssignmentRequest>) -> AppResult<Json<Worker>> {
    user.require(Permission::ManageWorkforce)?;
    let turn = PATCH_LOCK.lock().await;
    let before = person(&state, id).await?.p;
    let now = chrono::Utc::now().to_rfc3339();
    let mut fields = Map::new();
    let mut assignment = before.get("assignment").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
    let mut changed = vec![];
    for (key, v) in [("area", &req.area), ("project", &req.project), ("specificTask", &req.specific_task)] {
        let Some(v) = v else { continue };
        let v = v.trim().to_string();
        let old = text(&before, key);
        if old != v {
            changed.push((key, old, v.clone()));
        }
        fields.insert(key.into(), json!(v));
        assignment[key] = json!(v);
    }
    assignment["updatedAt"] = json!(now);
    fields.insert("assignment".into(), assignment);
    fields.insert("isAssignedToday".into(), json!(true));
    fields.insert("updatedAt".into(), json!(now));
    if changed.iter().any(|(k, _, _)| *k == "area" || *k == "specificTask") {
        fields.insert("taskStartedAt".into(), json!(now));
    }
    let x = patch_locked(&state, id, &Value::Object(fields)).await?;
    drop(turn);
    for (field, old, new) in changed {
        workforce::append(
            &state.db,
            "assignment_log",
            json!({ "aNumber": text(&x.p, "aNumber"), "workerName": text(&x.p, "name"), "date": today(), "field": field, "oldValue": old, "newValue": new,
                    "timestamp": chrono::Utc::now().timestamp_millis(), "by": user.0.name }),
        )
        .await?;
    }
    announce(&state, Some(&headers)).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

#[derive(serde::Deserialize)]
pub struct ArchiveRequest {
    #[serde(default)]
    category: String,
    #[serde(default)]
    date: String,
    #[serde(default)]
    remarks: String,
}

/// A date the form sent, or today.
fn date_or_today(d: &str) -> String {
    match chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d") {
        Ok(_) => d.trim().to_string(),
        Err(_) => today(),
    }
}

/// `POST /api/workers/{id}/archive` — Service 5's separation: the person is marked
/// absent for good, unassigned, without a job order, and the move is logged.
pub async fn archive(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ArchiveRequest>) -> AppResult<Json<Worker>> {
    user.require(Permission::ManageWorkforce)?;
    let category = req.category.trim();
    if !["Dismissed", "Retired", "Deceased"].contains(&category) {
        return Err(AppError::bad("Please choose a separation category: Dismissed, Retired or Deceased."));
    }
    let date = date_or_today(&req.date);
    let remarks = req.remarks.trim();
    let x = patch(
        &state,
        id,
        &json!({
            "archived": true, "isArchived": true, "archiveCategory": category, "archiveReason": category,
            "archivedAt": date, "archivedRemarks": remarks, "dailyStatus": "Absent", "status": "Absent",
            "absentReason": category, "isAssignedToday": false, "jOrder": "NO", "area": "", "project": "", "specificTask": "",
        }),
    )
    .await?;
    workforce::append(
        &state.db,
        "assignment_log",
        json!({ "timestamp": chrono::Utc::now().timestamp_millis(), "workerName": text(&x.p, "name"), "aNumber": text(&x.p, "aNumber"),
                "action": "archive", "category": category, "date": date, "remarks": remarks }),
    )
    .await?;
    announce(&state, None).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

#[derive(serde::Deserialize)]
pub struct ReemployRequest {
    #[serde(default)]
    date: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    project_group: String,
    #[serde(default)]
    remarks: String,
}

/// `POST /api/workers/{id}/reemploy` — brings an archived person back, with a
/// starting status, optionally a new project group, and job orders allowed again.
pub async fn reemploy(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReemployRequest>) -> AppResult<Json<Worker>> {
    user.require(Permission::ManageWorkforce)?;
    let status = match req.status.trim() {
        "" | "Present" => "Present",
        "Absent" => "Absent",
        "Passes" => "Passes",
        _ => return Err(AppError::bad("The starting status must be Present, Absent or Passes.")),
    };
    let date = date_or_today(&req.date);
    let prior = text(&person(&state, id).await?.p, "archiveCategory");
    let mut fields = json!({
        "archived": false, "isArchived": false, "archiveCategory": "", "archiveReason": "", "dailyStatus": status, "status": status,
        "absentReason": "", "jOrder": "", "reemployedAt": date, "reemployedRemarks": req.remarks.trim(),
    });
    if !req.project_group.trim().is_empty() {
        fields["projectGroup"] = json!(req.project_group.trim());
    }
    let x = patch(&state, id, &fields).await?;
    workforce::append(
        &state.db,
        "assignment_log",
        json!({ "timestamp": chrono::Utc::now().timestamp_millis(), "workerName": text(&x.p, "name"), "aNumber": text(&x.p, "aNumber"),
                "action": "reemploy", "priorCategory": if prior.is_empty() { "Dismissed".to_string() } else { prior }, "date": date,
                "status": status, "remarks": req.remarks.trim() }),
    )
    .await?;
    announce(&state, None).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

fn counts(items: impl Iterator<Item = String>, blank: &str) -> Vec<(String, u32)> {
    let mut m: HashMap<String, u32> = HashMap::new();
    for i in items {
        *m.entry(if i.is_empty() { blank.to_string() } else { i }).or_default() += 1;
    }
    let mut v: Vec<(String, u32)> = m.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// `GET /api/workforce/summary` — the workforce dashboard (a Site Monitor's zones only).
pub async fn summary(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<WorkforceSummary>> {
    can_read_workforce(&user)?;
    let (people, scoped) = visible_people(&state, &user).await?;
    // The attendance log names people by A#, so a zone-limited trend counts theirs only.
    let theirs: Option<HashSet<String>> = scoped.then(|| people.iter().map(|x| text(x.profile(), "aNumber")).collect());
    let active: Vec<Worker> = people.iter().map(ListPerson::worker).filter(|w| !w.archived).collect();
    let trades = counts(active.iter().map(|w| w.trade.clone()), "No trade");
    let departments = counts(active.iter().map(|w| w.department.clone()), "No department");
    let since = (chrono::Local::now().date_naive() - chrono::Duration::days(13)).format("%Y-%m-%d").to_string();
    let mut days: BTreeMap<String, (HashSet<String>, HashSet<String>)> = BTreeMap::new();
    for e in workforce::list_records(&state.db, "attendance_log").await? {
        let d = text(&e, "date");
        if d < since || theirs.as_ref().is_some_and(|a| !a.contains(&text(&e, "aNumber"))) {
            continue;
        }
        let slot = days.entry(d).or_default();
        match text(&e, "newStatus").as_str() {
            "Absent" => {
                slot.0.insert(text(&e, "aNumber"));
            }
            "Passes" | "On Pass" => {
                slot.1.insert(text(&e, "aNumber"));
            }
            _ => {}
        }
    }
    let trend = days.into_iter().map(|(d, (a, p))| (d, a.len() as u32, p.len() as u32)).collect();
    let month = chrono::Local::now().format("-%m-").to_string();
    let mut birthdays: Vec<(String, String)> = active.iter().filter(|w| w.birthday.contains(&month)).map(|w| (w.name.clone(), w.birthday.clone())).collect();
    birthdays.sort_by(|a, b| a.1.get(8..10).cmp(&b.1.get(8..10)));
    Ok(Json(WorkforceSummary { trades, departments, trend, birthdays }))
}

/// `GET /api/workforce/family-roster` — everyone's personal details for the
/// printed reports (family roster, records update forms). Health details only
/// with "Clinic ledger"; any other workforce grant gets names and numbers only.
/// A Site Monitor or Office Staff gets their zones' people (`visible_ids`).
pub async fn family_roster(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Value>>> {
    can_read_workforce(&user)?;
    let full = user.0.can(Permission::ManageWorkforce) || user.0.can(Permission::PrintWorkforce);
    let clinic = user.0.can(Permission::ManageClinic);
    let (people, _) = visible_people(&state, &user).await?;
    let mut out: Vec<Value> = people
        .into_iter()
        .filter_map(|x| {
            let w = x.worker();
            if w.archived {
                return None;
            }
            let id = x.id();
            let mut p = if full { x.into_profile() } else { json!({}) };
            let m = p.as_object_mut()?;
            for k in ["attendanceHistory", "assignmentHistory", "photoUrl"] {
                m.remove(k);
            }
            // An older record's `photo` is only its data URL header in the list copy; the link below replaces it.
            if m.get("photo").and_then(Value::as_str).is_some_and(|s| s.starts_with("data:")) {
                m.remove("photo");
            }
            if !clinic {
                for k in HEALTH_FIELDS {
                    m.remove(*k);
                }
            }
            m.insert("id".into(), json!(id));
            m.insert("name".into(), json!(w.name));
            m.insert("aNumber".into(), json!(w.a_number));
            m.insert("group".into(), json!(w.project_group));
            m.insert("trade".into(), json!(w.trade));
            // Service 5's print templates show photos; send a link, not the picture itself.
            if full && w.has_photo {
                m.insert("photoUrl".into(), json!(format!("/api/workers/{id}/photo")));
            }
            Some(p)
        })
        .collect();
    out.sort_by_key(|p| (text(p, "group"), text(p, "name").to_lowercase()));
    Ok(Json(out))
}

/// `GET /api/workers` — everyone who manages crew can see the list.
pub async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Worker>>> {
    can_read_workforce(&user)?;
    let (people, _) = visible_people(&state, &user).await?;
    let mut out: Vec<Worker> = people.iter().map(|x| for_user(x.worker(), &user)).collect();
    out.sort_by_key(|w| (w.archived, w.name.to_lowercase()));
    Ok(Json(out))
}

fn legacy(s: WorkerStatus) -> &'static str {
    match s {
        WorkerStatus::Present => "Present",
        WorkerStatus::Absent => "Absent",
        WorkerStatus::OnPass => "Passes",
    }
}

/// Checks the form and returns the Service 5-style fields kept in the record.
async fn check(state: &AppState, req: &SaveWorkerRequest, id: Option<Uuid>) -> AppResult<Value> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(AppError::bad("Please enter the person's name (up to 120 characters)."));
    }
    let a = req.a_number.trim();
    if !a.is_empty() {
        if let Some(other) = workforce::list_people(&state.db).await?.into_iter().find(|x| Some(x.id()) != id && text(x.profile(), "aNumber") == a) {
            return Err(AppError::bad(format!("A# {a} already belongs to {}.", text(other.profile(), "name"))));
        }
    }
    let mut fields = json!({
        "aNumber": a, "name": name, "phone": req.phone.trim(), "trade": req.trade.trim(), "department": req.department.trim(),
        "area": req.area.trim(), "projectGroup": req.project_group.trim(), "groupRole": req.group_role.trim(),
        "dailyStatus": legacy(req.status), "status": legacy(req.status), "archived": req.archived, "isArchived": req.archived,
    });
    if let Some(area_id) = req.work_area_id {
        fields["workAreaId"] = json!(area_id);
    }
    if id.is_none() {
        crate::services::workforce_zones::normalize_assignment(&state.db, fields.as_object_mut().unwrap(), &Value::Null).await?;
    }
    if let Some(deployable) = req.deployable_to_jobsites {
        fields["deployableToJobsites"] = json!(deployable);
        fields["assignedZoneId"] = json!(req.assigned_zone_id);
        // Updates are checked while holding PATCH_LOCK, against the current record.
        if id.is_none() {
            validate_deployment(state, fields.as_object_mut().unwrap(), &Value::Null).await?;
        }
    } else if id.is_none() {
        fields["deployableToJobsites"] = json!(req.department.trim() == "Job-site Construction");
        fields["assignedZoneId"] = Value::Null;
    }
    Ok(fields)
}

/// `POST /api/workers`
pub async fn create(State(state): State<AppState>, user: CurrentUser, Json(req): Json<SaveWorkerRequest>) -> AppResult<Json<Worker>> {
    user.require(Permission::ManageWorkforce)?;
    let id = Uuid::new_v4();
    let mut p = check(&state, &req, None).await?;
    p["workerId"] = json!(id);
    workforce::save_person(&state.db, id, &p).await?;
    announce(&state, None).await;
    Ok(Json(one(&state, &user, id).await?))
}

/// `PUT /api/workers/{id}` — the Service 5 fields stay in step.
pub async fn update(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<SaveWorkerRequest>) -> AppResult<Json<Worker>> {
    user.require(Permission::ManageWorkforce)?;
    person(&state, id).await?;
    let fields = check(&state, &req, Some(id)).await?;
    let x = patch(&state, id, &fields).await?;
    announce(&state, None).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

/// Tells every open screen that workforce data changed; the sending device
/// (its `x-client-id`) ignores its own echo.
async fn announce(state: &AppState, headers: Option<&HeaderMap>) {
    let origin = headers.and_then(|h| h.get("x-client-id")).and_then(|v| v.to_str().ok());
    state.hub.changed_from(&[DataScope::Workforce], origin).await;
}

/// Any workforce module (or managing crew, or the clinic) needs the people list and the shared lists.
const WORKFORCE_MODULES: &[Permission] = &[
    Permission::ManageWorkforce, Permission::ManageCrew, Permission::ViewWorkforceReports, Permission::ManageDuty, Permission::ManageOvertime,
    Permission::ManageVisitations, Permission::ManageSignatories, Permission::PrintWorkforce, Permission::BackupWorkforce, Permission::ManageClinic,
];

fn can_read_workforce(user: &CurrentUser) -> AppResult<()> {
    if WORKFORCE_MODULES.iter().any(|p| user.0.can(*p)) {
        return Ok(());
    }
    user.require(Permission::ManageCrew)
}

/// Marking attendance and moving people: the workforce modules, but not the clinic alone.
fn can_update_crew(user: &CurrentUser) -> AppResult<()> {
    if WORKFORCE_MODULES.iter().any(|p| *p != Permission::ManageClinic && user.0.can(*p)) {
        return Ok(());
    }
    user.require(Permission::ManageCrew)
}

/// Backups, imports and snapshots hold every worker, so they stay with the office.
fn whole_estate(user: &CurrentUser) -> AppResult<()> {
    user.require(Permission::BackupWorkforce)?;
    if user.0.role.zone_scoped() {
        return Err(AppError::forbidden("Workforce backups, imports and snapshots cover the whole estate, so they are for the office."));
    }
    Ok(())
}

fn require_any(user: &CurrentUser, perms: &[Permission]) -> AppResult<()> {
    match perms.iter().find(|p| user.0.can(**p)) {
        Some(_) => Ok(()),
        None => user.require(perms[0]),
    }
}

/// The module that may change a list.
fn module_of(collection: &str) -> Permission {
    match collection {
        "duty_areas" | "duty_schedules" => Permission::ManageDuty,
        "ot_entries" => Permission::ManageOvertime,
        "visitations" | "visitation_groups" | "ministers" => Permission::ManageVisitations,
        "signatories" => Permission::ManageSignatories,
        _ => Permission::ManageWorkforce,
    }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// `PUT /api/workers/{id}/status` — marks today's attendance and logs it.
pub async fn set_status(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, headers: HeaderMap, Json(req): Json<WorkerStatusRequest>) -> AppResult<Json<Worker>> {
    can_update_crew(&user)?;
    require_visible(&state, &user, id).await?;
    let w = one(&state, &user, id).await?;
    if w.status == req.status {
        return Ok(Json(w));
    }
    let reason = req.reason.trim().to_string();
    let x = patch(&state, id, &json!({ "dailyStatus": legacy(req.status), "status": legacy(req.status), "absentReason": reason })).await?;
    workforce::append(
        &state.db,
        "attendance_log",
        json!({ "aNumber": w.a_number, "workerName": w.name, "date": today(), "oldStatus": legacy(w.status), "newStatus": legacy(req.status),
                "reason": reason, "timestamp": chrono::Utc::now().timestamp_millis(), "by": user.0.name }),
    )
    .await?;
    announce(&state, Some(&headers)).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

/// `PUT /api/workers/{id}/reassign` (Shift+R) — moves someone to another group,
/// area or department; each change goes in the assignment log.
pub async fn reassign(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>, Json(req): Json<ReassignRequest>) -> AppResult<Json<Worker>> {
    can_update_crew(&user)?;
    require_visible(&state, &user, id).await?;
    let w = one(&state, &user, id).await?;
    let changes = [("projectGroup", &w.project_group, req.project_group.trim()), ("area", &w.area, req.area.trim()), ("department", &w.department, req.department.trim())];
    if changes.iter().all(|(_, old, new)| old.as_str() == *new) {
        return Ok(Json(w));
    }
    let x = patch(&state, id, &json!({ "projectGroup": req.project_group.trim(), "area": req.area.trim(), "department": req.department.trim() })).await?;
    for (field, old, new) in changes.iter().filter(|(_, old, new)| old.as_str() != *new) {
        workforce::append(
            &state.db,
            "assignment_log",
            json!({ "aNumber": w.a_number, "workerName": w.name, "date": today(), "field": field, "oldValue": old, "newValue": new,
                    "reason": req.reason.trim(), "timestamp": chrono::Utc::now().timestamp_millis(), "by": user.0.name }),
        )
        .await?;
    }
    announce(&state, None).await;
    Ok(Json(for_user(workforce::worker_of(&x), &user)))
}

/// `GET /api/workforce/groups` — every project group with today's head-count
/// and the job it is linked to.
pub async fn groups(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<WorkGroup>>> {
    can_read_workforce(&user)?;
    let links: HashMap<String, Uuid> = workforce::list_records(&state.db, "group_links")
        .await?
        .into_iter()
        .filter_map(|v| Some((v["id"].as_str()?.to_string(), Uuid::parse_str(v["work_item_id"].as_str()?).ok()?)))
        .collect();
    let mut by: BTreeMap<String, WorkGroup> = BTreeMap::new();
    for w in workforce::list_people(&state.db).await?.iter().map(ListPerson::worker).filter(|w| !w.archived && !w.project_group.is_empty()) {
        let g = by.entry(w.project_group.clone()).or_insert_with(|| WorkGroup { name: w.project_group.clone(), total: 0, present: 0, absent: 0, on_pass: 0, work_item_id: None });
        g.total += 1;
        match w.status {
            WorkerStatus::Present => g.present += 1,
            WorkerStatus::Absent => g.absent += 1,
            WorkerStatus::OnPass => g.on_pass += 1,
        }
    }
    let mut out: Vec<WorkGroup> = by.into_values().collect();
    // Groups Service 5 knows about but nobody is in right now still show up.
    for meta in workforce::list_records(&state.db, "project_groups_meta").await? {
        for name in meta.as_object().into_iter().flat_map(|m| m.keys()).filter(|k| !matches!(k.as_str(), "id" | "updatedAt" | "_clientId")) {
            if !out.iter().any(|g| &g.name == name) {
                out.push(WorkGroup { name: name.clone(), total: 0, present: 0, absent: 0, on_pass: 0, work_item_id: None });
            }
        }
    }
    for g in out.iter_mut() {
        g.work_item_id = links.get(&g.name).copied();
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(Json(out))
}

/// `PUT /api/workforce/groups` — links a project group to a job.
pub async fn link_group(State(state): State<AppState>, user: CurrentUser, Json(req): Json<GroupLinkRequest>) -> AppResult<Json<Vec<WorkGroup>>> {
    user.require(Permission::ManageWorkforce)?;
    let name = req.group.trim();
    if name.is_empty() {
        return Err(AppError::bad("Choose a project group."));
    }
    // The project it joins and the one it leaves: their workspace, and zones for zone-limited staff.
    let leaving = workforce::list_records(&state.db, "group_links")
        .await?
        .into_iter()
        .find(|v| v["id"].as_str() == Some(name))
        .and_then(|v| Uuid::parse_str(v["work_item_id"].as_str()?).ok());
    for job in req.work_item_id.into_iter().chain(leaving) {
        // A removed project no longer holds the group; one in a hidden workspace still does.
        let removed = Some(job) == leaving
            && Some(job) != req.work_item_id
            && crate::entities::work_item::Entity::find_by_id(job).one(&state.db).await?.is_none();
        if !removed {
            user.require_job(&state.db, job).await?;
        }
    }
    match req.work_item_id {
        Some(job) => {
            workforce::put_record(&state.db, "group_links", name, json!({ "work_item_id": job }), None).await?;
        }
        None => workforce::delete_record(&state.db, "group_links", name).await?,
    }
    announce(&state, None).await;
    groups(State(state), user).await
}

/// Who may touch a collection: clinic lists need "Clinic ledger"; the rest
/// can be read by crew managers and changed by workforce managers.
fn check_collection(user: &CurrentUser, collection: &str, write: bool) -> AppResult<()> {
    if !workforce::known(collection) {
        return Err(AppError::not_found("list"));
    }
    if workforce::CLINIC.contains(&collection) {
        if write && collection == "medical_audit_logs" {
            return Err(AppError::bad("The medical audit trail can't be edited."));
        }
        return user.require(Permission::ManageClinic);
    }
    if write && collection == "group_links" {
        // `link_group` checks the projects joined and left (D-27); this route would skip that.
        return Err(AppError::forbidden("Link a project group to its job on the Project Groups page."));
    }
    if write {
        user.require(module_of(collection))
    } else {
        can_read_workforce(user)
    }
}

/// Every clinic change leaves a line in the medical audit trail.
async fn audit_clinic(state: &AppState, user: &CurrentUser, collection: &str, id: &str, action: &str) -> AppResult<()> {
    if workforce::CLINIC.contains(&collection) {
        workforce::append(
            &state.db,
            "medical_audit_logs",
            json!({ "action": action, "recordId": id, "details": collection, "editedBy": user.0.name, "timestamp": chrono::Utc::now().to_rfc3339() }),
        )
        .await?;
    }
    Ok(())
}

/// `GET /api/workforce/records/{collection}`
pub async fn records(State(state): State<AppState>, user: CurrentUser, Path(collection): Path<String>) -> AppResult<Json<Vec<Value>>> {
    check_collection(&user, &collection, false)?;
    let mut records = workforce::list_records(&state.db, &collection).await?;
    if collection == "project_groups_meta" {
        for record in &mut records { crate::services::workforce_zones::group_areas(&state.db, record, false).await?; }
    }
    Ok(Json(records))
}

/// `PUT /api/workforce/records/{collection}/{id}` — last write wins.
pub async fn put_record(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((collection, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(mut data): Json<Value>,
) -> AppResult<Json<Value>> {
    check_collection(&user, &collection, true)?;
    if collection == "area_zones" {
        crate::services::workforce_zones::validate_link(&state.db, &data).await?;
    }
    if collection == "project_groups_meta" {
        crate::services::workforce_zones::group_areas(&state.db, &mut data, true).await?;
    }
    let client = headers.get("x-client-id").and_then(|v| v.to_str().ok());
    let saved = workforce::put_record(&state.db, &collection, &id, data, client).await?;
    audit_clinic(&state, &user, &collection, &id, "saved").await?;
    announce(&state, Some(&headers)).await;
    Ok(Json(saved))
}

/// `DELETE /api/workforce/records/{collection}/{id}`
pub async fn delete_record(State(state): State<AppState>, user: CurrentUser, Path((collection, id)): Path<(String, String)>) -> AppResult<axum::http::StatusCode> {
    check_collection(&user, &collection, true)?;
    workforce::delete_record(&state.db, &collection, &id).await?;
    audit_clinic(&state, &user, &collection, &id, "deleted").await?;
    announce(&state, None).await;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// The passphrase arrives hex-encoded (UTF-8 bytes) so any characters survive the header.
pub fn passphrase(headers: &HeaderMap) -> Option<String> {
    headers.get("x-backup-passphrase").and_then(|v| v.to_str().ok()).and_then(|h| {
        let bytes: Option<Vec<u8>> = (0..h.len()).step_by(2).map(|i| h.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect();
        String::from_utf8(bytes?).ok()
    })
}

/// `POST /api/workforce/import` — any Service 5 backup, `.agwcz`, `service5.db`,
/// or our own backup, as the raw body. A snapshot is taken first, so it can be undone.
pub async fn import(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(req): Query<ImportOptions>,
    headers: HeaderMap,
    bytes: Bytes,
) -> AppResult<Json<WorkforceImportReport>> {
    whole_estate(&user)?;
    if bytes.is_empty() {
        return Err(AppError::bad("The file was empty. Please choose the backup again."));
    }
    let pass = passphrase(&headers);
    // Key derivation is deliberately slow (600,000 rounds), so keep it off the async workers.
    let data = tokio::task::spawn_blocking(move || workforce::read(&bytes, pass.as_deref()))
        .await
        .map_err(|e| AppError::bad(format!("The import stopped unexpectedly: {e}")))??;
    let resolutions: Map<String, Value> = serde_json::from_str(&req.resolutions).unwrap_or_default();
    let report = workforce::import(&state.db, data, req.mode, req.allow_empty, &resolutions).await?;
    announce(&state, None).await;
    refresh_portals(&state, None).await;
    tracing::info!(by = %user.0.name, file = %req.file_name, detected = %report.detected, workers = report.workers, "workforce import");
    Ok(Json(report))
}

/// `POST /api/workforce/import/preview` — Service 5's merge review: what merging the
/// file would bring (new people, new attendance, newer sections) and the collisions to decide.
pub async fn import_preview(State(state): State<AppState>, user: CurrentUser, headers: HeaderMap, bytes: Bytes) -> AppResult<Json<Value>> {
    whole_estate(&user)?;
    if bytes.is_empty() {
        return Err(AppError::bad("The file was empty. Please choose the backup again."));
    }
    let pass = passphrase(&headers);
    let data = tokio::task::spawn_blocking(move || workforce::read(&bytes, pass.as_deref()))
        .await
        .map_err(|e| AppError::bad(format!("The check stopped unexpectedly: {e}")))??;
    let local: Vec<Value> = workforce::people(&state.db).await?.into_iter().map(|x| { let mut p = x.p; p["workerId"] = json!(x.id.to_string()); p }).collect();
    let mut a = crate::services::sync_merge::analyze(&local, &data.workers, &data.source_device, &data.exported_at);
    a["detected"] = json!(data.label);
    a["collections"] = json!(data.collections.iter().map(|(c, v)| (c.clone(), v.len())).collect::<Vec<_>>());
    Ok(Json(a))
}

/// `GET /api/workforce/export` — one file with every workforce record, encrypted
/// with the passphrase in `x-backup-passphrase` (`.agwcz`, the format Service 5 uses).
pub async fn export(State(state): State<AppState>, user: CurrentUser, Query(q): Query<ExportQuery>, headers: HeaderMap) -> AppResult<Json<Value>> {
    whole_estate(&user)?;
    let mut all = workforce::export(&state.db).await?;
    // Selective backup (Service 5's backup picker): keep only the chosen lists.
    if let (Some(keep), Some(m)) = (q.collections.as_deref().filter(|c| !c.is_empty()), all.as_object_mut()) {
        let keep: Vec<&str> = keep.split(',').map(str::trim).collect();
        m.retain(|k, _| matches!(k.as_str(), "format" | "version" | "exportedAt") || keep.contains(&k.as_str()));
    }
    // Personnel data only leaves the server encrypted.
    let pass = passphrase(&headers).ok_or_else(|| AppError::bad("Choose a passphrase (at least 8 characters) to encrypt the backup."))?;
    let sealed = tokio::task::spawn_blocking(move || workforce::encrypt_agwcz(&all, &pass)).await.map_err(|e| AppError::bad(e.to_string()))??;
    Ok(Json(sealed))
}

#[derive(serde::Deserialize)]
pub struct ExportQuery {
    collections: Option<String>,
}

/// `POST /api/workforce/start-day` — Service 5's "Start New Day": staged
/// assignments (tomorrow's) become today's; everyone else is unassigned.
/// A snapshot is taken first so it can be undone.
pub async fn start_day(State(state): State<AppState>, user: CurrentUser, headers: HeaderMap) -> AppResult<Json<Value>> {
    user.require(Permission::ManageWorkforce)?;
    workforce::snapshot(&state.db, "before Start New Day").await?;
    let today = today();
    let mut applied = 0;
    for mut x in workforce::people(&state.db).await? {
        if workforce::worker_of(&x).archived {
            continue;
        }
        let area = text(&x.p, "area");
        let tm = x.p.get("tomorrowAssignment").cloned().unwrap_or(Value::Null);
        let due = staged(&tm, &today);
        let mut fields = match &due {
            Some(st) => {
                applied += 1;
                let field = |k: &str, cur: &str| st.get(k).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| cur.to_string());
                let legacy = st.get("dailyStatus").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("Present").to_string();
                json!({ "area": field("area", &area), "project": field("project", ""), "specificTask": field("specificTask", ""), "dailyStatus": legacy, "status": legacy,
                        "absentReason": field("absentReason", ""), "isAssignedToday": st.get("isAssigned").and_then(Value::as_bool).unwrap_or(true),
                        "taskStartedAt": st.get("encodedAt").cloned().unwrap_or(json!(chrono::Utc::now().to_rfc3339())) })
            }
            None => json!({ "isAssignedToday": false }),
        };
        if let Some(zone) = due.as_ref().and_then(|st| st.get("workAreaId")) {
            fields["workAreaId"] = zone.clone();
        }
        crate::services::workforce_zones::normalize_assignment(&state.db, fields.as_object_mut().unwrap(), &x.p).await?;
        if let Some(p) = x.p.as_object_mut() {
            // A staging dated after today stays put for its own day.
            if due.is_some() {
                p.remove("tomorrowAssignment");
            }
            for (k, v) in fields.as_object().into_iter().flatten() {
                p.insert(k.clone(), v.clone());
            }
        }
        workforce::save_person(&state.db, x.id, &x.p).await?;
    }
    announce(&state, Some(&headers)).await;
    refresh_portals(&state, None).await;
    Ok(Json(json!({ "applied": applied })))
}

/// Tomorrow's assignment if it is due today (or undated): Service 5's object
/// form, or the plain task text older SiteMonitor builds saved.
fn staged(tm: &Value, today: &str) -> Option<Map<String, Value>> {
    match tm {
        Value::Object(o) if o.get("date").and_then(Value::as_str).is_none_or(|d| d.is_empty() || d <= today) => Some(o.clone()),
        Value::String(task) if !task.trim().is_empty() => Some(Map::from_iter([("specificTask".to_string(), json!(task))])),
        _ => None,
    }
}

/// `POST /api/workers/delete` — permanent removal (Service 5's "Delete selected").
/// A snapshot is taken first so a mistake can be restored.
pub async fn delete_workers(State(state): State<AppState>, user: CurrentUser, headers: HeaderMap, Json(req): Json<DeleteWorkersRequest>) -> AppResult<Json<Value>> {
    user.require(Permission::ManageWorkforce)?;
    if req.ids.is_empty() {
        return Err(AppError::bad("Choose who to delete."));
    }
    let who = if req.ids.len() == 1 { "1 person".to_string() } else { format!("{} people", req.ids.len()) };
    workforce::snapshot(&state.db, &format!("before deleting {who}")).await?;
    let mut deleted = 0;
    for id in &req.ids {
        deleted += state.db.execute(stmt("DELETE FROM workers WHERE id = $1", vec![(*id).into()])).await?.rows_affected();
    }
    announce(&state, Some(&headers)).await;
    refresh_portals(&state, None).await;
    Ok(Json(json!({ "deleted": deleted })))
}

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

/// Who was on which project each day: (date, project, A#, name, status, task),
/// the newest record per person and day winning. `theirs`: only these A#s.
fn roster_rows(days: Vec<(String, Vec<Value>)>, theirs: Option<&HashSet<String>>) -> Vec<Value> {
    let mut best: BTreeMap<(String, String), Value> = BTreeMap::new();
    for (d, workers) in days {
        for w in workers {
            let (p, a) = (text(&w, "project"), text(&w, "aNumber"));
            if p.is_empty() || a.is_empty() || theirs.is_some_and(|t| !t.contains(&a)) {
                continue;
            }
            let status = if text(&w, "dailyStatus").is_empty() { text(&w, "status") } else { text(&w, "dailyStatus") };
            best.insert((d.clone(), a.clone()), json!({ "date": d, "project": p, "aNumber": a, "name": text(&w, "name"), "status": status, "task": text(&w, "specificTask") }));
        }
    }
    let mut out: Vec<Value> = best.into_values().collect();
    out.sort_by(|a, b| text(b, "date").cmp(&text(a, "date")).then(text(a, "project").cmp(&text(b, "project"))).then(text(a, "name").cmp(&text(b, "name"))));
    out
}

/// `GET /api/workforce/project-history` — who was on each project, day by day,
/// from the daily snapshots and today (Service 5's "Project Roster History").
/// `GET /api/workforce/dependability` — each person's attendance records, the way
/// Service 5's analytics reads them (`queryWorkerSnapshots`): their attendance
/// history, or else the daily snapshots. No clinic details.
pub async fn dependability(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Value>>> {
    require_any(&user, &[Permission::ManageWorkforce, Permission::ViewWorkforceReports])?;
    let snaps = workforce::list_records(&state.db, "history").await?;
    let ts_of = |v: &Value, date: &str| match &v["timestamp"] {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(x) => chrono::DateTime::parse_from_rfc3339(x).map(|d| d.timestamp_millis()).unwrap_or(0),
        _ => chrono::NaiveDate::parse_from_str(date.get(..10).unwrap_or(""), "%Y-%m-%d").map(|d| d.and_hms_opt(8, 0, 0).unwrap().and_utc().timestamp_millis()).unwrap_or(0),
    };
    let out = visible_people(&state, &user)
        .await?
        .0
        .into_iter()
        .map(|x| {
            let w = x.worker();
            let live = |k: &str| text(x.profile(), k);
            let mut records: Vec<Value> = match x.profile()["attendanceHistory"].as_array().filter(|h| !h.is_empty()) {
                Some(h) => h
                    .iter()
                    .map(|e| {
                        let date = if text(e, "date").is_empty() { text(e, "timestamp").chars().take(10).collect() } else { text(e, "date") };
                        let pick = |k: &str| if text(e, k).is_empty() { live(k) } else { text(e, k) };
                        let status = ["status", "newStatus", "dailyStatus"].iter().map(|k| text(e, k)).find(|v| !v.is_empty()).unwrap_or_else(|| "Present".into());
                        json!({ "date": date, "timestamp": ts_of(e, &date), "dailyStatus": status, "area": pick("area"), "project": pick("project"), "specificTask": pick("specificTask") })
                    })
                    .collect(),
                None => snaps
                    .iter()
                    .filter_map(|snap| {
                        let m = snap["data"].as_array()?.iter().find(|d| (!w.a_number.is_empty() && text(d, "aNumber") == w.a_number) || text(d, "name").trim().eq_ignore_ascii_case(w.name.trim()))?;
                        let date = text(snap, "dateStr");
                        let status = if text(m, "dailyStatus").is_empty() { "Present".into() } else { text(m, "dailyStatus") };
                        Some(json!({ "date": date, "timestamp": ts_of(snap, &date), "dailyStatus": status, "area": text(m, "area"), "project": text(m, "project"), "specificTask": text(m, "specificTask") }))
                    })
                    .collect(),
            };
            records.sort_by_key(|r| std::cmp::Reverse(r["timestamp"].as_i64().unwrap_or(0)));
            json!({ "id": x.id(), "name": w.name, "aNumber": w.a_number, "trade": w.trade, "hasPhoto": w.has_photo, "archived": w.archived, "records": records })
        })
        .collect();
    Ok(Json(out))
}

pub async fn project_history(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Value>>> {
    require_any(&user, &[Permission::ManageWorkforce, Permission::ViewWorkforceReports])?;
    let mut days: Vec<(String, Vec<Value>)> = workforce::all_snapshots(&state.db)
        .await?
        .into_iter()
        .map(|(at, data)| (at.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string(), data["workers"].as_array().cloned().unwrap_or_default()))
        .collect();
    let (people, scoped) = visible_people(&state, &user).await?;
    // Snapshots name people by A#, so a zone-limited reader gets their people's rows only (as `summary`).
    let theirs: Option<HashSet<String>> = scoped.then(|| people.iter().map(|x| text(x.profile(), "aNumber")).collect());
    let now: Vec<Value> = people.into_iter().filter(|x| !x.worker().archived).map(ListPerson::into_profile).collect();
    days.push((today(), now));
    Ok(Json(roster_rows(days, theirs.as_ref())))
}

/// `GET /api/workforce/snapshots`
pub async fn snapshots(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<WorkforceSnapshotInfo>>> {
    whole_estate(&user)?;
    let rows = state.db.query_all(stmt("SELECT id, taken_at, reason, workers FROM workforce_snapshots ORDER BY taken_at DESC", vec![])).await?;
    Ok(Json(
        rows.iter()
            .filter_map(|r| {
                Some(WorkforceSnapshotInfo {
                    id: r.try_get("", "id").ok()?,
                    taken_at: r.try_get("", "taken_at").ok()?,
                    reason: r.try_get("", "reason").ok()?,
                    workers: r.try_get("", "workers").ok()?,
                })
            })
            .collect(),
    ))
}

/// `POST /api/workforce/snapshots` — "take a snapshot now".
pub async fn take_snapshot(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<WorkforceSnapshotInfo>>> {
    whole_estate(&user)?;
    workforce::snapshot(&state.db, "manual").await?;
    snapshots(State(state), user).await
}

/// `POST /api/workforce/snapshots/{id}/restore` — puts the workforce data back
/// as it was (the current data is snapshotted first, and empty parts never wipe).
pub async fn restore_snapshot(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<Json<WorkforceImportReport>> {
    whole_estate(&user)?;
    let data = workforce::snapshot_data(&state.db, id).await?.ok_or_else(|| AppError::not_found("snapshot"))?;
    let mut n = workforce::normalize(data)?;
    n.label = "Snapshot restore".into();
    let report = workforce::import(&state.db, n, ImportMode::Replace, false, &serde_json::Map::new()).await?;
    announce(&state, None).await;
    refresh_portals(&state, None).await;
    Ok(Json(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deployment_validation_clears_assignment_on_yes_and_leaves_unrelated_patches_alone() {
        let state = AppState {
            db: Default::default(), hub: Default::default(), upload_dir: std::env::temp_dir(), throttle: Default::default(), setup: crate::setup::SetupGate::new(&std::env::temp_dir()),
        };
        let current = json!({ "deployableToJobsites": false, "assignedZoneId": Uuid::new_v4(), "department": "Garden" });
        let mut unrelated = json!({ "phone": "123" }).as_object().unwrap().clone();
        validate_deployment(&state, &mut unrelated, &current).await.unwrap();
        assert_eq!(unrelated, json!({ "phone": "123" }).as_object().unwrap().clone());
        let mut yes = json!({ "deployableToJobsites": true }).as_object().unwrap().clone();
        validate_deployment(&state, &mut yes, &current).await.unwrap();
        assert!(yes["assignedZoneId"].is_null());
        let mut invalid = json!({ "deployableToJobsites": "false" }).as_object().unwrap().clone();
        assert!(validate_deployment(&state, &mut invalid, &current).await.is_err());
        let mut invalid_id = json!({ "deployableToJobsites": false, "assignedZoneId": "unknown" }).as_object().unwrap().clone();
        assert!(validate_deployment(&state, &mut invalid_id, &current).await.is_err());
    }

    #[test]
    fn start_day_applies_due_or_undated_stagings_only() {
        let today = "2026-11-20";
        assert!(staged(&json!({ "specificTask": "Paint", "date": "2026-11-20" }), today).is_some());
        assert!(staged(&json!({ "specificTask": "Paint" }), today).is_some());
        assert!(staged(&json!({ "specificTask": "Paint", "date": "2026-11-19" }), today).is_some());
        assert!(staged(&json!({ "specificTask": "Paint", "date": "2026-11-21" }), today).is_none());
        // Plain text from older builds still counts; blanks and nothing do not.
        assert_eq!(staged(&json!("Sweep"), today).unwrap()["specificTask"], "Sweep");
        assert!(staged(&json!(" "), today).is_none());
        assert!(staged(&Value::Null, today).is_none());
    }

    fn someone(role: &str, permissions: &[&str]) -> CurrentUser {
        CurrentUser(serde_json::from_value(json!({ "id": Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": [], "permissions": permissions })).unwrap())
    }

    #[test]
    fn single_grants_reach_only_their_part() {
        // Visitations alone: the group and role only. Any other field is refused whatever its
        // value, so a 200 or 403 can't confirm a guess at a field this grant can't read.
        assert_eq!(beyond_visitations(&json!({ "visitationGroup": "B", "visitationRole": "Member" })), None);
        assert_eq!(beyond_visitations(&json!({ "visitationGroup": "B", "phone": "0917 000 0000" })), Some("phone"));
        assert_eq!(beyond_visitations(&json!({ "bloodType": "A+" })), Some("bloodType"));
        assert_eq!(beyond_visitations(&json!({ "healthClearance": null })), Some("healthClearance"));
        // Project links go through `link_group`, which checks the projects; the generic list route refuses them.
        let office = someone("OfficeAdmin", &["ManageWorkforce"]);
        assert!(matches!(check_collection(&office, "group_links", true), Err(AppError::Forbidden(_))));
        assert!(check_collection(&office, "group_links", false).is_ok());
        assert!(check_collection(&office, "area_zones", true).is_ok());
        // The clinic reads the people and lists but doesn't mark attendance; backups stay with the office.
        let clinic = someone("OfficeStaff", &["ManageClinic"]);
        assert!(can_read_workforce(&clinic).is_ok());
        assert!(can_update_crew(&clinic).is_err());
        assert!(can_update_crew(&someone("OfficeStaff", &["ManageDuty"])).is_ok());
        assert!(can_update_crew(&someone("SiteMonitor", &["ManageCrew"])).is_ok());
        assert!(whole_estate(&someone("OfficeAdmin", &["BackupWorkforce"])).is_ok());
        assert!(whole_estate(&someone("OfficeStaff", &["BackupWorkforce"])).is_err());
        assert!(whole_estate(&someone("SiteMonitor", &["BackupWorkforce"])).is_err());
        assert!(whole_estate(&someone("OfficeAdmin", &[])).is_err());
    }

    #[test]
    fn roster_keeps_the_newest_record_per_person_and_day() {
        let days = vec![
            ("2026-11-19".into(), vec![json!({ "aNumber": 1, "name": "A", "project": "Hall", "dailyStatus": "Absent" })]),
            ("2026-11-19".into(), vec![json!({ "aNumber": "1", "name": "A", "project": "Hall", "dailyStatus": "Present" }), json!({ "aNumber": "2", "name": "B", "project": "" })]),
            ("2026-11-20".into(), vec![json!({ "aNumber": "1", "name": "A", "project": "Pool", "status": "Passes" }), json!({ "aNumber": "3", "name": "C", "project": "Pool" })]),
        ];
        let rows = roster_rows(days.clone(), None);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["date"], "2026-11-20");
        assert_eq!(rows[0]["status"], "Passes");
        assert_eq!(rows[2]["status"], "Present");
        // A zone-limited reader gets their people's rows only.
        let theirs = HashSet::from(["3".to_string()]);
        let rows = roster_rows(days, Some(&theirs));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["name"], "C");
    }
}

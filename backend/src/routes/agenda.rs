//! Estate agenda, Quiet Day override and Master Scheduler.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, IntoActiveModel, ModelTrait, QueryFilter, QueryOrder, Set, TransactionTrait,
};
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::convert::{self, enc};
use crate::entities::{equipment_reservation, estate_agenda_item, prelude::*};
use crate::error::{AppError, AppResult};
use crate::services::agenda;
use crate::state::{AppState, CurrentUser};

/// `GET /api/agenda`
pub async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    axum::extract::Query(view): axum::extract::Query<DomainView>,
) -> AppResult<Json<AgendaResponse>> {
    let mut items: Vec<EstateAgendaItem> = EstateAgendaItems::find()
        .order_by_asc(estate_agenda_item::Column::StartTime)
        .all(&state.db)
        .await?
        .into_iter()
        .filter_map(convert::agenda)
        .collect();
    // Shared items (Quiet Days, occasions) appear in every workspace.
    items.retain(|i| user.0.sees_domain(i.domain) && Domain::in_view(view.domain, i.domain));
    // Bookings follow their schedule item: none from a workspace this person can't enter.
    let shown: std::collections::HashSet<Uuid> = items.iter().map(|i| i.id).collect();
    let reservations: Vec<EquipmentReservation> = EquipmentReservations::find()
        .all(&state.db)
        .await?
        .into_iter()
        .map(convert::reservation)
        .filter(|r: &EquipmentReservation| shown.contains(&r.agenda_item_id))
        .collect();
    let assets: Vec<Asset> = Assets::find().all(&state.db).await?.into_iter().filter_map(convert::asset).collect();
    let equipment_conflicts = agenda::equipment_conflicts(&items, &reservations, &assets);
    Ok(Json(AgendaResponse { items, reservations, equipment_conflicts }))
}

/// `POST /api/agenda` — staff schedule work (optionally booking machinery).
pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(req): Json<CreateAgendaItemRequest>,
) -> AppResult<Json<EstateAgendaItem>> {
    user.require(Permission::ManageSchedule)?;
    check(&req)?;
    if let Some(area) = req.area_id {
        user.require_zone(&state.db, area).await?;
    }
    if let Some(job) = req.work_item_id {
        user.require_job(&state.db, job).await?;
    }
    let domain = own_domain(&user, &req, None)?;
    let txn = state.db.begin().await?;
    let conflict = clashes_with_quiet_day(&txn, &req).await?;
    let row = estate_agenda_item::ActiveModel {
        id: Set(Uuid::new_v4()),
        area_id: Set(req.area_id),
        work_item_id: Set(req.work_item_id),
        title: Set(req.title.trim().to_string()),
        description: Set(req.description.trim().to_string()),
        event_type: Set(enc(&req.event_type)),
        intrusion_level: Set(enc(&req.intrusion_level)),
        start_time: Set(req.start_time),
        end_time: Set(req.end_time),
        is_flagged_conflict: Set(conflict),
        domain: Set(domain),
    }
    .insert(&txn)
    .await?;
    book(&txn, &user, row.id, &req.asset_ids, &[]).await?;
    crate::services::domains::reconcile(&txn).await?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Agenda, DataScope::Map]).await;
    Ok(Json(convert::agenda(row).ok_or_else(|| convert::unreadable("schedule item"))?))
}

/// `PUT /api/agenda/{id}` — change any detail of a staff-planned item.
pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<CreateAgendaItemRequest>,
) -> AppResult<Json<EstateAgendaItem>> {
    user.require(Permission::ManageSchedule)?;
    check(&req)?;
    let row = editable(&state, &user, id).await?;
    if let Some(area) = req.area_id {
        user.require_zone(&state.db, area).await?;
    }
    if let Some(job) = req.work_item_id {
        user.require_job(&state.db, job).await?;
    }
    let domain = own_domain(&user, &req, Some(&row))?;
    let txn = state.db.begin().await?;
    let conflict = clashes_with_quiet_day(&txn, &req).await?;
    let mut a = row.into_active_model();
    a.area_id = Set(req.area_id);
    a.work_item_id = Set(req.work_item_id);
    a.title = Set(req.title.trim().to_string());
    a.description = Set(req.description.trim().to_string());
    a.event_type = Set(enc(&req.event_type));
    a.intrusion_level = Set(enc(&req.intrusion_level));
    a.start_time = Set(req.start_time);
    a.end_time = Set(req.end_time);
    a.is_flagged_conflict = Set(conflict);
    a.domain = Set(domain);
    a.update(&txn).await?;
    let kept: Vec<Uuid> = EquipmentReservations::find()
        .filter(equipment_reservation::Column::AgendaItemId.eq(id))
        .all(&txn)
        .await?
        .into_iter()
        .map(|r| r.asset_id)
        .collect();
    EquipmentReservations::delete_many().filter(equipment_reservation::Column::AgendaItemId.eq(id)).exec(&txn).await?;
    book(&txn, &user, id, &req.asset_ids, &kept).await?;
    crate::services::domains::reconcile(&txn).await?;
    let saved = EstateAgendaItems::find_by_id(id).one(&txn).await?.ok_or_else(|| AppError::not_found("schedule item"))?;
    txn.commit().await?;
    state.hub.changed(&[DataScope::Agenda, DataScope::Map]).await;
    Ok(Json(convert::agenda(saved).ok_or_else(|| convert::unreadable("schedule item"))?))
}

/// `DELETE /api/agenda/{id}` — removes the item and frees its machinery bookings.
pub async fn remove(State(state): State<AppState>, user: CurrentUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    user.require(Permission::ManageSchedule)?;
    let row = editable(&state, &user, id).await?;
    row.delete(&state.db).await?;
    state.hub.changed(&[DataScope::Agenda, DataScope::Map]).await;
    Ok(StatusCode::NO_CONTENT)
}

fn check(req: &CreateAgendaItemRequest) -> Result<(), AppError> {
    if req.title.trim().is_empty() {
        return Err(AppError::bad("Please give this schedule item a title."));
    }
    if req.end_time <= req.start_time {
        return Err(AppError::bad("The end time must be after the start time."));
    }
    if req.event_type == AgendaEventType::VipSpecialOccasion {
        return Err(AppError::bad("Only the owner can book a Quiet Day."));
    }
    Ok(())
}

/// Owner's Quiet Days and project handover dates aren't edited here.
async fn editable(state: &AppState, user: &CurrentUser, id: Uuid) -> AppResult<estate_agenda_item::Model> {
    let row = EstateAgendaItems::find_by_id(id).one(&state.db).await?.ok_or_else(|| AppError::not_found("schedule item"))?;
    user.require_domain(row.domain.as_deref().and_then(Domain::parse))?;
    match convert::agenda(row.clone()).ok_or_else(|| convert::unreadable("schedule item"))?.event_type {
        AgendaEventType::VipSpecialOccasion => return Err(AppError::bad("This is the owner's Quiet Day. Only the owner can change it.")),
        AgendaEventType::TargetDeadline => {
            return Err(AppError::bad("This is a project's handover date. Change the project's target date instead."))
        }
        _ => {}
    }
    if let Some(area) = row.area_id {
        user.require_zone(&state.db, area).await?;
    }
    // Items linked to a project take that project's workspace (their own domain is empty).
    if let Some(job) = row.work_item_id {
        user.require_job(&state.db, job).await?;
    }
    Ok(row)
}

async fn clashes_with_quiet_day(txn: &DatabaseTransaction, req: &CreateAgendaItemRequest) -> AppResult<bool> {
    if !req.intrusion_level.is_intrusive() {
        return Ok(false);
    }
    // Raw rows, as in `agenda::reschedule`: an unreadable intrusion level can't hide a Quiet Day.
    Ok(EstateAgendaItems::find()
        .filter(estate_agenda_item::Column::EventType.eq(enc(&AgendaEventType::VipSpecialOccasion)))
        .all(txn)
        .await?
        .into_iter()
        .any(|o| req.start_time < o.end_time && o.start_time < req.end_time))
}

/// A schedule item's own workspace: its project's when linked (`require_job`
/// checked it; `reconcile` fills it in), otherwise its event type's. An edit that
/// keeps the type and project keeps the workspace (`editable` checked it; an
/// admin may have classified it).
fn own_domain(user: &CurrentUser, req: &CreateAgendaItemRequest, before: Option<&estate_agenda_item::Model>) -> AppResult<Option<String>> {
    if let Some(row) = before.filter(|r| r.event_type == enc(&req.event_type) && r.work_item_id == req.work_item_id) {
        return Ok(row.domain.clone());
    }
    if req.work_item_id.is_some() {
        return Ok(None);
    }
    let domain = Domain::for_event_type(req.event_type);
    user.require_workspace(domain)?;
    Ok(domain.map(|d| d.as_str().to_string()))
}

/// Zone-limited staff book only machines kept in their zones; bookings the item already had stay.
async fn book(txn: &DatabaseTransaction, user: &CurrentUser, item: Uuid, asset_ids: &[Uuid], kept: &[Uuid]) -> AppResult<()> {
    for asset_id in asset_ids {
        let asset = Assets::find_by_id(*asset_id).one(txn).await?.ok_or_else(|| AppError::not_found("equipment"))?;
        if !kept.contains(asset_id) {
            user.require_zone(txn, asset.current_area_id).await?;
        }
        equipment_reservation::ActiveModel { id: Set(Uuid::new_v4()), asset_id: Set(*asset_id), agenda_item_id: Set(item) }.insert(txn).await?;
    }
    Ok(())
}

/// `POST /api/agenda/quiet-day`
pub async fn quiet_day(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(req): Json<QuietDayRequest>,
) -> AppResult<Json<QuietDayResponse>> {
    user.require(Permission::BookQuietDays)?;
    Ok(Json(agenda::schedule_quiet_day(&state, req).await?))
}

/// `PUT /api/agenda/{id}/reschedule`
pub async fn reschedule(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<RescheduleRequest>,
) -> AppResult<Json<EstateAgendaItem>> {
    user.require(Permission::ManageSchedule)?;
    let item = EstateAgendaItems::find_by_id(id).one(&state.db).await?.ok_or_else(|| AppError::not_found("schedule item"))?;
    user.require_domain(item.domain.as_deref().and_then(Domain::parse))?;
    if let Some(area) = item.area_id {
        user.require_zone(&state.db, area).await?;
    }
    if let Some(job) = item.work_item_id {
        user.require_job(&state.db, job).await?;
    }
    Ok(Json(agenda::reschedule(&state, id, req.start_time, req.end_time).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(permissions: Vec<Permission>) -> CurrentUser {
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "role": "OfficeStaff", "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap();
        u.permissions = permissions;
        CurrentUser(u)
    }

    fn item(event_type: AgendaEventType, work_item_id: Option<Uuid>) -> CreateAgendaItemRequest {
        CreateAgendaItemRequest {
            area_id: None,
            work_item_id,
            title: "Item".into(),
            description: String::new(),
            event_type,
            intrusion_level: IntrusionLevel::Silent,
            start_time: chrono::Utc::now(),
            end_time: chrono::Utc::now(),
            asset_ids: vec![],
        }
    }

    #[test]
    fn schedule_items_need_their_workspace() {
        let builder = person(vec![Permission::AccessConstruction]);
        let upkeep = item(AgendaEventType::RoutineMaintenance, None);
        assert!(matches!(own_domain(&builder, &upkeep, None), Err(AppError::Forbidden(_))), "maintenance work needs that workspace");
        assert_eq!(own_domain(&builder, &item(AgendaEventType::TargetDeadline, None), None).unwrap(), None, "shared items need any workspace");
        assert_eq!(
            own_domain(&builder, &item(AgendaEventType::RoutineMaintenance, Some(Uuid::nil())), None).unwrap(),
            None,
            "a project's item takes the project's"
        );
        let both = person(vec![Permission::AccessConstruction, Permission::AccessMaintenance]);
        assert_eq!(own_domain(&both, &upkeep, None).unwrap().as_deref(), Some("Maintenance"));
        assert!(matches!(own_domain(&person(vec![]), &item(AgendaEventType::TargetDeadline, None), None), Err(AppError::Forbidden(_))));
        // An admin moved this routine item to Construction (domains::classify): editing it keeps that.
        let classified = estate_agenda_item::Model {
            id: Uuid::nil(),
            area_id: None,
            work_item_id: None,
            title: "Item".into(),
            description: String::new(),
            event_type: enc(&AgendaEventType::RoutineMaintenance),
            intrusion_level: enc(&IntrusionLevel::Silent),
            start_time: chrono::Utc::now(),
            end_time: chrono::Utc::now(),
            is_flagged_conflict: false,
            domain: Some("Construction".into()),
        };
        assert_eq!(own_domain(&both, &upkeep, Some(&classified)).unwrap().as_deref(), Some("Construction"), "an admin's choice stays");
        let retyped = item(AgendaEventType::IntrusiveMaintenance, None);
        assert_eq!(own_domain(&both, &retyped, Some(&classified)).unwrap().as_deref(), Some("Maintenance"), "a new type takes its rule");
    }
}

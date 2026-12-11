//! Conversions between database rows and the shared domain models.
//!
//! Enums are stored as their variant name (e.g. `"PendingSignOff"`), which is
//! exactly how serde serialises them, so the two always stay in sync.


use sea_orm::prelude::Json;
use serde::de::DeserializeOwned;
use serde::Serialize;
use shared::*;
use uuid::Uuid;

use crate::entities::*;
use crate::error::AppError;

/// Enum -> its variant name.
pub fn enc<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

/// Variant name -> enum; `None` (logged) for a value outside the enum. The
/// columns it reads have CHECKs (`enum_checks`), but one left NOT VALID keeps
/// older rows and a later version may drop a variant: lists skip such a row,
/// single reads answer [`unreadable`].
pub fn try_dec<T: DeserializeOwned>(raw: &str) -> Option<T> {
    let value = serde_json::from_value(serde_json::Value::String(raw.to_string())).ok();
    if value.is_none() {
        tracing::warn!("unknown enum value in the database: {raw:?} is not a {}", std::any::type_name::<T>());
    }
    value
}

/// The 500 for one record holding a value [`try_dec`] can't read (it logged which).
pub fn unreadable(what: &str) -> AppError {
    AppError::Unreadable(format!(
        "This {what} holds a value this version of Service 5 Management can't read. Ask the Office Admin to check the server log."
    ))
}

pub fn to_json<T: Serialize>(value: &T) -> Json {
    serde_json::to_value(value).unwrap_or(Json::Null)
}

pub fn from_json<T: DeserializeOwned + Default>(value: &Json) -> T {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

/// Whether the Clinic module is switched on (Access -> Modules); kept in step
/// with the estate settings. While off, nobody has clinic access.
pub static CLINIC_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A person's effective permissions: role defaults and overrides, minus the
/// permissions of modules that are switched off.
pub fn permissions(access: &AccessOverrides, role: UserRole) -> Vec<Permission> {
    let mut p = access.effective(role);
    if !CLINIC_ON.load(std::sync::atomic::Ordering::Relaxed) {
        p.retain(|x| *x != Permission::ManageClinic);
    }
    p
}

pub fn user(m: user::Model) -> Option<User> {
    let role: UserRole = try_dec(&m.role)?;
    let access = serde_json::from_value::<AccessOverrides>(m.permission_overrides.clone()).unwrap_or_default().normalized(role);
    Some(User {
        id: m.id,
        name: m.name,
        role,
        phone: m.phone,
        username: m.username,
        assigned_area_ids: from_json::<Vec<Uuid>>(&m.assigned_area_ids),
        is_active: m.is_active,
        permissions: permissions(&access, role),
        access,
        must_change_password: m.must_change_password,
        last_sign_in_at: m.last_sign_in_at,
        last_workspace: m.last_workspace.as_deref().and_then(Domain::parse),
        appearance: serde_json::from_value(m.appearance.clone()).unwrap_or_default(),
        worker_id: m.worker_id,
    })
}

pub fn base_map(m: base_map_version::Model) -> BaseMapVersion {
    BaseMapVersion {
        id: m.id,
        version_name: m.version_name,
        orthographic_image_url: m.orthographic_image_url,
        is_active: m.is_active,
        created_at: m.created_at,
        tiles: m.tiles.and_then(|t| serde_json::from_value(t).ok()),
    }
}

pub fn area(m: spatial_area::Model) -> Option<SpatialArea> {
    Some(SpatialArea {
        id: m.id,
        base_map_id: m.base_map_id,
        parent_id: m.parent_id,
        name: m.name,
        zone_class: try_dec(&m.zone_class)?,
        polygon_points: from_json::<Vec<Point2D>>(&m.polygon_points),
        is_archived: m.is_archived,
    })
}

pub fn work_item(m: work_item::Model) -> Option<WorkItem> {
    let stream: WorkStream = try_dec(&m.stream)?;
    // A construction project from before categories (or from an older package) is plain Construction (D1).
    let category = (stream == WorkStream::CapitalProject).then(|| m.category.as_deref().and_then(try_dec).unwrap_or_default());
    Some(WorkItem {
        id: m.id,
        area_id: m.area_id,
        stream,
        title: m.title,
        description: m.description,
        status: try_dec(&m.status)?,
        calculated_progress: m.calculated_progress.clamp(0, 100) as u8,
        original_deadline: m.original_deadline,
        current_target_deadline: m.current_target_deadline,
        personnel: ProjectPersonnel {
            group_leader_name: m.group_leader_name,
            group_leader_phone: m.group_leader_phone,
            site_qc_officer_name: m.site_qc_officer_name,
            site_qc_officer_phone: m.site_qc_officer_phone,
            admin_coordinator_name: m.admin_coordinator_name,
            admin_coordinator_phone: m.admin_coordinator_phone,
        },
        active_worker_count: m.active_worker_count.max(0) as u32,
        before_photo_url: m.before_photo_url,
        after_photo_url: m.after_photo_url,
        domain: m.domain.as_deref().and_then(Domain::parse),
        version: m.version,
        category,
        progress_mode: try_dec(&m.progress_mode).unwrap_or_default(),
    })
}

pub fn phase(m: project_phase::Model) -> ProjectPhase {
    ProjectPhase {
        id: m.id,
        work_item_id: m.work_item_id,
        phase_name: m.phase_name,
        order_index: m.order_index.clamp(0, 255) as u8,
        weight_percentage: m.weight_percentage.clamp(0, 100) as u8,
        is_completed: m.is_completed,
        completed_at: m.completed_at,
        proof_photo_url: m.proof_photo_url,
    }
}

pub fn ledger(m: manpower_ledger_entry::Model) -> ManpowerLedgerEntry {
    ManpowerLedgerEntry {
        id: m.id,
        work_item_id: m.work_item_id,
        source_work_item_id: m.source_work_item_id,
        headcount_delta: m.headcount_delta,
        resulting_headcount: m.resulting_headcount.max(0) as u32,
        reason: m.reason,
        logged_by: m.logged_by,
        timestamp: m.timestamp,
    }
}

pub fn decision(m: decision_alert::Model) -> Option<DecisionAlert> {
    Some(DecisionAlert {
        id: m.id,
        // Only project reports reach the Construction screens (they filter on a project).
        work_item_id: m.work_item_id.unwrap_or_default(),
        area_id: m.area_id,
        urgency: try_dec(&m.urgency)?,
        category: try_dec(&m.category)?,
        title: m.title,
        issue_description: m.issue_description,
        mitigation_action_taken: m.mitigation_action_taken,
        option_a_label: m.option_a_label,
        option_b_label: m.option_b_label,
        status: try_dec(&m.status)?,
        created_at: m.created_at,
        resolved_at: m.resolved_at,
        photo_url: m.photo_url,
        reported_by: m.reported_by,
        office_note: m.office_note,
    })
}

pub fn asset(m: asset::Model) -> Option<Asset> {
    Some(Asset {
        id: m.id,
        name: m.name,
        mobility: try_dec(&m.mobility)?,
        current_area_id: m.current_area_id,
        parent_asset_id: m.parent_asset_id,
        health: try_dec(&m.health)?,
        active_issue_report: m.active_issue_report,
        impact_level: try_dec(&m.impact_level)?,
        repair_eta: m.repair_eta,
        is_retired: m.is_retired,
    })
}

pub fn transfer(m: asset_transfer_log::Model) -> AssetTransferLog {
    AssetTransferLog {
        id: m.id,
        asset_id: m.asset_id,
        from_area_id: m.from_area_id,
        to_area_id: m.to_area_id,
        moved_by: m.moved_by,
        timestamp: m.timestamp,
    }
}

pub fn photo(m: site_photo::Model) -> SitePhoto {
    SitePhoto {
        id: m.id,
        work_item_id: m.work_item_id,
        area_id: m.area_id,
        image_url: m.image_url,
        caption: m.caption,
        uploaded_by: m.uploaded_by,
        uploaded_at: m.uploaded_at,
        client_acknowledged: m.client_acknowledged,
    }
}

pub fn callout(m: photo_call_out::Model) -> Option<PhotoCallOut> {
    Some(PhotoCallOut {
        id: m.id,
        photo_id: m.photo_id,
        x_percent: m.x_percent,
        y_percent: m.y_percent,
        client_comment: m.client_comment,
        staff_reply: m.staff_reply,
        status: try_dec(&m.status)?,
        created_at: m.created_at,
        resolved_at: m.resolved_at,
    })
}

pub fn timeline(m: timeline_event_record::Model) -> Option<TimelineEventRecord> {
    Some(TimelineEventRecord {
        id: m.id,
        work_item_id: m.work_item_id,
        title: m.title,
        description: m.description,
        is_milestone: m.is_milestone,
        delay_category: try_dec(&m.delay_category)?,
        days_delayed: m.days_delayed.clamp(0, u16::MAX as i32) as u16,
        timestamp: m.timestamp,
    })
}

pub fn agenda(m: estate_agenda_item::Model) -> Option<EstateAgendaItem> {
    Some(EstateAgendaItem {
        id: m.id,
        area_id: m.area_id,
        work_item_id: m.work_item_id,
        title: m.title,
        description: m.description,
        event_type: try_dec(&m.event_type)?,
        intrusion_level: try_dec(&m.intrusion_level)?,
        start_time: m.start_time,
        end_time: m.end_time,
        is_flagged_conflict: m.is_flagged_conflict,
        domain: m.domain.as_deref().and_then(Domain::parse),
    })
}

pub fn handover(m: executive_handover_report::Model) -> ExecutiveHandoverReport {
    ExecutiveHandoverReport {
        id: m.id,
        work_item_id: m.work_item_id,
        before_photo_url: m.before_photo_url,
        after_photo_url: m.after_photo_url,
        original_deadline: m.original_deadline,
        actual_completion_date: m.actual_completion_date,
        total_delay_days: m.total_delay_days.clamp(0, u16::MAX as i32) as u16,
        delay_audit_summary: from_json::<Vec<String>>(&m.delay_audit_summary),
        handed_over_assets: from_json::<Vec<Asset>>(&m.handed_over_assets),
        client_signed_off: m.client_signed_off,
    }
}

pub fn notification(m: notification::Model) -> Option<Notification> {
    Some(Notification {
        id: m.id,
        audience: try_dec(&m.audience)?,
        kind: try_dec(&m.kind)?,
        work_item_id: m.work_item_id,
        title: m.title,
        body: m.body,
        lines: from_json::<Vec<String>>(&m.lines),
        visible_from: m.visible_from,
        created_at: m.created_at,
        dismissed: m.dismissed,
        domain: m.domain.as_deref().and_then(Domain::parse),
    })
}

pub fn reservation(m: equipment_reservation::Model) -> EquipmentReservation {
    EquipmentReservation { id: m.id, asset_id: m.asset_id, agenda_item_id: m.agenda_item_id }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_encoding_matches_serde() {
        assert_eq!(enc(&WorkStatus::PendingSignOff), "PendingSignOff");
        let back: Option<WorkStatus> = try_dec("PendingSignOff");
        assert_eq!(back, Some(WorkStatus::PendingSignOff));
        assert_eq!(enc(&UserRole::VipClient), "VipClient");
    }

    #[test]
    fn try_dec_reads_every_variant_and_nothing_else() {
        for role in UserRole::ALL {
            assert_eq!(try_dec(&enc(&role)), Some(role));
        }
        let statuses = [
            WorkStatus::Planning,
            WorkStatus::InProgress,
            WorkStatus::Halted,
            WorkStatus::PendingSignOff,
            WorkStatus::CompletedAndArchived,
            WorkStatus::Cancelled,
        ];
        for status in statuses {
            assert_eq!(try_dec(&enc(&status)), Some(status));
        }
        assert_eq!(try_dec::<UserRole>("NotARole"), None);
        assert_eq!(try_dec::<WorkStatus>(""), None);
        assert_eq!(try_dec::<WorkStatus>("pendingsignoff"), None);
    }

    fn person(role: &str) -> user::Model {
        user::Model {
            id: Uuid::new_v4(),
            name: format!("Test {role}"),
            role: role.into(),
            phone: String::new(),
            username: role.to_lowercase(),
            assigned_area_ids: serde_json::json!([]),
            is_active: true,
            password_hash: None,
            must_change_password: false,
            permission_overrides: serde_json::json!({}),
            last_sign_in_at: None,
            last_workspace: None,
            appearance: serde_json::json!({}),
            worker_id: None,
        }
    }

    #[test]
    fn an_unreadable_role_gives_no_user() {
        assert_eq!(user(person("NotARole")), None);
        assert_eq!(user(person("OfficeAdmin")).map(|u| u.role), Some(UserRole::OfficeAdmin));
    }

    #[test]
    fn a_list_skips_only_the_unreadable_row() {
        let rows = vec![person("OfficeAdmin"), person("NotARole"), person("SiteMonitor")];
        let users: Vec<User> = rows.into_iter().filter_map(user).collect();
        assert_eq!(users.iter().map(|u| u.role).collect::<Vec<_>>(), [UserRole::OfficeAdmin, UserRole::SiteMonitor]);
    }

    #[tokio::test]
    async fn unreadable_is_a_500_with_its_message() {
        use axum::response::IntoResponse;
        let res = unreadable("project").into_response();
        assert_eq!(res.status(), axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        let body: serde_json::Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(
            body["message"],
            "This project holds a value this version of Service 5 Management can't read. Ask the Office Admin to check the server log."
        );
    }
}

//! Real-time WebSocket hub with role-based routing ("VIP Attention Protection").
//!
//! * Tier-1 events go to the VIP Client instantly (published decisions, full
//!   work stoppages, resolved call-outs) — nothing else interrupts them.
//! * Client actions go instantly to the staff who can open that workspace
//!   (and, when the action is in a zone, zone-limited staff of that zone only).
//! * Silent `DataChanged` refreshes go to everyone allowed to read that data.
//! * A change to someone's account or access closes their connections
//!   (`Hub::drop_user`), so nothing keeps flowing under the old access.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use sea_orm::{ConnectionTrait, EntityTrait};
use shared::access::{can_see_notice, works_in};
use shared::ws::{DataScope, WsEvent};
use shared::{Domain, Permission, User, UserRole};
use tokio::sync::{mpsc, RwLock};
use uuid::Uuid;

use crate::entities::spatial_area;
use crate::error::{AppError, AppResult};
use crate::state::{AppState, CurrentUser};

/// Any of these reads some workforce data (personnel, lists, reports, prints).
const WORKFORCE_READERS: [Permission; 10] = [
    Permission::ManageWorkforce,
    Permission::ManageCrew,
    Permission::ViewWorkforceReports,
    Permission::PrintWorkforce,
    Permission::ManageDuty,
    Permission::ManageOvertime,
    Permission::ManageVisitations,
    Permission::ManageSignatories,
    Permission::BackupWorkforce,
    Permission::ManageClinic,
];

/// Whether a person may hear that this data changed (as the routes that read it decide).
fn hears(u: &User, scope: DataScope) -> bool {
    // A Maytungkulin hears only notices (their own records come through `changed_for`).
    if u.role == UserRole::Maytungkulin {
        return scope == DataScope::Notifications;
    }
    let staff = u.role.is_staff();
    match scope {
        DataScope::Financial => u.can(Permission::AccessFinancial),
        // Only a refresh signal, never content; a VIP holding the reading grant hears it, a Maytungkulin never (returned above).
        DataScope::Infractions => u.can(Permission::ViewInfractions),
        // As `services::construction::require_project`: the reading grant (which needs the Construction workspace).
        DataScope::Construction => u.can(Permission::ViewConstructionProgress),
        DataScope::Maintenance => staff && u.can(Permission::AccessMaintenance) && u.permissions.iter().any(|p| p.is_maintenance() || p.is_residential()),
        // As `routes::job_orders`: people who print job orders or approve them.
        DataScope::JobOrders => {
            staff && (u.can(Permission::PrintWorkforce) || u.can(Permission::ManageWorkforce) || u.can(Permission::ApproveJobOrders))
        }
        DataScope::Workforce => WORKFORCE_READERS.iter().any(|p| u.can(*p)),
        DataScope::Notifications | DataScope::Settings | DataScope::Users => true,
        // Financial entry alone never broadcasts estate work or files.
        _ => u.sees_domain(None),
    }
}

/// Whether a staff member hears an instant event about a record of `domain` in
/// zone `area` (zone-limited roles: as `CurrentUser::require_zone` decides).
fn staff_in(u: &User, domain: Option<Domain>, area: Uuid, parents: &HashMap<Uuid, Option<Uuid>>) -> bool {
    u.role.is_staff() && u.sees_domain(domain) && works_in(u, area, |z| parents.get(&z).copied().flatten())
}

#[derive(Clone, Default)]
pub struct Hub {
    connections: Arc<RwLock<HashMap<Uuid, (User, mpsc::UnboundedSender<String>)>>>,
}

impl Hub {
    async fn register(&self, user: User) -> (Uuid, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = Uuid::new_v4();
        self.connections.write().await.insert(id, (user, tx));
        (id, rx)
    }

    async fn unregister(&self, id: Uuid) {
        self.connections.write().await.remove(&id);
    }

    /// Closes every live connection of one person (call it after the change
    /// commits). A last nudge to refresh their notices comes first: a tab whose
    /// session ended then gets 401 and shows the sign-in page, and one still
    /// signed in reconnects with its new access.
    pub async fn drop_user(&self, user_id: Uuid) {
        self.changed_for(user_id, &[DataScope::Notifications]).await;
        self.connections.write().await.retain(|_, (u, _)| u.id != user_id);
    }

    async fn send_where(&self, event: &WsEvent, to: impl Fn(&User) -> bool) {
        let Ok(text) = serde_json::to_string(event) else { return };
        for (user, tx) in self.connections.read().await.values() {
            if to(user) {
                let _ = tx.send(text.clone());
            }
        }
    }

    /// A pushed notice reaches only those whose notice list shows it.
    pub async fn send_to(&self, roles: &[UserRole], event: &WsEvent) {
        let shows = |u: &User| match event {
            WsEvent::StaffNotice(n) => can_see_notice(u, n),
            _ => true,
        };
        self.send_where(event, |u| roles.contains(&u.role) && shows(u)).await;
    }

    /// Operational Tier-1 push to VIPs who can open estate work. Financial
    /// entry alone never subscribes an owner to operational event payloads.
    pub async fn to_vip(&self, event: WsEvent) {
        self.send_where(&event, |u| u.role == UserRole::VipClient && u.sees_domain(None)).await;
    }

    /// Instant push to the staff who can open records of `domain` (None: the whole estate).
    pub async fn to_staff(&self, domain: Option<Domain>, event: WsEvent) {
        self.send_where(&event, |u| u.role.is_staff() && u.sees_domain(domain)).await;
    }

    /// Like `to_staff`, for an event in zone `area`: Site Monitors and Office
    /// Staff hear it only for their own zones and the zones inside them.
    pub async fn to_staff_in(&self, db: &impl ConnectionTrait, domain: Option<Domain>, area: Uuid, event: WsEvent) {
        // A failed read leaves only zones assigned directly: never more people.
        let parents: HashMap<Uuid, Option<Uuid>> =
            spatial_area::Entity::find().all(db).await.map(|all| all.into_iter().map(|a| (a.id, a.parent_id)).collect()).unwrap_or_default();
        self.send_where(&event, |u| staff_in(u, domain, area, &parents)).await;
    }

    /// Instant push to Office Admins who can open estate work (Financial entry alone can't).
    pub async fn to_office(&self, event: WsEvent) {
        self.send_where(&event, |u| u.role == UserRole::OfficeAdmin && u.sees_domain(None)).await;
    }

    /// Silent refresh for staff only: internal data the owner must never hear about.
    pub async fn changed_staff(&self, scopes: &[DataScope]) {
        self.changed_where(scopes, None, |u| u.role.is_staff()).await;
    }

    /// Silent refresh for one person's own records (a Maytungkulin's portal), whatever their role hears.
    pub async fn changed_for(&self, user: Uuid, scopes: &[DataScope]) {
        let Ok(text) = serde_json::to_string(&WsEvent::DataChanged { scopes: scopes.to_vec(), origin: None }) else { return };
        for (u, tx) in self.connections.read().await.values() {
            if u.id == user {
                let _ = tx.send(text.clone());
            }
        }
    }

    /// Silent background refresh for everyone allowed to read the data.
    pub async fn changed(&self, scopes: &[DataScope]) {
        self.changed_from(scopes, None).await;
    }

    /// Like `changed`, naming the device that made the change (echo suppression).
    pub async fn changed_from(&self, scopes: &[DataScope], origin: Option<&str>) {
        self.changed_where(scopes, origin, |_| true).await;
    }

    async fn changed_where(&self, scopes: &[DataScope], origin: Option<&str>, to: impl Fn(&User) -> bool) {
        for (user, tx) in self.connections.read().await.values() {
            let theirs: Vec<DataScope> = scopes.iter().copied().filter(|s| hears(user, *s)).collect();
            if theirs.is_empty() || !to(user) {
                continue;
            }
            let event = WsEvent::DataChanged { scopes: theirs, origin: origin.map(str::to_string) };
            if let Ok(text) = serde_json::to_string(&event) {
                let _ = tx.send(text);
            }
        }
    }
}

/// Who may open live updates: an active account (its session was checked by
/// `CurrentUser`), on this site's own pages, not waiting for a new password.
fn may_connect(user: &User, headers: &HeaderMap) -> AppResult<()> {
    if !user.is_active {
        return Err(AppError::Unauthorized("Your session has ended. Please sign in again.".into()));
    }
    if !crate::net::same_origin(headers) {
        return Err(AppError::forbidden("Live updates are only for this site's own pages."));
    }
    // Like every other route (`auth::guard`): nothing until the new password is chosen.
    if user.must_change_password {
        return Err(AppError::forbidden("Please choose a new password before continuing."));
    }
    Ok(())
}

/// Live updates for the signed-in person (the session cookie rides along on
/// the same-origin upgrade request).
pub async fn handler(ws: WebSocketUpgrade, State(state): State<AppState>, headers: HeaderMap, user: CurrentUser) -> AppResult<Response> {
    may_connect(&user.0, &headers)?;
    // `CurrentUser` found a session, so the headers carry its token.
    let token = crate::auth::token_from(&headers).unwrap_or_default();
    let (hub, db) = (state.hub.clone(), state.db.clone());
    Ok(ws.on_upgrade(move |socket| serve(socket, hub, db, token, user.0)))
}

/// Whether `token`'s session still opens the account exactly as `snapshot` read it.
async fn still_current(db: &impl ConnectionTrait, token: &str, snapshot: &User) -> bool {
    let fresh = crate::auth::user_for_token(db, token).await.ok().flatten().and_then(crate::convert::user);
    fresh.as_ref() == Some(snapshot)
}

async fn serve(socket: WebSocket, hub: Hub, db: sea_orm::DatabaseConnection, token: String, user: User) {
    let role = user.role;
    let snapshot = user.clone();
    let (id, mut rx) = hub.register(user).await;
    // A change (or sign-out) saved after the handshake read the account ran
    // `drop_user` before this connection existed, so look again once registered.
    if !still_current(&db, &token, &snapshot).await {
        hub.unregister(id).await;
        return;
    }
    let (mut sink, mut stream) = socket.split();

    let hello = serde_json::to_string(&WsEvent::Hello { role }).unwrap_or_default();
    if sink.send(Message::Text(hello.into())).await.is_err() {
        hub.unregister(id).await;
        return;
    }

    let mut send_task = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    });
    tokio::select! {
        _ = &mut send_task => recv_task.abort(),
        _ = &mut recv_task => send_task.abort(),
    }
    hub.unregister(id).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(role: UserRole) -> User {
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap();
        u.permissions = shared::access::role_defaults(role).to_vec();
        u
    }

    #[test]
    fn infraction_refreshes_follow_the_reading_grant() {
        let mut admin = person(UserRole::OfficeAdmin);
        assert!(!hears(&admin, DataScope::Infractions), "no one starts with Infractions");
        admin.permissions = vec![Permission::RecordInfractions];
        assert!(!hears(&admin, DataScope::Infractions), "writing without reading hears nothing");
        admin.permissions = vec![Permission::ViewInfractions];
        assert!(hears(&admin, DataScope::Infractions));
        let mut vip = person(UserRole::VipClient);
        vip.permissions = vec![Permission::ViewInfractions];
        assert!(hears(&vip, DataScope::Infractions), "a VIP holding the reading grant hears the refresh signal");
        let mut worker = person(UserRole::Maytungkulin);
        worker.permissions = shared::Permission::ALL.to_vec();
        assert!(!hears(&worker, DataScope::Infractions), "a Maytungkulin never does");
        assert!(!hears(&worker, DataScope::Construction));
        let mut builder = admin.clone();
        builder.permissions = vec![Permission::AccessConstruction];
        assert!(!hears(&builder, DataScope::Construction), "the workspace alone hears no progress records");
        builder.permissions = vec![Permission::AccessConstruction, Permission::ViewConstructionProgress];
        assert!(hears(&builder, DataScope::Construction));
    }

    #[test]
    fn refreshes_follow_permissions() {
        let (vip, monitor, admin) = (person(UserRole::VipClient), person(UserRole::SiteMonitor), person(UserRole::OfficeAdmin));
        assert!(!hears(&vip, DataScope::Workforce) && !hears(&vip, DataScope::Maintenance) && !hears(&vip, DataScope::JobOrders));
        assert!(hears(&vip, DataScope::WorkItems));
        assert!(hears(&monitor, DataScope::Workforce), "Site Monitors manage their crew");
        assert!(hears(&admin, DataScope::JobOrders) && hears(&admin, DataScope::Workforce));
        assert!(!hears(&admin, DataScope::Maintenance), "the Office Admin starts without maintenance grants");
        let mut worker = person(UserRole::Maytungkulin);
        worker.permissions = shared::Permission::ALL.to_vec(); // even if a grant slipped through
        assert!(DataScope::ALL.iter().all(|s| hears(&worker, *s) == (*s == DataScope::Notifications)), "a Maytungkulin hears notices only");
        // No workspace at all (an ungranted Office Staff, or anyone whose workspaces were revoked):
        // nothing workspace-bound, only what every signed-in person reads.
        let mut staff = person(UserRole::OfficeStaff);
        let everyones = |s: &DataScope| matches!(s, DataScope::Notifications | DataScope::Settings | DataScope::Users);
        assert!(DataScope::ALL.iter().all(|s| hears(&staff, *s) == everyones(s)), "an ungranted Office Staff");
        let mut unplaced = person(UserRole::SiteMonitor);
        unplaced.permissions.retain(|p| !matches!(p, Permission::AccessConstruction | Permission::AccessMaintenance));
        assert!(!hears(&unplaced, DataScope::WorkItems) && hears(&unplaced, DataScope::Notifications));
        assert!(hears(&unplaced, DataScope::Workforce), "their crew's records need no workspace");
        staff.permissions = vec![Permission::ManageWorkforce];
        assert!(hears(&staff, DataScope::Workforce) && hears(&staff, DataScope::JobOrders), "a workforce clerk with no workspace (R01)");
        assert!(!hears(&staff, DataScope::Map) && !hears(&staff, DataScope::Photos) && !hears(&staff, DataScope::Decisions));
        staff.permissions = vec![Permission::AccessConstruction];
        assert!(hears(&staff, DataScope::WorkItems) && !hears(&staff, DataScope::Workforce), "a workspace, still no workforce access");
        for user in [&vip, &monitor, &admin] {
            assert!(!hears(user, DataScope::Financial), "Financial hints need an explicit grant too");
        }
        staff.permissions = vec![Permission::AccessFinancial];
        assert!(hears(&staff, DataScope::Financial) && hears(&staff, DataScope::Notifications));
        assert!(!hears(&staff, DataScope::Map) && !hears(&staff, DataScope::WorkItems) && !hears(&staff, DataScope::Assets));
        assert!(!hears(&staff, DataScope::Maintenance));
        staff.permissions.extend([Permission::ManageWorkforce, Permission::PrintWorkforce]);
        assert!(hears(&staff, DataScope::Workforce) && hears(&staff, DataScope::JobOrders), "granted Workforce remains shared from Financial");
    }

    #[test]
    fn staff_events_follow_workspaces_and_zones() {
        let (garden, rose, pool) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let parents = HashMap::from([(garden, None), (rose, Some(garden)), (pool, None)]);
        let hears_in = |u: &User, area| staff_in(u, Some(Domain::Construction), area, &parents);
        let mut monitor = person(UserRole::SiteMonitor);
        monitor.assigned_area_ids = vec![garden];
        assert!(hears_in(&monitor, garden) && hears_in(&monitor, rose), "their zone and the zones inside it");
        assert!(!hears_in(&monitor, pool), "not another zone's call-outs or sign-offs");
        assert!(hears_in(&person(UserRole::OfficeAdmin), pool), "the office isn't limited to zones");
        assert!(!hears_in(&person(UserRole::VipClient), garden) && !hears_in(&person(UserRole::Maytungkulin), garden));
        let mut staff = person(UserRole::OfficeStaff);
        staff.assigned_area_ids = vec![garden];
        assert!(!hears_in(&staff, garden), "no workspace, no content");
        staff.permissions = vec![Permission::AccessConstruction];
        assert!(hears_in(&staff, rose) && !hears_in(&staff, pool));
        assert!(!staff_in(&staff, Some(Domain::Maintenance), rose, &parents), "nor another workspace's");
    }

    #[tokio::test]
    async fn dropping_a_person_closes_only_their_connections() {
        let hub = Hub::default();
        let mut ana = person(UserRole::SiteMonitor);
        ana.id = Uuid::from_u128(7);
        let (_, mut ana_rx) = hub.register(ana.clone()).await;
        let (_, mut ana_tablet) = hub.register(ana.clone()).await;
        let (_, mut jun_rx) = hub.register(person(UserRole::SiteMonitor)).await;
        hub.drop_user(ana.id).await;
        hub.to_staff(None, WsEvent::Hello { role: UserRole::SiteMonitor }).await;
        for rx in [&mut ana_rx, &mut ana_tablet] {
            // A last nudge (the tab asks the server, and a 401 signs it out), then closed.
            assert!(rx.recv().await.is_some_and(|t| t.contains("Notifications")));
            assert!(rx.recv().await.is_none(), "a dropped connection gets nothing more");
        }
        assert!(jun_rx.recv().await.is_some_and(|t| t.contains("Hello")), "everyone else stays connected");
    }

    #[tokio::test]
    async fn financial_only_vips_never_receive_operational_push_payloads() {
        let hub = Hub::default();
        let (_, mut estate) = hub.register(person(UserRole::VipClient)).await;
        let mut financial = person(UserRole::VipClient);
        financial.permissions = vec![Permission::AccessFinancial];
        let (_, mut finance) = hub.register(financial).await;
        hub.to_vip(WsEvent::DataChanged { scopes: vec![DataScope::WorkItems], origin: None }).await;
        assert!(estate.try_recv().is_ok(), "the existing owner keeps operational updates");
        assert!(finance.try_recv().is_err(), "Financial alone cannot receive the event's payload");
        hub.changed(&[DataScope::Financial]).await;
        assert!(estate.try_recv().is_err(), "financial hints do not go to an ungranted owner");
        assert!(finance.try_recv().is_ok(), "only the explicitly granted owner hears Financial");
    }

    #[tokio::test]
    async fn financial_only_staff_get_no_estate_pushes_but_keep_shared_notices() {
        let hub = Hub::default();
        let (_, mut estate) = hub.register(person(UserRole::OfficeAdmin)).await;
        let mut financial = person(UserRole::OfficeAdmin);
        financial.permissions = vec![Permission::AccessFinancial, Permission::ManageWorkforce];
        let (_, mut finance) = hub.register(financial).await;
        let notice = |kind, work_item_id| shared::Notification {
            id: Uuid::nil(), audience: UserRole::OfficeAdmin, kind, work_item_id, title: String::new(), body: String::new(), lines: vec![],
            visible_from: chrono::Utc::now(), created_at: chrono::Utc::now(), dismissed: false, domain: None,
        };
        let warning = WsEvent::StaffNotice(notice(shared::NotificationKind::DeadlineWarning, Some(Uuid::from_u128(1))));
        hub.send_to(&[UserRole::OfficeAdmin], &warning).await;
        assert!(estate.try_recv().is_ok());
        assert!(finance.try_recv().is_err(), "a deadline warning about estate work");
        hub.send_to(&[UserRole::OfficeAdmin], &WsEvent::StaffNotice(notice(shared::NotificationKind::MorningRosterPrompt, None))).await;
        assert!(estate.try_recv().is_ok() && finance.try_recv().is_ok(), "the roster prompt stays shared");
        // Its one caller pushes the owner's answer on estate work (DecisionResponded).
        hub.to_office(WsEvent::Hello { role: UserRole::VipClient }).await;
        assert!(estate.try_recv().is_ok());
        assert!(finance.try_recv().is_err(), "Financial entry alone");
    }

    #[tokio::test]
    async fn a_connection_registers_only_with_the_account_as_it_still_is() {
        use sea_orm::{ActiveModelTrait, IntoActiveModel, Set, TransactionTrait};
        let Some(db) = crate::testdb::connect().await else { return };
        let txn = db.begin().await.unwrap();
        let id = Uuid::new_v4();
        let row = crate::entities::user::ActiveModel {
            id: Set(id),
            name: Set("Test monitor".into()),
            role: Set(crate::convert::enc(&UserRole::SiteMonitor)),
            phone: Set(String::new()),
            username: Set(format!("test-{}", id.simple())),
            assigned_area_ids: Set(serde_json::json!([])),
            is_active: Set(true),
            password_hash: Set(None),
            must_change_password: Set(false),
            permission_overrides: Set(serde_json::json!({})),
            last_sign_in_at: Set(None),
            last_workspace: Set(None),
            appearance: Set(serde_json::json!({})),
            worker_id: Set(None),
        }
        .insert(&txn)
        .await
        .unwrap();
        let token = crate::auth::start_session(&txn, id, "test").await.unwrap();
        let snapshot = crate::convert::user(row.clone()).unwrap();
        assert!(still_current(&txn, &token, &snapshot).await);
        let mut a = row.into_active_model();
        let grant = shared::AccessOverrides { granted: vec![Permission::AccessFinancial], revoked: vec![] };
        a.permission_overrides = Set(serde_json::to_value(grant).unwrap());
        let changed = a.update(&txn).await.unwrap();
        assert!(!still_current(&txn, &token, &snapshot).await, "access saved while the handshake was in flight (R04)");
        let snapshot = crate::convert::user(changed).unwrap();
        assert!(still_current(&txn, &token, &snapshot).await);
        crate::auth::end_sessions(&txn, id, None).await.unwrap();
        let gone = !still_current(&txn, &token, &snapshot).await;
        txn.rollback().await.unwrap();
        assert!(gone, "signed out while the handshake was in flight");
    }

    #[test]
    fn live_updates_need_an_active_account_this_site_and_no_pending_password() {
        let mut headers = HeaderMap::new();
        headers.insert("host", "localhost:8737".parse().unwrap());
        headers.insert("origin", "http://localhost:8737".parse().unwrap());
        let mut u = person(UserRole::SiteMonitor);
        u.is_active = true;
        assert!(may_connect(&u, &headers).is_ok());
        u.must_change_password = true;
        assert!(matches!(may_connect(&u, &headers), Err(AppError::Forbidden(_))), "refused until the new password is chosen");
        u.must_change_password = false;
        u.is_active = false;
        assert!(matches!(may_connect(&u, &headers), Err(AppError::Unauthorized(_))));
        u.is_active = true;
        headers.insert("origin", "https://evil.example".parse().unwrap());
        assert!(matches!(may_connect(&u, &headers), Err(AppError::Forbidden(_))), "another site's page");
    }
}

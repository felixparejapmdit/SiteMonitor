//! People and the access matrix: the office adds, edits and deactivates
//! accounts, resets passwords, and decides what each person may do.

use axum::extract::{Path, State};
use axum::Json;
use sea_orm::{ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait, IntoActiveModel, PaginatorTrait, QueryFilter, Set, Statement, TransactionTrait};
use shared::access::password_problem;
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::convert::{self, enc, to_json};
use crate::entities::{prelude::*, spatial_area, user};
use crate::error::{AppError, AppResult};
use crate::auth;
use crate::state::{AppState, CurrentUser};

/// A username: 3 to 40 characters, letters, digits, dot, dash or underscore.
pub fn username_ok(u: &str) -> bool {
    (3..=40).contains(&u.chars().count()) && u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Trims and checks the form; returns the cleaned values.
async fn validate(state: &AppState, req: &SaveUserRequest, editing: Option<Uuid>) -> AppResult<(String, UserRole, String, String, Vec<Uuid>)> {
    let name = req.name.trim().to_string();
    let username = req.username.trim().to_lowercase();
    let phone = req.phone.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("Please enter the person's name."));
    }
    let Some(role) = req.role else { return Err(AppError::bad("Please choose a role.")) };
    if !username_ok(&username) {
        return Err(AppError::bad("Please enter a username of 3 to 40 letters, digits, dots, dashes or underscores (no spaces)."));
    }
    let mut taken = Users::find().filter(user::Column::Username.eq(username.clone()));
    if let Some(id) = editing {
        taken = taken.filter(user::Column::Id.ne(id));
    }
    if taken.count(&state.db).await? > 0 {
        return Err(AppError::bad("Someone already uses that username."));
    }
    let areas = if role.zone_scoped() { req.assigned_area_ids.clone() } else { vec![] };
    if !areas.is_empty() {
        let found = SpatialAreas::find().filter(spatial_area::Column::Id.is_in(areas.clone())).count(&state.db).await?;
        if found as usize != areas.len() {
            return Err(AppError::bad("One of the chosen zones no longer exists. Please refresh and try again."));
        }
    }
    Ok((name, role, phone, username, areas))
}

/// A Maytungkulin's worker record (D-02): a new link must point at a worker
/// that exists and belongs to no other account. An unchanged link isn't checked
/// again, so an account whose worker was removed can still be edited or
/// deactivated (XC-11). Other roles have none.
async fn worker_link(db: &impl ConnectionTrait, role: UserRole, wanted: Option<Uuid>, before: Option<&User>) -> AppResult<Option<Uuid>> {
    let Some(w) = wanted.filter(|_| role == UserRole::Maytungkulin) else { return Ok(None) };
    if before.is_some_and(|b| b.worker_id == Some(w)) {
        return Ok(Some(w));
    }
    if crate::services::workforce::person(db, w).await?.is_none() {
        return Err(AppError::bad("That worker record no longer exists. Please refresh and choose again."));
    }
    let mut taken = Users::find().filter(user::Column::WorkerId.eq(w));
    if let Some(b) = before {
        taken = taken.filter(user::Column::Id.ne(b.id));
    }
    if taken.count(db).await? > 0 {
        return Err(AppError::bad("Another account is already linked to that worker."));
    }
    Ok(Some(w))
}

/// A Maytungkulin account opens one worker's personal record, so adding,
/// linking, editing or resetting one needs "Change access" or the workforce
/// permission as well as "Add people" (HOST-085-12).
fn may_manage_worker_accounts(actor: &User) -> bool {
    actor.can(Permission::ManageAccess) || actor.can(Permission::ManageWorkforce)
}

fn worker_accounts_only() -> AppError {
    AppError::forbidden(
        "Only someone with \u{201c}Change access\u{201d} or \u{201c}Assignments, personnel & project groups\u{201d} can add, link, change or reset a Maytungkulin account.",
    )
}

/// Nobody deactivates their own account or changes their own role (an Office
/// Staff account included): someone else has to.
fn own_account_change(me: Uuid, before: &User, role: UserRole, is_active: bool) -> bool {
    before.id == me && (!is_active || role != before.role)
}

/// A zone-limited person's own zones are their access: "Add people" alone can't
/// widen them (R02), so only "Change access" may change one's own zones.
fn own_zone_change(actor: &User, before: &User, role: UserRole, areas: &[Uuid]) -> bool {
    before.id == actor.id && role.zone_scoped() && areas != before.assigned_area_ids && !actor.can(Permission::ManageAccess)
}

/// Without "Change access", "Add people" gives only zones the actor works in
/// (R02's rule, for other people's accounts too); zones an account already has
/// aren't checked again.
fn zones_out_of_reach(actor: &User, before: &[Uuid], after: &[Uuid], parent_of: impl Fn(Uuid) -> Option<Uuid>) -> bool {
    !actor.can(Permission::ManageAccess) && after.iter().any(|z| !before.contains(z) && !shared::access::works_in(actor, *z, &parent_of))
}

async fn check_zones_in_reach(db: &impl ConnectionTrait, actor: &User, before: &[Uuid], after: &[Uuid]) -> AppResult<()> {
    if actor.can(Permission::ManageAccess) || !actor.role.zone_scoped() || after.iter().all(|z| before.contains(z)) {
        return Ok(());
    }
    let parents: std::collections::HashMap<Uuid, Option<Uuid>> = SpatialAreas::find().all(db).await?.into_iter().map(|a| (a.id, a.parent_id)).collect();
    if zones_out_of_reach(actor, before, after, |z| parents.get(&z).copied().flatten()) {
        return Err(AppError::forbidden("You can only give zones you work in yourself. Ask someone with \u{201c}Change access\u{201d}."));
    }
    Ok(())
}

/// The administration permissions: whoever holds one can change other people's
/// accounts, access or the whole estate.
const ADMINISTRATION: [Permission; 3] = [Permission::ManagePeople, Permission::ManageAccess, Permission::ManageSettings];

/// Whether `actor` may create, edit, reset or (de)activate an account whose
/// permissions are `before` now and `after` afterwards. "Change access" is the
/// top authority (it can grant anything, its holder included). Without it,
/// "Add people" reaches only accounts with no administration permission and
/// nothing the actor doesn't hold, so it can't mint or take over an admin.
pub fn may_manage(actor: &User, before: &[Permission], after: &[Permission]) -> bool {
    actor.can(Permission::ManageAccess) || before.iter().chain(after).all(|p| !ADMINISTRATION.contains(p) && actor.can(*p))
}

fn beyond_your_access() -> AppError {
    AppError::forbidden(
        "Only someone with \u{201c}Change access\u{201d} can add, change or reset an account with more access than yours, or an administrator.",
    )
}

/// `POST /api/users` — add a person (Office Admin).
pub async fn create(State(state): State<AppState>, me: CurrentUser, Json(req): Json<SaveUserRequest>) -> AppResult<Json<User>> {
    me.require(Permission::ManagePeople)?;
    if req.role == Some(UserRole::Maytungkulin) && !may_manage_worker_accounts(&me.0) {
        return Err(worker_accounts_only());
    }
    let (name, role, phone, username, areas) = validate(&state, &req, None).await?;
    let link = worker_link(&state.db, role, req.worker_id, None).await?;
    if !may_manage(&me.0, &[], &convert::permissions(&AccessOverrides::default(), role)) {
        return Err(beyond_your_access());
    }
    check_zones_in_reach(&state.db, &me.0, &[], &areas).await?;
    let first = req.initial_password.clone().unwrap_or_default();
    if let Some(p) = password_problem(&first, &username) {
        return Err(AppError::bad(format!("First password: {p}")));
    }
    let hash = auth::hash_blocking(first).await?;
    let saved = user::ActiveModel {
        id: Set(Uuid::new_v4()),
        name: Set(name),
        role: Set(enc(&role)),
        phone: Set(phone),
        username: Set(username),
        assigned_area_ids: Set(to_json(&areas)),
        is_active: Set(true),
        password_hash: Set(Some(hash)),
        must_change_password: Set(true),
        permission_overrides: Set(serde_json::json!({})),
        last_sign_in_at: Set(None),
        last_workspace: Set(None),
        appearance: Set(serde_json::json!({})),
        worker_id: Set(link),
    }
    .insert(&state.db)
    .await?;
    auth::audit(&state.db, me.0.id, saved.id, &format!("Account created as {}", role.label())).await?;
    if link.is_some() {
        auth::audit(&state.db, me.0.id, saved.id, "Linked to a worker record").await?;
    }
    state.hub.changed(&[DataScope::Users]).await;
    Ok(Json(convert::user(saved).ok_or_else(|| convert::unreadable("person"))?))
}

/// `PUT /api/users/{id}` — edit details, change role, or (de)activate (Office Admin).
pub async fn update(
    State(state): State<AppState>,
    me: CurrentUser,
    Path(id): Path<Uuid>,
    Json(req): Json<SaveUserRequest>,
) -> AppResult<Json<User>> {
    me.require(Permission::ManagePeople)?;
    let (name, role, phone, username, areas) = validate(&state, &req, Some(id)).await?;
    // One account change at a time, so two admins can't switch each other off at once.
    let txn = state.db.begin().await?;
    auth::lock_accounts(&txn).await?;
    let row = Users::find_by_id(id).one(&txn).await?.ok_or_else(|| AppError::not_found("person"))?;
    let before = convert::user(row.clone()).ok_or_else(|| convert::unreadable("person"))?;
    if own_account_change(me.0.id, &before, role, req.is_active) {
        return Err(AppError::bad("You can't deactivate yourself or change your own role. Ask another Office Admin."));
    }
    if own_zone_change(&me.0, &before, role, &areas) {
        return Err(AppError::bad("You can't change your own zones. Ask another admin."));
    }
    check_zones_in_reach(&txn, &me.0, &before.assigned_area_ids, &areas).await?;
    let wanted = req.worker_id.filter(|_| role == UserRole::Maytungkulin);
    let worker_account = before.role == UserRole::Maytungkulin || role == UserRole::Maytungkulin || wanted != before.worker_id;
    if worker_account && !may_manage_worker_accounts(&me.0) {
        return Err(worker_accounts_only());
    }
    let link = worker_link(&txn, role, wanted, Some(&before)).await?;
    let role_changed = role != before.role;
    // A new role starts from that role's defaults.
    let mut after = before.clone();
    after.role = role;
    after.is_active = req.is_active;
    if role_changed {
        after.access = AccessOverrides::default();
    }
    after.permissions = convert::permissions(&after.access, role);
    if id != me.0.id && !may_manage(&me.0, &before.permissions, &after.permissions) {
        return Err(beyond_your_access());
    }
    keep_an_administrator(&txn, &[after]).await?;
    let mut a = row.into_active_model();
    if role_changed {
        a.permission_overrides = Set(serde_json::json!({}));
    }
    a.name = Set(name);
    a.role = Set(enc(&role));
    a.phone = Set(phone);
    a.username = Set(username);
    a.assigned_area_ids = Set(to_json(&areas));
    a.is_active = Set(req.is_active);
    a.worker_id = Set(link);
    let saved = a.update(&txn).await?;
    // A new role, a new link (whose records the portal shows) or deactivation:
    // open sessions end, so the person signs in again under what they may do now.
    let relinked = link != before.worker_id;
    if role_changed || relinked || !req.is_active {
        auth::end_sessions(&txn, id, None).await?;
    }
    if relinked {
        auth::audit(&txn, me.0.id, id, if link.is_some() { "Linked to a worker record; signed out" } else { "Unlinked from its worker record; signed out" }).await?;
    }
    if role_changed {
        let msg = format!("Role changed from {} to {} (access reset to the role's defaults); signed out", before.role.label(), role.label());
        auth::audit(&txn, me.0.id, id, &msg).await?;
    }
    if before.is_active != req.is_active {
        auth::audit(&txn, me.0.id, id, if req.is_active { "Account reactivated" } else { "Account deactivated and signed out" }).await?;
    }
    txn.commit().await?;
    state.hub.changed(&[DataScope::Users]).await;
    // Live updates follow the role, zones and account as they are now.
    if role_changed || relinked || before.is_active != req.is_active || areas != before.assigned_area_ids {
        state.hub.drop_user(id).await;
    }
    Ok(Json(convert::user(saved).ok_or_else(|| convert::unreadable("person"))?))
}

/// An active person who can run the administration: add people, change
/// access and change estate settings.
fn administrator(u: &User) -> bool {
    u.is_active && ADMINISTRATION.iter().all(|p| u.can(*p))
}

/// The last active administrator stays one, or nobody could run SiteMonitor's
/// administration again. `replaced` are users as they would be after the
/// change. Call it inside a transaction holding `auth::lock_accounts`.
async fn keep_an_administrator(db: &impl ConnectionTrait, replaced: &[User]) -> AppResult<()> {
    // An account that can't be read can't sign in, so it never counts as an administrator.
    let all: Vec<User> = Users::find().all(db).await?.into_iter().filter_map(convert::user).collect();
    let after = all.iter().map(|u| replaced.iter().find(|r| r.id == u.id).unwrap_or(u));
    // Only a change that removes the last one is refused, so an installation
    // that already lacks one can still be fixed.
    if all.iter().any(administrator) && !after.clone().any(administrator) {
        return Err(AppError::bad(
            "At least one active person must keep \u{201c}Add people & reset passwords\u{201d}, \u{201c}Change access\u{201d} and \u{201c}Change estate settings\u{201d}, or nobody could run the administration any more.",
        ));
    }
    Ok(())
}

/// `POST /api/users/{id}/reset-password` — issues a one-time password and signs the person out.
pub async fn reset_password(
    State(state): State<AppState>,
    me: CurrentUser,
    Path(id): Path<Uuid>,
) -> AppResult<Json<ResetPasswordResponse>> {
    me.require(Permission::ManagePeople)?;
    if id == me.0.id {
        return Err(AppError::bad("To change your own password, use \u{201c}Change password\u{201d} in your account menu."));
    }
    let row = Users::find_by_id(id).one(&state.db).await?.ok_or_else(|| AppError::not_found("person"))?;
    // A reset hands over the account, so it is held to the same limits as an edit.
    let target = convert::user(row.clone()).ok_or_else(|| convert::unreadable("person"))?;
    if target.role == UserRole::Maytungkulin && !may_manage_worker_accounts(&me.0) {
        return Err(worker_accounts_only());
    }
    if !may_manage(&me.0, &target.permissions, &target.permissions) {
        return Err(beyond_your_access());
    }
    let temporary_password = auth::temporary_password();
    let mut a = row.into_active_model();
    a.password_hash = Set(Some(auth::hash_blocking(temporary_password.clone()).await?));
    a.must_change_password = Set(true);
    a.update(&state.db).await?;
    auth::end_sessions(&state.db, id, None).await?;
    auth::audit(&state.db, me.0.id, id, "Password reset; signed out everywhere").await?;
    state.hub.changed(&[DataScope::Users]).await;
    state.hub.drop_user(id).await;
    Ok(Json(ResetPasswordResponse { temporary_password }))
}

async fn matrix(state: &AppState) -> AppResult<AccessMatrixResponse> {
    let mut users: Vec<User> = Users::find().all(&state.db).await?.into_iter().filter_map(convert::user).collect();
    users.sort_by_key(|u| (!u.is_active, UserRole::ALL.iter().position(|r| *r == u.role), u.name.clone()));
    let rows = state
        .db
        .query_all(Statement::from_string(
            DatabaseBackend::Postgres,
            "SELECT a.id, a.at, coalesce(ac.name, 'Someone') AS actor, coalesce(t.name, 'Someone') AS target, a.summary
             FROM access_audit a LEFT JOIN users ac ON ac.id = a.actor_id LEFT JOIN users t ON t.id = a.target_id
             ORDER BY a.at DESC LIMIT 60",
        ))
        .await?;
    let audit = rows
        .into_iter()
        .map(|r| {
            Ok(AccessAuditEntry {
                id: r.try_get("", "id")?,
                at: r.try_get("", "at")?,
                actor_name: r.try_get("", "actor")?,
                target_name: r.try_get("", "target")?,
                summary: r.try_get("", "summary")?,
            })
        })
        .collect::<Result<Vec<_>, sea_orm::DbErr>>()?;
    Ok(AccessMatrixResponse { users, audit })
}

/// `GET /api/access` — everyone's effective permissions plus the change log.
pub async fn access_matrix(State(state): State<AppState>, me: CurrentUser) -> AppResult<Json<AccessMatrixResponse>> {
    me.require(Permission::ManageAccess)?;
    Ok(Json(matrix(&state).await?))
}

fn names(ps: &[Permission]) -> String {
    ps.iter().map(|p| p.label()).collect::<Vec<_>>().join(", ")
}

/// `PUT /api/access` — saves several people's access at once (all or nothing).
pub async fn save_access(
    State(state): State<AppState>,
    me: CurrentUser,
    Json(req): Json<SaveAccessRequest>,
) -> AppResult<Json<AccessMatrixResponse>> {
    me.require(Permission::ManageAccess)?;
    let txn = state.db.begin().await?;
    auth::lock_accounts(&txn).await?;
    let mut planned: Vec<(User, String)> = vec![];
    for c in &req.changes {
        let row = Users::find_by_id(c.user_id).one(&txn).await?.ok_or_else(|| AppError::not_found("person"))?;
        let before = convert::user(row).ok_or_else(|| convert::unreadable("person"))?;
        let mut access = c.access.normalized(before.role);
        // While the Clinic module is off its permission can't be seen or changed:
        // keep whatever each person had, so switching the module back on restores it.
        if !convert::CLINIC_ON.load(std::sync::atomic::Ordering::Relaxed) {
            access.granted.retain(|p| *p != Permission::ManageClinic);
            access.revoked.retain(|p| *p != Permission::ManageClinic);
            if before.access.granted.contains(&Permission::ManageClinic) {
                access.granted.push(Permission::ManageClinic);
            }
            if before.access.revoked.contains(&Permission::ManageClinic) {
                access.revoked.push(Permission::ManageClinic);
            }
            access = access.normalized(before.role);
        }
        let effective = convert::permissions(&access, before.role);
        if before.id == me.0.id && !effective.contains(&Permission::ManageAccess) {
            return Err(AppError::bad("You can't remove your own \u{201c}Change access\u{201d} permission. Ask another admin."));
        }
        let added: Vec<Permission> = effective.iter().copied().filter(|p| !before.permissions.contains(p)).collect();
        let removed: Vec<Permission> = before.permissions.iter().copied().filter(|p| !effective.contains(p)).collect();
        if added.is_empty() && removed.is_empty() && access == before.access {
            continue;
        }
        let mut parts = vec![];
        if !added.is_empty() {
            parts.push(format!("Granted: {}", names(&added)));
        }
        if !removed.is_empty() {
            parts.push(format!("Removed: {}", names(&removed)));
        }
        if parts.is_empty() {
            parts.push("Reset to the role's defaults".to_string());
        }
        let mut after = before;
        after.access = access;
        after.permissions = effective;
        planned.push((after, parts.join(" \u{b7} ")));
    }
    if planned.is_empty() {
        return Ok(Json(matrix(&state).await?));
    }
    keep_an_administrator(&txn, &planned.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>()).await?;
    for (u, summary) in &planned {
        txn.execute(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE users SET permission_overrides = $1 WHERE id = $2",
            [serde_json::to_value(&u.access).unwrap_or_default().into(), u.id.into()],
        ))
        .await?;
        auth::audit(&txn, me.0.id, u.id, summary).await?;
    }
    txn.commit().await?;
    state.hub.changed(&[DataScope::Users]).await;
    // Sessions stay; each live connection reopens with the new access.
    for (u, _) in &planned {
        state.hub.drop_user(u.id).await;
    }
    Ok(Json(matrix(&state).await?))
}

#[cfg(test)]
mod tests {
    use super::{administrator, may_manage, may_manage_worker_accounts, own_account_change, own_zone_change, username_ok, zones_out_of_reach};
    use shared::access::AccessOverrides;
    use shared::{Permission, User, UserRole};

    fn person(role: UserRole, granted: Vec<Permission>, revoked: Vec<Permission>) -> User {
        let access = AccessOverrides { granted, revoked };
        User {
            id: uuid::Uuid::nil(),
            name: String::new(),
            role,
            phone: String::new(),
            username: String::new(),
            assigned_area_ids: vec![],
            is_active: true,
            permissions: access.effective(role),
            access,
            must_change_password: false,
            last_sign_in_at: None,
            last_workspace: None,
            appearance: Default::default(),
            worker_id: None,
        }
    }

    #[test]
    fn add_people_alone_cannot_reach_an_administrator() {
        use Permission::*;
        use UserRole::*;
        let admin = person(OfficeAdmin, vec![], vec![]);
        let clerk = person(SiteMonitor, vec![ManagePeople], vec![]);
        let monitor = person(SiteMonitor, vec![], vec![]);
        let office = |p: &User| p.permissions.clone();
        let office_defaults = office(&admin);

        // The full administrator may do anything, including adding another administrator.
        assert!(may_manage(&admin, &[], &office_defaults));
        assert!(may_manage(&admin, &office_defaults, &office_defaults));

        // "Add people" without "Change access": ordinary staff only.
        assert!(may_manage(&clerk, &[], &office(&monitor)), "a Site Monitor within the clerk's own access");
        assert!(!may_manage(&clerk, &[], &office_defaults), "creating an Office Admin");
        assert!(!may_manage(&clerk, &office(&monitor), &office_defaults), "promoting a Site Monitor");
        assert!(!may_manage(&clerk, &office_defaults, &office_defaults), "resetting an administrator's password");
        assert!(!may_manage(&clerk, &office(&clerk), &office(&clerk)), "taking over another people manager");
        let owner = person(VipClient, vec![], vec![]);
        assert!(!may_manage(&clerk, &[], &office(&owner)), "access the clerk doesn't hold");

        // An Office Admin whose "Change access" was removed is held to the same limits.
        let limited = person(OfficeAdmin, vec![], vec![ManageAccess]);
        assert!(!may_manage(&limited, &[], &office_defaults));
        assert!(may_manage(&limited, &[], &office(&monitor)));

        assert!(administrator(&admin));
        assert!(!administrator(&limited));
        assert!(!administrator(&User { is_active: false, ..admin.clone() }));
    }

    #[test]
    fn worker_accounts_need_change_access_or_the_workforce_permission() {
        use Permission::*;
        use UserRole::*;
        // "Add people" alone passes may_manage for a Maytungkulin (who holds no
        // permission), so this second check is what stops a clerk linking or
        // taking over a worker's portal.
        let clerk = person(OfficeStaff, vec![ManagePeople], vec![]);
        assert!(may_manage(&clerk, &[], &[]));
        assert!(!may_manage_worker_accounts(&clerk));
        assert!(!may_manage_worker_accounts(&person(SiteMonitor, vec![ManagePeople], vec![])));
        assert!(may_manage_worker_accounts(&person(OfficeStaff, vec![ManagePeople, ManageWorkforce], vec![])));
        assert!(may_manage_worker_accounts(&person(OfficeStaff, vec![ManagePeople, ManageAccess], vec![])));
        assert!(may_manage_worker_accounts(&person(OfficeAdmin, vec![], vec![])));
        assert!(may_manage_worker_accounts(&person(OfficeAdmin, vec![], vec![ManageAccess])), "workforce alone is enough");
        assert!(!may_manage_worker_accounts(&person(OfficeAdmin, vec![], vec![ManageAccess, ManageWorkforce])));
    }

    #[test]
    fn nobody_deactivates_themselves_or_changes_their_own_role() {
        use UserRole::*;
        let me = uuid::Uuid::new_v4();
        let staff = User { id: me, ..person(OfficeStaff, vec![Permission::ManagePeople], vec![]) };
        assert!(own_account_change(me, &staff, OfficeStaff, false), "deactivating itself");
        assert!(own_account_change(me, &staff, OfficeAdmin, true), "promoting itself");
        assert!(own_account_change(me, &staff, SiteMonitor, true), "changing its own role");
        assert!(!own_account_change(me, &staff, OfficeStaff, true), "its own name, phone or zones");
        assert!(!own_account_change(uuid::Uuid::new_v4(), &staff, SiteMonitor, false), "someone else's account");
    }

    #[test]
    fn a_zone_limited_person_cannot_widen_their_own_zones() {
        use Permission::*;
        use UserRole::*;
        let (garden, pool) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        let clerk = User { id: uuid::Uuid::from_u128(9), assigned_area_ids: vec![garden], ..person(SiteMonitor, vec![ManagePeople], vec![]) };
        assert!(own_zone_change(&clerk, &clerk, SiteMonitor, &[garden, pool]), "giving itself another zone (R02)");
        assert!(own_zone_change(&clerk, &clerk, SiteMonitor, &[]), "dropping its own zones is refused too");
        assert!(!own_zone_change(&clerk, &clerk, SiteMonitor, &[garden]), "its zones unchanged");
        let other = User { id: uuid::Uuid::from_u128(5), ..clerk.clone() };
        assert!(!own_zone_change(&clerk, &other, SiteMonitor, &[garden, pool]), "someone else's zones are not its own change");
        let top = User { id: uuid::Uuid::from_u128(10), assigned_area_ids: vec![garden], ..person(SiteMonitor, vec![ManagePeople, ManageAccess], vec![]) };
        assert!(!own_zone_change(&top, &top, SiteMonitor, &[garden, pool]), "Change access may change its own zones");
        assert!(!own_zone_change(&clerk, &clerk, OfficeAdmin, &[]), "a role without zones has none to change");
    }

    #[test]
    fn add_people_gives_only_zones_the_actor_works_in() {
        use Permission::*;
        use UserRole::*;
        let (garden, bed, pool) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2), uuid::Uuid::from_u128(3));
        let parent = |z: uuid::Uuid| (z == bed).then_some(garden);
        let clerk = User { assigned_area_ids: vec![garden], ..person(SiteMonitor, vec![ManagePeople], vec![]) };
        assert!(zones_out_of_reach(&clerk, &[], &[pool], parent), "a new account in a zone the clerk can't reach");
        assert!(zones_out_of_reach(&clerk, &[garden], &[garden, pool], parent), "adding an unreachable zone to someone");
        assert!(!zones_out_of_reach(&clerk, &[], &[garden, bed], parent), "its own zone and one inside it");
        assert!(!zones_out_of_reach(&clerk, &[pool], &[pool], parent), "a zone the account already had isn't checked again");
        assert!(!zones_out_of_reach(&clerk, &[pool, garden], &[garden], parent), "removing a zone");
        let top = User { assigned_area_ids: vec![garden], ..person(SiteMonitor, vec![ManagePeople, ManageAccess], vec![]) };
        assert!(!zones_out_of_reach(&top, &[], &[pool], parent), "Change access gives any zone");
        let admin = person(OfficeAdmin, vec![], vec![ManageAccess]);
        assert!(!zones_out_of_reach(&admin, &[], &[pool], parent), "an office-wide role works in every zone");
    }

    #[test]
    fn usernames() {
        for ok in ["marco", "jun.dela-cruz", "ana_2", "abc"] {
            assert!(username_ok(ok), "{ok}");
        }
        for bad in ["ab", "has space", "name@example.com", "", &"x".repeat(41)] {
            assert!(!username_ok(bad), "{bad}");
        }
    }
}

//! Approved cross-workspace links (Phase 17, D-93 to D-97): a Construction project names at most one
//! Financial project, and a Residential replacement request names at most one Financial purchase.
//!
//! A link is a reference and nothing more: it never moves, copies or changes a figure, and is never made
//! automatically. Each write function runs in the caller's transaction and checks the rights of both sides
//! first; nothing here commits. Nothing here touches a report: the link is read by the project and replacement
//! pages only, and only by someone with Financial View (D-95), so no one else can tell a link exists.

use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, SqlErr};
use serde_json::{json, Value};
use uuid::Uuid;

use shared::financial::{FinancialLink, LinkedReplacement, LinkedWork, ProjectLinks, PurchaseLinks};
use shared::residential_assets::{ReplacementRow, ReplacementStage};
use shared::{Domain, Permission, User, UserRole};

use crate::convert;
use crate::entities::{prelude::WorkItems, work_item};
use crate::error::{AppError, AppResult};
use crate::routes::maint::residential::{audit, VISIBLE};
use crate::routes::maint::residential_replace::{lock, FROM, STAGE_SQL};
use crate::routes::maint::{need, Scope};
use crate::services::all_areas;
use crate::services::financial_write::{count, project_exists, stmt};
use crate::state::CurrentUser;

pub const NO_PROJECT: &str = "That Financial project no longer exists.";
pub const NO_PURCHASE: &str = "That purchase no longer exists.";
/// Words for a delete refused because work in another workspace points at the project. It doesn't name the work: the approver may not be able to see it.
pub const PROJECT_LINKED: &str = "This project is linked to work in another workspace. Unlink it there first.";

/// The words for a purchase that a replacement request points at.
pub fn purchase_linked(item: &str) -> String {
    format!("{item} is linked to a replacement request. Unlink it there first.")
}

/// A foreign-key violation (SQLSTATE 23503) becomes `refusal`: the record was linked or deleted between the check and the write.
pub(crate) fn fk_to(e: DbErr, refusal: AppError) -> AppError {
    if matches!(e.sql_err(), Some(SqlErr::ForeignKeyConstraintViolation(_))) {
        refusal
    } else {
        e.into()
    }
}

/// A delete that hit a link in a race: the same 409 in words, never a 500.
pub(crate) fn if_linked(e: DbErr, words: impl Into<String>) -> AppError {
    fk_to(e, AppError::Conflict(words.into()))
}

/// Both Financial rights a write on either side needs (D-94).
fn finance_rights(me: &CurrentUser) -> AppResult<()> {
    me.require(Permission::AccessFinancial)?;
    me.require(Permission::EditFinancial)
}

/// D-95: only someone who can open the Financial workspace and read it sees a link at all.
pub fn sees_financial(me: &User) -> bool {
    me.can(Permission::AccessFinancial) && me.can(Permission::ViewFinancial)
}

// ------------------------------------------------------------------ Construction project <-> Financial project

/// Links a Construction project to a Financial project, replacing any current link; `None` unlinks.
// shortcut: a Construction project's link and unlink are not recorded anywhere but the row's `linked_by` and `linked_at`
// (its timeline is shown to everyone who sees the project), so an unlink leaves no trace; upgrade when the owner decides where it is kept (O-41).
pub async fn link_work(db: &impl ConnectionTrait, me: &CurrentUser, work: Uuid, project: Option<Uuid>) -> AppResult<()> {
    me.require(Permission::ManageProjects)?;
    finance_rights(me)?;
    me.require_job(db, work).await?;
    let item = WorkItems::find_by_id(work).one(db).await?.ok_or_else(|| AppError::not_found("project"))?;
    if item.domain.as_deref().and_then(Domain::parse) != Some(Domain::Construction) {
        return Err(AppError::bad("Only a Construction project can be linked to a Financial project."));
    }
    let Some(project) = project else {
        db.execute(stmt("DELETE FROM fin_work_links WHERE work_item_id = $1", vec![work.into()])).await?;
        return Ok(());
    };
    // Locked shared, so a delete of the project waits for this transaction.
    let found = db.query_one(stmt("SELECT status FROM bmp_projects WHERE id = $1 FOR SHARE", vec![project.into()])).await?.ok_or_else(|| AppError::NotFound(NO_PROJECT.into()))?;
    if found.try_get::<Option<String>>("", "status")?.as_deref() == Some("completed") {
        return Err(AppError::Conflict("This Financial project is completed; reopen it to link work.".into()));
    }
    db.execute(stmt(
        "INSERT INTO fin_work_links (work_item_id, bmp_project_id, linked_by) VALUES ($1, $2, $3) \
         ON CONFLICT (work_item_id) DO UPDATE SET bmp_project_id = EXCLUDED.bmp_project_id, linked_by = EXCLUDED.linked_by, linked_at = now()",
        vec![work.into(), project.into(), me.0.id.into()],
    ))
    .await
    .map_err(|e| fk_to(e, AppError::NotFound(NO_PROJECT.into())))?;
    Ok(())
}

/// The Financial project a Construction project names, for someone who may see it (D-95); `None` for everyone else.
pub async fn work_link(db: &impl ConnectionTrait, me: &CurrentUser, work: Uuid) -> AppResult<Option<FinancialLink>> {
    if !sees_financial(&me.0) {
        return Ok(None);
    }
    let Some(r) = db
        .query_one(stmt("SELECT p.id, p.name FROM fin_work_links l JOIN bmp_projects p ON p.id = l.bmp_project_id WHERE l.work_item_id = $1", vec![work.into()]))
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(FinancialLink { project_id: r.try_get("", "id")?, name: r.try_get("", "name")? }))
}

/// Whether this person can open a Construction project: its workspace, and its zone for a Site Monitor or Office Staff.
/// The same rule as `CurrentUser::require_job`, for lists (D-95).
pub fn can_open_work(me: &User, domain: Option<Domain>, area: Uuid, parent_of: impl Fn(Uuid) -> Option<Uuid>) -> bool {
    me.sees_domain(domain) && shared::access::works_in(me, area, parent_of)
}

/// `GET /api/financial/projects/{id}/links`: the linked Construction projects the caller can open, and no others.
pub async fn project_links(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid) -> AppResult<ProjectLinks> {
    me.require(Permission::ViewFinancial)?;
    project_exists(db, project).await?;
    let ids: Vec<Uuid> = db
        .query_all(stmt("SELECT work_item_id FROM fin_work_links WHERE bmp_project_id = $1", vec![project.into()]))
        .await?
        .iter()
        .map(|r| r.try_get("", "work_item_id"))
        .collect::<Result<_, _>>()?;
    if ids.is_empty() {
        return Ok(ProjectLinks::default());
    }
    let parents: std::collections::HashMap<Uuid, Option<Uuid>> = all_areas(db).await?.into_iter().map(|a| (a.id, a.parent_id)).collect();
    let mut work: Vec<LinkedWork> = WorkItems::find()
        .filter(work_item::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .filter_map(convert::work_item)
        .filter(|w| can_open_work(&me.0, w.domain, w.area_id, |z| parents.get(&z).copied().flatten()))
        .map(|w| LinkedWork { id: w.id, title: w.title, status: w.status })
        .collect();
    work.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
    Ok(ProjectLinks { work })
}

// ------------------------------------------------------------------ replacement request <-> Financial purchase

/// Links a replacement request to a Financial purchase, replacing any current link; `None` unlinks. The request's
/// `purchase_ref` column is never written: its readers get the purchase's name filled in per caller (`fill_replacements`).
pub async fn link_replacement(db: &impl ConnectionTrait, me: &CurrentUser, scope: &Scope, id: Uuid, purchase: Option<Uuid>) -> AppResult<()> {
    need(me, Permission::WorkResidential)?;
    finance_rights(me)?;
    let l = lock(db, scope, id).await?;
    let before: Option<Uuid> =
        db.query_one(stmt("SELECT bmp_purchase_id FROM fin_replacement_links WHERE replacement_id = $1 FOR UPDATE", vec![id.into()])).await?.map(|r| r.try_get("", "bmp_purchase_id")).transpose()?;
    let Some(purchase) = purchase else {
        if before.is_some() {
            db.execute(stmt("DELETE FROM fin_replacement_links WHERE replacement_id = $1", vec![id.into()])).await?;
            audit(db, me.0.id, "res_replacement_requests", id, "unlink_purchase", json!({ "purchase_id": before }), json!({ "purchase_id": null }), "").await?;
        }
        return Ok(());
    };
    if l.stage == Some(ReplacementStage::Cancelled) {
        return Err(AppError::Conflict("A cancelled request can't be linked.".into()));
    }
    // Locked shared, so a delete of the purchase waits for this transaction.
    if db.query_one(stmt("SELECT 1 AS found FROM bmp_purchases WHERE id = $1 FOR SHARE", vec![purchase.into()])).await?.is_none() {
        return Err(AppError::NotFound(NO_PURCHASE.into()));
    }
    if before == Some(purchase) {
        return Ok(());
    }
    db.execute(stmt(
        "INSERT INTO fin_replacement_links (replacement_id, bmp_purchase_id, linked_by) VALUES ($1, $2, $3) \
         ON CONFLICT (replacement_id) DO UPDATE SET bmp_purchase_id = EXCLUDED.bmp_purchase_id, linked_by = EXCLUDED.linked_by, linked_at = now()",
        vec![id.into(), purchase.into(), me.0.id.into()],
    ))
    .await
    .map_err(|e| fk_to(e, AppError::NotFound(NO_PURCHASE.into())))?;
    audit(db, me.0.id, "res_replacement_requests", id, "link_purchase", json!({ "purchase_id": before }), json!({ "purchase_id": purchase }), "").await
}

/// Fills `purchase_ref` ("item · project") and `purchase_id` on replacement rows, for someone who may see them (D-95).
/// Everyone else keeps `None` in both, so nothing shows that a link exists. The stored `purchase_ref` column is never read.
pub async fn fill_replacements(db: &impl ConnectionTrait, me: &CurrentUser, rows: &mut [ReplacementRow]) -> AppResult<()> {
    if rows.is_empty() || !sees_financial(&me.0) {
        return Ok(());
    }
    let ids = json!(rows.iter().map(|r| r.id).collect::<Vec<_>>());
    let found = db
        .query_all(stmt(
            "SELECT l.replacement_id, l.bmp_purchase_id, p.item_name, j.name AS project FROM fin_replacement_links l \
             JOIN bmp_purchases p ON p.id = l.bmp_purchase_id JOIN bmp_projects j ON j.id = p.project_id \
             WHERE l.replacement_id IN (SELECT jsonb_array_elements_text($1::jsonb)::uuid)",
            vec![ids.into()],
        ))
        .await?;
    for f in found {
        let request: Uuid = f.try_get("", "replacement_id")?;
        if let Some(row) = rows.iter_mut().find(|r| r.id == request) {
            row.purchase_id = Some(f.try_get("", "bmp_purchase_id")?);
            row.purchase_ref = Some(format!("{} \u{b7} {}", f.try_get::<String>("", "item_name")?, f.try_get::<String>("", "project")?));
        }
    }
    Ok(())
}

/// Whether this person can open replacement requests at all: the Maintenance workspace and Residential View (the owner never).
pub fn can_open_replacements(me: &User) -> bool {
    me.role != UserRole::VipClient && me.can(Permission::AccessMaintenance) && me.can(Permission::ViewResidential)
}

/// `GET /api/financial/purchases/{id}/links`: the linked replacement requests the caller can open (their rights and their zones), and no others.
pub async fn purchase_links(db: &impl ConnectionTrait, me: &CurrentUser, scope: &Scope, purchase: Uuid) -> AppResult<PurchaseLinks> {
    me.require(Permission::ViewFinancial)?;
    if db.query_one(stmt("SELECT 1 AS found FROM bmp_purchases WHERE id = $1", vec![purchase.into()])).await?.is_none() {
        return Err(AppError::not_found("purchase"));
    }
    if !can_open_replacements(&me.0) {
        return Ok(PurchaseLinks::default());
    }
    let found = db
        .query_all(stmt(
            &format!(
                "SELECT jsonb_build_object('id', q.id, 'label', e.label, 'stage', {STAGE_SQL}) AS j FROM {FROM} \
                 JOIN fin_replacement_links l ON l.replacement_id = q.id WHERE l.bmp_purchase_id = $2 AND {VISIBLE} \
                 ORDER BY q.submitted_at DESC NULLS LAST, q.id"
            ),
            vec![scope.sql(), purchase.into()],
        ))
        .await?;
    let mut replacements = vec![];
    for r in found {
        let j: Value = r.try_get("", "j")?;
        replacements.push(LinkedReplacement {
            id: serde_json::from_value(j["id"].clone()).map_err(|e| AppError::Internal(e.into()))?,
            label: j["label"].as_str().map(str::to_string),
            stage: serde_json::from_value(j["stage"].clone()).ok().flatten(),
        });
    }
    Ok(PurchaseLinks { replacements })
}

/// Rows linked to a purchase, whoever can see them: only for the delete guard.
pub async fn replacements_of(db: &impl ConnectionTrait, purchase: Uuid) -> AppResult<i64> {
    count(db, "SELECT count(*) AS n FROM fin_replacement_links WHERE bmp_purchase_id = $1", purchase).await
}

/// Rows linked to a project, whoever can see them: only for the delete guard.
pub async fn work_of(db: &impl ConnectionTrait, project: Uuid) -> AppResult<i64> {
    count(db, "SELECT count(*) AS n FROM fin_work_links WHERE bmp_project_id = $1", project).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::financial_write::tests::{project, start, who};
    use crate::services::financial_write::{create_project, delete_project};
    use sea_orm::{DatabaseTransaction, TransactionTrait};
    use shared::financial::DeleteRequest;
    use shared::UserRole;

    fn user(role: UserRole, perms: &[Permission], areas: Vec<Uuid>) -> User {
        let mut u: User = serde_json::from_value(json!({ "id": Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": areas })).unwrap();
        u.permissions = perms.to_vec();
        u
    }

    #[test]
    fn financial_sight_needs_the_workspace_and_view() {
        assert!(sees_financial(&user(UserRole::OfficeAdmin, &[Permission::AccessFinancial, Permission::ViewFinancial], vec![])));
        assert!(!sees_financial(&user(UserRole::OfficeAdmin, &[Permission::AccessFinancial], vec![])), "no View");
        assert!(!sees_financial(&user(UserRole::OfficeAdmin, &[Permission::ViewFinancial], vec![])), "no workspace");
        assert!(!sees_financial(&user(UserRole::OfficeAdmin, &[Permission::AccessConstruction], vec![])));
    }

    #[test]
    fn a_linked_construction_project_opens_only_in_its_workspace_and_zone() {
        let (zone, inside, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let parent_of = |z: Uuid| (z == inside).then_some(zone);
        let office = user(UserRole::OfficeAdmin, &[Permission::AccessConstruction], vec![]);
        assert!(can_open_work(&office, Some(Domain::Construction), other, parent_of), "the office sees every zone");
        assert!(!can_open_work(&office, Some(Domain::Maintenance), other, parent_of), "not a workspace it lacks");
        let monitor = user(UserRole::SiteMonitor, &[Permission::AccessConstruction], vec![zone]);
        assert!(can_open_work(&monitor, Some(Domain::Construction), zone, parent_of) && can_open_work(&monitor, Some(Domain::Construction), inside, parent_of), "its zone and the zones inside");
        assert!(!can_open_work(&monitor, Some(Domain::Construction), other, parent_of), "not another zone");
        let finance_only = user(UserRole::SiteMonitor, &[Permission::AccessFinancial, Permission::ViewFinancial], vec![zone]);
        assert!(!can_open_work(&finance_only, Some(Domain::Construction), zone, parent_of), "Financial alone doesn't open Construction");
    }

    #[test]
    fn a_linked_replacement_opens_only_with_maintenance_and_residential_view() {
        assert!(can_open_replacements(&user(UserRole::OfficeAdmin, &[Permission::AccessMaintenance, Permission::ViewResidential], vec![])));
        assert!(!can_open_replacements(&user(UserRole::OfficeAdmin, &[Permission::ViewResidential], vec![])), "no workspace");
        assert!(!can_open_replacements(&user(UserRole::OfficeAdmin, &[Permission::AccessMaintenance], vec![])), "no Residential View");
        assert!(!can_open_replacements(&user(UserRole::VipClient, &[Permission::AccessMaintenance, Permission::ViewResidential], vec![])), "never the owner");
    }

    #[test]
    fn the_words_name_the_purchase_only_where_the_spec_says() {
        assert_eq!(purchase_linked("Cement"), "Cement is linked to a replacement request. Unlink it there first.");
        assert!(!PROJECT_LINKED.contains("work item") && PROJECT_LINKED.ends_with("Unlink it there first."));
    }

    #[test]
    fn only_a_foreign_key_violation_is_a_refusal() {
        let other = DbErr::Custom("boom".into());
        assert!(matches!(if_linked(other, "x"), AppError::Db(_)), "anything else stays a database error");
    }

    // ---- database tests (skip without SITEMONITOR_TEST_DATABASE_URL); each runs in a transaction that is rolled back ----

    async fn n(db: &impl ConnectionTrait, sql: &str) -> i64 {
        db.query_one(stmt(sql, vec![])).await.unwrap().unwrap().try_get("", "n").unwrap()
    }

    /// A work item of `domain` in a new zone, and that zone.
    async fn make_work(txn: &DatabaseTransaction, domain: &str) -> (Uuid, Uuid) {
        let (map, area, work) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        txn.execute_unprepared(&format!(
            "INSERT INTO base_map_versions (id, version_name, orthographic_image_url) VALUES ('{map}', 'Link test', '');
             INSERT INTO spatial_areas (id, base_map_id, name, zone_class) VALUES ('{area}', '{map}', 'Link test zone', 'Recreational');
             INSERT INTO work_items (id, area_id, stream, title, description, status, original_deadline, current_target_deadline, group_leader_name, group_leader_phone, site_qc_officer_name, site_qc_officer_phone, admin_coordinator_name, admin_coordinator_phone, domain)
               VALUES ('{work}', '{area}', 'CapitalProject', 'Link test project', '', 'InProgress', now(), now(), '', '', '', '', '', '', '{domain}');"
        ))
        .await
        .unwrap();
        (work, area)
    }

    /// A violated foreign key inside a nested transaction (a savepoint), so the outer one survives.
    async fn violates(txn: &DatabaseTransaction, sql: &str, v: Vec<sea_orm::Value>) -> DbErr {
        let sp = txn.begin().await.unwrap();
        let e = sp.execute(stmt(sql, v)).await.unwrap_err();
        sp.rollback().await.unwrap();
        e
    }

    fn without_financial(me: CurrentUser) -> CurrentUser {
        CurrentUser(User { permissions: me.0.permissions.iter().copied().filter(|p| !matches!(p, Permission::ViewFinancial | Permission::AccessFinancial)).collect(), ..me.0 })
    }

    #[tokio::test]
    async fn a_foreign_key_violation_maps_to_the_words_and_nothing_else_does() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(_)) = start(&db).await else { return };
        let e = violates(&txn, "INSERT INTO fin_work_links (work_item_id, bmp_project_id) VALUES ($1, $2)", vec![Uuid::new_v4().into(), Uuid::new_v4().into()]).await;
        assert!(matches!(fk_to(e, AppError::NotFound(NO_PROJECT.into())), AppError::NotFound(m) if m == NO_PROJECT), "23503 on the link insert is the 404 in words");
        let e = violates(&txn, "INSERT INTO fin_replacement_links (replacement_id, bmp_purchase_id) VALUES ($1, $2)", vec![Uuid::new_v4().into(), Uuid::new_v4().into()]).await;
        assert!(matches!(if_linked(e, PROJECT_LINKED), AppError::Conflict(m) if m == PROJECT_LINKED), "and a delete's is the 409");
        let e = violates(&txn, "INSERT INTO bmp_boq_items (origin, project_id, item_name) VALUES ('native', NULL, 'x')", vec![]).await;
        assert!(matches!(if_linked(e, "x"), AppError::Db(_)), "a not-null violation is not a refusal");
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_construction_project_links_once_with_rights_on_both_sides_and_only_to_an_open_financial_project() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let (work, _) = make_work(&txn, "Construction").await;
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ManageProjects, Permission::AccessConstruction], actor);
        let no_finance_edit = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::ManageProjects, Permission::AccessConstruction], actor);
        // Office Staff holds no default right; an Office Admin would bring ManageProjects with it.
        let no_manage = who(UserRole::OfficeStaff, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::AccessConstruction], actor);
        let a = create_project(&txn, &editor, &project("Tower A")).await.unwrap();
        let b = create_project(&txn, &editor, &project("Tower B")).await.unwrap();
        assert!(matches!(link_work(&txn, &no_finance_edit, work, Some(a)).await, Err(AppError::Forbidden(_))), "a Construction manager without EditFinancial");
        assert!(matches!(link_work(&txn, &no_manage, work, Some(a)).await, Err(AppError::Forbidden(_))), "a Financial editor without ManageProjects");
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_work_links").await, 0);
        link_work(&txn, &editor, work, Some(a)).await.unwrap();
        assert_eq!(work_link(&txn, &editor, work).await.unwrap().map(|l| (l.project_id, l.name)), Some((a, "Tower A".into())));
        // D-95: a reader without Financial View sees nothing.
        let blind = without_financial(who(UserRole::OfficeAdmin, &[Permission::ManageProjects, Permission::AccessConstruction], actor));
        assert_eq!(work_link(&txn, &blind, work).await.unwrap(), None);
        // Relinking replaces the one row; unlinking twice is fine.
        link_work(&txn, &editor, work, Some(b)).await.unwrap();
        assert_eq!((n(&txn, "SELECT count(*) AS n FROM fin_work_links").await, work_link(&txn, &editor, work).await.unwrap().unwrap().project_id), (1, b));
        // A missing project is a 404 in words; a completed one is refused in words (an audited one is not), and unlinking always works.
        assert!(matches!(link_work(&txn, &editor, work, Some(Uuid::new_v4())).await, Err(AppError::NotFound(m)) if m == NO_PROJECT));
        txn.execute(stmt("UPDATE bmp_projects SET status = 'completed' WHERE id = $1", vec![a.into()])).await.unwrap();
        assert!(matches!(link_work(&txn, &editor, work, Some(a)).await, Err(AppError::Conflict(m)) if m == "This Financial project is completed; reopen it to link work."));
        txn.execute(stmt("UPDATE bmp_projects SET status = 'audited' WHERE id = $1", vec![a.into()])).await.unwrap();
        link_work(&txn, &editor, work, Some(a)).await.unwrap();
        txn.execute(stmt("UPDATE bmp_projects SET status = 'completed' WHERE id = $1", vec![a.into()])).await.unwrap();
        link_work(&txn, &editor, work, None).await.unwrap();
        link_work(&txn, &editor, work, None).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_work_links").await, 0);
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn only_a_construction_project_links_and_a_linked_project_cannot_be_deleted() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let (work, _) = make_work(&txn, "Construction").await;
        let (repair, _) = make_work(&txn, "Maintenance").await;
        let editor = who(
            UserRole::OfficeAdmin,
            &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial, Permission::ManageProjects, Permission::AccessConstruction, Permission::AccessMaintenance],
            actor,
        );
        let p = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        link_work(&txn, &editor, work, Some(p)).await.unwrap();
        let del = DeleteRequest { reason: "Entered twice".into(), version: 1 };
        assert!(matches!(delete_project(&txn, &editor, p, &del).await, Err(AppError::Conflict(m)) if m == PROJECT_LINKED), "refused in words");
        assert_eq!(work_of(&txn, p).await.unwrap(), 1);
        link_work(&txn, &editor, work, None).await.unwrap();
        delete_project(&txn, &editor, p, &del).await.unwrap();
        // A Maintenance-domain work item can't be linked.
        let q = create_project(&txn, &editor, &project("Other")).await.unwrap();
        assert!(matches!(link_work(&txn, &editor, repair, Some(q)).await, Err(AppError::BadRequest(m)) if m.contains("Only a Construction project")));
        txn.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn deleting_the_work_item_removes_its_link_and_the_project_read_lists_only_what_the_caller_can_open() {
        let Some(db) = crate::testdb::connect().await else { return };
        let (txn, Some(actor)) = start(&db).await else { return };
        let (work, area) = make_work(&txn, "Construction").await;
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ManageProjects, Permission::AccessConstruction], actor);
        let p = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        link_work(&txn, &editor, work, Some(p)).await.unwrap();
        assert_eq!(project_links(&txn, &editor, p).await.unwrap().work.iter().map(|w| w.id).collect::<Vec<_>>(), vec![work]);
        // No Construction workspace: an empty list, never a count or a name.
        let finance_only = who(UserRole::OfficeStaff, &[Permission::ViewFinancial], actor);
        assert!(project_links(&txn, &finance_only, p).await.unwrap().work.is_empty());
        // A Site Monitor of another zone sees none; one of this zone sees it.
        let mut monitor = who(UserRole::SiteMonitor, &[Permission::ViewFinancial, Permission::AccessConstruction], actor);
        monitor.0.assigned_area_ids = vec![Uuid::new_v4()];
        assert!(project_links(&txn, &monitor, p).await.unwrap().work.is_empty(), "outside its zones");
        monitor.0.assigned_area_ids = vec![area];
        assert_eq!(project_links(&txn, &monitor, p).await.unwrap().work.len(), 1, "inside its zone");
        assert!(matches!(project_links(&txn, &editor, Uuid::new_v4()).await, Err(AppError::NotFound(_))));
        assert!(matches!(project_links(&txn, &without_financial(CurrentUser(editor.0.clone())), p).await, Err(AppError::Forbidden(_))), "no Financial View");
        // Cascade: the link goes with the work item.
        txn.execute(stmt("DELETE FROM work_items WHERE id = $1", vec![work.into()])).await.unwrap();
        assert_eq!(n(&txn, "SELECT count(*) AS n FROM fin_work_links").await, 0);
        txn.rollback().await.unwrap();
    }
}

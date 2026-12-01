//! Canonical map zones for workforce assignments. Legacy area text remains
//! readable, while UUID links keep live assignments attached through renames.

use std::collections::HashSet;

use sea_orm::{ConnectionTrait, DatabaseBackend, Statement};
use serde_json::{json, Map, Value};
use shared::SpatialArea;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::services::{all_areas, vault, workforce};

fn id(v: &Value) -> Option<Uuid> {
    v.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

pub fn path(areas: &[SpatialArea], zone: Uuid) -> String {
    let mut names = vec![];
    let mut cursor = Some(zone);
    let mut seen = HashSet::new();
    while let Some(current) = cursor {
        if !seen.insert(current) { break; }
        let Some(area) = areas.iter().find(|a| a.id == current) else { break };
        names.push(area.name.as_str());
        cursor = area.parent_id;
    }
    names.reverse();
    names.join(" \u{203a} ")
}

pub fn active(areas: &[SpatialArea], zone: Uuid) -> bool {
    let mut cursor = Some(zone);
    let mut seen = HashSet::new();
    while let Some(current) = cursor {
        if !seen.insert(current) { return false; }
        let Some(area) = areas.iter().find(|a| a.id == current) else { return false };
        if area.is_archived { return false; }
        cursor = area.parent_id;
    }
    true
}

fn resolve(areas: &[SpatialArea], links: &[Value], name: &str) -> Option<Uuid> {
    if name.is_empty() { return None; }
    if let Some(link) = links.iter().find(|v| v["id"].as_str() == Some(name)) {
        if let Some(zone) = id(&link["zone_id"]).filter(|z| areas.iter().any(|a| a.id == *z)) { return Some(zone); }
    }
    // Full paths distinguish sub-zones that happen to share a name.
    let mut matches = areas.iter().filter(|a| a.name == name || path(areas, a.id) == name || a.id.to_string() == name);
    let first = matches.next()?;
    matches.next().is_none().then_some(first.id)
}

fn hydrate(areas: &[SpatialArea], links: &[Value], profile: &mut Value) {
    let zone = id(&profile["workAreaId"]).or_else(|| resolve(areas, links, profile["area"].as_str().unwrap_or_default()));
    if let Some(zone) = zone.filter(|z| areas.iter().any(|a| a.id == *z)) {
        profile["workAreaId"] = json!(zone);
        profile["area"] = json!(path(areas, zone));
    }
    if let Some(Value::Object(plan)) = profile.get_mut("tomorrowAssignment") {
        let zone = id(&plan.get("workAreaId").cloned().unwrap_or_default())
            .or_else(|| resolve(areas, links, plan.get("area").and_then(Value::as_str).unwrap_or_default()));
        if let Some(zone) = zone.filter(|z| areas.iter().any(|a| a.id == *z)) {
            plan.insert("workAreaId".into(), json!(zone));
            plan.insert("area".into(), json!(path(areas, zone)));
        }
    }
}

pub async fn hydrate_people<C: ConnectionTrait>(db: &C, people: &mut [workforce::Person]) -> AppResult<()> {
    if people.is_empty() { return Ok(()); }
    let areas = all_areas(db).await?;
    let links = workforce::list_records(db, "area_zones").await?;
    for person in people { hydrate(&areas, &links, &mut person.p); }
    Ok(())
}

pub async fn link_profile<C: ConnectionTrait>(db: &C, profile: &mut Value) -> AppResult<()> {
    let areas = all_areas(db).await?;
    let links = workforce::list_records(db, "area_zones").await?;
    hydrate(&areas, &links, profile);
    Ok(())
}

/// Run once at startup and before map renames so inferred legacy links survive
/// future name changes even if nobody has edited that worker yet.
pub async fn backfill<C: ConnectionTrait>(db: &C) -> AppResult<usize> {
    let areas = all_areas(db).await?;
    if areas.is_empty() { return Ok(0); }
    let links = workforce::list_records(db, "area_zones").await?;
    let rows = db.query_all(Statement::from_string(DatabaseBackend::Postgres, "SELECT id, profile FROM workers")).await?;
    let mut count = 0;
    for row in rows {
        let worker_id: Uuid = row.try_get("", "id")?;
        let mut profile = vault::open(row.try_get("", "profile")?)?;
        let before = profile.clone();
        hydrate(&areas, &links, &mut profile);
        if profile != before {
            db.execute(Statement::from_sql_and_values(DatabaseBackend::Postgres,
                "UPDATE workers SET profile = $2 WHERE id = $1", [worker_id.into(), vault::seal(&profile)?.into()])).await?;
            count += 1;
        }
    }
    let rows = db.query_all(Statement::from_string(DatabaseBackend::Postgres,
        "SELECT id, data FROM workforce_records WHERE collection = 'project_groups_meta'")).await?;
    for row in rows {
        let record_id: String = row.try_get("", "id")?;
        let mut data = vault::open(row.try_get("", "data")?)?;
        let before = data.clone();
        if let Some(fields) = data.as_object_mut() {
            for (name, value) in fields {
                if matches!(name.as_str(), "id" | "updatedAt" | "_clientId") { continue; }
                if let Some(zone) = value.as_str().and_then(|text| resolve(&areas, &links, text)) { *value = json!(zone); }
            }
        }
        if data != before {
            db.execute(Statement::from_sql_and_values(DatabaseBackend::Postgres,
                "UPDATE workforce_records SET data = $2 WHERE collection = 'project_groups_meta' AND id = $1",
                [record_id.into(), vault::seal(&data)?.into()])).await?;
        }
    }
    Ok(count)
}

/// Resolve only fields being edited. Historical attendance/assignment logs keep
/// the names recorded at the time; current assignments use today's map labels.
pub async fn normalize_assignment<C: ConnectionTrait>(db: &C, fields: &mut Map<String, Value>, current: &Value) -> AppResult<()> {
    if !fields.contains_key("area") && !fields.contains_key("workAreaId") && !fields.contains_key("tomorrowAssignment") { return Ok(()); }
    // An explicit clear must clear its label too, or legacy-name hydration
    // would resolve the previous area and restore the same zone on save.
    if fields.get("workAreaId").is_some_and(|v| v.is_null() || v.as_str() == Some("")) && !fields.contains_key("area") {
        fields.insert("area".into(), json!(""));
    }
    let areas = all_areas(db).await?;
    let links = workforce::list_records(db, "area_zones").await?;
    if let Some(Value::Object(plan)) = fields.get_mut("tomorrowAssignment") {
        let name = plan.get("area").and_then(Value::as_str).unwrap_or_default();
        let zone = id(&plan.get("workAreaId").cloned().unwrap_or_default()).or_else(|| resolve(&areas, &links, name));
        if let Some(zone) = zone {
            if !active(&areas, zone) && id(&current["tomorrowAssignment"]["workAreaId"]) != Some(zone) {
                return Err(AppError::bad("Choose an active map zone or sub-zone for tomorrow's assignment."));
            }
            plan.insert("workAreaId".into(), json!(zone));
            plan.insert("area".into(), json!(path(&areas, zone)));
        }
    }
    if !fields.contains_key("area") && !fields.contains_key("workAreaId") { return Ok(()); }
    let explicit = fields.get("workAreaId").filter(|v| !v.is_null() && v.as_str() != Some(""));
    let zone = if let Some(value) = explicit {
        Some(id(value).ok_or_else(|| AppError::bad("Choose an existing map zone or sub-zone."))?)
    } else if let Some(name) = fields.get("area").and_then(Value::as_str) {
        if name == current["area"].as_str().unwrap_or_default() && !fields.contains_key("workAreaId") {
            id(&current["workAreaId"])
        } else {
            resolve(&areas, &links, name.trim())
        }
    } else { None };
    if let Some(zone) = zone {
        if !areas.iter().any(|a| a.id == zone) { return Err(AppError::bad("That map zone no longer exists.")); }
        if !active(&areas, zone) && id(&current["workAreaId"]) != Some(zone) {
            return Err(AppError::bad("Choose an active map zone or sub-zone."));
        }
        let name = path(&areas, zone);
        fields.insert("workAreaId".into(), json!(zone));
        fields.insert("area".into(), json!(name));
        if let Some(Value::Object(assignment)) = fields.get_mut("assignment") {
            assignment.insert("workAreaId".into(), json!(zone));
            assignment.insert("area".into(), json!(name));
        }
    } else {
        fields.insert("workAreaId".into(), Value::Null);
    }
    Ok(())
}

pub async fn validate_link<C: ConnectionTrait>(db: &C, data: &Value) -> AppResult<()> {
    let value = &data["zone_id"];
    if value.is_null() || value.as_str() == Some("") { return Ok(()); }
    let zone = id(value).ok_or_else(|| AppError::bad("Choose an existing map zone or sub-zone."))?;
    if !active(&all_areas(db).await?, zone) { return Err(AppError::bad("Choose an active map zone or sub-zone.")); }
    Ok(())
}

/// Project-group metadata keeps its existing dictionary shape, but canonical
/// values are UUIDs at rest and current map paths in the screen response.
pub async fn group_areas<C: ConnectionTrait>(db: &C, data: &mut Value, storing: bool) -> AppResult<()> {
    let Some(fields) = data.as_object_mut() else { return Ok(()); };
    let areas = all_areas(db).await?;
    let links = workforce::list_records(db, "area_zones").await?;
    for (name, value) in fields {
        if matches!(name.as_str(), "id" | "updatedAt" | "_clientId") { continue; }
        let Some(text) = value.as_str() else { continue };
        if let Some(zone) = resolve(&areas, &links, text) {
            *value = if storing { json!(zone) } else { json!(path(&areas, zone)) };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::ZoneClass;

    fn zone(id: Uuid, parent: Option<Uuid>, name: &str) -> SpatialArea {
        SpatialArea { id, base_map_id: Uuid::nil(), parent_id: parent, name: name.into(), zone_class: ZoneClass::Recreational, polygon_points: vec![], is_archived: false }
    }

    #[test]
    fn uuid_assignments_follow_renamed_and_reparented_zones() {
        let root = Uuid::from_u128(1);
        let child = Uuid::from_u128(2);
        let mut areas = vec![zone(root, None, "North"), zone(child, Some(root), "Workshop")];
        let mut profile = json!({ "area": "North \u{203a} Workshop" });
        hydrate(&areas, &[], &mut profile);
        assert_eq!(profile["area"], "North \u{203a} Workshop");
        assert_eq!(profile["workAreaId"], json!(child));
        let persisted = serde_json::to_string(&profile).unwrap();
        let mut profile: Value = serde_json::from_str(&persisted).unwrap();
        areas[0].name = "East".into();
        hydrate(&areas, &[], &mut profile);
        assert_eq!(profile["area"], "East \u{203a} Workshop");
        assert_eq!(profile["workAreaId"], json!(child));
        areas[1].parent_id = None;
        hydrate(&areas, &[], &mut profile);
        assert_eq!(profile["area"], "Workshop");
    }

    #[test]
    fn legacy_links_resolve_to_map_ids_and_ambiguous_names_need_paths() {
        let north = Uuid::from_u128(1);
        let south = Uuid::from_u128(2);
        let shop = Uuid::from_u128(3);
        let areas = vec![zone(north, None, "North"), zone(south, None, "South"), zone(shop, Some(north), "Shop"), zone(Uuid::from_u128(4), Some(south), "Shop")];
        assert_eq!(resolve(&areas, &[], "Shop"), None);
        assert_eq!(resolve(&areas, &[], "North \u{203a} Shop"), Some(shop));
        let mut profile = json!({ "area": "Imported shop" });
        hydrate(&areas, &[json!({ "id": "Imported shop", "zone_id": shop })], &mut profile);
        assert_eq!(profile["workAreaId"], json!(shop));
        assert_eq!(profile["area"], "North \u{203a} Shop");
    }

    #[test]
    fn descendants_of_archived_zones_are_unavailable() {
        let root = Uuid::from_u128(1);
        let child = Uuid::from_u128(2);
        let mut areas = vec![zone(root, None, "North"), zone(child, Some(root), "Shop")];
        assert!(active(&areas, child));
        areas[0].is_archived = true;
        assert!(!active(&areas, child));
    }
}

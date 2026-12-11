//! The one write path for Financial incomes and receipt files (Phase 16A; BMP-289, 295, 706, 716; D-84, D-85).
//!
//! Same contract as `financial_write` and `financial_purchase`: each function runs in the caller's
//! transaction, checks its permission first, validates with `shared`, locks the project row and then the
//! record (`FOR UPDATE`), checks the version, writes, and appends one audit row per request. Nothing here commits.
//!
//! Receipt files are stored content-addressed at `UPLOAD_DIR/financial/<sha256>`, exactly as the importer
//! stores them, and a file is never deleted from disk: identical uploads share it. `/uploads` never serves
//! them (`routes::uploads::stored` has no such path); `attachment_file` is the one way to read one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use shared::financial::{self, Amount, AttachRequest, AttachmentRow, DeleteRequest, IncomeInput, IncomeRow, IncomeUpdate, ValidIncome};
use shared::money::{income_duplicate, Cents, IncomeKey};
use shared::Permission;

use crate::error::{AppError, AppResult};
use crate::services::financial_purchase::project_of_purchase;
use crate::services::financial_write::{audit, count, plain, project_state, reason, returning_id, sealed_text, stale, stmt, words, Entry};
use crate::services::media;
use crate::state::CurrentUser;

/// A receipt is at most this big after the page has shrunk it (D-85).
pub const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_FILE_PIXELS: u64 = 40_000_000;

fn valid(input: &IncomeInput) -> AppResult<ValidIncome> {
    financial::validate_income(input).map_err(|e| AppError::bad(financial::field_words(&e)))
}

fn opt_plain(v: Option<Value>) -> AppResult<Option<String>> {
    v.map(|v| plain(Some(v))).transpose()
}

// ---- reads ----

const ATTACHMENT_COLUMNS: &str = "id, origin, version, owner_type, owner_id, ordinal, file_name, content_type, size_bytes, stored, created_at";

fn attachment_of(r: &sea_orm::QueryResult) -> AppResult<AttachmentRow> {
    Ok(AttachmentRow {
        id: r.try_get("", "id")?,
        origin: r.try_get("", "origin")?,
        version: r.try_get("", "version")?,
        owner_type: r.try_get("", "owner_type")?,
        owner_id: r.try_get("", "owner_id")?,
        ordinal: r.try_get("", "ordinal")?,
        file_name: r.try_get("", "file_name")?,
        content_type: r.try_get("", "content_type")?,
        size_bytes: r.try_get("", "size_bytes")?,
        stored: r.try_get("", "stored")?,
        created_at: r.try_get("", "created_at")?,
    })
}

/// The files of every owner of `owner_type` that `owners` (a query of ids with one uuid parameter) selects: one query.
pub(crate) async fn files(db: &impl ConnectionTrait, owner_type: &str, owners: &str, id: Uuid) -> AppResult<HashMap<Uuid, Vec<AttachmentRow>>> {
    let mut map: HashMap<Uuid, Vec<AttachmentRow>> = HashMap::new();
    for r in db
        .query_all(stmt(
            &format!("SELECT {ATTACHMENT_COLUMNS} FROM bmp_attachments WHERE owner_type = '{owner_type}' AND owner_id IN ({owners}) ORDER BY owner_id, ordinal"),
            vec![id.into()],
        ))
        .await?
    {
        let row = attachment_of(&r)?;
        map.entry(row.owner_id).or_default().push(row);
    }
    Ok(map)
}

/// Incomes matching `filter` (SQL over the alias `i`, one uuid parameter): one query per table.
async fn rows(db: &impl ConnectionTrait, filter: &str, id: Uuid) -> AppResult<Vec<IncomeRow>> {
    let mut files = files(db, "income", &format!("SELECT i.id FROM bmp_incomes i WHERE {filter}"), id).await?;
    db.query_all(stmt(
        &format!(
            "SELECT i.id, i.origin, i.version, i.project_id, i.amount_cents, i.income_date, i.source_sealed, i.category, i.notes_sealed, i.created_at \
             FROM bmp_incomes i WHERE {filter} ORDER BY i.income_date NULLS LAST, i.created_at, i.id"
        ),
        vec![id.into()],
    ))
    .await?
    .iter()
    .map(|r| {
        let income: Uuid = r.try_get("", "id")?;
        Ok(IncomeRow {
            id: income,
            origin: r.try_get("", "origin")?,
            version: r.try_get("", "version")?,
            project_id: r.try_get("", "project_id")?,
            date: r.try_get("", "income_date")?,
            amount: r.try_get::<Option<i64>>("", "amount_cents")?.map(|c| Amount::from(Cents(c))),
            source: opt_plain(r.try_get("", "source_sealed")?)?,
            category: r.try_get("", "category")?,
            notes: opt_plain(r.try_get("", "notes_sealed")?)?,
            files: files.remove(&income).unwrap_or_default(),
            created_at: r.try_get("", "created_at")?,
        })
    })
    .collect()
}

/// A project's incomes in order (date, creation time, id), undated last.
pub async fn income_rows(db: &impl ConnectionTrait, project: Uuid) -> AppResult<Vec<IncomeRow>> {
    rows(db, "i.project_id = $1", project).await
}

pub async fn income_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<IncomeRow> {
    rows(db, "i.id = $1", id).await?.pop().ok_or_else(|| AppError::not_found("income"))
}

pub async fn project_of_income(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Uuid> {
    let r = db.query_one(stmt("SELECT project_id FROM bmp_incomes WHERE id = $1", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("income"))?;
    Ok(r.try_get("", "project_id")?)
}

/// An income's stored fields as the audit trail and the restore see them (the sealed copy is rebuilt from this).
pub(crate) async fn snapshot(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Value> {
    let row = income_row(db, id).await?;
    let by = db.query_one(stmt("SELECT created_by FROM bmp_incomes WHERE id = $1", vec![id.into()])).await?.map(|r| r.try_get::<Option<Uuid>>("", "created_by")).transpose()?.flatten();
    Ok(json!({
        "id": row.id, "origin": row.origin, "version": row.version, "project_id": row.project_id, "date": row.date, "amount_cents": row.amount.map(|a| a.cents),
        "source": row.source, "category": row.category, "notes": row.notes, "created_at": row.created_at, "created_by": by
    }))
}

/// Locks the income's project first, then the income: the order every income write uses.
async fn lock(db: &impl ConnectionTrait, id: Uuid) -> AppResult<IncomeRow> {
    project_state(db, project_of_income(db, id).await?).await?;
    db.query_one(stmt("SELECT id FROM bmp_incomes WHERE id = $1 FOR UPDATE", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("income"))?;
    income_row(db, id).await
}

// ---- incomes ----

/// The incomes already in the project that this one looks like (D-84), as a 409 in words.
async fn warn_duplicates(db: &impl ConnectionTrait, project: Uuid, v: &ValidIncome) -> AppResult<()> {
    let new = IncomeKey { date: Some(v.date), amount: v.amount, source: v.source.clone() };
    let mut hits = vec![];
    for r in db
        .query_all(stmt("SELECT amount_cents, income_date, source_sealed FROM bmp_incomes WHERE project_id = $1 ORDER BY income_date, created_at, id", vec![project.into()]))
        .await?
    {
        let (Some(amount), date) = (r.try_get::<Option<i64>>("", "amount_cents")?, r.try_get::<Option<chrono::NaiveDate>>("", "income_date")?) else { continue };
        let source = opt_plain(r.try_get("", "source_sealed")?)?.unwrap_or_default();
        let old = IncomeKey { date, amount: Cents(amount), source: source.clone() };
        if income_duplicate(&new, &old) {
            let from = if source.trim().is_empty() { "no named source".to_string() } else { source.trim().to_string() };
            hits.push(format!("{} on {} from {from}", Cents(amount).format(), date.map(|d| d.to_string()).unwrap_or_default()));
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    let more = hits.len().saturating_sub(3);
    let shown = hits.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
    Err(AppError::Conflict(format!(
        "This looks like an income already in this project: {shown}{}. Confirm to save it anyway.",
        if more > 0 { format!(" and {more} more") } else { String::new() }
    )))
}

/// Creates a native income (D-84) and returns its id. A likely duplicate is a 409 until `duplicate_ok`.
pub async fn create_income(db: &impl ConnectionTrait, me: &CurrentUser, project: Uuid, input: &IncomeInput) -> AppResult<Uuid> {
    me.require(Permission::EditFinancial)?;
    let v = valid(input)?;
    project_state(db, project).await?;
    if !input.duplicate_ok {
        warn_duplicates(db, project, &v).await?;
    }
    let id = returning_id(
        db,
        "INSERT INTO bmp_incomes (origin, project_id, amount_cents, income_date, source_sealed, category, notes_sealed, created_by) \
         VALUES ('native', $1, $2, $3, $4, $5, $6, $7) RETURNING id",
        vec![
            project.into(),
            v.amount.0.into(),
            v.date.into(),
            sealed_text(&v.source)?.into(),
            (!v.category.is_empty()).then(|| v.category.clone()).into(),
            sealed_text(&v.notes)?.into(),
            me.0.id.into(),
        ],
    )
    .await?;
    let after = snapshot(db, id).await?;
    audit(db, me, Entry { entity: "income", id, project, action: "CREATE", before: None, after: Some(after), reason: None }).await?;
    Ok(id)
}

/// Edits an income. An imported income keeps its origin and source id, so a re-import leaves the edit
/// alone; its first edit must meet the rule, so an unknown amount or date is completed then (D-78, D-84).
/// An edit never checks for duplicates.
pub async fn edit_income(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, u: &IncomeUpdate) -> AppResult<()> {
    me.require(Permission::EditFinancial)?;
    let v = valid(&u.income)?;
    let before = lock(db, id).await?;
    stale(u.version, before.version)?;
    let before_snap = snapshot(db, id).await?;
    db.execute(stmt(
        "UPDATE bmp_incomes SET amount_cents = $2, income_date = $3, source_sealed = $4, category = $5, notes_sealed = $6, version = version + 1, updated_at = now() WHERE id = $1",
        vec![
            id.into(),
            v.amount.0.into(),
            v.date.into(),
            sealed_text(&v.source)?.into(),
            (!v.category.is_empty()).then(|| v.category.clone()).into(),
            sealed_text(&v.notes)?.into(),
        ],
    ))
    .await?;
    let after = snapshot(db, id).await?;
    audit(db, me, Entry { entity: "income", id, project: before.project_id, action: "UPDATE", before: Some(before_snap), after: Some(after), reason: None }).await
}

/// Deletes a native income with no receipt files (D-84). The audit row keeps a sealed copy of everything it held.
pub async fn delete_income(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &DeleteRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let why = reason(&req.reason)?;
    let before = lock(db, id).await?;
    stale(req.version, before.version)?;
    if before.origin != "native" {
        return Err(AppError::Conflict("This income was imported from a BMP backup, so it can't be deleted.".into()));
    }
    let n = count(db, "SELECT count(*) AS n FROM bmp_attachments WHERE owner_id = $1", id).await?;
    if n > 0 {
        return Err(AppError::Conflict(format!("It has {} attached, so it can't be deleted.", words(n, "file", "files"))));
    }
    let copy = snapshot(db, id).await?;
    db.execute(stmt("DELETE FROM bmp_incomes WHERE id = $1", vec![id.into()])).await?;
    audit(db, me, Entry { entity: "income", id, project: before.project_id, action: "DELETE", before: Some(copy), after: None, reason: Some(why) }).await
}

// ---- receipt files ----

fn file_path(upload_dir: &Path, sha: &str) -> AppResult<PathBuf> {
    // The hash is ours, but it is a path: only 64 hex characters ever reach the disk.
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::not_found("file"));
    }
    Ok(upload_dir.join("financial").join(sha))
}

/// What the owner is called in a refusal.
async fn describe(db: &impl ConnectionTrait, owner_type: &str, id: Uuid) -> AppResult<String> {
    if owner_type == "purchase" {
        let r = db.query_one(stmt("SELECT item_name FROM bmp_purchases WHERE id = $1", vec![id.into()])).await?;
        return Ok(match r {
            Some(r) => format!("the purchase \"{}\"", r.try_get::<String>("", "item_name")?),
            None => "another purchase".into(),
        });
    }
    Ok(match income_row(db, id).await {
        Ok(i) => format!("an income of {} on {}", i.amount.map(|a| a.text).unwrap_or_default(), i.date.map(|d| d.to_string()).unwrap_or_else(|| "an unknown day".into())),
        Err(_) => "another income".into(),
    })
}

/// Attaches a picture to a purchase or an income (D-85). The picture is checked before anything is locked;
/// the file is written, then the row is inserted (if the transaction then fails the file stays, which is
/// harmless: it is content-addressed and shared).
pub async fn attach(db: &impl ConnectionTrait, me: &CurrentUser, upload_dir: &Path, owner_type: &str, owner: Uuid, req: &AttachRequest) -> AppResult<AttachmentRow> {
    me.require(Permission::EditFinancial)?;
    let pic = media::decode_data_url(&req.data_url, MAX_FILE_BYTES, MAX_FILE_PIXELS)?;
    let (project, table) = match owner_type {
        "purchase" => (project_of_purchase(db, owner).await?, "bmp_purchases"),
        "income" => (project_of_income(db, owner).await?, "bmp_incomes"),
        _ => return Err(AppError::bad("Files go on a purchase or an income.")),
    };
    project_state(db, project).await?;
    db.query_one(stmt(&format!("SELECT id FROM {table} WHERE id = $1 FOR UPDATE"), vec![owner.into()])).await?.ok_or_else(|| AppError::not_found(owner_type))?;
    let sha = format!("{:x}", Sha256::digest(&pic.bytes));
    if !req.duplicate_ok {
        let other = db
            .query_one(stmt(
                "SELECT owner_type, owner_id, file_name FROM bmp_attachments WHERE project_id = $1 AND sha256 = $2 AND NOT (owner_type = $3 AND owner_id = $4) ORDER BY created_at, id LIMIT 1",
                vec![project.into(), sha.clone().into(), owner_type.into(), owner.into()],
            ))
            .await?;
        if let Some(r) = other {
            let what = describe(db, &r.try_get::<String>("", "owner_type")?, r.try_get("", "owner_id")?).await?;
            return Err(AppError::Conflict(format!("This picture is already attached to {what} ({}). Confirm to attach it anyway.", r.try_get::<String>("", "file_name")?)));
        }
    }
    let path = file_path(upload_dir, &sha)?;
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(anyhow::Error::from)?;
    }
    if !path.exists() {
        tokio::fs::write(&path, &pic.bytes).await.map_err(anyhow::Error::from)?;
    }
    let ordinal: i32 = db
        .query_one(stmt("SELECT COALESCE(MAX(ordinal), 0) + 1 AS n FROM bmp_attachments WHERE owner_type = $1 AND owner_id = $2", vec![owner_type.into(), owner.into()]))
        .await?
        .map(|r| r.try_get("", "n"))
        .transpose()?
        .unwrap_or(1);
    let name = format!("receipt-{ordinal}.{}", pic.ext);
    let id = returning_id(
        db,
        "INSERT INTO bmp_attachments (origin, owner_type, owner_id, project_id, ordinal, file_name, content_type, size_bytes, sha256, stored, created_by) \
         VALUES ('native', $1, $2, $3, $4, $5, $6, $7, $8, true, $9) RETURNING id",
        vec![owner_type.into(), owner.into(), project.into(), ordinal.into(), name.clone().into(), pic.mime.into(), (pic.bytes.len() as i64).into(), sha.clone().into(), me.0.id.into()],
    )
    .await?;
    let copy = json!({ "owner_type": owner_type, "owner_id": owner, "ordinal": ordinal, "file_name": name, "content_type": pic.mime, "size_bytes": pic.bytes.len(), "sha256": sha });
    audit(db, me, Entry { entity: "attachment", id, project, action: "CREATE", before: None, after: Some(copy), reason: None }).await?;
    attachment_row(db, id).await
}

pub async fn attachment_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<AttachmentRow> {
    let r = db.query_one(stmt(&format!("SELECT {ATTACHMENT_COLUMNS} FROM bmp_attachments WHERE id = $1"), vec![id.into()])).await?.ok_or_else(|| AppError::not_found("file"))?;
    attachment_of(&r)
}

/// Where a receipt is on disk, its content type and the name to show (D-85). Needs "See Financial records".
pub async fn attachment_file(db: &impl ConnectionTrait, me: &CurrentUser, upload_dir: &Path, id: Uuid) -> AppResult<(PathBuf, String, String)> {
    me.require(Permission::ViewFinancial)?;
    let r = db
        .query_one(stmt("SELECT file_name, content_type, sha256, stored FROM bmp_attachments WHERE id = $1", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("file"))?;
    if !r.try_get::<bool>("", "stored")? {
        return Err(AppError::NotFound("This file wasn't in the backup.".into()));
    }
    let mime = r.try_get::<Option<String>>("", "content_type")?.filter(|m| matches!(m.as_str(), "image/jpeg" | "image/webp" | "image/png")).unwrap_or_else(|| "application/octet-stream".into());
    let mut name: String = r.try_get::<String>("", "file_name")?.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).collect();
    if !name.contains('.') {
        name.push_str(match mime.as_str() {
            "image/jpeg" => ".jpg",
            "image/webp" => ".webp",
            "image/png" => ".png",
            _ => "",
        });
    }
    let path = file_path(upload_dir, &r.try_get::<String>("", "sha256")?)?;
    if !path.exists() {
        return Err(AppError::NotFound("This file isn't on the server.".into()));
    }
    Ok((path, mime, name))
}

/// Removes a native receipt's record (D-85): an approver, with a reason. The file stays on disk (it may be shared).
pub async fn remove_attachment(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, req: &DeleteRequest) -> AppResult<()> {
    me.require(Permission::ApproveFinancial)?;
    let why = reason(&req.reason)?;
    let first = attachment_row(db, id).await?;
    project_state(db, db_project(db, id).await?).await?;
    db.query_one(stmt("SELECT id FROM bmp_attachments WHERE id = $1 FOR UPDATE", vec![id.into()])).await?.ok_or_else(|| AppError::not_found("file"))?;
    stale(req.version, first.version)?;
    if first.origin != "native" {
        return Err(AppError::Conflict("This file was imported from a BMP backup, so it can't be removed.".into()));
    }
    let copy = json!({ "owner_type": first.owner_type, "owner_id": first.owner_id, "ordinal": first.ordinal, "file_name": first.file_name, "content_type": first.content_type, "size_bytes": first.size_bytes });
    let project = db_project(db, id).await?;
    db.execute(stmt("DELETE FROM bmp_attachments WHERE id = $1", vec![id.into()])).await?;
    audit(db, me, Entry { entity: "attachment", id, project, action: "DELETE", before: Some(copy), after: None, reason: Some(why) }).await
}

async fn db_project(db: &impl ConnectionTrait, attachment: Uuid) -> AppResult<Uuid> {
    let r = db.query_one(stmt("SELECT project_id FROM bmp_attachments WHERE id = $1", vec![attachment.into()])).await?.ok_or_else(|| AppError::not_found("file"))?;
    Ok(r.try_get("", "project_id")?)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::services::financial_purchase::{create_purchase, delete_purchases};
    use crate::services::financial_write::create_project;
    use crate::services::financial_write::tests::{audits, project, start, who};
    use base64::Engine;
    use chrono::NaiveDate;
    use sea_orm::{DatabaseConnection, DatabaseTransaction};
    use shared::financial::{BulkDeleteRequest, PurchaseInput, VersionedId};
    use shared::money::Stage;
    use shared::UserRole;

    pub(crate) struct Fx {
        pub(crate) _db: DatabaseConnection,
        pub(crate) txn: DatabaseTransaction,
        pub(crate) editor: CurrentUser,
        pub(crate) approver: CurrentUser,
        pub(crate) viewer: CurrentUser,
        pub(crate) project: Uuid,
        pub(crate) dir: PathBuf,
    }

    /// An open transaction on an emptied BMP schema with a project and a scratch upload folder, or `None` without the test database or an account.
    pub(crate) async fn setup() -> Option<Fx> {
        let db = crate::testdb::connect().await?;
        let (txn, actor) = start(&db).await;
        let actor = actor?;
        let editor = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial], actor);
        let approver = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial, Permission::EditFinancial, Permission::ApproveFinancial], actor);
        let viewer = who(UserRole::OfficeAdmin, &[Permission::ViewFinancial], actor);
        let project = create_project(&txn, &editor, &project("Tower")).await.unwrap();
        Some(Fx { _db: db, txn, editor, approver, viewer, project, dir: std::env::temp_dir().join(format!("sm-fin-{}", Uuid::new_v4())) })
    }

    pub(crate) fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, d).unwrap()
    }

    pub(crate) fn income_form(amount: &str, source: &str) -> IncomeInput {
        IncomeInput { date: Some(day(1)), amount: amount.into(), source: source.into(), category: "Down payment".into(), notes: "A note".into(), duplicate_ok: false }
    }

    /// A valid Quote on day 1 (no duplicate warning); `paid` makes it Paid in full.
    pub(crate) fn purchase_form(name: &str, actual: &str, paid: bool) -> PurchaseInput {
        PurchaseInput {
            item_name: name.into(),
            supplier: "Acme".into(),
            actual: actual.into(),
            discount: String::new(),
            stage: if paid { Stage::Paid } else { Stage::Quote },
            delivery_date: Some(day(1)),
            down: String::new(),
            down_date: None,
            full: if paid { actual.into() } else { String::new() },
            full_date: None,
            full_includes_charges: false,
            boq_items: vec![],
            charges: vec![],
            batches: vec![],
            duplicate_ok: true,
        }
    }

    /// A small picture; `seed` makes it a different one.
    pub(crate) fn png(seed: u8) -> String {
        let img = image::RgbImage::from_fn(8, 8, |x, y| image::Rgb([seed, (x * 8) as u8, (y * 8) as u8]));
        let mut buf = std::io::Cursor::new(vec![]);
        image::DynamicImage::ImageRgb8(img).write_to(&mut buf, image::ImageFormat::Png).unwrap();
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    /// A PNG whose header claims 8,000 x 8,000 pixels (64 megapixels) in a few dozen bytes.
    fn huge_png() -> String {
        let raw = png(1);
        let mut bytes = base64::engine::general_purpose::STANDARD.decode(raw.trim_start_matches("data:image/png;base64,")).unwrap();
        bytes[16..20].copy_from_slice(&8000u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&8000u32.to_be_bytes());
        let crc = crc32(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&crc.to_be_bytes());
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    fn attach_req(data_url: String, duplicate_ok: bool) -> AttachRequest {
        AttachRequest { data_url, duplicate_ok }
    }

    fn files_on_disk(dir: &Path) -> usize {
        std::fs::read_dir(dir.join("financial")).map(|d| d.count()).unwrap_or(0)
    }

    #[test]
    fn a_receipt_must_really_be_a_small_enough_jpeg_webp_or_png() {
        assert!(media::decode_data_url(&png(1), MAX_FILE_BYTES, MAX_FILE_PIXELS).is_ok());
        let mislabelled = png(1).replace("data:image/png", "data:image/jpeg");
        assert!(matches!(media::decode_data_url(&mislabelled, MAX_FILE_BYTES, MAX_FILE_PIXELS), Err(AppError::BadRequest(_))), "a PNG labelled JPEG");
        assert!(matches!(media::decode_data_url(&huge_png(), MAX_FILE_BYTES, MAX_FILE_PIXELS), Err(AppError::BadRequest(m)) if m.contains("too big")), "64 megapixels");
        assert!(matches!(media::decode_data_url(&png(1), 10, MAX_FILE_PIXELS), Err(AppError::BadRequest(_))), "over the size limit");
        assert!(matches!(media::decode_data_url("data:text/html;base64,PGgxPg==", MAX_FILE_BYTES, MAX_FILE_PIXELS), Err(AppError::BadRequest(_))));
    }

    #[tokio::test]
    async fn an_income_lifecycle_writes_once_per_request_and_refuses_in_words() {
        let Some(fx) = setup().await else { return };
        let before = audits(&fx.txn, "CREATE").await;
        assert!(matches!(create_income(&fx.txn, &fx.viewer, fx.project, &income_form("1", "A")).await, Err(AppError::Forbidden(_))), "viewing is not writing");
        assert!(matches!(create_income(&fx.txn, &fx.editor, fx.project, &IncomeInput { date: None, ..income_form("1", "A") }).await, Err(AppError::BadRequest(m)) if m.contains("date")));
        assert!(matches!(create_income(&fx.txn, &fx.editor, fx.project, &income_form("0", "A")).await, Err(AppError::BadRequest(_))), "a zero amount");
        assert!(matches!(create_income(&fx.txn, &fx.editor, Uuid::new_v4(), &income_form("1", "A")).await, Err(AppError::NotFound(_))));
        let id = create_income(&fx.txn, &fx.editor, fx.project, &income_form("1,500", " Acme ")).await.unwrap();
        assert_eq!(audits(&fx.txn, "CREATE").await, before + 1, "one CREATE row");
        let row = income_row(&fx.txn, id).await.unwrap();
        assert_eq!((row.version, row.origin.as_str(), row.amount.as_ref().unwrap().cents, row.source.as_deref(), row.category.as_deref()), (1, "native", 150_000, Some("Acme"), Some("Down payment")));
        let sealed: Value = fx.txn.query_one(stmt("SELECT source_sealed FROM bmp_incomes WHERE id = $1", vec![id.into()])).await.unwrap().unwrap().try_get("", "source_sealed").unwrap();
        assert!(!sealed.to_string().contains("Acme"), "the source is sealed at rest");

        let edit = |version: i32, amount: &str| IncomeUpdate { version, income: income_form(amount, "Acme") };
        assert!(matches!(edit_income(&fx.txn, &fx.editor, id, &edit(9, "1")).await, Err(AppError::Conflict(_))), "a stale version is a 409");
        assert!(matches!(edit_income(&fx.txn, &fx.editor, id, &edit(1, "-1")).await, Err(AppError::BadRequest(_))));
        assert!(matches!(edit_income(&fx.txn, &fx.viewer, id, &edit(1, "1")).await, Err(AppError::Forbidden(_))));
        edit_income(&fx.txn, &fx.editor, id, &edit(1, "2,000")).await.unwrap();
        assert_eq!((audits(&fx.txn, "UPDATE").await, income_row(&fx.txn, id).await.unwrap().version), (1, 2));

        // Blank source and notes are allowed; the amount can be an expression.
        let blank = create_income(&fx.txn, &fx.editor, fx.project, &IncomeInput { notes: String::new(), date: Some(day(2)), ..income_form("100+50", "") }).await.unwrap();
        assert_eq!(income_row(&fx.txn, blank).await.unwrap().amount.unwrap().cents, 15_000);
        assert_eq!(income_rows(&fx.txn, fx.project).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_likely_duplicate_income_is_a_warning_on_create_only() {
        let Some(fx) = setup().await else { return };
        let first = create_income(&fx.txn, &fx.editor, fx.project, &income_form("500", "Acme")).await.unwrap();
        let again = |amount: &str, source: &str, ok: bool| IncomeInput { duplicate_ok: ok, ..income_form(amount, source) };
        assert!(matches!(create_income(&fx.txn, &fx.editor, fx.project, &again("500", " ACME ", false)).await, Err(AppError::Conflict(m)) if m.contains("Acme") && m.contains("Confirm")), "same centavos, date and source");
        create_income(&fx.txn, &fx.editor, fx.project, &again("500.01", "Acme", false)).await.unwrap();
        create_income(&fx.txn, &fx.editor, fx.project, &again("500", "Acme", true)).await.unwrap();
        create_income(&fx.txn, &fx.editor, fx.project, &again("9", "", false)).await.unwrap();
        assert!(matches!(create_income(&fx.txn, &fx.editor, fx.project, &again("9", "", false)).await, Err(AppError::Conflict(_))), "two blank sources match");
        // An edit never checks.
        edit_income(&fx.txn, &fx.editor, first, &IncomeUpdate { version: 1, income: again("500", "Acme", false) }).await.unwrap();
    }

    #[tokio::test]
    async fn only_a_native_income_without_files_is_deleted_by_an_approver_with_a_reason() {
        let Some(fx) = setup().await else { return };
        let id = create_income(&fx.txn, &fx.editor, fx.project, &income_form("700", "Acme")).await.unwrap();
        let del = |reason: &str| DeleteRequest { reason: reason.into(), version: 1 };
        assert!(matches!(delete_income(&fx.txn, &fx.editor, id, &del("x")).await, Err(AppError::Forbidden(_))), "an editor can't delete");
        assert!(matches!(delete_income(&fx.txn, &fx.approver, id, &del(" ")).await, Err(AppError::BadRequest(_))), "a reason is needed");
        assert!(matches!(delete_income(&fx.txn, &fx.approver, id, &DeleteRequest { reason: "x".into(), version: 7 }).await, Err(AppError::Conflict(_))));
        attach(&fx.txn, &fx.editor, &fx.dir, "income", id, &attach_req(png(1), false)).await.unwrap();
        assert!(matches!(delete_income(&fx.txn, &fx.approver, id, &del("Entered twice")).await, Err(AppError::Conflict(m)) if m.contains("1 file attached")), "a receipt stops it");
        fx.txn.execute(stmt("DELETE FROM bmp_attachments WHERE owner_id = $1", vec![id.into()])).await.unwrap();
        delete_income(&fx.txn, &fx.approver, id, &del("Entered twice")).await.unwrap();
        assert_eq!(audits(&fx.txn, "DELETE").await, 1, "one DELETE row");
        let copy: Value = fx.txn.query_one(stmt("SELECT before_sealed FROM bmp_audit_events WHERE entity_id = $1 AND action = 'DELETE'", vec![id.into()])).await.unwrap().unwrap().try_get("", "before_sealed").unwrap();
        let copy = crate::services::vault::open(copy).unwrap();
        assert_eq!((copy["amount_cents"].as_i64(), copy["source"].as_str(), copy["version"].as_i64()), (Some(70_000), Some("Acme"), Some(1)), "the sealed copy holds everything");
        assert!(matches!(income_row(&fx.txn, id).await, Err(AppError::NotFound(_))));

        // An imported income is never deleted, and its first edit completes what the import left blank.
        let imported: Uuid = fx.txn.query_one(stmt("INSERT INTO bmp_incomes (source_id, origin, project_id) VALUES ('inc-1', 'import', $1) RETURNING id", vec![fx.project.into()])).await.unwrap().unwrap().try_get("", "id").unwrap();
        assert!(matches!(delete_income(&fx.txn, &fx.approver, imported, &del("x")).await, Err(AppError::Conflict(m)) if m.contains("BMP backup")));
        assert!(matches!(edit_income(&fx.txn, &fx.editor, imported, &IncomeUpdate { version: 1, income: IncomeInput { date: None, ..income_form("", "") } }).await, Err(AppError::BadRequest(_))), "an unknown amount and date must be completed");
        edit_income(&fx.txn, &fx.editor, imported, &IncomeUpdate { version: 1, income: income_form("10", "Late") }).await.unwrap();
        let row = income_row(&fx.txn, imported).await.unwrap();
        assert_eq!((row.origin.as_str(), row.version, row.source.as_deref()), ("import", 2, Some("Late")));
    }

    #[tokio::test]
    async fn a_receipt_is_stored_once_by_its_hash_and_shared() {
        let Some(fx) = setup().await else { return };
        let one = create_purchase(&fx.txn, &fx.editor, fx.project, &purchase_form("Cement", "1000", false)).await.unwrap();
        let two = create_purchase(&fx.txn, &fx.editor, fx.project, &purchase_form("Sand", "500", false)).await.unwrap();
        let income = create_income(&fx.txn, &fx.editor, fx.project, &income_form("900", "Acme")).await.unwrap();
        assert!(matches!(attach(&fx.txn, &fx.viewer, &fx.dir, "purchase", one, &attach_req(png(1), false)).await, Err(AppError::Forbidden(_))), "attaching needs Record Financial work");
        assert!(matches!(attach(&fx.txn, &fx.editor, &fx.dir, "purchase", one, &attach_req(png(1).replace("image/png", "image/jpeg"), false)).await, Err(AppError::BadRequest(_))), "a PNG labelled JPEG");
        assert!(matches!(attach(&fx.txn, &fx.editor, &fx.dir, "purchase", one, &attach_req(huge_png(), false)).await, Err(AppError::BadRequest(m)) if m.contains("too big")));
        assert_eq!(files_on_disk(&fx.dir), 0, "a refusal writes nothing");

        let before = audits(&fx.txn, "CREATE").await;
        let a = attach(&fx.txn, &fx.editor, &fx.dir, "purchase", one, &attach_req(png(1), false)).await.unwrap();
        assert_eq!((a.file_name.as_str(), a.ordinal, a.content_type.as_deref(), a.stored, a.origin.as_str()), ("receipt-1.png", 1, Some("image/png"), true, "native"));
        assert_eq!((audits(&fx.txn, "CREATE").await, files_on_disk(&fx.dir)), (before + 1, 1), "one audit row, one file");
        let b = attach(&fx.txn, &fx.editor, &fx.dir, "purchase", one, &attach_req(png(2), false)).await.unwrap();
        assert_eq!(b.file_name, "receipt-2.png", "the next number for that purchase");
        assert!(matches!(attach(&fx.txn, &fx.editor, &fx.dir, "purchase", two, &attach_req(png(1), false)).await, Err(AppError::Conflict(m)) if m.contains("Cement") && m.contains("receipt-1.png")), "the same picture is on another purchase");
        assert!(matches!(attach(&fx.txn, &fx.editor, &fx.dir, "income", income, &attach_req(png(1), false)).await, Err(AppError::Conflict(_))), "or on an income");
        let shared = attach(&fx.txn, &fx.editor, &fx.dir, "purchase", two, &attach_req(png(1), true)).await.unwrap();
        assert_eq!((shared.ordinal, files_on_disk(&fx.dir)), (1, 2), "duplicate_ok attaches, and the file is shared");
        attach(&fx.txn, &fx.editor, &fx.dir, "income", income, &attach_req(png(3), false)).await.unwrap();
        assert_eq!(income_row(&fx.txn, income).await.unwrap().files.len(), 1);
        assert_eq!(crate::services::financial_purchase::purchase_row(&fx.txn, one).await.unwrap().files.len(), 2, "the purchase lists its files in order");

        // Reading needs See Financial records.
        let (path, mime, name) = attachment_file(&fx.txn, &fx.viewer, &fx.dir, a.id).await.unwrap();
        assert!(path.exists() && mime == "image/png" && name == "receipt-1.png");
        let outsider = who(UserRole::Maytungkulin, &[Permission::ViewFinancial], fx.editor.0.id);
        assert!(matches!(attachment_file(&fx.txn, &outsider, &fx.dir, a.id).await, Err(AppError::Forbidden(_))));
        let missing: Uuid = fx
            .txn
            .query_one(stmt(
                "INSERT INTO bmp_attachments (origin, owner_type, owner_id, project_id, ordinal, file_name, size_bytes, sha256, stored) VALUES ('import', 'purchase', $1, $2, 0, 'attachment-1', 5, repeat('b', 64), false) RETURNING id",
                vec![one.into(), fx.project.into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();
        assert!(matches!(attachment_file(&fx.txn, &fx.viewer, &fx.dir, missing).await, Err(AppError::NotFound(m)) if m == "This file wasn't in the backup."));

        // A purchase with a file can't be deleted; removing the file needs an approver and a reason, and keeps the picture on disk.
        let gone = BulkDeleteRequest { items: vec![VersionedId { id: two, version: 1 }], reason: "x".into() };
        assert!(matches!(delete_purchases(&fx.txn, &fx.approver, fx.project, &gone).await, Err(AppError::Conflict(m)) if m.contains("attached")));
        let del = |reason: &str| DeleteRequest { reason: reason.into(), version: 1 };
        assert!(matches!(remove_attachment(&fx.txn, &fx.editor, shared.id, &del("x")).await, Err(AppError::Forbidden(_))));
        assert!(matches!(remove_attachment(&fx.txn, &fx.approver, shared.id, &del(" ")).await, Err(AppError::BadRequest(_))));
        assert!(matches!(remove_attachment(&fx.txn, &fx.approver, missing, &del("x")).await, Err(AppError::Conflict(m)) if m.contains("imported")), "an imported file stays");
        remove_attachment(&fx.txn, &fx.approver, shared.id, &del("Wrong receipt")).await.unwrap();
        assert!(matches!(attachment_row(&fx.txn, shared.id).await, Err(AppError::NotFound(_))));
        assert_eq!((files_on_disk(&fx.dir), audits(&fx.txn, "DELETE").await), (3, 1), "the file is never deleted from disk; one DELETE row");
        let _ = std::fs::remove_dir_all(&fx.dir);
    }

    #[test]
    fn only_a_64_character_hex_hash_becomes_a_path() {
        let dir = Path::new("/up");
        assert!(file_path(dir, &"a".repeat(64)).is_ok());
        assert!(file_path(dir, &"a".repeat(63)).is_err());
        assert!(file_path(dir, &format!("../{}", "a".repeat(61))).is_err());
        assert!(file_path(dir, &"g".repeat(64)).is_err());
    }
}

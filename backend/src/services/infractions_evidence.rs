//! IDM evidence (Phase 22): statements, the original files and the manual transcriptions.
//!
//! - No AI or OCR: a person types or pastes the text next to the original; another person verifies it.
//! - Originals are stored by their SHA-256 under `<UPLOAD_DIR>/infractions/` and never served by `/uploads`;
//!   only `GET /api/infractions/attachments/{id}` reads them, and every opening is logged.
//! - Revisions are append-only; editing after a verification clears the verification.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use sea_orm::ConnectionTrait;
use sha2::{Digest, Sha256};
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::infractions::{audit, clean, need_open, parsed, required, sealed, snapshot, st, stale, today, unsealed, who_is, Entry, ReasonInput};
use crate::error::{AppError, AppResult};
use crate::state::CurrentUser;

fn both(me: &CurrentUser, write: Permission) -> AppResult<()> {
    me.require(write)?;
    me.require(Permission::ViewInfractionEvidence)
}

/// Where an original is on disk: only a 64-character hex digest names a file, never anything the client sent.
pub(crate) fn file_path(upload_dir: &Path, sha: &str) -> AppResult<PathBuf> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(AppError::bad("That file name isn't valid."));
    }
    Ok(upload_dir.join("infractions").join(sha))
}

/// A name to show, never to store under: no folders, no odd characters, at most 100 long, with the kind's extension.
pub(crate) fn display_name(raw: &str, mime: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut name: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    name = name.trim_matches(|c: char| c == '.' || c == ' ').chars().take(100).collect();
    if name.is_empty() {
        name = "file".into();
    }
    let ext = match mime {
        "application/pdf" => "pdf",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => "webp",
    };
    if !name.to_lowercase().ends_with(&format!(".{ext}")) && !(ext == "jpg" && name.to_lowercase().ends_with(".jpeg")) {
        name.push('.');
        name.push_str(ext);
    }
    name
}

// ---- statements ----

/// A case's statements with their (live) originals, in two queries.
pub(crate) async fn statements_of(db: &impl ConnectionTrait, case: Uuid) -> AppResult<Vec<StatementRow>> {
    statement_rows(db, "s.case_id = $1", case).await
}

async fn statement_rows(db: &impl ConnectionTrait, filter: &str, id: Uuid) -> AppResult<Vec<StatementRow>> {
    let rows = db
        .query_all(st(
            &format!(
                "SELECT s.id, s.case_id, s.case_person_id, s.title, s.statement_date, s.status, s.current_revision, s.created_at, p.worker_id, p.person_sealed \
                 FROM idm_statements s LEFT JOIN idm_case_people p ON p.id = s.case_person_id WHERE {filter} ORDER BY s.created_at, s.id"
            ),
            vec![id.into()],
        ))
        .await?;
    let files = db
        .query_all(st(
            &format!(
                "SELECT a.id, a.statement_id, a.file_name, a.mime, a.size_bytes, a.sha256, COALESCE(u.name, '') AS uploaded_by, a.uploaded_at FROM idm_attachments a \
                 JOIN idm_statements s ON s.id = a.statement_id LEFT JOIN users u ON u.id = a.uploaded_by WHERE a.removed_at IS NULL AND {filter} ORDER BY a.uploaded_at, a.id"
            ),
            vec![id.into()],
        ))
        .await?;
    let mut by_statement: HashMap<Uuid, Vec<AttachmentRow>> = HashMap::new();
    for r in &files {
        by_statement.entry(r.try_get("", "statement_id")?).or_default().push(attachment_of(r)?);
    }
    let ids: HashSet<Uuid> = rows.iter().filter_map(|r| r.try_get::<Option<Uuid>>("", "worker_id").ok().flatten()).collect();
    let live = who_is(db, &ids).await?;
    rows.iter()
        .map(|r| {
            let sid: Uuid = r.try_get("", "id")?;
            let person = match r.try_get::<Option<Uuid>>("", "worker_id")? {
                Some(w) => live.get(&w).cloned().unwrap_or_else(|| snapshot(r.try_get("", "person_sealed").ok())).display(),
                None => String::new(),
            };
            Ok(StatementRow {
                id: sid,
                case_id: r.try_get("", "case_id")?,
                case_person_id: r.try_get("", "case_person_id")?,
                person,
                title: r.try_get("", "title")?,
                statement_date: r.try_get("", "statement_date")?,
                attachments: by_statement.remove(&sid).unwrap_or_default(),
                transcription: r.try_get::<Option<String>>("", "status")?.map(|s| TranscriptionStatus::parse(&s).ok_or_else(|| crate::convert::unreadable("statement"))).transpose()?,
                current_revision: r.try_get("", "current_revision")?,
                created_at: r.try_get("", "created_at")?,
            })
        })
        .collect()
}

fn attachment_of(r: &sea_orm::QueryResult) -> AppResult<AttachmentRow> {
    Ok(AttachmentRow {
        id: r.try_get("", "id")?,
        statement_id: r.try_get("", "statement_id")?,
        file_name: r.try_get("", "file_name")?,
        mime: r.try_get("", "mime")?,
        size_bytes: r.try_get("", "size_bytes")?,
        sha256: r.try_get("", "sha256")?,
        uploaded_by: r.try_get("", "uploaded_by")?,
        uploaded_at: r.try_get("", "uploaded_at")?,
    })
}

async fn statement_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<StatementRow> {
    statement_rows(db, "s.id = $1", id).await?.pop().ok_or_else(|| AppError::not_found("statement"))
}

/// `POST /infractions/cases/{id}/statements` (Record + evidence): a statement to attach originals and a transcription to.
pub async fn create_statement(db: &impl ConnectionTrait, me: &CurrentUser, case: Uuid, i: &StatementInput) -> AppResult<StatementRow> {
    both(me, Permission::RecordInfractions)?;
    super::infractions::open_case(db, case).await?;
    let title = required(&i.title, 200, "title")?;
    if i.statement_date > today() {
        return Err(AppError::bad("The statement date can't be in the future."));
    }
    if let Some(p) = i.case_person_id {
        if db.query_one(st("SELECT 1 AS x FROM idm_case_people WHERE id = $1 AND case_id = $2 AND removed_at IS NULL", vec![p.into(), case.into()])).await?.is_none() {
            return Err(AppError::not_found("person on the case"));
        }
    }
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO idm_statements (case_id, case_person_id, title, statement_date, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            vec![case.into(), i.case_person_id.into(), title.clone().into(), i.statement_date.into(), me.0.id.into()],
        ))
        .await?
        .ok_or_else(|| crate::convert::unreadable("statement"))?
        .try_get("", "id")?;
    audit(db, me, Entry { case: Some(case), entity: "statement", id: Some(id), action: "statement added", summary: format!("Added the statement \u{201c}{title}\u{201d}"), reason: "" }).await?;
    statement_row(db, id).await
}

// ---- originals ----

/// `POST /infractions/cases/{id}/attachments` (Record + evidence): the file's own bytes are checked, not its name or type.
pub async fn upload(db: &impl ConnectionTrait, me: &CurrentUser, upload_dir: &Path, case: Uuid, file_name: &str, statement: Option<Uuid>, bytes: &[u8]) -> AppResult<AttachmentRow> {
    both(me, Permission::RecordInfractions)?;
    if bytes.is_empty() {
        return Err(AppError::bad("The file is empty."));
    }
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(AppError::bad(format!("The file is too large (at most {} MB).", MAX_UPLOAD_BYTES / 1024 / 1024)));
    }
    let mime = sniff_mime(bytes).ok_or_else(|| AppError::bad("Only PDF, JPEG, PNG and WebP files can be added."))?;
    super::infractions::open_case(db, case).await?;
    // Every original belongs to a statement: that is where it is listed, previewed and transcribed.
    let Some(s) = statement else { return Err(AppError::bad("Choose the statement this original belongs to.")) };
    if db.query_one(st("SELECT 1 AS x FROM idm_statements WHERE id = $1 AND case_id = $2", vec![s.into(), case.into()])).await?.is_none() {
        return Err(AppError::not_found("statement"));
    }
    let sha = format!("{:x}", Sha256::digest(bytes));
    if db.query_one(st("SELECT 1 AS x FROM idm_attachments WHERE case_id = $1 AND sha256 = $2 AND removed_at IS NULL", vec![case.into(), sha.clone().into()])).await?.is_some() {
        return Err(AppError::Conflict("This file is already attached to the case.".into()));
    }
    let path = file_path(upload_dir, &sha)?;
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(anyhow::Error::from)?;
    }
    if !path.exists() {
        // Encrypted with the personnel key; written beside, then renamed: a half-written file is never one a row points at.
        let part = path.with_extension("part");
        tokio::fs::write(&part, crate::services::vault::seal_bytes(bytes)?).await.map_err(anyhow::Error::from)?;
        tokio::fs::rename(&part, &path).await.map_err(anyhow::Error::from)?;
    }
    let name = display_name(file_name, mime);
    let id: Uuid = db
        .query_one(st(
            "INSERT INTO idm_attachments (case_id, statement_id, file_name, mime, size_bytes, sha256, uploaded_by) VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
            vec![case.into(), statement.into(), name.clone().into(), mime.into(), (bytes.len() as i64).into(), sha.into(), me.0.id.into()],
        ))
        .await?
        .ok_or_else(|| crate::convert::unreadable("file"))?
        .try_get("", "id")?;
    audit(db, me, Entry { case: Some(case), entity: "attachment", id: Some(id), action: "uploaded", summary: format!("Added the file {name} ({} bytes)", bytes.len()), reason: "" }).await?;
    attachment_row(db, id).await
}

async fn attachment_row(db: &impl ConnectionTrait, id: Uuid) -> AppResult<AttachmentRow> {
    let r = db
        .query_one(st(
            "SELECT a.id, a.statement_id, a.file_name, a.mime, a.size_bytes, a.sha256, COALESCE(u.name, '') AS uploaded_by, a.uploaded_at FROM idm_attachments a LEFT JOIN users u ON u.id = a.uploaded_by WHERE a.id = $1",
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("file"))?;
    attachment_of(&r)
}

/// `GET /infractions/attachments/{id}` (View + evidence): the original bytes, its type and the name to show. The opening is logged.
pub async fn open_original(db: &impl ConnectionTrait, me: &CurrentUser, upload_dir: &Path, id: Uuid) -> AppResult<(Vec<u8>, String, String)> {
    me.require(Permission::ViewInfractions)?;
    me.require(Permission::ViewInfractionEvidence)?;
    let r = db
        .query_one(st("SELECT case_id, file_name, mime, sha256 FROM idm_attachments WHERE id = $1 AND removed_at IS NULL", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("file"))?;
    let sha: String = r.try_get("", "sha256")?;
    let raw = tokio::fs::read(file_path(upload_dir, &sha)?).await.map_err(|_| AppError::NotFound("This file isn't on the server.".into()))?;
    let bytes = crate::services::vault::open_bytes(raw)?;
    if format!("{:x}", Sha256::digest(&bytes)) != sha {
        return Err(AppError::bad("The stored file is damaged: it no longer matches what was uploaded."));
    }
    let (name, mime): (String, String) = (r.try_get("", "file_name")?, r.try_get("", "mime")?);
    audit(db, me, Entry { case: Some(r.try_get("", "case_id")?), entity: "attachment", id: Some(id), action: "opened", summary: format!("Opened the file {name}"), reason: "" }).await?;
    Ok((bytes, mime, name))
}

/// `POST /infractions/attachments/{id}/remove` (Record): hides the file from the case; the bytes and the row stay.
pub async fn remove_original(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, r: &ReasonInput) -> AppResult<()> {
    me.require(Permission::RecordInfractions)?;
    let reason = required(&r.reason, MAX_REASON, "reason")?;
    let row = db
        .query_one(st("SELECT case_id, file_name FROM idm_attachments WHERE id = $1 AND removed_at IS NULL FOR UPDATE", vec![id.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("file"))?;
    let case = row.try_get("", "case_id")?;
    db.execute(st("UPDATE idm_attachments SET removed_at = now(), removed_by = $2, removed_reason_sealed = $3 WHERE id = $1", vec![id.into(), me.0.id.into(), sealed(&reason)?])).await?;
    audit(db, me, Entry { case: Some(case), entity: "attachment", id: Some(id), action: "attachment removed", summary: format!("Removed the file {}", row.try_get::<String>("", "file_name")?), reason: &reason }).await?;
    Ok(())
}

// ---- transcription ----

struct Stmt {
    case: Uuid,
    status: Option<TranscriptionStatus>,
    current: i32,
    verified_revision: Option<i32>,
    verified_by: Option<String>,
    verified_at: Option<chrono::DateTime<chrono::Utc>>,
    reference: String,
    case_open: bool,
}

async fn load_statement(db: &impl ConnectionTrait, id: Uuid, lock: bool) -> AppResult<Stmt> {
    let r = db
        .query_one(st(
            &format!(
                "SELECT s.case_id, s.status, s.current_revision, s.verified_revision, s.verified_at, vu.name AS verified_by, c.reference, c.status AS case_status, c.archived \
                 FROM idm_statements s JOIN idm_cases c ON c.id = s.case_id LEFT JOIN users vu ON vu.id = s.verified_by WHERE s.id = $1{}",
                if lock { " FOR UPDATE OF s, c" } else { "" }
            ),
            vec![id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::not_found("statement"))?;
    let case_status = parsed(&r, "case_status", CaseStatus::parse)?;
    Ok(Stmt {
        case: r.try_get("", "case_id")?,
        status: r.try_get::<Option<String>>("", "status")?.and_then(|s| TranscriptionStatus::parse(&s)),
        current: r.try_get("", "current_revision")?,
        verified_revision: r.try_get("", "verified_revision")?,
        verified_by: r.try_get("", "verified_by")?,
        verified_at: r.try_get("", "verified_at")?,
        reference: r.try_get("", "reference")?,
        case_open: need_open(&case_status, r.try_get("", "archived")?).is_ok(),
    })
}

fn revision_of(r: &sea_orm::QueryResult) -> AppResult<Revision> {
    Ok(Revision {
        revision: r.try_get("", "revision")?,
        text: unsealed(r.try_get("", "text_sealed")?)?,
        note: r.try_get("", "note")?,
        edited_by: r.try_get("", "edited_by")?,
        edited_by_id: r.try_get("", "edited_by_id")?,
        edited_at: r.try_get("", "edited_at")?,
    })
}

const REVISION: &str = "SELECT v.revision, v.text_sealed, v.note, COALESCE(u.name, '') AS edited_by, v.edited_by AS edited_by_id, v.edited_at FROM idm_transcription_revisions v LEFT JOIN users u ON u.id = v.edited_by";

/// The statement's transcription as the screens and the print read it (no log row; the callers log).
pub(crate) async fn transcription_of(db: &impl ConnectionTrait, id: Uuid) -> AppResult<Transcription> {
    let s = load_statement(db, id, false).await?;
    let statement = statement_row(db, id).await?;
    let current = match s.current {
        0 => None,
        n => Some(revision_of(&db.query_one(st(&format!("{REVISION} WHERE v.statement_id = $1 AND v.revision = $2"), vec![id.into(), n.into()])).await?.ok_or_else(|| AppError::not_found("revision"))?)?),
    };
    let revisions = db
        .query_all(st(
            "SELECT v.revision, v.note, COALESCE(u.name, '') AS edited_by, v.edited_at, v.text_len FROM idm_transcription_revisions v LEFT JOIN users u ON u.id = v.edited_by WHERE v.statement_id = $1 ORDER BY v.revision DESC",
            vec![id.into()],
        ))
        .await?
        .iter()
        .map(|r| Ok(RevisionRow { revision: r.try_get("", "revision")?, note: r.try_get("", "note")?, edited_by: r.try_get("", "edited_by")?, edited_at: r.try_get("", "edited_at")?, length: i64::from(r.try_get::<i32>("", "text_len")?) }))
        .collect::<AppResult<_>>()?;
    let unreadable = current.as_ref().map_or(0, |c| unreadable_marks(&c.text));
    Ok(Transcription { statement, case_reference: s.reference, status: s.status, current, revisions, verified_revision: s.verified_revision, verified_by: s.verified_by, verified_at: s.verified_at, unreadable_marks: unreadable })
}

/// `GET /infractions/statements/{id}/transcription` (evidence): the current text and the list of revisions. The read is logged.
pub async fn read_transcription(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid) -> AppResult<Transcription> {
    me.require(Permission::ViewInfractionEvidence)?;
    let t = transcription_of(db, id).await?;
    audit(db, me, Entry { case: Some(t.statement.case_id), entity: "statement", id: Some(id), action: "read", summary: format!("Read the transcription of \u{201c}{}\u{201d}", t.statement.title), reason: "" }).await?;
    Ok(t)
}

/// `GET /infractions/statements/{id}/revisions/{rev}` (evidence): one earlier text, as it was saved. The read is logged.
pub async fn read_revision(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, revision: i32) -> AppResult<Revision> {
    me.require(Permission::ViewInfractionEvidence)?;
    let s = load_statement(db, id, false).await?;
    let r = db
        .query_one(st(&format!("{REVISION} WHERE v.statement_id = $1 AND v.revision = $2"), vec![id.into(), revision.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("revision"))?;
    audit(db, me, Entry { case: Some(s.case), entity: "statement", id: Some(id), action: "read", summary: format!("Read revision {revision} of a transcription"), reason: "" }).await?;
    revision_of(&r)
}

/// `POST /infractions/statements/{id}/transcription` (Transcribe + evidence): saves revision n+1 and makes the statement a draft.
pub async fn save_revision(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, i: &RevisionInput) -> AppResult<Transcription> {
    both(me, Permission::TranscribeStatements)?;
    let s = load_statement(db, id, true).await?;
    if !s.case_open {
        return Err(AppError::Conflict("This case is closed or archived. Reopen it before changing it.".into()));
    }
    let text = clean(&i.text, MAX_TRANSCRIPTION, "transcription")?;
    if text.is_empty() {
        return Err(AppError::bad("Type or paste the text of the statement."));
    }
    let note = clean(&i.note, MAX_REASON, "note")?;
    if i.base_revision != s.current {
        return Err(AppError::Conflict("The transcription was saved by someone else since you opened it. Reload to see their text.".into()));
    }
    let next = s.current + 1;
    db.execute(st(
        "INSERT INTO idm_transcription_revisions (statement_id, revision, text_sealed, text_len, note, edited_by) VALUES ($1, $2, $3, $4, $5, $6)",
        vec![id.into(), next.into(), sealed(&text)?, (text.chars().count() as i32).into(), note.into(), me.0.id.into()],
    ))
    .await?;
    db.execute(st("UPDATE idm_statements SET current_revision = $2, status = 'Draft', verified_revision = NULL, verified_by = NULL, verified_at = NULL WHERE id = $1", vec![id.into(), next.into()])).await?;
    audit(db, me, Entry { case: Some(s.case), entity: "statement", id: Some(id), action: "transcribed", summary: format!("Saved revision {next} ({} characters)", text.chars().count()), reason: "" }).await?;
    transcription_of(db, id).await
}

/// `POST /infractions/statements/{id}/verify` (Verify + evidence): the current revision only, and never by the person who wrote it.
pub async fn verify(db: &impl ConnectionTrait, me: &CurrentUser, id: Uuid, v: &VerifyInput) -> AppResult<Transcription> {
    both(me, Permission::VerifyTranscriptions)?;
    let s = load_statement(db, id, true).await?;
    if !s.case_open {
        return Err(AppError::Conflict("This case is closed or archived. Reopen it before changing it.".into()));
    }
    stale(v.revision, s.current).map_err(|_| AppError::Conflict("Another revision was saved since you opened it. Reload and check the new text.".into()))?;
    if s.current == 0 {
        return Err(AppError::Conflict("There is no transcription to verify yet.".into()));
    }
    if s.status == Some(TranscriptionStatus::Verified) {
        return Err(AppError::Conflict("This transcription is already verified.".into()));
    }
    let editor: Uuid = db
        .query_one(st("SELECT edited_by FROM idm_transcription_revisions WHERE statement_id = $1 AND revision = $2", vec![id.into(), s.current.into()]))
        .await?
        .ok_or_else(|| AppError::not_found("revision"))?
        .try_get("", "edited_by")?;
    if editor == me.0.id {
        return Err(AppError::forbidden("You wrote this revision, so someone else has to verify it."));
    }
    db.execute(st("UPDATE idm_statements SET status = 'Verified', verified_revision = $2, verified_by = $3, verified_at = now() WHERE id = $1", vec![id.into(), s.current.into(), me.0.id.into()])).await?;
    audit(db, me, Entry { case: Some(s.case), entity: "statement", id: Some(id), action: "verified", summary: format!("Verified revision {} against the original", s.current), reason: "" }).await?;
    transcription_of(db, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hex_digest_names_a_file_and_a_client_name_never_does() {
        let dir = Path::new("/up");
        assert!(file_path(dir, &"ab12".repeat(16)).is_ok());
        for bad in [String::new(), "../etc/passwd".into(), "A".repeat(64), "g".repeat(64), "a".repeat(63), "..\\..\\x".into()] {
            assert!(file_path(dir, &bad).is_err(), "{bad}");
        }
        assert_eq!(display_name("../../etc/passwd", "application/pdf"), "passwd.pdf");
        assert_eq!(display_name("C:\\Users\\x\\scan 1.PDF", "application/pdf"), "scan 1.PDF");
        assert_eq!(display_name("a<b>\"c.jpeg", "image/jpeg"), "a_b__c.jpeg");
        assert_eq!(display_name("..", "image/png"), "file.png");
        assert!(display_name(&"x".repeat(300), "image/webp").chars().count() <= 105);
    }
}

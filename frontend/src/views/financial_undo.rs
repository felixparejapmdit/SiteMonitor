//! Undo and redo of Financial deletes (Phase 16B; D-89; BMP-342-01..03, 790-01, 928-H06).
//!
//! The stacks live in memory only. A step remembers the deleted records' ids, a label and what it needs to delete
//! again (path, versions, the reason). Undo is a restore through the server, so it is permission-checked and audited
//! there; the page only keeps the list. A step the server refuses is dropped and the server's words are shown.

use dioxus::prelude::*;
use serde_json::Value;
use shared::financial::{BulkDeleteRequest, DeleteRequest, VersionedId};
use shared::financial_ledger::{RestoreReply, RestoreRequest, RestoredRow};
use uuid::Uuid;

use super::financial::refresh;
use crate::api;
use crate::state::{use_app, AppState};

/// At most this many steps are kept; the oldest drops.
pub(crate) const MAX_STEPS: usize = 10;
/// How long the Undo toast stays.
const TOAST_MS: u32 = 6_000;

/// One delete: what to restore, and what deletes it again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Step {
    pub label: String,
    /// The delete's own route, for redo.
    pub path: String,
    /// A purchase delete takes a list of ids; a BOQ item or an income takes its own version.
    pub bulk: bool,
    pub reason: String,
    pub items: Vec<VersionedId>,
}

impl Step {
    pub fn ids(&self) -> Vec<Uuid> {
        self.items.iter().map(|i| i.id).collect()
    }

    /// The body that deletes this step's records again.
    fn delete_body(&self) -> Value {
        if self.bulk {
            serde_json::to_value(&BulkDeleteRequest { items: self.items.clone(), reason: self.reason.clone() })
        } else {
            serde_json::to_value(&DeleteRequest { reason: self.reason.clone(), version: self.items.first().map(|i| i.version).unwrap_or_default() })
        }
        .unwrap_or(Value::Null)
    }

    /// After a restore the records have new versions; redo must send those.
    fn take_versions(&mut self, restored: &[RestoredRow]) {
        for item in &mut self.items {
            if let Some(r) = restored.iter().find(|r| r.id == item.id) {
                item.version = r.version;
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Stacks {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl Stacks {
    /// A new delete: it is the next undo, and anything that could be redone is gone.
    pub fn record(&mut self, step: Step) {
        self.redo.clear();
        self.push_undo(step);
    }

    fn push_undo(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// The step to undo: the latest (keyboard), or the toast's own step wherever it is now; `None` if it is gone.
    pub fn take(&mut self, own: Option<&[Uuid]>) -> Option<Step> {
        match own {
            None => self.undo.pop(),
            Some(ids) => {
                let at = self.undo.iter().rposition(|s| s.ids() == ids)?;
                Some(self.undo.remove(at))
            }
        }
    }

    #[cfg(test)]
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

pub(crate) static STACKS: GlobalSignal<Stacks> = Signal::global(Stacks::default);

/// Both stacks go on sign-out (`on_signed_out`, `sign_out`).
pub(crate) fn clear() {
    STACKS.write().clear();
}

/// Remembers a delete that just succeeded and offers Undo for six seconds.
pub(crate) fn record(app: AppState, step: Step) {
    let (label, ids) = (step.label.clone(), step.ids());
    STACKS.write().record(step);
    // The toast undoes its own delete, even when a later delete came after it.
    app.toast_with_action(format!("Deleted {label}"), "Undo", move || { spawn(undo(app, Some(ids.clone()))); }, TOAST_MS);
}

/// Restores a delete: the latest one (`None`, the keyboard) or the given step. The step is dropped whether or not
/// the server accepts it; a step already undone does nothing.
pub(crate) async fn undo(app: AppState, own: Option<Vec<Uuid>>) {
    let Some(mut step) = STACKS.write().take(own.as_deref()) else { return };
    let req = RestoreRequest { events: vec![], records: step.ids() };
    match api::post::<RestoreRequest, RestoreReply>("/financial/audit/restore", &req).await {
        Ok(reply) => {
            step.take_versions(&reply.restored);
            let label = step.label.clone();
            STACKS.write().redo.push(step);
            refresh();
            app.success(format!("Restored {label}"));
        }
        Err(e) => app.error(e.message()),
    }
}

/// Deletes the last undone step again, with the reason it was first deleted for.
pub(crate) async fn redo(app: AppState) {
    let Some(step) = STACKS.write().redo.pop() else { return };
    match api::send_raw("POST", &step.path, Some(&step.delete_body())).await {
        Ok(_) => {
            let label = step.label.clone();
            STACKS.write().push_undo(step);
            refresh();
            app.success(format!("Deleted {label} again"));
        }
        Err(e) => app.error(e.message()),
    }
}

// ------------------------------------------------------------------ keyboard

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Move {
    Undo,
    Redo,
}

/// Ctrl or Command with Z undoes; with Shift (or with Y) it redoes. Never while typing in a field (Ctrl+Z there
/// undoes the typing) and never while a dialog is open. 16D moves this into its shortcut table.
pub(crate) fn shortcut(key: &str, command: bool, shift: bool, typing: bool, dialog: bool) -> Option<Move> {
    if !command || typing || dialog {
        return None;
    }
    match key.to_lowercase().as_str() {
        "z" if shift => Some(Move::Redo),
        "z" => Some(Move::Undo),
        "y" if !shift => Some(Move::Redo),
        _ => None,
    }
}

/// Reports Ctrl/Command+Z and +Y as `[key, command, shift, typing, dialog]`, and keeps the browser's own undo off the page.
const KEYS_ON: &str = "window.__finKeysOff?.();
const h = e => {
  const command = e.ctrlKey || e.metaKey;
  const key = (e.key || '').toLowerCase();
  if (!command || (key !== 'z' && key !== 'y')) return;
  const t = e.target;
  const typing = !!(t && (t.isContentEditable || (t.closest && t.closest('input, textarea, select'))));
  const dialog = !!document.querySelector('[role=dialog]');
  if (!typing && !dialog) e.preventDefault();
  dioxus.send([e.key, command, e.shiftKey, typing, dialog]);
};
document.addEventListener('keydown', h);
window.__finKeysOff = () => document.removeEventListener('keydown', h);";

/// Mounted on every Financial page (inside the section links), so the shortcuts exist only there.
#[component]
pub(crate) fn UndoKeys() -> Element {
    let app = use_app();
    use_future(move || async move {
        let mut keys = document::eval(KEYS_ON);
        while let Ok((key, command, shift, typing, dialog)) = keys.recv::<(String, bool, bool, bool, bool)>().await {
            match shortcut(&key, command, shift, typing, dialog) {
                Some(Move::Undo) => spawn(undo(app, None)),
                Some(Move::Redo) => spawn(redo(app)),
                None => continue,
            };
        }
    });
    use_drop(|| {
        let _ = document::eval("window.__finKeysOff?.()");
    });
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(label: &str) -> Step {
        Step { label: label.into(), path: "/financial/incomes/x/delete".into(), bulk: false, reason: "Wrong entry".into(), items: vec![VersionedId { id: Uuid::from_u128(1), version: 3 }] }
    }

    #[test]
    fn the_stack_keeps_ten_steps_and_the_oldest_drops() {
        let mut s = Stacks::default();
        for n in 0..12 {
            s.record(step(&format!("step {n}")));
        }
        assert_eq!(s.depth(), (10, 0));
        assert_eq!(s.undo.first().map(|x| x.label.as_str()), Some("step 2"), "steps 0 and 1 dropped");
        assert_eq!(s.undo.last().map(|x| x.label.as_str()), Some("step 11"));
    }

    #[test]
    fn a_new_delete_clears_redo_but_a_redo_keeps_it() {
        let mut s = Stacks::default();
        s.record(step("a"));
        let undone = s.undo.pop().unwrap();
        s.redo.push(undone);
        assert_eq!(s.depth(), (0, 1));
        // Redo puts the step back on undo without touching what is left to redo.
        s.redo.push(step("b"));
        let again = s.redo.pop().unwrap();
        s.push_undo(again);
        assert_eq!(s.depth(), (1, 1));
        s.record(step("c"));
        assert_eq!(s.depth(), (2, 0), "a new delete empties redo");
        s.clear();
        assert_eq!(s.depth(), (0, 0), "sign-out clears both");
    }

    #[test]
    fn a_bulk_delete_is_one_step_and_redo_sends_the_restored_versions() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut bulk = Step { label: "2 purchases".into(), path: "/financial/projects/p/purchases/delete".into(), bulk: true, reason: "Duplicates".into(), items: vec![VersionedId { id: a, version: 4 }, VersionedId { id: b, version: 7 }] };
        let mut s = Stacks::default();
        s.record(bulk.clone());
        assert_eq!(s.depth(), (1, 0), "two records, one step");
        assert_eq!(bulk.ids(), vec![a, b]);
        bulk.take_versions(&[RestoredRow { entity_type: "purchase".into(), id: b, version: 8 }, RestoredRow { entity_type: "charge".into(), id: Uuid::from_u128(9), version: 1 }]);
        assert_eq!(bulk.items.iter().map(|i| i.version).collect::<Vec<_>>(), vec![4, 8], "only the step's own records change");
        let body = bulk.delete_body();
        assert_eq!(body["reason"], "Duplicates");
        assert_eq!(body["items"][1]["version"], 8);
        let single = step("income");
        assert_eq!(single.delete_body(), serde_json::json!({ "reason": "Wrong entry", "version": 3 }));
    }

    #[test]
    fn a_toast_undoes_its_own_delete_and_the_keyboard_the_latest() {
        let one = |label: &str, n: u128| Step { items: vec![VersionedId { id: Uuid::from_u128(n), version: 1 }], ..step(label) };
        let mut s = Stacks::default();
        s.record(one("first", 1));
        s.record(one("second", 2));
        let ids = one("first", 1).ids();
        assert_eq!(s.take(Some(&ids)).map(|x| x.label), Some("first".into()), "the older toast restores its own delete");
        assert_eq!(s.take(Some(&ids)), None, "an undone step is gone, so a second click does nothing");
        assert_eq!(s.take(None).map(|x| x.label), Some("second".into()), "the keyboard undoes the latest");
        assert_eq!(s.depth(), (0, 0));
    }

    #[test]
    fn the_shortcuts_are_ctrl_or_command_z_and_y_outside_fields_and_dialogs() {
        let k = |key, command, shift, typing, dialog| shortcut(key, command, shift, typing, dialog);
        assert_eq!(k("z", true, false, false, false), Some(Move::Undo));
        assert_eq!(k("Z", true, true, false, false), Some(Move::Redo), "Shift+Z redoes (the key arrives upper-case)");
        assert_eq!(k("y", true, false, false, false), Some(Move::Redo));
        assert_eq!(k("y", true, true, false, false), None);
        assert_eq!(k("z", false, false, false, false), None, "no modifier");
        assert_eq!(k("a", true, false, false, false), None);
        assert_eq!(k("z", true, false, true, false), None, "typing in a field is that field's own undo");
        assert_eq!(k("z", true, false, false, true), None, "a dialog is open");
    }
}

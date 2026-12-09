//! Every key the app handles, in one table (Phase 16D; D-92; BMP-383-13, 1164-18, 804-17, 452-03, 383-14), and the
//! pure rules behind the Financial key listener: chords, row movement, the Escape order, the quick-search actions.
//! The listener (`views/financial_keys.rs`) only reports keys and carries out what these functions decide.

use shared::Permission;

use crate::state::AppState;

/// Where a key works. A key must not be listed twice in scopes that can be live together (`overlaps`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Everywhere,
    Financial,
    Project,
    Purchases,
    Ledger,
    Boq,
    Encode,
    Gallery,
    Dialog,
}

impl Scope {
    pub const ALL: [Scope; 9] = [Scope::Everywhere, Scope::Financial, Scope::Project, Scope::Purchases, Scope::Ledger, Scope::Boq, Scope::Encode, Scope::Gallery, Scope::Dialog];

    pub fn label(self) -> &'static str {
        match self {
            Scope::Everywhere => "Everywhere",
            Scope::Financial => "Financial pages",
            Scope::Project => "On a project",
            Scope::Purchases => "Purchases table",
            Scope::Ledger => "Ledger",
            Scope::Boq => "BOQ",
            Scope::Encode => "Encode receipts",
            Scope::Gallery => "Receipt gallery",
            Scope::Dialog => "In a form or dialog",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Scope::Everywhere => "everywhere",
            Scope::Financial => "financial",
            Scope::Project => "project",
            Scope::Purchases => "purchases",
            Scope::Ledger => "ledger",
            Scope::Boq => "boq",
            Scope::Encode => "encode",
            Scope::Gallery => "gallery",
            Scope::Dialog => "dialog",
        }
    }

    /// Can a key of `self` and a key of `other` be live at the same moment?
    #[cfg(test)]
    pub fn overlaps(self, other: Scope) -> bool {
        use Scope::*;
        if self == other || matches!(self, Everywhere | Dialog) || matches!(other, Everywhere | Dialog) {
            return true;
        }
        let tab = |s: Scope| matches!(s, Purchases | Ledger | Boq);
        match (self, other) {
            (Financial, _) | (_, Financial) => true,
            (Project, o) | (o, Project) => tab(o) || o == Gallery,
            (Gallery, o) | (o, Gallery) => tab(o),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub keys: &'static str,
    pub action: &'static str,
    pub scope: Scope,
}

const fn s(keys: &'static str, action: &'static str, scope: Scope) -> Shortcut {
    Shortcut { keys, action, scope }
}

/// The table. Browser keys (Ctrl+P, Ctrl+F, Ctrl+1 to 9, Ctrl+T, Ctrl+W, Ctrl+N, Ctrl+L, Ctrl+B) stay the browser's (D-92).
pub const SHORTCUTS: &[Shortcut] = &[
    s("Ctrl/\u{2318} + K", "Quick search: pages, people, Financial records", Scope::Everywhere),
    s("J", "Job orders", Scope::Everywhere),
    s("?", "Show these shortcuts", Scope::Financial),
    s("Ctrl/\u{2318} + /", "Show these shortcuts", Scope::Financial),
    s("N then J", "New project", Scope::Financial),
    s("/", "Focus the open tab's search box", Scope::Financial),
    s("\\", "Fold or open the side menu", Scope::Financial),
    s("Ctrl/\u{2318} + E", "Encode receipts", Scope::Financial),
    s("Ctrl/\u{2318} + Z", "Undo the last delete", Scope::Financial),
    s("Ctrl/\u{2318} + Shift + Z or Ctrl/\u{2318} + Y", "Redo", Scope::Financial),
    s("G then D", "Dashboard tab", Scope::Project),
    s("G then L", "Ledger tab", Scope::Project),
    s("G then B", "BOQ tab", Scope::Project),
    s("G then P", "Purchases board", Scope::Project),
    s("G then U", "Purchases table", Scope::Project),
    s("N then P", "New purchase", Scope::Project),
    s("N then I", "New income", Scope::Project),
    s("N then B", "New BOQ item", Scope::Project),
    s("\u{2191} \u{2193}", "Move the highlighted row", Scope::Purchases),
    s("Shift + \u{2191} \u{2193}", "Extend the selection", Scope::Purchases),
    s("Home End PgUp PgDn", "Jump to the first, last or a page away", Scope::Purchases),
    s("Space", "Tick or untick the row", Scope::Purchases),
    s("Ctrl/\u{2318} + A", "Select all purchases", Scope::Purchases),
    s("E or Enter", "Edit the row", Scope::Purchases),
    s("P", "Advance the row's stage", Scope::Purchases),
    s("Ctrl/\u{2318} + D", "Duplicate the row", Scope::Purchases),
    s("Delete", "Delete (approvers)", Scope::Purchases),
    s("\u{2191} \u{2193}", "Move the highlighted row", Scope::Boq),
    s("Home End PgUp PgDn", "Jump to the first, last or a page away", Scope::Boq),
    s("E or Enter", "Edit the row", Scope::Boq),
    s("Ctrl/\u{2318} + D", "Duplicate the row", Scope::Boq),
    s("Delete", "Delete (approvers)", Scope::Boq),
    s("\u{2191} \u{2193}", "Move the highlighted row", Scope::Ledger),
    s("Home End PgUp PgDn", "Jump to the first, last or a page away", Scope::Ledger),
    s("Space", "Open the row's files", Scope::Ledger),
    s("E or Enter", "Edit the row", Scope::Ledger),
    s("Delete", "Delete (approvers)", Scope::Ledger),
    s("Ctrl/\u{2318} + Enter", "Save and next", Scope::Encode),
    s("Alt + S", "Skip this picture", Scope::Encode),
    s("Alt + R", "Rotate", Scope::Encode),
    s("Alt + \u{2190}", "Previous picture", Scope::Encode),
    s("Alt + \u{2192}", "Next picture", Scope::Encode),
    s("\u{2190} \u{2192}", "Previous or next picture", Scope::Gallery),
    s("Ctrl/\u{2318} + S", "Save the open form (not in a delete or discard question)", Scope::Dialog),
    s("Enter in a text field", "Save the open form", Scope::Dialog),
    s("Esc", "Close the top layer: inline edit, question, gallery, help, form, then the row selection", Scope::Dialog),
];

/// The keys of one scope, in table order.
pub fn of(scope: Scope) -> impl Iterator<Item = &'static Shortcut> {
    SHORTCUTS.iter().filter(move |k| k.scope == scope)
}

// ------------------------------------------------------------------ chords and the key rules

/// How long the second key of a chord may take.
pub const CHORD_MS: f64 = 1000.0;

/// Which row table is on screen (the Purchases board has none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rows {
    #[default]
    None,
    Purchases,
    Boq,
    Ledger,
}

/// A key as the page's listener reports it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Key {
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub repeat: bool,
    /// Focus is in an input, textarea, select or contenteditable.
    pub typing: bool,
    /// Focus is on a button, link or other control that uses Space and Enter itself.
    pub control: bool,
    /// A dialog is open.
    pub dialog: bool,
}

/// What the person may do and where they are.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ctx {
    /// On a project's page (its tabs are there).
    pub project: bool,
    pub rows: Rows,
    pub edit: bool,
    pub approve: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewKind {
    Purchase,
    Income,
    Boq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Up,
    Down,
    ExtendUp,
    ExtendDown,
    Home,
    End,
    PageUp,
    PageDown,
    Toggle,
    SelectAll,
    Edit,
    Advance,
    Duplicate,
    Delete,
    /// Escape: drop the inline edit, or the row selection.
    CancelCell,
    ClearSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Help,
    FocusSearch,
    FoldSidebar,
    EncodePage,
    NewProject,
    /// A project tab; `table` also puts Purchases on its table view.
    Tab { tab: &'static str, table: bool },
    New(NewKind),
    Row(Row),
    /// Puts Purchases on its table view (G then U).
    PurchasesTable,
}

/// A chord in progress: its first letter and when it was pressed.
pub type Pending = Option<(char, f64)>;

/// Decides what one key does. `pending` is the chord state and is updated; `now` is in milliseconds.
/// Never while typing or behind a dialog, never on auto-repeat, never with Alt.
pub fn resolve(k: &Key, ctx: &Ctx, pending: &mut Pending, now: f64) -> Option<Cmd> {
    if k.typing || k.dialog || k.alt {
        *pending = None;
        return None;
    }
    let letter = if k.key.chars().count() == 1 { k.key.chars().next().map(|c| c.to_ascii_lowercase()) } else { None };
    if k.command {
        *pending = None;
        if k.repeat {
            return None;
        }
        return match (letter, k.shift) {
            (Some('e'), false) if ctx.edit => Some(Cmd::EncodePage),
            (Some('/'), false) => Some(Cmd::Help),
            (Some('a'), false) if ctx.rows == Rows::Purchases => Some(Cmd::Row(Row::SelectAll)),
            (Some('d'), false) if ctx.edit && matches!(ctx.rows, Rows::Purchases | Rows::Boq) => Some(Cmd::Row(Row::Duplicate)),
            _ => None,
        };
    }
    // The second key of a chord, within the window; any other key cancels it.
    if let Some((first, at)) = pending.take() {
        if now - at <= CHORD_MS && !k.repeat {
            return chord(first, letter?, ctx);
        }
    }
    if k.repeat {
        return None;
    }
    match (letter, k.key.as_str()) {
        (Some(c @ ('g' | 'n')), _) if !k.shift => {
            *pending = Some((c, now));
            return None;
        }
        (Some('/'), _) => return Some(Cmd::FocusSearch),
        (Some('?'), _) => return Some(Cmd::Help),
        (Some('\\'), _) => return Some(Cmd::FoldSidebar),
        _ => {}
    }
    if ctx.rows == Rows::None {
        return None;
    }
    let (rows, edit) = (ctx.rows, ctx.edit);
    let r = match (k.key.as_str(), letter) {
        ("ArrowUp", _) if k.shift => (rows == Rows::Purchases).then_some(Row::ExtendUp)?,
        ("ArrowDown", _) if k.shift => (rows == Rows::Purchases).then_some(Row::ExtendDown)?,
        _ if k.shift => return None,
        ("ArrowUp", _) => Row::Up,
        ("ArrowDown", _) => Row::Down,
        ("Home", _) => Row::Home,
        ("End", _) => Row::End,
        ("PageUp", _) => Row::PageUp,
        ("PageDown", _) => Row::PageDown,
        // Space and Enter belong to a focused button or link.
        (" ", _) if !k.control && matches!(rows, Rows::Purchases | Rows::Ledger) => Row::Toggle,
        ("Enter", _) if !k.control => Row::Edit,
        (_, Some('e')) => Row::Edit,
        (_, Some('p')) if rows == Rows::Purchases && edit => Row::Advance,
        ("Delete", _) if ctx.approve => Row::Delete,
        _ => return None,
    };
    Some(Cmd::Row(r))
}

fn chord(first: char, second: char, ctx: &Ctx) -> Option<Cmd> {
    match (first, second) {
        ('g', 'd') if ctx.project => Some(Cmd::Tab { tab: "Dashboard", table: false }),
        ('g', 'l') if ctx.project => Some(Cmd::Tab { tab: "Ledger", table: false }),
        ('g', 'b') if ctx.project => Some(Cmd::Tab { tab: "BOQ", table: false }),
        ('g', 'p') if ctx.project => Some(Cmd::Tab { tab: "Purchases", table: false }),
        ('g', 'u') if ctx.project => Some(Cmd::Tab { tab: "Purchases", table: true }),
        ('n', 'p') if ctx.project && ctx.edit => Some(Cmd::New(NewKind::Purchase)),
        ('n', 'i') if ctx.project && ctx.edit => Some(Cmd::New(NewKind::Income)),
        ('n', 'b') if ctx.project && ctx.edit => Some(Cmd::New(NewKind::Boq)),
        ('n', 'j') if ctx.edit => Some(Cmd::NewProject),
        _ => None,
    }
}

/// The tab a "New ..." command belongs on.
pub fn tab_of(kind: NewKind) -> &'static str {
    match kind {
        NewKind::Purchase => "Purchases",
        NewKind::Income => "Ledger",
        NewKind::Boq => "BOQ",
    }
}

// ------------------------------------------------------------------ rows

/// Where the highlight goes: `cur` is the highlighted row's place (none at first), `len` the rows shown. The first move
/// lands on the first row (Down, PgDn, Home) or the last (Up, End, PgUp); the ends stop. `None` when no row is shown.
pub fn row_move(len: usize, cur: Option<usize>, row: Row) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let page = 10;
    Some(match (row, cur) {
        (Row::Home, _) => 0,
        (Row::End, _) => last,
        (Row::Up | Row::ExtendUp | Row::PageUp, None) => last,
        (Row::Down | Row::ExtendDown | Row::PageDown, None) => 0,
        (Row::Up | Row::ExtendUp, Some(i)) => i.saturating_sub(1).min(last),
        (Row::Down | Row::ExtendDown, Some(i)) => (i + 1).min(last),
        (Row::PageUp, Some(i)) => i.saturating_sub(page).min(last),
        (Row::PageDown, Some(i)) => (i + page).min(last),
        (_, Some(i)) => i.min(last),
        (_, None) => 0,
    })
}

// ------------------------------------------------------------------ Escape

/// What is open, from the top: the order Escape closes them in (BMP-383-07).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Layers {
    pub inline_edit: bool,
    pub confirm: bool,
    pub gallery: bool,
    pub help: bool,
    pub modal: bool,
    pub selection: bool,
    pub field: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Esc {
    InlineEdit,
    Confirm,
    Gallery,
    Help,
    Modal,
    Selection,
    Blur,
}

/// The one layer Escape closes: inline edit, a confirmation, the gallery, the shortcut help, any other form, the row
/// selection, then the focused field's focus.
pub fn esc_target(l: &Layers) -> Option<Esc> {
    [
        (l.inline_edit, Esc::InlineEdit),
        (l.confirm, Esc::Confirm),
        (l.gallery, Esc::Gallery),
        (l.help, Esc::Help),
        (l.modal, Esc::Modal),
        (l.selection, Esc::Selection),
        (l.field, Esc::Blur),
    ]
    .into_iter()
    .find_map(|(open, what)| open.then_some(what))
}

// ------------------------------------------------------------------ quick-search actions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QAct {
    Tab { tab: &'static str, table: bool },
    New(NewKind),
    Encode,
    Review,
    Audit,
    Import,
    Help,
    Replay,
    Backup,
}

pub struct QuickCtx {
    /// The Financial workspace is open and "See Financial records" is held.
    pub financial: bool,
    pub edit: bool,
    pub project: bool,
    /// The host's Settings has a Backup DB tab for this person.
    pub backup: bool,
}

impl QuickCtx {
    pub fn of(app: AppState, project: bool) -> Self {
        let financial = crate::views::financial::can_view(app);
        QuickCtx { financial, edit: financial && app.can(Permission::EditFinancial), project, backup: crate::views::settings_tabs(app).contains(&"Backup DB") }
    }
}

/// The `>` list: what the person may do here, with the words shown.
pub fn quick_actions(c: &QuickCtx) -> Vec<(QAct, &'static str)> {
    let mut v = vec![];
    if c.financial {
        if c.project {
            v.extend([
                (QAct::Tab { tab: "Dashboard", table: false }, "Go to Dashboard"),
                (QAct::Tab { tab: "Ledger", table: false }, "Go to Ledger"),
                (QAct::Tab { tab: "BOQ", table: false }, "Go to BOQ"),
                (QAct::Tab { tab: "Purchases", table: false }, "Go to Purchases board"),
                (QAct::Tab { tab: "Purchases", table: true }, "Go to Purchases table"),
            ]);
            if c.edit {
                v.extend([(QAct::New(NewKind::Purchase), "New purchase"), (QAct::New(NewKind::Income), "New income"), (QAct::New(NewKind::Boq), "New BOQ item")]);
            }
        }
        if c.edit {
            v.push((QAct::Encode, "Encode receipts"));
        }
        v.extend([(QAct::Review, "Review queue"), (QAct::Audit, "Audit trail")]);
        if c.edit {
            v.push((QAct::Import, "Import a backup"));
        }
        v.extend([(QAct::Help, "Keyboard shortcuts"), (QAct::Replay, "Show the first-visit help again")]);
    }
    if c.backup {
        v.push((QAct::Backup, "Backup and restore"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(keys: &str) -> String {
        keys.to_lowercase().replace(['\u{2318}', ' '], "")
    }

    const BROWSER: [&str; 16] = [
        "ctrl+p", "ctrl+b", "ctrl+f", "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8", "ctrl+9", "ctrl+t", "ctrl+w", "ctrl+n", "ctrl+l",
    ];

    #[test]
    fn no_key_is_listed_twice_where_scopes_overlap_and_no_financial_key_shadows_an_everywhere_key() {
        for (i, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[i + 1..] {
                if a.scope.overlaps(b.scope) {
                    assert_ne!(norm(a.keys), norm(b.keys), "{} is listed in {:?} and {:?}", a.keys, a.scope, b.scope);
                }
            }
        }
        // A chord's first letter is a key of its own: nothing else in an overlapping scope may use it alone.
        for a in SHORTCUTS.iter().filter(|k| k.keys.contains(" then ")) {
            let first = a.keys.split(" then ").next().unwrap_or_default();
            for b in SHORTCUTS.iter().filter(|b| a.scope.overlaps(b.scope)) {
                assert_ne!(norm(first), norm(b.keys), "{} starts a chord but is also {:?}'s own key", first, b.scope);
            }
        }
        for fin in SHORTCUTS.iter().filter(|k| k.scope != Scope::Everywhere) {
            for every in of(Scope::Everywhere) {
                assert_ne!(norm(fin.keys), norm(every.keys), "{} shadows an Everywhere key", fin.keys);
            }
        }
    }

    #[test]
    fn the_table_never_claims_a_browser_key() {
        for k in SHORTCUTS {
            let n = norm(k.keys).replace("ctrl/", "ctrl");
            for b in BROWSER {
                assert!(!n.split("or").any(|part| part == b), "{} is the browser's", k.keys);
            }
        }
        assert!(SHORTCUTS.iter().any(|k| k.scope == Scope::Encode) && Scope::ALL.iter().all(|s| of(*s).count() > 0), "every scope has keys");
    }

    #[test]
    fn the_encode_page_keys_are_in_the_table() {
        use crate::views::financial_encode::KEYS;
        for (_, _, combo, words) in KEYS {
            assert!(of(Scope::Encode).any(|k| k.action == words), "{combo} ({words}) is missing");
        }
        assert_eq!(of(Scope::Encode).count(), KEYS.len());
    }

    fn key(c: &str) -> Key {
        Key { key: c.into(), ..Key::default() }
    }

    fn project() -> Ctx {
        Ctx { project: true, rows: Rows::None, edit: true, approve: false }
    }

    #[test]
    fn a_chord_waits_one_second_and_another_key_cancels_it() {
        let mut p: Pending = None;
        assert_eq!(resolve(&key("g"), &project(), &mut p, 0.0), None);
        assert_eq!(p, Some(('g', 0.0)), "the first letter is pending");
        assert_eq!(resolve(&key("l"), &project(), &mut p, 900.0), Some(Cmd::Tab { tab: "Ledger", table: false }));
        assert_eq!(p, None);
        resolve(&key("g"), &project(), &mut p, 0.0);
        assert_eq!(resolve(&key("l"), &project(), &mut p, 1001.0), None, "too slow");
        resolve(&key("g"), &project(), &mut p, 0.0);
        assert_eq!(resolve(&key("x"), &project(), &mut p, 10.0), None, "another key cancels");
        assert_eq!(resolve(&key("l"), &project(), &mut p, 20.0), None, "and the chord is gone");
        resolve(&key("g"), &project(), &mut p, 0.0);
        assert_eq!(resolve(&key("u"), &project(), &mut p, 5.0), Some(Cmd::Tab { tab: "Purchases", table: true }));
    }

    #[test]
    fn new_chords_need_a_project_page_and_the_right_to_record_but_new_project_does_not() {
        let mut p: Pending = None;
        let go = |ctx: &Ctx, second: &str, p: &mut Pending| {
            resolve(&key("n"), ctx, p, 0.0);
            resolve(&key(second), ctx, p, 10.0)
        };
        assert_eq!(go(&project(), "p", &mut p), Some(Cmd::New(NewKind::Purchase)));
        assert_eq!(go(&project(), "i", &mut p), Some(Cmd::New(NewKind::Income)));
        assert_eq!(go(&project(), "b", &mut p), Some(Cmd::New(NewKind::Boq)));
        let list = Ctx { project: false, ..project() };
        assert_eq!(go(&list, "p", &mut p), None, "not on a project page");
        assert_eq!(go(&list, "j", &mut p), Some(Cmd::NewProject));
        let viewer = Ctx { edit: false, ..project() };
        assert_eq!(go(&viewer, "p", &mut p), None, "no Record Financial work");
        assert_eq!(go(&viewer, "j", &mut p), None);
        assert_eq!(resolve(&key("g"), &list, &mut p, 0.0).or(resolve(&key("l"), &list, &mut p, 1.0)), None, "G then L needs a project");
    }

    #[test]
    fn keys_do_nothing_while_typing_behind_a_dialog_with_alt_or_on_repeat() {
        let mut p: Pending = None;
        let ctx = Ctx { rows: Rows::Purchases, ..project() };
        for k in ["g", "n", "?", "/", "e", "p"] {
            assert_eq!(resolve(&Key { typing: true, ..key(k) }, &ctx, &mut p, 0.0), None, "{k} while typing");
            assert_eq!(resolve(&Key { dialog: true, ..key(k) }, &ctx, &mut p, 0.0), None, "{k} behind a dialog");
            assert_eq!(resolve(&Key { alt: true, ..key(k) }, &ctx, &mut p, 0.0), None, "{k} with Alt");
        }
        assert_eq!(p, None, "typing never starts a chord");
        assert_eq!(resolve(&Key { repeat: true, ..key("p") }, &ctx, &mut p, 0.0), None, "held keys don't repeat actions");
        assert_eq!(resolve(&key("p"), &ctx, &mut p, 0.0), Some(Cmd::Row(Row::Advance)));
        assert_eq!(resolve(&key("?"), &ctx, &mut p, 0.0), Some(Cmd::Help));
        assert_eq!(resolve(&key("/"), &ctx, &mut p, 0.0), Some(Cmd::FocusSearch));
        assert_eq!(resolve(&Key { command: true, ..key("/") }, &ctx, &mut p, 0.0), Some(Cmd::Help));
        assert_eq!(resolve(&Key { command: true, ..key("e") }, &ctx, &mut p, 0.0), Some(Cmd::EncodePage));
        assert_eq!(resolve(&Key { command: true, ..key("e") }, &Ctx { edit: false, ..ctx }, &mut p, 0.0), None, "editors only");
    }

    #[test]
    fn row_keys_follow_the_table_the_role_and_a_focused_control() {
        let mut p: Pending = None;
        let pur = Ctx { rows: Rows::Purchases, approve: false, ..project() };
        assert_eq!(resolve(&Key { shift: true, ..key("ArrowDown") }, &pur, &mut p, 0.0), Some(Cmd::Row(Row::ExtendDown)));
        let boq = Ctx { rows: Rows::Boq, ..pur };
        assert_eq!(resolve(&Key { shift: true, ..key("ArrowDown") }, &boq, &mut p, 0.0), None, "only Purchases extends");
        assert_eq!(resolve(&key(" "), &boq, &mut p, 0.0), None, "BOQ has no checkbox");
        assert_eq!(resolve(&key(" "), &Ctx { rows: Rows::Ledger, ..pur }, &mut p, 0.0), Some(Cmd::Row(Row::Toggle)));
        assert_eq!(resolve(&Key { control: true, ..key(" ") }, &pur, &mut p, 0.0), None, "Space on a button presses it");
        assert_eq!(resolve(&Key { control: true, ..key("Enter") }, &pur, &mut p, 0.0), None);
        assert_eq!(resolve(&key("Enter"), &pur, &mut p, 0.0), Some(Cmd::Row(Row::Edit)));
        assert_eq!(resolve(&key("Delete"), &pur, &mut p, 0.0), None, "editors can't delete");
        assert_eq!(resolve(&key("Delete"), &Ctx { approve: true, ..pur }, &mut p, 0.0), Some(Cmd::Row(Row::Delete)));
        assert_eq!(resolve(&Key { command: true, ..key("a") }, &pur, &mut p, 0.0), Some(Cmd::Row(Row::SelectAll)));
        assert_eq!(resolve(&Key { command: true, ..key("a") }, &boq, &mut p, 0.0), None, "Select all is Purchases only");
        assert_eq!(resolve(&Key { command: true, ..key("d") }, &boq, &mut p, 0.0), Some(Cmd::Row(Row::Duplicate)));
        assert_eq!(resolve(&key("p"), &boq, &mut p, 0.0), None, "no stages in BOQ");
        assert_eq!(resolve(&key("ArrowDown"), &project(), &mut p, 0.0), None, "no row table on screen");
    }

    #[test]
    fn the_highlight_stops_at_the_ends_and_the_first_move_picks_an_end() {
        use Row::*;
        assert_eq!(row_move(0, None, Down), None, "no rows");
        assert_eq!(row_move(5, None, Down), Some(0));
        assert_eq!(row_move(5, None, Up), Some(4));
        assert_eq!(row_move(5, Some(4), Down), Some(4), "stops at the end");
        assert_eq!(row_move(5, Some(0), Up), Some(0), "stops at the start");
        assert_eq!(row_move(5, Some(2), Home), Some(0));
        assert_eq!(row_move(5, Some(2), End), Some(4));
        assert_eq!(row_move(30, Some(3), PageDown), Some(13));
        assert_eq!(row_move(30, Some(25), PageDown), Some(29));
        assert_eq!(row_move(30, Some(3), PageUp), Some(0));
        assert_eq!(row_move(3, Some(9), Down), Some(2), "a stale place is clamped");
        assert_eq!(row_move(5, Some(1), ExtendDown), Some(2));
    }

    #[test]
    fn escape_closes_one_layer_in_the_documented_order() {
        let all = Layers { inline_edit: true, confirm: true, gallery: true, help: true, modal: true, selection: true, field: true };
        assert_eq!(esc_target(&all), Some(Esc::InlineEdit));
        let order = [Esc::InlineEdit, Esc::Confirm, Esc::Gallery, Esc::Help, Esc::Modal, Esc::Selection, Esc::Blur];
        let mut l = all;
        for want in order {
            assert_eq!(esc_target(&l), Some(want));
            match want {
                Esc::InlineEdit => l.inline_edit = false,
                Esc::Confirm => l.confirm = false,
                Esc::Gallery => l.gallery = false,
                Esc::Help => l.help = false,
                Esc::Modal => l.modal = false,
                Esc::Selection => l.selection = false,
                Esc::Blur => l.field = false,
            }
        }
        assert_eq!(esc_target(&l), None, "nothing open, nothing to do");
    }

    fn quick(financial: bool, edit: bool, project: bool, backup: bool) -> Vec<&'static str> {
        quick_actions(&QuickCtx { financial, edit, project, backup }).into_iter().map(|a| a.1).collect()
    }

    #[test]
    fn the_action_list_follows_permission_and_context() {
        assert!(quick(false, false, false, false).is_empty(), "no Financial access, no actions");
        assert_eq!(quick(false, false, false, true), vec!["Backup and restore"], "only Settings for a backup-only person");
        let list = quick(true, true, false, false);
        assert!(!list.contains(&"New income") && !list.contains(&"New purchase"), "new records only on a project page");
        assert!(list.contains(&"Encode receipts") && list.contains(&"Import a backup") && list.contains(&"Keyboard shortcuts") && list.contains(&"Show the first-visit help again"));
        let on_project = quick(true, true, true, false);
        assert!(on_project.contains(&"New income") && on_project.contains(&"New BOQ item") && on_project.contains(&"Go to Purchases table"));
        let viewer = quick(true, false, true, false);
        assert!(!viewer.contains(&"New income") && !viewer.contains(&"Encode receipts") && !viewer.contains(&"Import a backup"));
        assert!(viewer.contains(&"Review queue") && viewer.contains(&"Audit trail"));
    }
}

//! The Financial key listener, the command bus the tabs read, and the shortcut help (Phase 16D; D-92).
//!
//! One listener, mounted with the section links, so the keys exist only on Financial pages. The page script only
//! reports a key (and keeps the browser's own action off the keys we claim); `shortcuts::resolve` decides, and the
//! result goes out as a `Cmd` on `CMD`, which the page or tab it is for takes (`use_cmd`).

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use serde::Deserialize;
use uuid::Uuid;

use crate::components::ui::Modal;
use crate::shortcuts::{self, Cmd, Ctx, Esc, Layers, Pending, Row, Rows, Scope};
use crate::state::use_app;
use crate::Route;
use shared::Permission;

/// The command waiting for the page or tab it is for. It expires after a second if nobody takes it.
pub(crate) static CMD: GlobalSignal<Option<Cmd>> = Signal::global(|| None);
/// The shortcut help is open.
pub(crate) static HELP: GlobalSignal<bool> = Signal::global(|| false);
/// The project page that is open (its tabs and the "new ..." chords need one).
pub(crate) static PROJECT: GlobalSignal<Option<Uuid>> = Signal::global(|| None);
/// Which row table is on screen: the row keys, and the page script's idea of what it may claim.
pub(crate) static ROWS: GlobalSignal<Rows> = Signal::global(Rows::default);
/// The highlighted row of the open table (the keys move it; quick search sets it).
pub(crate) static HOT: GlobalSignal<Option<Uuid>> = Signal::global(|| None);

/// Where quick search sends a person: a project, one of its tabs, and a row or a supplier to show.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Focus {
    pub project: Uuid,
    pub tab: &'static str,
    pub row: Option<Uuid>,
    pub supplier: Option<String>,
}

pub(crate) static FOCUS: GlobalSignal<Option<Focus>> = Signal::global(|| None);

/// Puts a command on the bus; it lapses after a second if no page takes it.
pub(crate) fn send(cmd: Cmd) {
    *CMD.write() = Some(cmd);
    spawn(async move {
        TimeoutFuture::new(1000).await;
        if *CMD.peek() == Some(cmd) {
            *CMD.write() = None;
        }
    });
}

/// Runs `run` for each command `mine` accepts, taking it off the bus.
pub(crate) fn use_cmd(mine: fn(&Cmd) -> bool, mut run: impl FnMut(Cmd) + 'static) {
    use_effect(move || {
        let Some(c) = *CMD.read() else { return };
        if mine(&c) {
            CMD.write().take();
            run(c);
        }
    });
}

/// Declares the row table on screen for as long as the caller is mounted.
pub(crate) fn use_rows(rows: Rows) {
    use_hook(move || *ROWS.write() = rows);
    use_drop(move || {
        if *ROWS.peek() == rows {
            *ROWS.write() = Rows::None;
        }
    });
}

/// The highlighted row's id after a row key, given the rows as shown; also scrolls it into view.
pub(crate) fn move_hot(order: &[Uuid], row: Row) -> Option<Uuid> {
    let at = HOT.peek().and_then(|h| order.iter().position(|i| *i == h));
    let to = shortcuts::row_move(order.len(), at, row)?;
    let id = order[to];
    *HOT.write() = Some(id);
    scroll_to(id);
    Some(id)
}

pub(crate) fn scroll_to(id: Uuid) {
    let _ = document::eval(&format!("setTimeout(() => document.querySelector('[data-id=\"{id}\"]')?.scrollIntoView({{ block: 'nearest' }}), 0)"));
}

#[derive(Deserialize)]
#[serde(tag = "t")]
enum Msg {
    #[serde(rename = "key")]
    Key { key: String, command: bool, shift: bool, alt: bool, repeat: bool, typing: bool, control: bool, dialog: bool, at: f64 },
    #[serde(rename = "esc")]
    Esc { inline_edit: bool, confirm: bool, gallery: bool, help: bool, modal: bool, selection: bool, field: bool },
}

/// The page script. `window.__finScope` (purchases, boq, ledger or empty) and `window.__finSel` are set by the page.
/// Ctrl+S and Enter work on the topmost dialog here (never a delete or discard question), Escape leaves dialogs to
/// themselves unless focus is outside them. The leave prompt is the one rule: a changed form or a queue of pictures.
const KEYS_ON: &str = r#"window.__finNavOff?.();
const MODS = ['Shift', 'Control', 'Alt', 'Meta'];
const NAMED = ['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown', 'Enter', 'Delete'];
const NOT_TEXT = ['checkbox', 'radio', 'button', 'submit', 'file', 'range', 'color', 'image', 'reset'];
let timer = 0;
const clearChord = () => { clearTimeout(timer); delete document.body.dataset.finChord; };
const primary = d => d.querySelector('[data-fin-confirm]') ? null : [...d.querySelectorAll('button.btn-primary')].filter(b => !b.disabled && b.offsetParent !== null).pop();
const h = e => {
  if (MODS.includes(e.key) || e.isComposing) return;
  const t = e.target;
  const closest = s => (t && t.closest ? t.closest(s) : null);
  if (closest('[role=menu]')) return;
  const typing = !!(t && t.isContentEditable) || !!closest('input, textarea, select');
  const control = !!closest('button, a[href], summary, [role=button], [role=menuitem], [role=tab]');
  const dialogs = [...document.querySelectorAll('[role=dialog]')];
  const command = e.ctrlKey || e.metaKey;
  const k = e.key, l = k.toLowerCase();
  clearChord();
  if (k === 'Escape') {
    if (closest('[role=dialog], [data-fin-cell]')) return;
    const layers = {
      t: 'esc',
      inline_edit: !!document.querySelector('[data-fin-cell]'),
      confirm: !!document.querySelector('[role=dialog] [data-fin-confirm]'),
      gallery: !!document.querySelector('[role=dialog] [data-fin-gallery]'),
      help: !!document.querySelector('[role=dialog] [data-fin-help]'),
      modal: dialogs.length > 0,
      selection: !!window.__finSel,
      field: typing,
    };
    if (Object.values(layers).some(v => v === true)) dioxus.send(layers);
    return;
  }
  if (dialogs.length) {
    const d = dialogs[dialogs.length - 1];
    if (command && l === 's' && !e.shiftKey && !e.altKey) { e.preventDefault(); primary(d)?.click(); }
    else if (k === 'Enter' && !command && !e.shiftKey && !e.altKey && !e.repeat && t && t.tagName === 'INPUT' && !NOT_TEXT.includes(t.type) && d.contains(t)) {
      const b = primary(d);
      if (b) { e.preventDefault(); b.click(); }
    }
    return;
  }
  if (typing) return;
  const scope = window.__finScope || '';
  let claim = false;
  if (command) {
    claim = l === 'e' || l === '/' || (l === 'a' && scope === 'purchases') || (l === 'd' && (scope === 'purchases' || scope === 'boq'));
  } else if (!e.altKey) {
    if ((l === 'g' || l === 'n') && !e.shiftKey && !e.repeat) { document.body.dataset.finChord = '1'; timer = setTimeout(clearChord, 1000); }
    if (k === '/' || k === '?' || k === '\\') claim = true;
    // Moving the highlight takes focus off a clicked button, so the next Space or Enter is the row's.
    if (scope && ['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].includes(k)) { claim = true; if (control) document.activeElement?.blur(); }
    if (scope && (k === ' ' || k === 'Enter') && !control) claim = true;
  }
  if (!(k.length === 1 || NAMED.includes(k))) return;
  if (claim) e.preventDefault();
  dioxus.send({ t: 'key', key: k, command, shift: e.shiftKey, alt: e.altKey, repeat: e.repeat, typing, control, dialog: false, at: e.timeStamp });
};
const unload = e => { if (!window.__finEncDirty && !window.__finFormDirty) return; e.preventDefault(); e.returnValue = ''; };
document.addEventListener('keydown', h);
window.addEventListener('beforeunload', unload);
window.__finNavOff = () => { clearChord(); document.removeEventListener('keydown', h); window.removeEventListener('beforeunload', unload); };"#;

/// What Escape does for a layer outside any dialog's own handling: click the right dialog's Close, or tell the table.
fn close_layer(which: &str) {
    let find = match which {
        "confirm" => "[...document.querySelectorAll('[role=dialog]')].reverse().find(d => d.querySelector('[data-fin-confirm]'))",
        "gallery" => "[...document.querySelectorAll('[role=dialog]')].reverse().find(d => d.querySelector('[data-fin-gallery]'))",
        "help" => "[...document.querySelectorAll('[role=dialog]')].reverse().find(d => d.querySelector('[data-fin-help]'))",
        _ => "[...document.querySelectorAll('[role=dialog]')].pop()",
    };
    let _ = document::eval(&format!("{find}?.querySelector('button[aria-label=Close]')?.click()"));
}

/// Mounted by `FinNav`: the listener and the help it opens.
#[component]
pub(crate) fn FinKeys() -> Element {
    let app = use_app();
    let nav = use_navigator();
    super::financial_onboarding::use_tip();
    use_future(move || async move {
        let mut ev = document::eval(KEYS_ON);
        let mut pending: Pending = None;
        while let Ok(msg) = ev.recv::<Msg>().await {
            match msg {
                Msg::Key { key, command, shift, alt, repeat, typing, control, dialog, at } => {
                    let ctx = Ctx { project: PROJECT.peek().is_some(), rows: *ROWS.peek(), edit: app.can(Permission::EditFinancial), approve: app.can(Permission::ApproveFinancial) };
                    let k = shortcuts::Key { key, command, shift, alt, repeat, typing, control, dialog };
                    let Some(cmd) = shortcuts::resolve(&k, &ctx, &mut pending, at) else { continue };
                    match cmd {
                        Cmd::Help => *HELP.write() = true,
                        Cmd::FocusSearch => {
                            let _ = document::eval("const el = [...document.querySelectorAll('[data-fin-search]')].find(e => e.offsetParent !== null); if (el) { el.focus(); el.select?.(); }");
                        }
                        Cmd::FoldSidebar => {
                            let _ = document::eval("document.querySelector('[data-testid=sidebar-toggle]')?.click()");
                        }
                        Cmd::EncodePage => {
                            let project = (*PROJECT.peek()).map(|p| p.to_string()).unwrap_or_default();
                            nav.push(Route::FinancialEncode { project });
                        }
                        Cmd::NewProject => {
                            send(cmd);
                            nav.push(Route::Financial {});
                        }
                        other => send(other),
                    }
                }
                Msg::Esc { inline_edit, confirm, gallery, help, modal, selection, field } => {
                    match shortcuts::esc_target(&Layers { inline_edit, confirm, gallery, help, modal, selection, field }) {
                        Some(Esc::InlineEdit) => send(Cmd::Row(Row::CancelCell)),
                        Some(Esc::Confirm) => close_layer("confirm"),
                        Some(Esc::Gallery) => close_layer("gallery"),
                        Some(Esc::Help) => close_layer("help"),
                        Some(Esc::Modal) => close_layer("modal"),
                        Some(Esc::Selection) => send(Cmd::Row(Row::ClearSelection)),
                        Some(Esc::Blur) => {
                            let _ = document::eval("document.activeElement?.blur?.()");
                        }
                        None => {}
                    }
                }
            }
        }
    });
    // The page script claims keys by what is on screen.
    use_effect(move || {
        let scope = match ROWS() {
            Rows::Purchases => "purchases",
            Rows::Boq => "boq",
            Rows::Ledger => "ledger",
            Rows::None => "",
        };
        let _ = document::eval(&format!("window.__finScope = '{scope}'"));
    });
    use_drop(|| {
        let _ = document::eval("window.__finNavOff?.(); window.__finScope = ''");
    });
    rsx! {
        if HELP() {
            HelpModal {}
        }
    }
}

/// Every key, grouped by where it works (BMP-383-13).
#[component]
fn HelpModal() -> Element {
    rsx! {
        Modal { title: "Keyboard shortcuts", wide: true, on_close: move |_| *HELP.write() = false,
            div { class: "space-y-5", "data-testid": "fin-keys-help", "data-fin-help": "1",
                for scope in Scope::ALL {
                    section { key: "{scope.id()}", "data-testid": "fin-keys-scope", "data-scope": "{scope.id()}",
                        h3 { class: "eyebrow mb-1", "{scope.label()}" }
                        dl { class: "divide-y divide-line border-y border-line text-sm",
                            for k in shortcuts::of(scope) {
                                div { key: "{k.keys}{k.action}", class: "flex flex-wrap items-baseline gap-x-4 gap-y-1 py-1.5", "data-testid": "fin-keys-row",
                                    dt { class: "w-56 shrink-0", kbd { class: "text-xs border border-line rounded px-1.5 py-0.5", "{k.keys}" } }
                                    dd { class: "text-muted flex-1 min-w-0", "{k.action}" }
                                }
                            }
                        }
                    }
                }
                p { class: "hint", "Typing in a box never triggers a key. Ctrl+P, Ctrl+F and Ctrl+1 to 5 stay the browser's." }
            }
        }
    }
}

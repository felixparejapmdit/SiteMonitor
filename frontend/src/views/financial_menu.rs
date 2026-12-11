//! Row menus (Phase 16D; BMP-430-01..08, 383-27/29/32, 189-09, 928-H09, 1054-L04..L06).
//!
//! One page script watches the document for a right-click, a 450 ms long press on touch and a middle-click on anything
//! marked `data-menu="kind"` (with `data-id`). It only reports where; the tab that owns that kind answers with its items
//! (`use_menu`), and `MenuHost` draws them. Items are offered only when the person may do them.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use serde::Deserialize;

use crate::state::AppState;

/// A press that is held this long opens the menu on touch.
pub(crate) const LONG_PRESS_MS: u32 = 450;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub(crate) struct MenuReq {
    pub kind: String,
    pub id: String,
    pub x: f64,
    pub y: f64,
    /// A middle-click: the kind's quick action, not a menu.
    #[serde(default)]
    pub middle: bool,
}

#[derive(Clone)]
pub(crate) struct Item {
    pub label: String,
    pub danger: bool,
    pub run: Rc<RefCell<dyn FnMut()>>,
}

impl Item {
    pub fn new(label: impl Into<String>, run: impl FnMut() + 'static) -> Self {
        Item { label: label.into(), danger: false, run: Rc::new(RefCell::new(run)) }
    }

    pub fn danger(label: impl Into<String>, run: impl FnMut() + 'static) -> Self {
        Item { danger: true, ..Item::new(label, run) }
    }
}

struct Open {
    x: f64,
    y: f64,
    items: Vec<Item>,
}

static REQ: GlobalSignal<Option<MenuReq>> = Signal::global(|| None);
static OPEN: GlobalSignal<Option<Open>> = Signal::global(|| None);

/// Shows a menu where the pointer was; nothing when no item is permitted.
pub(crate) fn open_menu(req: &MenuReq, items: Vec<Item>) {
    *OPEN.write() = (!items.is_empty()).then(|| Open { x: req.x, y: req.y, items });
}

/// Runs `answer` for each request of `kind`.
pub(crate) fn use_menu(kind: &'static str, mut answer: impl FnMut(MenuReq) + 'static) {
    use_effect(move || {
        let Some(r) = REQ.read().clone() else { return };
        if r.kind == kind {
            REQ.write().take();
            answer(r);
        }
    });
}

/// The item the arrow lands on: the first Up from nothing is the last item, the first Down the first; the ends wrap.
pub(crate) fn menu_step(cur: Option<usize>, len: usize, up: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (cur, up) {
        (None, true) => len - 1,
        (None, false) => 0,
        (Some(0), true) => len - 1,
        (Some(i), true) => i - 1,
        (Some(i), false) => (i + 1) % len,
    })
}

/// Where the menu's corner goes so it stays on screen: it flips to the other side of the pointer at the right and
/// bottom edges and never goes past the left or top.
pub(crate) fn place(x: f64, y: f64, w: f64, h: f64, screen_w: f64, screen_h: f64) -> (f64, f64) {
    let left = if x + w + 8.0 > screen_w { x - w } else { x };
    let top = if y + h + 8.0 > screen_h { y - h } else { y };
    (left.max(8.0), top.max(8.0))
}

/// Copies text and says so only when the clipboard took it (BMP-1054-L04).
pub(crate) fn copy(app: AppState, text: String) {
    spawn(async move {
        let quoted = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
        let mut done = document::eval(&format!("(async () => {{ try {{ await navigator.clipboard.writeText({quoted}); dioxus.send(true); }} catch (_) {{ dioxus.send(false); }} }})()"));
        match done.recv::<bool>().await {
            Ok(true) => app.success("Copied"),
            _ => app.error("Couldn't copy to the clipboard"),
        }
    });
}

/// Right-click, long press and middle-click on `[data-menu]`. A long press that moves is a scroll, and the click that
/// ends one is swallowed.
const MENU_ON: &str = r#"window.__finMenuOff?.();
let timer = 0, start = null, fired = 0, pressed = null;
const find = e => (e.target && e.target.closest ? e.target.closest('[data-menu]') : null);
const free = e => !(e.target && e.target.closest && e.target.closest('input, textarea, select, [role=menu]'));
const report = (el, x, y, middle) => dioxus.send({ kind: el.dataset.menu, id: el.dataset.id || el.dataset.col || '', x, y, middle: !!middle });
const cancel = () => { clearTimeout(timer); if (pressed) delete pressed.dataset.pressing; pressed = null; start = null; };
const ctx = e => { const el = find(e); if (!el || !free(e) || Date.now() - fired < 1200) { if (el && free(e)) e.preventDefault(); return; } e.preventDefault(); report(el, e.clientX, e.clientY); };
const down = e => {
  if (e.button === 1 && find(e) && free(e)) { e.preventDefault(); return; }
  if (e.pointerType !== 'touch' || !free(e)) return;
  const el = find(e); if (!el) return;
  cancel(); start = [e.clientX, e.clientY]; pressed = el; el.dataset.pressing = '1';
  timer = setTimeout(() => { fired = Date.now(); navigator.vibrate?.(10); const [x, y] = start || [0, 0]; const t = pressed; cancel(); if (t) report(t, x, y); }, __MS__);
};
const move = e => { if (start && Math.hypot(e.clientX - start[0], e.clientY - start[1]) > 10) cancel(); };
const aux = e => { if (e.button !== 1) return; const el = find(e); if (!el || !free(e)) return; e.preventDefault(); report(el, e.clientX, e.clientY, true); };
const click = e => { if (Date.now() - fired < 600) { e.preventDefault(); e.stopPropagation(); } };
document.addEventListener('contextmenu', ctx);
document.addEventListener('pointerdown', down);
document.addEventListener('pointermove', move);
document.addEventListener('pointerup', cancel);
document.addEventListener('pointercancel', cancel);
document.addEventListener('auxclick', aux);
document.addEventListener('click', click, true);
window.__finMenuOff = () => { cancel(); document.removeEventListener('contextmenu', ctx); document.removeEventListener('pointerdown', down); document.removeEventListener('pointermove', move);
  document.removeEventListener('pointerup', cancel); document.removeEventListener('pointercancel', cancel); document.removeEventListener('auxclick', aux); document.removeEventListener('click', click, true); };"#;

/// Mounted once by `FinNav`: listens for the page script and draws the open menu.
#[component]
pub(crate) fn MenuHost() -> Element {
    use_future(move || async move {
        let mut ev = document::eval(&MENU_ON.replace("__MS__", &LONG_PRESS_MS.to_string()));
        while let Ok(r) = ev.recv::<MenuReq>().await {
            *OPEN.write() = None;
            *REQ.write() = Some(r);
            // Nobody owning the kind (a stale element) leaves nothing behind.
            spawn(async move {
                gloo_timers::future::TimeoutFuture::new(500).await;
                *REQ.write() = None;
            });
        }
    });
    use_drop(|| {
        let _ = document::eval("window.__finMenuOff?.()");
        *OPEN.write() = None;
    });
    let mut cur = use_signal(|| None::<usize>);
    let shown = OPEN.read();
    let Some(open) = shown.as_ref() else { return rsx! {} };
    let n = open.items.len();
    let (w, h) = (224.0, n as f64 * 36.0 + 8.0);
    let win = crate::util::window();
    let (sw, sh) = (win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1024.0), win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(768.0));
    let (left, top) = place(open.x, open.y, w, h, sw, sh);
    let items = open.items.clone();
    let chosen = items.clone();
    let choose: Rc<dyn Fn(usize)> = Rc::new(move |i: usize| {
        if let Some(it) = chosen.get(i) {
            let run = it.run.clone();
            *OPEN.write() = None;
            (run.borrow_mut())();
        }
    });
    let pick = choose.clone();
    rsx! {
        div { class: "fixed inset-0 z-[55]", "data-testid": "fin-menu-backdrop",
            onclick: move |_| *OPEN.write() = None,
            oncontextmenu: move |e| { e.prevent_default(); *OPEN.write() = None; },
            div {
                class: "fixed card shadow-pop py-1 w-56 outline-none",
                style: "left: {left}px; top: {top}px;",
                role: "menu",
                tabindex: "0",
                "data-testid": "fin-menu",
                onclick: move |e| e.stop_propagation(),
                onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                onkeydown: move |e: KeyboardEvent| match e.key() {
                    Key::ArrowDown => { e.prevent_default(); cur.set(menu_step(cur(), n, false)); }
                    Key::ArrowUp => { e.prevent_default(); cur.set(menu_step(cur(), n, true)); }
                    Key::Enter => { e.prevent_default(); if let Some(i) = cur() { pick(i); } }
                    Key::Escape => { *OPEN.write() = None; }
                    _ => {}
                },
                for (i, it) in items.into_iter().enumerate() {
                    {
                    let on = choose.clone();
                    let look = format!("{} {}", if cur() == Some(i) { "bg-hover" } else { "hover:bg-hover" }, if it.danger { "text-tag-red-text" } else { "text-ink" });
                    rsx! { button {
                        key: "{i}",
                        role: "menuitem",
                        "data-testid": "fin-menu-item",
                        "data-active": "{cur() == Some(i)}",
                        class: "w-full text-left px-3 h-9 text-sm {look}",
                        onmouseenter: move |_| cur.set(Some(i)),
                        onclick: move |_| on(i),
                        "{it.label}"
                    } }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_up_lands_on_the_last_item_and_the_first_down_on_the_first() {
        assert_eq!(menu_step(None, 5, true), Some(4));
        assert_eq!(menu_step(None, 5, false), Some(0));
        assert_eq!(menu_step(Some(0), 5, true), Some(4), "wraps");
        assert_eq!(menu_step(Some(4), 5, false), Some(0), "wraps");
        assert_eq!(menu_step(Some(2), 5, true), Some(1));
        assert_eq!(menu_step(None, 0, true), None);
    }

    #[test]
    fn the_menu_stays_on_screen_at_the_edges() {
        assert_eq!(place(100.0, 100.0, 224.0, 200.0, 1000.0, 800.0), (100.0, 100.0));
        assert_eq!(place(900.0, 100.0, 224.0, 200.0, 1000.0, 800.0), (676.0, 100.0), "flips left at the right edge");
        assert_eq!(place(100.0, 700.0, 224.0, 200.0, 1000.0, 800.0), (100.0, 500.0), "flips up at the bottom");
        assert_eq!(place(5.0, 5.0, 224.0, 200.0, 1000.0, 800.0), (8.0, 8.0));
        assert_eq!(place(100.0, 100.0, 224.0, 900.0, 1000.0, 800.0).1, 8.0, "taller than the screen starts at the top");
    }
}

//! Dialogs keep focus (D-110): Tab and Shift+Tab stay inside the topmost dialog, and closing it returns focus to
//! whatever opened it (or the main area if that element is gone). Enter, Escape and backdrop clicks are untouched.

use dioxus::prelude::*;
use wasm_bindgen::prelude::*;

// The one place that says what can take focus.
#[wasm_bindgen(inline_js = r#"
const FOCUSABLE = 'a[href], button, input, select, textarea, [tabindex]';
function focusable(d) {
  return [...d.querySelectorAll(FOCUSABLE)].filter((e) =>
    !e.disabled && e.type !== 'hidden' && e.getAttribute('tabindex') !== '-1' && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden');
}
export function dialog_remember() {
  const a = document.activeElement;
  return a && a !== document.body ? a : null;
}
export function dialog_restore(el) {
  if (el && el.isConnected) { el.focus(); return; }
  const m = document.querySelector('main');
  if (m) { if (!m.hasAttribute('tabindex')) m.setAttribute('tabindex', '-1'); m.focus(); }
}
// True when it moved focus itself (the caller then cancels the browser's Tab).
export function dialog_trap(shift) {
  const all = document.querySelectorAll('[role=dialog]');
  const d = all[all.length - 1];
  if (!d) return false;
  const f = focusable(d);
  if (f.length === 0) { d.focus(); return true; }
  const i = f.indexOf(document.activeElement);
  if (shift && i <= 0) { f[f.length - 1].focus(); return true; }
  if (!shift && (i === -1 || i === f.length - 1)) { f[0].focus(); return true; }
  return false;
}
"#)]
extern "C" {
    fn dialog_remember() -> JsValue;
    fn dialog_restore(el: &JsValue);
    fn dialog_trap(shift: bool) -> bool;
}

/// The skip link: focus the page's main area (no hash change, so the router never sees it).
pub fn focus_main() {
    dialog_restore(&JsValue::NULL);
}

/// Call once at the top of a dialog component: remembers the focused element now, restores it when the dialog unmounts.
pub fn use_dialog_focus() {
    let opener = use_hook(dialog_remember);
    use_drop(move || dialog_restore(&opener));
}

/// Call from the dialog's `onkeydown`: keeps Tab and Shift+Tab inside the topmost dialog.
pub fn trap_tab(e: &KeyboardEvent) {
    if e.key() == Key::Tab && dialog_trap(e.modifiers().shift()) {
        e.prevent_default();
    }
}

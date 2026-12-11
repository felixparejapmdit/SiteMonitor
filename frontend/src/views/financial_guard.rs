//! Unsaved changes in Financial forms (Phase 16D; BMP-928-H15, 056-02).
//!
//! A form takes a snapshot of its values when it opens (`use_snapshot`) and compares it with what it holds now. Closing a
//! changed form (Esc, the backdrop, the cross, Cancel) asks "Discard changes?" with Keep editing as the default; an
//! unchanged form closes at once. While any form holds changes the page script's one leave prompt is armed
//! (`window.__finFormDirty`, read by `financial_keys`); a saved form closes through its own `on_close` and never asks.

use std::collections::HashSet;

use dioxus::prelude::*;

use crate::components::ui::Modal;

static DIRTY: GlobalSignal<HashSet<u64>> = Signal::global(HashSet::new);
static NEXT: GlobalSignal<u64> = Signal::global(|| 0);

/// The values a form opened with, and whether they differ from `now`.
pub(crate) fn use_snapshot<T: PartialEq + Clone + 'static>(now: T) -> bool {
    let first = use_hook({
        let now = now.clone();
        move || now
    });
    first != now
}

fn arm() {
    let any = !DIRTY.peek().is_empty();
    let _ = document::eval(&format!("window.__finFormDirty = {any}"));
}

#[derive(Clone, Copy)]
pub(crate) struct Guard {
    /// What Esc, the backdrop, the cross and Cancel call.
    pub request: Callback<()>,
    asking: Signal<bool>,
    close: EventHandler<()>,
}

impl Guard {
    /// The "Discard changes?" question while it is asked; put it beside the form's `Modal`.
    pub fn dialog(self) -> Element {
        let mut asking = self.asking;
        if !asking() {
            return rsx! {};
        }
        let close = self.close;
        rsx! { DiscardDialog { keep: move |_| asking.set(false), discard: move |_| close.call(()) } }
    }
}

/// `dirty` is whether the form holds changes now; `on_close` closes it for good.
pub(crate) fn use_guard(dirty: bool, on_close: EventHandler<()>) -> Guard {
    let id = use_hook(|| {
        *NEXT.write() += 1;
        *NEXT.peek()
    });
    use_effect(use_reactive!(|dirty| {
        if dirty {
            DIRTY.write().insert(id);
        } else {
            DIRTY.write().remove(&id);
        }
        arm();
    }));
    use_drop(move || {
        DIRTY.write().remove(&id);
        arm();
    });
    let mut asking = use_signal(|| false);
    let request = use_callback(move |_: ()| {
        if dirty {
            asking.set(true);
        } else {
            on_close.call(());
        }
    });
    Guard { request, asking, close: on_close }
}

#[component]
fn DiscardDialog(keep: EventHandler<()>, discard: EventHandler<()>) -> Element {
    rsx! {
        Modal { title: "Discard changes?", on_close: move |_| keep.call(()),
            div { class: "space-y-4", "data-testid": "fin-discard", "data-fin-confirm": "1",
                p { class: "text-sm", "What you changed in this form isn't saved yet." }
                div { class: "flex flex-wrap justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "fin-discard-yes", onclick: move |_| discard.call(()), "Discard" }
                    button {
                        class: "btn-primary",
                        "data-testid": "fin-discard-keep",
                        onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                        onclick: move |_| keep.call(()),
                        "Keep editing"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_snapshot_differs_only_when_a_value_differs() {
        let opened = ("Cement".to_string(), String::new(), vec![1, 2]);
        assert!(!(opened != opened.clone()), "unchanged after open");
        let mut edited = opened.clone();
        edited.1 = "Holcim".into();
        assert!(opened != edited, "changed after an edit");
        edited.1.clear();
        assert!(!(opened != edited), "typing it back is no change");
    }
}

//! Receipt pictures on Financial purchases and incomes, and the gallery that shows them (Phase 16B; D-85;
//! BMP-265-11, 295-01/02/04, 1024-M13/M15/M16). Pictures are shrunk in the browser, then sent to the server, which
//! re-checks them. On a record that exists each picture is attached at once; on a new record pictures wait in the
//! form and go up right after the create. A picture the server refuses stays in the form with the server's words.

use dioxus::prelude::*;
use shared::financial::{AttachRequest, AttachmentRow};
use uuid::Uuid;
use wasm_bindgen::JsCast;

use super::financial::DeleteDialog;
use super::financial_menu::{open_menu, use_menu, Item};
use crate::api;
use crate::components::ui::{Icon, Modal};
use crate::services::media_canvas;

/// The pictures a page card or row asks to see: the page renders one gallery over itself.
pub(crate) static VIEWING: GlobalSignal<Option<Vec<AttachmentRow>>> = Signal::global(|| None);

/// A picture on its way to a record: shrunk, and either waiting for the record to exist or refused once.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Waiting {
    key: u32,
    name: String,
    data_url: String,
    /// The server's words, once it has refused this picture.
    error: Option<String>,
    /// The refusal was "already on another record" (409): the person may attach it anyway.
    duplicate: bool,
}

/// One form's receipt state. `owner` is `None` until a new record has been created.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Receipts {
    /// `purchase` or `income`.
    kind: &'static str,
    pub owner: Signal<Option<Uuid>>,
    pub files: Signal<Vec<AttachmentRow>>,
    waiting: Signal<Vec<Waiting>>,
    problem: Signal<Option<String>>,
    next: Signal<u32>,
    /// The picture open in the gallery, and the one being removed: shown by `ReceiptsOverlays`, beside the form's dialog.
    viewing: Signal<Option<usize>>,
    removing: Signal<Option<AttachmentRow>>,
}

pub(crate) fn use_receipts(kind: &'static str, owner: Option<Uuid>, files: Vec<AttachmentRow>) -> Receipts {
    Receipts {
        kind,
        owner: use_signal(|| owner),
        files: use_signal(|| files),
        waiting: use_signal(Vec::new),
        problem: use_signal(|| None),
        next: use_signal(|| 0),
        viewing: use_signal(|| None),
        removing: use_signal(|| None),
    }
}

impl Receipts {
    /// Pictures chosen but not yet attached: the form holds unsaved changes while there are any.
    pub(crate) fn has_waiting(&self) -> bool {
        !self.waiting.read().is_empty()
    }

    fn path(&self, owner: Uuid) -> String {
        format!("/financial/{}s/{owner}/attachments", self.kind)
    }

    /// True while a picture the server refused is still in the form (the modal then stays open).
    pub fn has_refused(&self) -> bool {
        self.waiting.read().iter().any(|w| w.error.is_some())
    }

    /// Shrinks the pictures; on an existing record they are attached at once.
    async fn add(mut self, files: Vec<web_sys::File>) {
        self.problem.set(None);
        for f in files {
            match media_canvas::shrink_image(&f).await {
                Ok(data_url) => {
                    let key = *self.next.peek() + 1;
                    self.next.set(key);
                    self.waiting.write().push(Waiting { key, name: f.name(), data_url, error: None, duplicate: false });
                }
                Err(e) => self.problem.set(Some(format!("{}: {e}", f.name()))),
            }
        }
        self.flush().await;
    }

    /// Attaches every waiting picture the server hasn't refused yet; a no-op while the record doesn't exist.
    pub async fn flush(self) {
        let Some(owner) = *self.owner.peek() else { return };
        let todo: Vec<u32> = self.waiting.peek().iter().filter(|w| w.error.is_none()).map(|w| w.key).collect();
        for key in todo {
            self.send(owner, key, false).await;
        }
    }

    async fn send(mut self, owner: Uuid, key: u32, duplicate_ok: bool) {
        let Some(w) = self.waiting.peek().iter().find(|w| w.key == key).cloned() else { return };
        let body = AttachRequest { data_url: w.data_url, duplicate_ok };
        match api::post::<AttachRequest, AttachmentRow>(&self.path(owner), &body).await {
            Ok(row) => {
                self.waiting.write().retain(|x| x.key != key);
                self.files.write().push(row);
                // The live feed skips this tab's own writes, so the page behind the form is told.
                super::financial::refresh();
            }
            Err(e) => {
                let duplicate = matches!(e, api::ApiFail::Server(409, _));
                if let Some(x) = self.waiting.write().iter_mut().find(|x| x.key == key) {
                    x.error = Some(e.message());
                    x.duplicate = duplicate;
                }
            }
        }
    }
}

/// The pictures in the file input `id`, then the input is emptied so the same picture can be chosen again.
pub(crate) fn picked(id: &str) -> Vec<web_sys::File> {
    let Some(input) = crate::util::document().get_element_by_id(id).and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok()) else { return vec![] };
    let files = input.files().map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect()).unwrap_or_default();
    input.set_value("");
    files
}

/// The files the paste listener left in `window.__finPasted`.
pub(crate) fn pasted() -> Vec<web_sys::File> {
    let Ok(v) = js_sys::Reflect::get(&crate::util::window(), &"__finPasted".into()) else { return vec![] };
    let _ = js_sys::Reflect::set(&crate::util::window(), &"__finPasted".into(), &wasm_bindgen::JsValue::NULL);
    if !js_sys::Array::is_array(&v) {
        return vec![];
    }
    js_sys::Array::from(&v).iter().filter_map(|f| f.dyn_into::<web_sys::File>().ok()).collect()
}

/// Paste acts only while this form is the topmost dialog (M-15), takes pictures only, and never throws.
const PASTE_ON: &str = "window.__finPasteOff?.();
const h = e => {
  try {
    const dialogs = [...document.querySelectorAll('[role=dialog]')];
    const zone = document.getElementById('fin-rcp-zone');
    const top = dialogs[dialogs.length - 1];
    if (!zone || !top || !top.contains(zone)) return;
    const files = [...((e.clipboardData && e.clipboardData.files) || [])].filter(f => f.type && f.type.startsWith('image/'));
    if (!files.length) return;
    window.__finPasted = files;
    e.preventDefault();
    dioxus.send('paste');
  } catch (_) {}
};
document.addEventListener('paste', h);
window.__finPasteOff = () => document.removeEventListener('paste', h);";

/// The Receipts section of the purchase and income forms.
#[component]
pub(crate) fn ReceiptsSection(r: Receipts, edit: bool, approve: bool) -> Element {
    let (mut viewing, mut removing) = (r.viewing, r.removing);
    let mut over = use_signal(|| false);
    use_future(move || async move {
        if !edit {
            return;
        }
        let mut ev = document::eval(PASTE_ON);
        while ev.recv::<String>().await.is_ok() {
            spawn(r.add(pasted()));
        }
    });
    use_drop(|| {
        let _ = document::eval("window.__finPasteOff?.()");
    });
    let files = r.files.read().clone();
    let waiting = r.waiting.read().clone();
    let owner = *r.owner.read();
    rsx! {
        section { class: "space-y-2", "data-testid": "fin-rcp",
            h3 { class: "text-sm font-semibold", "Receipts ", span { class: "text-muted font-normal", "data-testid": "fin-rcp-count", "data-count": "{files.len()}", "({files.len()})" } }
            if files.is_empty() && waiting.is_empty() {
                p { class: "hint", "data-testid": "fin-rcp-none", "No receipts yet." }
            }
            if !files.is_empty() {
                ul { class: "flex flex-wrap gap-2", "data-testid": "fin-rcp-list",
                    for (i, f) in files.iter().cloned().enumerate() {
                        li { key: "{f.id}", class: "w-24 space-y-1", "data-testid": "fin-rcp-file", "data-id": "{f.id}", "data-origin": "{f.origin}",
                            button { r#type: "button", class: "block w-24 h-24 rounded-md border border-line overflow-hidden bg-hover", "data-testid": "fin-rcp-thumb", "aria-label": "Open {f.file_name}", onclick: move |_| viewing.set(Some(i)),
                                if f.stored {
                                    img { class: "w-full h-full object-cover", src: "/api/financial/attachments/{f.id}", alt: "{f.file_name}", loading: "lazy" }
                                } else {
                                    span { class: "flex w-full h-full items-center justify-center text-muted", Icon { name: "image", size: 20 } }
                                }
                            }
                            p { class: "hint truncate", title: "{f.file_name}", "{f.file_name}" }
                            if approve && f.origin != "import" {
                                button { r#type: "button", class: "btn-ghost text-xs", "data-testid": "fin-rcp-remove", onclick: {
                                    let f = f.clone();
                                    move |_| removing.set(Some(f.clone()))
                                }, "Remove" }
                            }
                        }
                    }
                }
            }
            if !waiting.is_empty() {
                ul { class: "space-y-2", "data-testid": "fin-rcp-waiting",
                    for w in waiting.iter().cloned() {
                        {
                            let key = w.key;
                            rsx! {
                                li { key: "{key}", class: "flex flex-wrap items-center gap-2 text-sm border border-line rounded-md p-2", "data-testid": "fin-rcp-wait", "data-refused": "{w.error.is_some()}",
                                    img { class: "w-12 h-12 rounded-md object-cover", src: "{w.data_url}", alt: "{w.name}" }
                                    div { class: "flex-1 min-w-0",
                                        p { class: "truncate", "{w.name}" }
                                        match w.error.clone() {
                                            Some(words) => rsx! { p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-rcp-error", "{words}" } },
                                            None if owner.is_none() => rsx! { p { class: "hint", "data-testid": "fin-rcp-queued", "Attached when the record is saved." } },
                                            None => rsx! { p { class: "hint", "Attaching\u{2026}" } },
                                        }
                                    }
                                    if let (Some(owner), true, true) = (owner, w.duplicate, w.error.is_some()) {
                                        button { r#type: "button", class: "btn-secondary text-xs", "data-testid": "fin-rcp-anyway", onclick: move |_| { spawn(r.send(owner, key, true)); }, "Attach anyway" }
                                    }
                                    button { r#type: "button", class: "btn-ghost text-xs", "data-testid": "fin-rcp-discard", onclick: move |_| r.waiting.write().retain(|x| x.key != key), "Discard" }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(p) = (r.problem)() {
                p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-rcp-problem", "{p}" }
            }
            if edit {
                div {
                    id: "fin-rcp-zone",
                    class: if over() { "rounded-md border-2 border-dashed border-ink bg-hover p-3 text-sm text-center" } else { "rounded-md border-2 border-dashed border-line p-3 text-sm text-center" },
                    "data-testid": "fin-rcp-zone",
                    ondragover: move |e: DragEvent| { e.prevent_default(); over.set(true); },
                    ondragleave: move |_| over.set(false),
                    ondrop: move |e: DragEvent| {
                        e.prevent_default();
                        over.set(false);
                        let dropped: Vec<web_sys::File> = e
                            .data()
                            .downcast::<web_sys::DragEvent>()
                            .and_then(|d| d.data_transfer())
                            .and_then(|t| t.files())
                            .map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect())
                            .unwrap_or_default();
                        spawn(r.add(dropped));
                    },
                    p { class: "text-muted", "Drop pictures here, paste them, or " }
                    label { class: "btn-secondary text-sm cursor-pointer inline-flex mt-2",
                        "Add pictures"
                        input { id: "fin-rcp-input", r#type: "file", class: "hidden", "data-testid": "fin-rcp-input", accept: "image/jpeg,image/png,image/webp", multiple: true, onchange: move |_| { spawn(r.add(picked("fin-rcp-input"))); } }
                    }
                }
            }
        }
    }
}

/// The gallery and the remove dialog of a form's receipts. They are dialogs of their own, so the form renders
/// them after its own `Modal` (Escape then closes only the one on top).
#[component]
pub(crate) fn ReceiptsOverlays(r: Receipts) -> Element {
    let (mut viewing, mut removing) = (r.viewing, r.removing);
    let files = r.files.read().clone();
    rsx! {
        if let Some(i) = viewing() {
            Gallery { files: files, start: i, on_close: move |_| viewing.set(None) }
        }
        if let Some(f) = removing() {
            DeleteDialog {
                title: format!("Remove \u{201c}{}\u{201d}?", f.file_name),
                path: format!("/financial/attachments/{}/delete", f.id),
                version: f.version,
                on_done: move |gone: bool| {
                    removing.set(None);
                    if gone {
                        r.files.write().retain(|x| x.id != f.id);
                        super::financial::refresh();
                    }
                },
            }
        }
    }
}

// ------------------------------------------------------------------ gallery

const ZOOM_MIN: f64 = 0.5;
const ZOOM_MAX: f64 = 4.0;
const ZOOM_STEP: f64 = 0.25;

/// One zoom step in or out, kept between 0.5x and 4x.
pub(crate) fn next_zoom(zoom: f64, up: bool) -> f64 {
    let z = if up { zoom + ZOOM_STEP } else { zoom - ZOOM_STEP };
    z.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// The picture `delta` places on, wrapping round at either end.
pub(crate) fn wrap_index(index: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        0
    } else {
        (index as i32 + delta).rem_euclid(len as i32) as usize
    }
}

/// The pictures of one record: previous and next, thumbnails, zoom, rotate (view only) and download.
#[component]
pub(crate) fn Gallery(files: Vec<AttachmentRow>, start: usize, on_close: EventHandler<()>) -> Element {
    let len = files.len();
    let mut index = use_signal(|| start.min(len.saturating_sub(1)));
    let mut zoom = use_signal(|| 1.0_f64);
    let mut turn = use_signal(|| 0_i32);
    // A different picture starts at 1x and upright (M-13).
    let mut go = move |delta: i32| {
        index.set(wrap_index(index(), len, delta));
        zoom.set(1.0);
        turn.set(0);
    };
    let Some(f) = files.get(index()).cloned() else { return rsx! {} };
    let (z, t) = (zoom(), turn());
    // Right-click or long press on the picture: reset the zoom, rotate, download, close.
    let stored = f.stored;
    use_menu("gallery", move |req| {
        let mut items = vec![];
        let (mut zm, mut tn) = (zoom, turn);
        items.push(Item::new("Reset zoom", move || zm.set(1.0)));
        items.push(Item::new("Rotate", move || tn.set((tn() + 90) % 360)));
        if stored {
            items.push(Item::new("Download", move || {
                let _ = document::eval("document.querySelector('[data-testid=fin-gal-download]')?.click()");
            }));
        }
        items.push(Item::new("Close", move || on_close.call(())));
        open_menu(&req, items);
    });
    rsx! {
        Modal { title: "Receipts", wide: true, on_close: move |_| on_close.call(()),
            div {
                class: "space-y-3 outline-none",
                tabindex: "0",
                "data-testid": "fin-gal",
                "data-fin-gallery": "1",
                onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                onkeydown: move |e: KeyboardEvent| match e.key() {
                    Key::ArrowLeft => go(-1),
                    Key::ArrowRight => go(1),
                    _ => {}
                },
                div { class: "flex flex-wrap items-center gap-2",
                    button { class: "btn-secondary text-sm", "data-testid": "fin-gal-prev", disabled: len < 2, onclick: move |_| go(-1), "Previous" }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-gal-next", disabled: len < 2, onclick: move |_| go(1), "Next" }
                    span { class: "text-sm text-muted", "data-testid": "fin-gal-count", "{index() + 1} of {len}" }
                    span { class: "flex-1" }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-gal-zoom-out", "aria-label": "Zoom out", onclick: move |_| zoom.set(next_zoom(zoom(), false)), "\u{2212}" }
                    span { class: "text-sm tabular-nums", "data-testid": "fin-gal-zoom", "{(z * 100.0).round()}%" }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-gal-zoom-in", "aria-label": "Zoom in", onclick: move |_| zoom.set(next_zoom(zoom(), true)), "+" }
                    button { class: "btn-secondary text-sm", "data-testid": "fin-gal-rotate", onclick: move |_| turn.set((turn() + 90) % 360), "Rotate" }
                    if f.stored {
                        a { class: "btn-secondary text-sm", "data-testid": "fin-gal-download", href: "/api/financial/attachments/{f.id}", download: "{f.file_name}", "Download" }
                    }
                }
                div {
                    class: "rounded-md border border-line bg-hover h-[60vh] overflow-auto flex items-center justify-center",
                    "data-testid": "fin-gal-stage",
                    "data-menu": "gallery",
                    onwheel: move |e: WheelEvent| {
                        // Ctrl+wheel zooms the picture instead of the page.
                        if e.modifiers().ctrl() {
                            e.prevent_default();
                            let up = e.delta().strip_units().y < 0.0;
                            zoom.set(next_zoom(zoom(), up));
                        }
                    },
                    if f.stored {
                        img {
                            key: "{f.id}",
                            class: "max-w-full max-h-full object-contain transition-transform",
                            style: "transform: scale({z}) rotate({t}deg)",
                            src: "/api/financial/attachments/{f.id}",
                            alt: "{f.file_name}",
                            "data-testid": "fin-gal-image",
                            "data-zoom": "{z}",
                            "data-rotate": "{t}",
                        }
                    } else {
                        p { class: "text-sm text-muted p-4", "data-testid": "fin-gal-missing", "This file wasn't in the backup." }
                    }
                }
                p { class: "text-sm truncate", "data-testid": "fin-gal-name", "{f.file_name}" }
                if len > 1 {
                    ul { class: "flex flex-wrap gap-2",
                        for (i, g) in files.iter().cloned().enumerate() {
                            li { key: "{g.id}",
                                button {
                                    r#type: "button",
                                    class: if i == index() { "block w-14 h-14 rounded-md border-2 border-ink overflow-hidden bg-hover" } else { "block w-14 h-14 rounded-md border border-line overflow-hidden bg-hover" },
                                    "data-testid": "fin-gal-thumb",
                                    "aria-label": "Show {g.file_name}",
                                    onclick: move |_| go(i as i32 - index() as i32),
                                    if g.stored {
                                        img { class: "w-full h-full object-cover", src: "/api/financial/attachments/{g.id}", alt: "" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "flex justify-end",
                    button { class: "btn-secondary", "data-testid": "fin-gal-close", onclick: move |_| on_close.call(()), "Close" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_moves_in_quarter_steps_between_half_and_four_times() {
        assert_eq!(next_zoom(1.0, true), 1.25);
        assert_eq!(next_zoom(1.0, false), 0.75);
        assert_eq!(next_zoom(0.5, false), 0.5, "not below 0.5x");
        assert_eq!(next_zoom(4.0, true), 4.0, "not above 4x");
        assert_eq!(next_zoom(3.9, true), 4.0);
    }

    #[test]
    fn previous_and_next_wrap_round_the_pictures() {
        assert_eq!(wrap_index(0, 3, -1), 2, "previous from the first goes to the last");
        assert_eq!(wrap_index(2, 3, 1), 0, "next from the last goes to the first");
        assert_eq!(wrap_index(1, 3, 1), 2);
        assert_eq!(wrap_index(0, 1, 1), 0, "one picture stays put");
        assert_eq!(wrap_index(0, 0, 1), 0, "no pictures does not divide by zero");
    }
}

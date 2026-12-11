//! Encode receipts (Phase 16C; D-90; BMP-306-01..11, 621-01, 752-01..05, 928-H17, 383-04/05/06): a queue of receipt
//! pictures, the open picture and one purchase form, three panes on a wide screen. Every save is the ordinary purchase
//! create followed by attaching the picture, so validation, the duplicate warning, permissions and the audit all apply and
//! every amount comes from the shared money engine. A picture leaves the queue only after it is attached. Queue pictures
//! live in memory only; the session tape of what was saved is kept in `sessionStorage` and cleared on sign-out.

use chrono::Utc;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared::financial::{validate_purchase, AttachRequest, AttachmentRow, BoqRow, ChargeInput, FieldErrors, ProjectList, PurchaseBoard, PurchaseInput, PurchaseRow, VersionedId};
use shared::money::{Cents, Stage};
use shared::residential::manila_today;
use shared::Permission;
use uuid::Uuid;

use super::financial::{can_view, denied, parse_day, refresh, settle, use_entry, DeleteDialog, FinNav, EPOCH, LAST_PROJECT};
use super::financial_purchases::{day_text, live, remember, stage_label, BoqPicker, ChargesList, Field, PurchaseModal};
use super::financial_receipts::{next_zoom, pasted, picked, wrap_index, Gallery};
use crate::components::ui::{EmptyState, Modal, Spinner};
use crate::services::media_canvas;
use crate::state::{use_app, AppState};
use crate::util::storage_set;
use crate::api;

// ------------------------------------------------------------------ pure rules (unit-tested below)

/// One receipt picture in the queue. It stays here until it is attached to a purchase.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shot {
    pub key: u32,
    pub name: String,
    /// The picture, already shrunk to 1400 px.
    pub data_url: String,
    /// Quarter turns clockwise (0 to 3), baked in when the picture is sent.
    pub turn: u32,
    /// The purchase made for this picture, once it exists: from then on a save only attaches the picture.
    pub saved: Option<Saved>,
    /// The server's words for a refused attach.
    pub error: Option<String>,
    /// The refusal was "already on another record" (409): the person may attach it anyway.
    pub duplicate: bool,
}

impl Shot {
    fn new(key: u32, name: String, data_url: String) -> Self {
        Shot { key, name, data_url, turn: 0, saved: None, error: None, duplicate: false }
    }
}

/// What the next Save & Next does for a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Make the purchase, then attach the picture.
    Create,
    /// The purchase is already saved: only attach the picture (no second purchase).
    AttachOnly(Uuid),
}

pub(crate) fn plan(shot: &Shot) -> Plan {
    match &shot.saved {
        Some(s) => Plan::AttachOnly(s.id),
        None => Plan::Create,
    }
}

/// The queue and the picture being looked at.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Queue {
    pub shots: Vec<Shot>,
    pub at: usize,
}

impl Queue {
    pub fn current(&self) -> Option<&Shot> {
        self.shots.get(self.at)
    }

    pub fn add(&mut self, shot: Shot) {
        self.shots.push(shot);
    }

    /// Previous or next, wrapping round at either end.
    pub fn step(&mut self, delta: i32) {
        self.at = wrap_index(self.at, self.shots.len(), delta);
    }

    /// Moves the open picture to the end; the next one shows (the first, when it was the last).
    pub fn skip(&mut self) {
        let len = self.shots.len();
        if len < 2 {
            return;
        }
        let shot = self.shots.remove(self.at);
        self.shots.push(shot);
        if self.at == len - 1 {
            self.at = 0;
        }
    }

    /// Takes one picture out; the one after it shows.
    pub fn remove(&mut self, key: u32) {
        let Some(i) = self.shots.iter().position(|s| s.key == key) else { return };
        self.shots.remove(i);
        if i < self.at {
            self.at -= 1;
        }
        if self.at >= self.shots.len() {
            self.at = 0;
        }
    }

    pub fn rotate_current(&mut self) {
        if let Some(s) = self.shots.get_mut(self.at) {
            s.turn = (s.turn + 1) % 4;
        }
    }

    /// The purchase for this picture now exists; a failed attach is retried without making another.
    pub fn saved(&mut self, key: u32, saved: Saved) {
        if let Some(s) = self.shots.iter_mut().find(|s| s.key == key) {
            s.saved = Some(saved);
        }
    }

    /// The attach was refused: the picture stays, marked with the server's words.
    pub fn fail(&mut self, key: u32, words: String, duplicate: bool) {
        if let Some(s) = self.shots.iter_mut().find(|s| s.key == key) {
            s.error = Some(words);
            s.duplicate = duplicate;
        }
    }

    pub fn clear(&mut self) {
        self.shots.clear();
        self.at = 0;
    }
}

/// One saved receipt on the session tape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub id: Uuid,
    pub project: Uuid,
    pub project_name: String,
    pub item: String,
    /// The purchase's effective price, from the server's reply.
    pub cents: i64,
    #[serde(default)]
    pub files: Vec<AttachmentRow>,
}

/// The tape's total, as the sum of the saved purchases' effective prices.
pub(crate) fn tape_total(tape: &[Saved]) -> Cents {
    Cents(tape.iter().map(|s| s.cents).sum())
}

/// Per project, in the order each first appears: the name, how many and how much.
pub(crate) fn tape_by_project(tape: &[Saved]) -> Vec<(String, usize, Cents)> {
    let mut out: Vec<(Uuid, String, usize, i64)> = vec![];
    for s in tape {
        match out.iter_mut().find(|o| o.0 == s.project) {
            Some(o) => {
                o.2 += 1;
                o.3 += s.cents;
            }
            None => out.push((s.project, s.project_name.clone(), 1, s.cents)),
        }
    }
    out.into_iter().map(|(_, name, n, c)| (name, n, Cents(c))).collect()
}

fn receipts_word(n: usize) -> String {
    format!("{n} {}", if n == 1 { "receipt" } else { "receipts" })
}

/// The plain text "Copy summary" puts on the clipboard.
pub(crate) fn tape_summary(tape: &[Saved]) -> String {
    let mut lines = vec![format!("Receipts encoded this session: {}, {}", receipts_word(tape.len()), tape_total(tape).format())];
    lines.extend(tape_by_project(tape).into_iter().map(|(name, n, c)| format!("{name}: {}, {}", receipts_word(n), c.format())));
    lines.join("\n")
}

/// The payment box of the encoder, by stage (752-01..05): Paid pays the full effective price (the engine's figure, charges
/// included), Deposit's down payment has to be typed (no guess), Delivered and Quote pay nothing.
pub(crate) fn default_pay(stage: Stage, actual: &str, discount: &str, charges: &[ChargeInput]) -> String {
    if stage != Stage::Paid {
        return String::new();
    }
    let probe = PurchaseInput {
        item_name: "-".into(),
        supplier: "-".into(),
        actual: actual.to_string(),
        discount: discount.to_string(),
        stage: Stage::Quote,
        // The engine only reads the amounts; the form's other rules are the server's.
        delivery_date: chrono::NaiveDate::from_ymd_opt(2000, 1, 1),
        down: String::new(),
        down_date: None,
        full: String::new(),
        full_date: None,
        full_includes_charges: false,
        boq_items: vec![],
        charges: charges.to_vec(),
        batches: vec![],
        duplicate_ok: false,
    };
    live(&probe).map(|l| l.effective.format()).unwrap_or_default()
}

/// The encoder's form, as the purchase form it becomes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Form {
    pub item: String,
    pub supplier: String,
    pub actual: String,
    pub discount: String,
    pub delivery: String,
    pub stage: Stage,
    /// The down payment for Deposit, the full payment for Paid; ignored for the other stages.
    pub pay: String,
    pub links: Vec<Uuid>,
    pub charges: Vec<ChargeInput>,
}

impl Form {
    pub fn input(&self) -> PurchaseInput {
        PurchaseInput {
            item_name: self.item.clone(),
            supplier: self.supplier.clone(),
            actual: self.actual.clone(),
            discount: self.discount.clone(),
            stage: self.stage,
            delivery_date: parse_day(&self.delivery),
            down: if self.stage == Stage::Deposit { self.pay.clone() } else { String::new() },
            down_date: None,
            full: if self.stage == Stage::Paid { self.pay.clone() } else { String::new() },
            full_date: None,
            // The default full payment is the effective price, which already contains the charges.
            full_includes_charges: self.stage == Stage::Paid,
            boq_items: self.links.clone(),
            charges: self.charges.clone(),
            batches: vec![],
            duplicate_ok: false,
        }
    }
}

/// The keys of this page, in one table (16D folds it into the shortcut list): the combination as the page's listener reads it,
/// what it does, and its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Save,
    Skip,
    Rotate,
    Prev,
    Next,
}

pub(crate) const KEYS: [(&str, Act, &str, &str); 5] = [
    ("ctrl+enter", Act::Save, "Ctrl+Enter", "Save and next"),
    ("alt+keys", Act::Skip, "Alt+S", "Skip this picture"),
    ("alt+keyr", Act::Rotate, "Alt+R", "Rotate"),
    ("alt+arrowleft", Act::Prev, "Alt+\u{2190}", "Previous picture"),
    ("alt+arrowright", Act::Next, "Alt+\u{2192}", "Next picture"),
];

pub(crate) fn act_for(combo: &str) -> Option<Act> {
    KEYS.iter().find(|k| k.0 == combo).map(|k| k.1)
}

const TAPE_KEY: &str = "fin-encode-tape";

fn session() -> Option<web_sys::Storage> {
    crate::util::window().session_storage().ok().flatten()
}

fn load_tape() -> Vec<Saved> {
    session().and_then(|s| s.get_item(TAPE_KEY).ok().flatten()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_tape(tape: &[Saved]) {
    if let Some(s) = session() {
        let _ = s.set_item(TAPE_KEY, &serde_json::to_string(tape).unwrap_or_default());
    }
}

/// Forgets the session tape (sign-out).
pub(crate) fn clear_tape() {
    if let Some(s) = session() {
        let _ = s.remove_item(TAPE_KEY);
    }
}

// ------------------------------------------------------------------ browser listeners

/// Paste takes pictures only while this page is the page: no dialog open, and never an error.
const PASTE_ON: &str = "window.__finEncPasteOff?.();
const h = e => {
  try {
    if (document.querySelector('[role=dialog]')) return;
    const files = [...((e.clipboardData && e.clipboardData.files) || [])].filter(f => f.type && f.type.startsWith('image/'));
    if (!files.length) return;
    window.__finPasted = files;
    e.preventDefault();
    dioxus.send('paste');
  } catch (_) {}
};
document.addEventListener('paste', h);
window.__finEncPasteOff = () => document.removeEventListener('paste', h);";

/// Leaving with pictures in the queue asks first: the page's dialog for a link inside the app (the browser's own prompt for a reload
/// or a closed tab is the one rule in `financial_keys`). It acts only while `window.__finEncDirty` is set.
const GUARD_ON: &str = "window.__finEncGuardOff?.();
const click = e => {
  if (!window.__finEncDirty || e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
  if (!a || (a.target && a.target !== '_self') || a.hasAttribute('download')) return;
  const u = new URL(a.href, location.href);
  if (u.origin !== location.origin || u.pathname.startsWith('/api/')) return;
  e.preventDefault(); e.stopPropagation();
  dioxus.send(u.pathname + u.search + u.hash);
};
document.addEventListener('click', click, true);
window.__finEncGuardOff = () => { document.removeEventListener('click', click, true); window.__finEncDirty = false; };";

fn keys_script() -> String {
    let combos: Vec<&str> = KEYS.iter().map(|k| k.0).collect();
    let combos = serde_json::to_string(&combos).unwrap_or_else(|_| "[]".into());
    format!(
        "window.__finEncKeysOff?.();
const combos = {combos};
const h = e => {{
  if (e.repeat) return;
  const combo = ((e.ctrlKey || e.metaKey) ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + (e.code || '').toLowerCase();
  if (!combos.includes(combo) || document.querySelector('[role=dialog]')) return;
  e.preventDefault();
  dioxus.send(combo);
}};
document.addEventListener('keydown', h);
window.__finEncKeysOff = () => document.removeEventListener('keydown', h);"
    )
}

/// Copies `text`; true only when the browser accepted it.
async fn copy_text(text: &str) -> bool {
    let mut ev = document::eval(
        "const t = await dioxus.recv();
let ok = false;
try { if (navigator.clipboard && navigator.clipboard.writeText) { await navigator.clipboard.writeText(t); ok = true; } } catch (_) {}
if (!ok) { try { const a = document.createElement('textarea'); a.value = t; a.style.position = 'fixed'; a.style.opacity = '0'; document.body.appendChild(a); a.select(); ok = document.execCommand('copy'); a.remove(); } catch (_) {} }
dioxus.send(ok);",
    );
    if ev.send(text.to_string()).is_err() {
        return false;
    }
    ev.recv::<bool>().await.unwrap_or(false)
}

// ------------------------------------------------------------------ the page

#[component]
pub fn EncodePage(project: String) -> Element {
    let app = use_app();
    use_entry(app);
    if !can_view(app) || !app.can(Permission::EditFinancial) {
        return denied("fin-denied", "Recording receipts isn't open to you", "Ask the Office Admin for \u{201c}Record Financial work\u{201d} in Access.");
    }
    rsx! { Workspace { key: "{project}", start: Uuid::parse_str(project.trim()).ok() } }
}

#[derive(Clone, PartialEq)]
enum Over {
    Gallery(Vec<AttachmentRow>),
    Open(Box<PurchaseRow>, Vec<BoqRow>),
    Delete(Box<PurchaseRow>),
}

fn blank_form_date() -> String {
    day_text(Some(manila_today(Utc::now())))
}

#[component]
fn Workspace(start: Option<Uuid>) -> Element {
    let app: AppState = use_app();
    let nav = use_navigator();
    let approve = app.can(Permission::ApproveFinancial);
    let projects = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<ProjectList>("/financial/projects?status=active").await.map(|l| l.items).map_err(|e| e.message())
    });
    // The page's starting project: `?project`, else the last one opened.
    let first = use_hook(|| start.or_else(|| crate::util::storage_get(LAST_PROJECT).and_then(|s| Uuid::parse_str(&s).ok())));
    let mut project = use_signal(|| first);
    let boq = use_resource(move || async move {
        let _ = EPOCH();
        match project() {
            Some(p) => api::get::<Vec<BoqRow>>(&format!("/financial/projects/{p}/boq")).await.unwrap_or_default(),
            None => vec![],
        }
    });
    let board = use_resource(move || async move {
        let _ = EPOCH();
        match project() {
            Some(p) => api::get::<PurchaseBoard>(&format!("/financial/projects/{p}/purchases")).await.ok(),
            None => None,
        }
    });

    let mut queue = use_signal(Queue::default);
    let next_key = use_signal(|| 0u32);
    let mut tape = use_signal(load_tape);
    let mut zoom = use_signal(|| 1.0_f64);
    let mut over_zone = use_signal(|| false);
    let problem = use_signal(|| None::<String>);

    let mut item = use_signal(String::new);
    let mut supplier = use_signal(String::new);
    let mut actual = use_signal(String::new);
    let mut discount = use_signal(String::new);
    let mut delivery = use_signal(blank_form_date);
    let mut stage = use_signal(|| Stage::Paid);
    let mut pay = use_signal(String::new);
    let mut pay_typed = use_signal(|| false);
    let mut links = use_signal(Vec::<Uuid>::new);
    let charges = use_signal(Vec::<ChargeInput>::new);
    let mut lock_project = use_signal(|| true);
    let mut lock_supplier = use_signal(|| false);
    let mut lock_date = use_signal(|| false);
    let mut errs = use_signal(FieldErrors::new);
    let mut form_error = use_signal(|| None::<String>);
    let mut duplicate = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut key = use_signal(api::new_request_key);
    let mut over = use_signal(|| None::<Over>);
    let mut clearing = use_signal(|| false);
    let mut leaving = use_signal(|| None::<String>);

    // Once the projects are known, the project is one of them (the first, when the remembered one is gone).
    use_effect(move || {
        let Some(Ok(list)) = &*projects.read() else { return };
        let now = *project.peek();
        if !now.is_some_and(|p| list.iter().any(|x| x.id == p)) {
            project.set(list.first().map(|p| p.id));
        }
    });

    let snapshot = move || Form {
        item: item(),
        supplier: supplier(),
        actual: actual(),
        discount: discount(),
        delivery: delivery(),
        stage: stage(),
        pay: pay(),
        links: links(),
        charges: charges(),
    };

    // The payment box follows the engine's effective price until the person types in it (752-01).
    use_effect(move || {
        let want = default_pay(stage(), &actual(), &discount(), &charges());
        if !*pay_typed.peek() && *pay.peek() != want {
            pay.set(want);
        }
    });
    // Words already shown clear as the field is fixed; a field's first words come on blur or on save.
    use_effect(move || {
        let full = validate_purchase(&snapshot().input()).err().unwrap_or_default();
        let mut shown = errs.peek().clone();
        let keys: Vec<String> = shown.keys().cloned().collect();
        keys.iter().for_each(|k| settle(&mut shown, &full, k));
        if shown != *errs.peek() {
            errs.set(shown);
        }
    });
    let mut check = move |field: String| {
        let all = validate_purchase(&snapshot().input()).err().unwrap_or_default();
        let mut shown = errs();
        settle(&mut shown, &all, &field);
        errs.set(shown);
    };
    // A different picture starts at 1x.
    use_effect(move || {
        let _ = queue.read().current().map(|s| s.key);
        zoom.set(1.0);
    });
    use_effect(move || save_tape(&tape.read()));
    use_effect(move || {
        let dirty = !queue.read().shots.is_empty();
        document::eval(&format!("window.__finEncDirty = {dirty}"));
    });

    // Pictures: paste, and the guard that asks before leaving.
    use_future(move || async move {
        let mut ev = document::eval(PASTE_ON);
        while ev.recv::<String>().await.is_ok() {
            spawn(add_files(queue, next_key, problem, pasted()));
        }
    });
    use_future(move || async move {
        let mut ev = document::eval(GUARD_ON);
        while let Ok(href) = ev.recv::<String>().await {
            leaving.set(Some(href));
        }
    });
    use_drop(|| {
        let _ = document::eval("window.__finEncPasteOff?.(); window.__finEncKeysOff?.(); window.__finEncGuardOff?.()");
    });

    // Save & Next (and "Attach anyway"): the normal purchase create, then the picture.
    let save = use_callback(move |(dup_ok, attach_ok): (bool, bool)| {
        if busy() {
            return;
        }
        let Some(shot) = queue.read().current().cloned() else { return };
        let Some(pid) = project() else { return };
        let form = snapshot();
        let input = form.input();
        if plan(&shot) == Plan::Create {
            let bad = validate_purchase(&input).err().unwrap_or_default();
            if !bad.is_empty() {
                errs.set(bad);
                form_error.set(None);
                return;
            }
        }
        let name = projects.read().as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.iter().find(|p| p.id == pid)).map(|p| p.name.clone()).unwrap_or_default();
        spawn(async move {
            busy.set(true);
            form_error.set(None);
            duplicate.set(None);
            errs.set(FieldErrors::new());
            let saved = match plan(&shot) {
                Plan::AttachOnly(_) => shot.saved.clone().unwrap_or_else(|| unreachable!("a picture with a purchase has its record")),
                Plan::Create => {
                    let body = serde_json::to_value(PurchaseInput { duplicate_ok: dup_ok, ..input.clone() }).unwrap_or(Value::Null);
                    let reply = api::send_keyed("POST", &format!("/financial/projects/{pid}/purchases"), Some(&body), Some(&key()))
                        .await
                        .and_then(|t| serde_json::from_str::<PurchaseRow>(&t).map_err(|_| api::ApiFail::Server(0, "Unexpected reply from the server.".into())));
                    match reply {
                        Ok(row) => {
                            key.set(api::new_request_key());
                            remember(pid, &input.supplier, input.stage);
                            storage_set(LAST_PROJECT, &pid.to_string());
                            refresh();
                            let saved = Saved { id: row.id, project: pid, project_name: name, item: row.item_name.clone(), cents: row.effective.0, files: vec![] };
                            queue.write().saved(shot.key, saved.clone());
                            // The purchase is in; the form is ready for the next receipt even if the picture still has to be attached.
                            item.set(String::new());
                            actual.set(String::new());
                            discount.set(String::new());
                            pay.set(String::new());
                            pay_typed.set(false);
                            links.set(vec![]);
                            let mut c = charges;
                            c.set(vec![]);
                            if !lock_supplier() {
                                supplier.set(String::new());
                            }
                            if !lock_date() {
                                delivery.set(blank_form_date());
                            }
                            if !lock_project() {
                                project.set(first);
                            }
                            saved
                        }
                        // A create has no version, so its only 409 is the duplicate warning (D-82); the failed reply released the key.
                        Err(api::ApiFail::Server(409, words)) if !dup_ok => {
                            duplicate.set(Some(words));
                            busy.set(false);
                            return;
                        }
                        Err(e) => {
                            if matches!(e, api::ApiFail::Server(..)) {
                                key.set(api::new_request_key());
                            }
                            form_error.set(Some(e.message()));
                            busy.set(false);
                            return;
                        }
                    }
                }
            };
            let data = if shot.turn % 4 == 0 {
                Ok(shot.data_url.clone())
            } else {
                media_canvas::rotate_data_url(&shot.data_url, shot.turn).await
            };
            let sent = match data {
                Ok(data_url) => api::post::<AttachRequest, AttachmentRow>(&format!("/financial/purchases/{}/attachments", saved.id), &AttachRequest { data_url, duplicate_ok: attach_ok }).await.map_err(|e| (matches!(e, api::ApiFail::Server(409, _)), e.message())),
                Err(words) => Err((false, words)),
            };
            match sent {
                Ok(row) => {
                    queue.write().remove(shot.key);
                    tape.write().push(Saved { files: vec![row], ..saved });
                    refresh();
                }
                Err((dup, words)) => queue.write().fail(shot.key, words, dup),
            }
            busy.set(false);
        });
    });

    let act = use_callback(move |a: Act| match a {
        Act::Save => save.call((false, false)),
        Act::Skip => queue.write().skip(),
        Act::Rotate => queue.write().rotate_current(),
        Act::Prev => queue.write().step(-1),
        Act::Next => queue.write().step(1),
    });
    use_future(move || async move {
        let mut ev = document::eval(&keys_script());
        while let Ok(combo) = ev.recv::<String>().await {
            if let Some(a) = act_for(&combo) {
                act.call(a);
            }
        }
    });

    let open_purchase = use_callback(move |s: Saved| {
        spawn(async move {
            let row = api::get::<PurchaseRow>(&format!("/financial/purchases/{}", s.id)).await;
            let rows = api::get::<Vec<BoqRow>>(&format!("/financial/projects/{}/boq", s.project)).await.unwrap_or_default();
            match row {
                Ok(r) => over.set(Some(Over::Open(Box::new(r), rows))),
                Err(e) => app.error(e.message()),
            }
        });
    });

    let Some(list) = projects.read().clone() else {
        return rsx! { div { class: "card h-40 flex items-center justify-center", Spinner {} } };
    };
    let list = match list {
        Ok(l) => l,
        Err(e) => return rsx! { div { class: "card p-5", role: "alert", "{e}" } },
    };
    if list.is_empty() {
        return rsx! {
            div { class: "space-y-4", FinNav { current: "encode" }
                div { class: "card p-6", "data-testid": "fin-enc-no-projects", EmptyState { icon: "layers", title: "No open projects", body: "Start a project, or import a backup, before encoding receipts." } }
            }
        };
    }
    let boq_now = boq.read().clone().unwrap_or_default();
    let mut suppliers: Vec<String> = board.read().clone().flatten().map(|b| b.purchases.iter().filter_map(|r| r.supplier.clone()).collect()).unwrap_or_default();
    suppliers.sort_by_key(|s| s.to_lowercase());
    suppliers.dedup();
    let q = queue.read().clone();
    let current = q.current().cloned();
    let n = q.shots.len();
    let form = snapshot();
    let figures = live(&form.input());
    let tape_now = tape.read().clone();
    let (z, st) = (zoom(), stage());
    let pay_label = match st {
        Stage::Deposit => "Down payment",
        Stage::Paid => "Full payment",
        _ => "Payment",
    };
    let pay_key = if st == Stage::Deposit { "down" } else { "full" };
    let overlay = over();

    rsx! {
        div { class: "space-y-4 rise-in min-w-0", "data-testid": "fin-encode",
            FinNav { current: "encode" }
            div { class: "flex flex-wrap items-baseline gap-x-3 gap-y-1",
                h1 { class: "text-2xl font-semibold tracking-tight", "Encode receipts" }
                span { class: "text-sm text-muted", "data-testid": "fin-enc-count", "data-count": "{n}", {if n == 1 { "1 picture in the queue".to_string() } else { format!("{n} pictures in the queue") }} }
            }
            div { class: "grid grid-cols-1 lg:grid-cols-[12rem_minmax(0,1fr)_minmax(0,26rem)] gap-4 items-start",
                // ---- the queue
                section {
                    class: if over_zone() { "card p-3 space-y-3 min-w-0 border-2 border-dashed border-ink" } else { "card p-3 space-y-3 min-w-0" },
                    "data-testid": "fin-enc-queue",
                    ondragover: move |e: DragEvent| { e.prevent_default(); over_zone.set(true); },
                    ondragleave: move |_| over_zone.set(false),
                    ondrop: move |e: DragEvent| {
                        e.prevent_default();
                        over_zone.set(false);
                        let dropped: Vec<web_sys::File> = e
                            .data()
                            .downcast::<web_sys::DragEvent>()
                            .and_then(|d| d.data_transfer())
                            .and_then(|t| t.files())
                            .map(|l| (0..l.length()).filter_map(|i| l.get(i)).collect())
                            .unwrap_or_default();
                        spawn(add_files(queue, next_key, problem, dropped));
                    },
                    div { class: "flex flex-wrap items-center gap-2",
                        label { class: "btn-secondary text-sm cursor-pointer inline-flex",
                            "Add pictures"
                            input { id: "fin-enc-input", r#type: "file", class: "hidden", "data-testid": "fin-enc-input", accept: "image/jpeg,image/png,image/webp", multiple: true, onchange: move |_| { spawn(add_files(queue, next_key, problem, picked("fin-enc-input"))); } }
                        }
                        if n > 0 {
                            button { class: "btn-ghost text-sm", "data-testid": "fin-enc-clear", onclick: move |_| clearing.set(true), "Clear all" }
                        }
                    }
                    p { class: "hint", "Drop pictures here, or paste them." }
                    if let Some(p) = problem() {
                        p { class: "hint text-tag-red-text", role: "alert", "data-testid": "fin-enc-problem", "{p}" }
                    }
                    if n > 0 {
                        ul { class: "flex lg:flex-col gap-2 overflow-x-auto lg:overflow-x-visible lg:max-h-[60vh] lg:overflow-y-auto pb-1", "data-testid": "fin-enc-film",
                            for (i, s) in q.shots.iter().cloned().enumerate() {
                                li { key: "{s.key}", class: "shrink-0",
                                    button {
                                        r#type: "button",
                                        class: if i == q.at { "block w-20 h-20 rounded-md border-2 border-ink overflow-hidden bg-hover" } else { "block w-20 h-20 rounded-md border border-line overflow-hidden bg-hover" },
                                        "data-testid": "fin-enc-thumb",
                                        "data-current": "{i == q.at}",
                                        "data-state": if s.error.is_some() { "failed" } else if s.saved.is_some() { "saved" } else { "new" },
                                        "aria-label": "Show picture {i + 1} of {n}",
                                        onclick: move |_| queue.write().at = i,
                                        img { class: "w-full h-full object-cover", src: "{s.data_url}", alt: "{s.name}" }
                                    }
                                }
                            }
                        }
                    }
                }
                // ---- the picture
                section { class: "card p-3 space-y-3 min-w-0", "data-testid": "fin-enc-picture",
                    match current.clone() {
                        None => rsx! {
                            div { "data-testid": "fin-enc-empty", EmptyState { icon: "image", title: "No pictures in the queue", body: "Add receipt pictures to start. Each one becomes a purchase with the picture attached." } }
                        },
                        Some(s) => rsx! {
                            div { class: "flex flex-wrap items-center gap-2",
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-prev", disabled: n < 2, onclick: move |_| queue.write().step(-1), "Previous" }
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-next", disabled: n < 2, onclick: move |_| queue.write().step(1), "Next" }
                                span { class: "text-sm text-muted", "data-testid": "fin-enc-position", "{q.at + 1} of {n}" }
                                span { class: "flex-1" }
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-zoom-out", "aria-label": "Zoom out", onclick: move |_| zoom.set(next_zoom(zoom(), false)), "\u{2212}" }
                                span { class: "text-sm tabular-nums", "data-testid": "fin-enc-zoom", "{(z * 100.0).round()}%" }
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-zoom-in", "aria-label": "Zoom in", onclick: move |_| zoom.set(next_zoom(zoom(), true)), "+" }
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-rotate", onclick: move |_| queue.write().rotate_current(), "Rotate" }
                                button { class: "btn-secondary text-sm", "data-testid": "fin-enc-skip", disabled: n < 2, onclick: move |_| queue.write().skip(), "Skip" }
                                button { class: "btn-ghost text-sm", "data-testid": "fin-enc-remove", onclick: { let k = s.key; move |_| queue.write().remove(k) }, "Remove" }
                            }
                            div { class: "rounded-md border border-line bg-hover h-[50vh] lg:h-[60vh] overflow-auto flex items-center justify-center", "data-testid": "fin-enc-stage",
                                img {
                                    class: "max-w-full max-h-full object-contain transition-transform",
                                    style: "transform: scale({z}) rotate({s.turn * 90}deg)",
                                    src: "{s.data_url}",
                                    alt: "{s.name}",
                                    "data-testid": "fin-enc-image",
                                    "data-turn": "{s.turn}",
                                    "data-zoom": "{z}",
                                }
                            }
                            p { class: "text-sm truncate", "data-testid": "fin-enc-name", "{s.name}" }
                            div { class: "text-xs text-muted", "data-testid": "fin-enc-keys",
                                for (_, _, combo, words) in KEYS {
                                    span { key: "{combo}", class: "mr-3 inline-block", span { class: "font-medium text-ink", "{combo}" } " {words}" }
                                }
                            }
                        },
                    }
                }
                // ---- the form
                section { class: "card p-4 space-y-3 min-w-0", "data-testid": "fin-enc-form",
                    match current.clone().and_then(|s| s.saved.clone().map(|v| (s, v))) {
                        Some((s, saved)) => rsx! {
                            div { class: "space-y-3", "data-testid": "fin-enc-attach",
                                p { class: "text-sm", "The purchase \u{201c}{saved.item}\u{201d} is saved. This picture still has to be attached to it." }
                                if let Some(w) = s.error.clone() {
                                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-enc-attach-error", "{w}" }
                                }
                                div { class: "flex flex-wrap gap-2",
                                    if s.duplicate {
                                        button { class: "btn-secondary", "data-testid": "fin-enc-attach-anyway", disabled: busy(), onclick: move |_| save.call((false, true)), "Attach anyway" }
                                    }
                                    button { class: "btn-primary", "data-testid": "fin-enc-save", disabled: busy(), onclick: move |_| save.call((false, false)), "Save & Next" }
                                }
                            }
                        },
                        None => rsx! {
                            div { class: "space-y-3",
                                div {
                                    label { class: "label", r#for: "fin-enc-project-input", "Project" }
                                    div { class: "flex items-center gap-2",
                                        select { id: "fin-enc-project-input", class: "field w-full", "data-testid": "fin-enc-project",
                                            onchange: move |e| {
                                                project.set(Uuid::parse_str(&e.value()).ok());
                                                links.set(vec![]);
                                            },
                                            for p in list.iter() {
                                                option { key: "{p.id}", value: "{p.id}", selected: project() == Some(p.id), "{p.name}" }
                                            }
                                        }
                                        label { class: "flex items-center gap-1 text-xs shrink-0",
                                            input { r#type: "checkbox", "data-testid": "fin-enc-lock-project", checked: lock_project(), onchange: move |e| lock_project.set(e.checked()) }
                                            "Keep"
                                        }
                                    }
                                }
                                Field { id: "item", label: "Item", errs: errs, key_name: "item_name", prefix: "fin-enc",
                                    input { id: "fin-enc-item-input", class: "field w-full", "data-testid": "fin-enc-item", value: "{item}", oninput: move |e| item.set(e.value()), onblur: move |_| check("item_name".into()) }
                                }
                                div { class: "grid grid-cols-2 gap-3",
                                    Field { id: "actual", label: "Price", errs: errs, key_name: "actual", prefix: "fin-enc",
                                        input { id: "fin-enc-actual-input", class: "field w-full", "data-testid": "fin-enc-actual", inputmode: "decimal", value: "{actual}", oninput: move |e| actual.set(e.value()), onblur: move |_| check("actual".into()) }
                                    }
                                    Field { id: "discount", label: "Discount", errs: errs, key_name: "discount", prefix: "fin-enc",
                                        input { id: "fin-enc-discount-input", class: "field w-full", "data-testid": "fin-enc-discount", inputmode: "decimal", value: "{discount}", oninput: move |e| discount.set(e.value()), onblur: move |_| check("discount".into()) }
                                    }
                                }
                                div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                                    div {
                                        Field { id: "supplier", label: "Supplier", errs: errs, key_name: "supplier", prefix: "fin-enc",
                                            input { id: "fin-enc-supplier-input", class: "field w-full", "data-testid": "fin-enc-supplier", list: "fin-enc-suppliers", autocomplete: "off", value: "{supplier}", oninput: move |e| supplier.set(e.value()), onblur: move |_| check("supplier".into()) }
                                            datalist { id: "fin-enc-suppliers",
                                                for s in suppliers.iter() {
                                                    option { key: "{s}", value: "{s}" }
                                                }
                                            }
                                        }
                                        label { class: "flex items-center gap-1 text-xs mt-1",
                                            input { r#type: "checkbox", "data-testid": "fin-enc-lock-supplier", checked: lock_supplier(), onchange: move |e| lock_supplier.set(e.checked()) }
                                            "Keep for the next receipt"
                                        }
                                    }
                                    div {
                                        Field { id: "delivery", label: "Delivery date", errs: errs, key_name: "delivery_date", prefix: "fin-enc",
                                            input { id: "fin-enc-delivery-input", r#type: "date", class: "field w-full", "data-testid": "fin-enc-delivery", value: "{delivery}", oninput: move |e| delivery.set(e.value()), onblur: move |_| check("delivery_date".into()) }
                                        }
                                        label { class: "flex items-center gap-1 text-xs mt-1",
                                            input { r#type: "checkbox", "data-testid": "fin-enc-lock-date", checked: lock_date(), onchange: move |e| lock_date.set(e.checked()) }
                                            "Keep for the next receipt"
                                        }
                                    }
                                }
                                div { class: "grid grid-cols-2 gap-3",
                                    div {
                                        label { class: "label", r#for: "fin-enc-stage-input", "Stage" }
                                        select { id: "fin-enc-stage-input", class: "field w-full", "data-testid": "fin-enc-stage-input",
                                            onchange: move |e| {
                                                stage.set(Stage::parse(&e.value()).unwrap_or(Stage::Quote));
                                                pay_typed.set(false);
                                                pay.set(String::new());
                                            },
                                            for s in Stage::ALL {
                                                option { key: "{s.as_str()}", value: "{s.as_str()}", selected: st == s, "{stage_label(s)}" }
                                            }
                                        }
                                    }
                                    if matches!(st, Stage::Deposit | Stage::Paid) {
                                        Field { id: "pay", label: pay_label, errs: errs, key_name: pay_key, prefix: "fin-enc",
                                            input { id: "fin-enc-pay-input", class: "field w-full", "data-testid": "fin-enc-pay", inputmode: "decimal", value: "{pay}", oninput: move |e| { pay_typed.set(true); pay.set(e.value()); }, onblur: move |_| check(pay_key.into()) }
                                        }
                                    }
                                }
                                if st == Stage::Deposit {
                                    p { class: "hint", "data-testid": "fin-enc-pay-hint", "Type the down payment. It isn't guessed." }
                                }
                                BoqPicker { boq: boq_now.clone(), links: links }
                                ChargesList { charges: charges, errs: errs, on_check: move |f: String| check(f) }
                                div { class: "border border-line rounded-md p-3 text-sm space-y-1", "data-testid": "fin-enc-live",
                                    match figures {
                                        Some(l) => rsx! {
                                            div { class: "grid grid-cols-2 gap-2",
                                                p { "Effective price " span { class: "tabular-nums font-medium", "data-testid": "fin-enc-live-effective", "data-cents": "{l.effective.0}", "{l.effective.format()}" } }
                                                p { "Paid " span { class: "tabular-nums font-medium", "data-testid": "fin-enc-live-paid", "data-cents": "{l.paid.0}", "{l.paid.format()}" } }
                                                p { "Balance " span { class: "tabular-nums font-medium", "data-testid": "fin-enc-live-balance", "data-cents": "{l.balance.0}", "{l.balance.format()}" } }
                                                p { "Saves as " span { class: "font-medium", "data-testid": "fin-enc-live-stage", "data-stage": "{l.stage.as_str()}", "{stage_label(l.stage)}" } }
                                            }
                                            if let Some(g) = l.gate {
                                                p { class: "hint text-tag-red-text", "data-testid": "fin-enc-live-gate", "{g}" }
                                            }
                                        },
                                        None => rsx! { p { class: "text-muted", "data-testid": "fin-enc-live-none", "The figures appear once the form is filled in correctly." } },
                                    }
                                }
                                if let Some(p) = form_error() {
                                    p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-enc-form-error", "{p}" }
                                }
                                div { class: "flex justify-end",
                                    button { class: "btn-primary", "data-testid": "fin-enc-save", disabled: busy() || current.is_none(), title: "Ctrl+Enter", onclick: move |_| save.call((false, false)), "Save & Next" }
                                }
                            }
                        },
                    }
                }
            }
            // ---- the session tape
            section { class: "card p-4 space-y-3", "data-testid": "fin-enc-tape",
                div { class: "flex flex-wrap items-center gap-x-4 gap-y-2",
                    h2 { class: "text-sm font-semibold", "This session" }
                    span { class: "text-sm", "data-testid": "fin-enc-tape-count", "data-count": "{tape_now.len()}", {receipts_word(tape_now.len())} }
                    span { class: "text-sm tabular-nums font-medium", "data-testid": "fin-enc-tape-total", "data-cents": "{tape_total(&tape_now).0}", "{tape_total(&tape_now).format()}" }
                    if !tape_now.is_empty() {
                        button { class: "btn-secondary text-sm ml-auto", "data-testid": "fin-enc-tape-copy", onclick: move |_| {
                            let text = tape_summary(&tape.read());
                            spawn(async move {
                                if copy_text(&text).await {
                                    app.success("Copied");
                                } else {
                                    app.error("Couldn't copy to the clipboard. Select the lines and copy them by hand.");
                                }
                            });
                        }, "Copy summary" }
                    }
                }
                if tape_now.is_empty() {
                    p { class: "hint", "data-testid": "fin-enc-tape-none", "Nothing saved yet this session." }
                } else {
                    ul { class: "text-sm space-y-1", "data-testid": "fin-enc-tape-projects",
                        for (name, count, cents) in tape_by_project(&tape_now) {
                            li { key: "{name}", "data-testid": "fin-enc-tape-project", "data-count": "{count}", "data-cents": "{cents.0}", "{name}: {receipts_word(count)}, {cents.format()}" }
                        }
                    }
                    ul { class: "divide-y divide-line", "data-testid": "fin-enc-tape-list",
                        for s in tape_now.iter().rev().take(20).cloned() {
                            {
                                let (open_s, files) = (s.clone(), s.files.clone());
                                rsx! {
                                    li { key: "{s.id}", class: "py-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm", "data-testid": "fin-enc-tape-item",
                                        span { class: "font-medium min-w-0 truncate", "{s.item}" }
                                        span { class: "text-muted", "{s.project_name}" }
                                        span { class: "tabular-nums", "{Cents(s.cents).format()}" }
                                        span { class: "flex-1" }
                                        if !files.is_empty() {
                                            button { class: "btn-ghost text-xs", "data-testid": "fin-enc-tape-pic", onclick: move |_| over.set(Some(Over::Gallery(files.clone()))), "Picture" }
                                        }
                                        // No Delete here: every saved receipt has its file, and a purchase with files is never deleted (D-85);
                                        // an approver opens it, removes the receipt with a reason, then deletes it.
                                        button { class: "btn-ghost text-xs", "data-testid": "fin-enc-tape-open", onclick: move |_| open_purchase.call(open_s.clone()), "Open" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(words) = duplicate() {
                Modal { title: "This looks like a purchase already there", on_close: move |_| duplicate.set(None),
                    div { class: "space-y-3", "data-testid": "fin-enc-dup",
                        p { class: "text-sm", "data-testid": "fin-enc-dup-words", "{words}" }
                        div { class: "flex justify-end gap-2",
                            button { class: "btn-secondary", "data-testid": "fin-enc-dup-back", onclick: move |_| duplicate.set(None), "Go back" }
                            button { class: "btn-primary", "data-testid": "fin-enc-dup-save", disabled: busy(), onclick: move |_| save.call((true, false)), "Save anyway" }
                        }
                    }
                }
            }
            if clearing() {
                Modal { title: "Clear the queue?", on_close: move |_| clearing.set(false),
                    div { class: "space-y-3", "data-testid": "fin-enc-clear-confirm",
                        p { class: "text-sm", "The {n} pictures in the queue will be dropped. Receipts already saved stay saved." }
                        div { class: "flex justify-end gap-2",
                            button { class: "btn-secondary", "data-testid": "fin-enc-clear-keep", onclick: move |_| clearing.set(false), "Keep them" }
                            button { class: "btn-danger", "data-testid": "fin-enc-clear-go", onclick: move |_| { queue.write().clear(); clearing.set(false); }, "Clear all" }
                        }
                    }
                }
            }
            if let Some(href) = leaving() {
                Modal { title: "Leave this page?", on_close: move |_| leaving.set(None),
                    div { class: "space-y-3", "data-testid": "fin-enc-leave",
                        p { class: "text-sm", "The {n} pictures in the queue haven't been saved, and they aren't kept anywhere. Leaving drops them." }
                        div { class: "flex justify-end gap-2",
                            button { class: "btn-secondary", "data-testid": "fin-enc-leave-stay", onclick: move |_| leaving.set(None), "Stay" }
                            button { class: "btn-danger", "data-testid": "fin-enc-leave-go", onclick: move |_| {
                                queue.write().clear();
                                leaving.set(None);
                                nav.push(href.clone());
                            }, "Leave" }
                        }
                    }
                }
            }
            match overlay {
                Some(Over::Gallery(files)) => rsx! { Gallery { files: files, start: 0, on_close: move |_| over.set(None) } },
                Some(Over::Open(row, boq)) => {
                    let pid = row.project_id;
                    rsx! { PurchaseModal { project: pid, row: Some(*row), stage: None, notice: None, boq: boq, suppliers: vec![], edit: true, approve: approve, on_close: move |_| over.set(None), on_delete: move |r: PurchaseRow| over.set(Some(Over::Delete(Box::new(r)))) } }
                }
                Some(Over::Delete(row)) => {
                    let (pid, id, version, label) = (row.project_id, row.id, row.version, row.item_name.clone());
                    rsx! {
                        DeleteDialog {
                            title: format!("Delete \u{201c}{label}\u{201d}?"),
                            path: format!("/financial/projects/{pid}/purchases/delete"),
                            version: version,
                            items: vec![VersionedId { id, version }],
                            undo_label: label.clone(),
                            on_done: move |gone: bool| {
                                over.set(None);
                                if gone {
                                    tape.write().retain(|s| s.id != id);
                                    refresh();
                                }
                            },
                        }
                    }
                }
                None => rsx! {},
            }
        }
    }
}

/// Shrinks the pictures and puts them in the queue (the browser applies a photo's orientation when it draws).
async fn add_files(mut queue: Signal<Queue>, mut next_key: Signal<u32>, mut problem: Signal<Option<String>>, files: Vec<web_sys::File>) {
    problem.set(None);
    for f in files {
        match media_canvas::shrink_image(&f).await {
            Ok(data_url) => {
                let key = *next_key.peek() + 1;
                next_key.set(key);
                queue.write().add(Shot::new(key, f.name(), data_url));
            }
            Err(e) => problem.set(Some(format!("{}: {e}", f.name()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(key: u32) -> Shot {
        Shot::new(key, format!("p{key}.png"), "data:image/png;base64,AA==".into())
    }

    fn saved(n: u128, project: u128, name: &str, cents: i64) -> Saved {
        Saved { id: Uuid::from_u128(n), project: Uuid::from_u128(project), project_name: name.into(), item: format!("item {n}"), cents, files: vec![] }
    }

    fn queue_of(n: u32) -> Queue {
        let mut q = Queue::default();
        (1..=n).for_each(|k| q.add(shot(k)));
        q
    }

    fn keys(q: &Queue) -> Vec<u32> {
        q.shots.iter().map(|s| s.key).collect()
    }

    fn charge(amount: &str, paid: bool) -> ChargeInput {
        ChargeInput { id: None, date: None, description: "Hauling".into(), amount: amount.into(), paid }
    }

    #[test]
    fn adding_keeps_the_first_picture_open_and_previous_and_next_wrap() {
        let mut q = queue_of(3);
        assert_eq!((keys(&q), q.current().map(|s| s.key)), (vec![1, 2, 3], Some(1)));
        q.step(-1);
        assert_eq!(q.current().map(|s| s.key), Some(3), "previous from the first goes to the last");
        q.step(1);
        assert_eq!(q.current().map(|s| s.key), Some(1), "next from the last goes to the first");
        assert!(Queue::default().current().is_none());
    }

    #[test]
    fn skip_moves_the_open_picture_to_the_end_and_shows_the_next() {
        let mut q = queue_of(3);
        q.skip();
        assert_eq!((keys(&q), q.current().map(|s| s.key)), (vec![2, 3, 1], Some(2)));
        q.step(1);
        q.skip();
        assert_eq!((keys(&q), q.current().map(|s| s.key)), (vec![2, 1, 3], Some(1)), "a middle picture skipped: the one that followed it shows");
        let mut last = queue_of(3);
        last.step(-1);
        last.skip();
        assert_eq!((keys(&last), last.current().map(|s| s.key)), (vec![1, 2, 3], Some(1)), "the last one skipped stays last and the first shows");
        let mut one = queue_of(1);
        one.skip();
        assert_eq!(keys(&one), vec![1], "a single picture stays");
    }

    #[test]
    fn removing_the_open_picture_shows_the_one_after_it_and_removing_an_earlier_one_keeps_the_open_one() {
        let mut q = queue_of(4);
        q.step(1);
        q.remove(2);
        assert_eq!((keys(&q), q.current().map(|s| s.key)), (vec![1, 3, 4], Some(3)));
        q.step(1);
        q.remove(1);
        assert_eq!((keys(&q), q.current().map(|s| s.key)), (vec![3, 4], Some(4)), "an earlier removal doesn't move the open picture");
        q.remove(4);
        assert_eq!(q.current().map(|s| s.key), Some(3), "removing the last open picture wraps to the first");
        q.remove(3);
        assert!(q.shots.is_empty() && q.current().is_none());
        q.remove(99);
    }

    #[test]
    fn a_failed_attach_keeps_the_picture_and_marks_it_and_a_retry_only_attaches() {
        let mut q = queue_of(2);
        assert_eq!(plan(q.current().unwrap()), Plan::Create, "a new picture makes a purchase");
        q.saved(1, saved(7, 1, "Villa", 100));
        q.fail(1, "That picture is already attached to another purchase.".into(), true);
        let s = q.current().unwrap();
        assert_eq!(keys(&q), vec![1, 2], "the picture is still in the queue");
        assert_eq!((s.error.as_deref(), s.duplicate), (Some("That picture is already attached to another purchase."), true));
        assert_eq!(plan(s), Plan::AttachOnly(Uuid::from_u128(7)), "the next save attaches to the purchase it made, with no second purchase");
        assert_eq!(plan(&q.shots[1]), Plan::Create, "the other picture is unaffected");
    }

    #[test]
    fn rotating_turns_a_quarter_at_a_time_and_comes_back_after_four() {
        let mut q = queue_of(1);
        for want in [1, 2, 3, 0] {
            q.rotate_current();
            assert_eq!(q.current().unwrap().turn, want);
        }
    }

    #[test]
    fn the_payment_default_follows_the_stage_and_the_engines_effective_price() {
        let none: &[ChargeInput] = &[];
        assert_eq!(default_pay(Stage::Paid, "1,000", "100", none), "\u{20b1}900.00", "price minus discount");
        assert_eq!(default_pay(Stage::Paid, "1,000", "100", &[charge("200", true)]), "\u{20b1}1,100.00", "plus the charges, as the engine counts them");
        assert_eq!(default_pay(Stage::Paid, "1,000", "100", &[charge("200", false)]), "\u{20b1}1,100.00", "an unpaid charge is still part of the price");
        assert_eq!(default_pay(Stage::Deposit, "1,000", "", none), "", "a down payment is typed, never guessed");
        assert_eq!(default_pay(Stage::Delivered, "1,000", "", none), "");
        assert_eq!(default_pay(Stage::Quote, "1,000", "", none), "");
        assert_eq!(default_pay(Stage::Paid, "", "", none), "", "no price, no payment");
        assert_eq!(default_pay(Stage::Paid, "abc", "", none), "", "an unreadable price gives nothing");
    }

    #[test]
    fn the_form_puts_the_payment_where_its_stage_says() {
        let form = |stage, pay: &str| Form { item: "Cement".into(), supplier: "Holcim".into(), actual: "1,000".into(), discount: String::new(), delivery: "2026-03-01".into(), stage, pay: pay.into(), links: vec![], charges: vec![] };
        let paid = form(Stage::Paid, "1000").input();
        assert_eq!((paid.full.as_str(), paid.down.as_str(), paid.full_includes_charges), ("1000", "", true));
        let deposit = form(Stage::Deposit, "300").input();
        assert_eq!((deposit.down.as_str(), deposit.full.as_str(), deposit.full_includes_charges), ("300", "", false));
        for s in [Stage::Quote, Stage::Delivered] {
            let i = form(s, "999").input();
            assert_eq!((i.down.as_str(), i.full.as_str()), ("", ""), "{s:?} takes no payment");
        }
        assert_eq!(paid.delivery_date, parse_day("2026-03-01"));
        let l = live(&paid).unwrap();
        assert_eq!((l.effective, l.paid, l.balance, l.stage), (Cents(100_000), Cents(100_000), Cents(0), Stage::Paid), "the engine reads the default as fully paid");
    }

    #[test]
    fn the_tape_totals_and_groups_by_project_in_the_order_first_seen() {
        let tape = vec![saved(1, 10, "Villa", 150_000), saved(2, 20, "Clinic", 20_000), saved(3, 10, "Villa", 50_000)];
        assert_eq!(tape_total(&tape), Cents(220_000));
        let by = tape_by_project(&tape);
        assert_eq!(by, vec![("Villa".to_string(), 2, Cents(200_000)), ("Clinic".to_string(), 1, Cents(20_000))]);
        assert_eq!(tape_total(&[]), Cents(0));
        assert!(tape_by_project(&[]).is_empty());
    }

    #[test]
    fn the_summary_text_names_the_count_the_total_and_each_project() {
        let tape = vec![saved(1, 10, "Villa", 150_000), saved(2, 20, "Clinic", 20_000)];
        assert_eq!(
            tape_summary(&tape),
            "Receipts encoded this session: 2 receipts, \u{20b1}1,700.00\nVilla: 1 receipt, \u{20b1}1,500.00\nClinic: 1 receipt, \u{20b1}200.00"
        );
        assert_eq!(tape_summary(&[]), "Receipts encoded this session: 0 receipts, \u{20b1}0.00");
    }

    #[test]
    fn the_tape_survives_a_round_trip_through_storage_text() {
        let s = Saved { files: vec![], ..saved(1, 10, "Villa", 5) };
        let back: Vec<Saved> = serde_json::from_str(&serde_json::to_string(&vec![s.clone()]).unwrap()).unwrap();
        assert_eq!(back, vec![s]);
        let old: Vec<Saved> = serde_json::from_str(r#"[{"id":"00000000-0000-0000-0000-000000000001","project":"00000000-0000-0000-0000-00000000000a","project_name":"V","item":"i","cents":1}]"#).unwrap();
        assert!(old[0].files.is_empty(), "a tape without files still reads");
    }

    #[test]
    fn the_page_keys_are_one_table_and_none_of_them_is_the_undo_key() {
        assert_eq!(act_for("ctrl+enter"), Some(Act::Save));
        assert_eq!(act_for("alt+keys"), Some(Act::Skip));
        assert_eq!(act_for("alt+keyr"), Some(Act::Rotate));
        assert_eq!(act_for("alt+arrowleft"), Some(Act::Prev));
        assert_eq!(act_for("alt+arrowright"), Some(Act::Next));
        for undo in ["ctrl+keyz", "ctrl+keyy", "enter", "alt+enter", ""] {
            assert_eq!(act_for(undo), None, "{undo} isn't ours");
        }
        assert!(keys_script().contains("alt+keyr"), "the listener is built from the table");
    }
}

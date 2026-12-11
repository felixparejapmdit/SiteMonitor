//! The guide engine (UX.md §7): one spotlight walkthrough that runs two kinds of tour. "Getting started" is
//! role-aware, offered once after first sign-in. Page tours come from the registry in `tutorials.rs`, started
//! with the Page guide button or from the User Guide library. A tour only points: it may open a page or a tab,
//! but it never saves, sends or changes a record. A step whose control isn't on screen (not granted, nothing
//! waiting, or hidden at this width) is skipped.

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use shared::{Permission, UserRole};
use wasm_bindgen::JsCast;

use crate::components::dialog_focus::{trap_tab, use_dialog_focus};
use crate::components::ui::{Icon, PAGE_TABS};
use crate::state::{use_app, AppState};
use crate::views::job_orders::{approves, prints};
use crate::Route;

/// The tour that is running, if any.
pub static TOUR: GlobalSignal<Option<Tour>> = Signal::global(|| None);
/// The User Guide library is open.
pub static LIBRARY: GlobalSignal<bool> = Signal::global(|| false);
/// How many routed shells host the library (the portal has none, so its User Guide starts Getting started).
static HOSTED: GlobalSignal<u32> = Signal::global(|| 0);

/// The Getting started tour's id; its steps are built from the person's permissions when it starts.
pub const WELCOME: &str = "welcome";

/// One tour: Getting started, or a page's tutorial from the registry.
#[derive(Clone, PartialEq)]
pub struct Tour {
    pub id: &'static str,
    /// Raised when a tutorial changes, so the library shows it as not yet done.
    pub version: u32,
    pub title: &'static str,
    pub about: &'static str,
    pub steps: Vec<Step>,
}

/// shortcut: remembered per account on this device (local storage), not across devices; move it to the
/// account's stored preferences if people ask for the offer to follow them.
fn key(app: AppState) -> Option<String> {
    app.current_user.read().as_ref().map(|u| format!("sm-guide:{}", u.id))
}

/// Finished, skipped or dismissed: the offer doesn't come back (the User Guide button still replays it).
fn seen(app: AppState) -> bool {
    key(app).and_then(|k| crate::util::storage_get(&k)).is_some()
}

fn remember(app: AppState, how: &str) {
    if let Some(k) = key(app) {
        crate::util::storage_set(&k, how);
    }
}

/// A page tour finished at this version, on this device.
fn done_key(app: AppState, id: &str) -> Option<String> {
    app.current_user.read().as_ref().map(|u| format!("sm-tour:{}:{id}", u.id))
}

pub fn finished(app: AppState, id: &str, version: u32) -> bool {
    done_key(app, id).and_then(|k| crate::util::storage_get(&k)) == Some(version.to_string())
}

/// Where a step's control lives: open that page or tab first. Only navigation and tab choice: nothing is saved.
#[derive(Clone, PartialEq)]
pub enum Go {
    Stay,
    Operations(&'static str),
    Workforce(&'static str),
    Portal(&'static str),
    /// The first project on the VIP's overview (its published reports live on the project page).
    FirstProject,
    /// A page's tab, by its `PAGE_TABS` key and name.
    Tab(&'static str, &'static str),
    /// A route (tabs chosen by the address, such as Infractions' `?tab=`).
    Nav(Route),
}

#[derive(Clone, PartialEq)]
pub struct Step {
    pub go: Go,
    /// CSS selectors; the first one on screen is highlighted.
    pub targets: &'static [&'static str],
    pub title: &'static str,
    pub body: &'static str,
}

const fn step(go: Go, targets: &'static [&'static str], title: &'static str, body: &'static str) -> Step {
    Step { go, targets, title, body }
}

/// The steps for what this person may do, in order. Nothing here grants anything: each control is
/// already gated by the same permission, and the server checks every request again.
fn steps(app: AppState) -> Vec<Step> {
    let mut v = Vec::new();
    match app.role() {
        Some(UserRole::Maytungkulin) => {
            v.push(step(Go::Portal("My Job Orders"), &["[data-testid='portal-today']"], "Your job orders", "Today's and tomorrow's job orders. Only yours are shown here."));
            v.push(step(Go::Portal("My Job Orders"), &["[data-testid='portal-jo-ask']"], "Ask for a printed job order", "Choose the date and ask. The office approves it and prints it for you."));
            v.push(step(Go::Portal("My Job Orders"), &["[data-testid='portal-jo-requests']"], "Your requests", "Each request shows whether it is waiting, approved or turned down."));
            v.push(step(Go::Portal("My Profile"), &["[data-testid='portal-details']"], "Your personal information", "Update your own details here."));
            v.push(step(Go::Portal("My Profile"), &["[data-testid='portal-profile-requests']", "[data-testid='portal-profile-send']"], "Changes wait for approval", "Changes to sensitive details go to the office first. Nothing changes until they approve, and you'll get a notice either way."));
        }
        Some(UserRole::VipClient) => {
            v.push(step(Go::Stay, &["[data-testid='capital-card']"], "Your projects", "Each project shows its progress. Open one to see its timeline and photos."));
            v.push(step(Go::FirstProject, &["[data-testid='published-reports']"], "Published reports", "The construction team's published progress reports for this project, read-only."));
            if app.can(Permission::AccessFinancial) {
                v.push(step(Go::Stay, &["[data-testid='sidebar'] a[href='/financial']"], "Financial", "Budgets and purchases for your projects, to read. Nothing there can be changed from your account."));
            }
        }
        Some(_) => {
            v.push(step(Go::Stay, &["[data-testid='workspace-switcher']"], "Your workspaces", "Switch between the workspaces open to you. Each one shows only its own pages and records."));
            if prints(app) {
                v.push(step(Go::Stay, &["[data-testid='jo-quick']"], "Job Orders", "Opens job orders from any page. Press J anywhere for the same."));
            }
            if approves(app) {
                v.push(step(Go::Stay, &["[data-testid='jo-quick-count']"], "Waiting for you", "This number counts the print requests waiting for your decision."));
                v.push(step(Go::Stay, &["[data-testid='jo-approvals']"], "Print approval queue", "Approve or reject each request here. A request you made yourself is decided by someone else."));
            }
            if app.can(Permission::ManageWorkforce) {
                v.push(step(Go::Operations("Encoder"), &["[data-testid='qa-create-jo']"], "Create a job order", "Starts a job order in the encoder: fill the group's area, project and task, then print."));
                v.push(step(Go::Operations("Encoder"), &["[data-testid='encoder-today']"], "Today and Tomorrow", "Today updates and re-issues today's job orders. Tomorrow encodes ahead."));
                v.push(step(Go::Operations("Encoder"), &["[data-testid='qa-update-worker']"], "Update worker information", "Find anyone by name or A# and edit their details. Each row's name and Edit info do the same."));
            }
            if prints(app) {
                let (title, body) = if approves(app) {
                    ("Print job orders", "Choose the job orders and print them directly.")
                } else {
                    ("Print approval requests", "Choose the job orders and ask an approver. The request's status shows here, and you'll get a notice when they answer.")
                };
                v.push(step(Go::Operations("Print"), &["[data-testid='jo-toolbar']"], title, body));
            }
            if app.can(Permission::ManageWorkforce) {
                v.push(step(Go::Workforce("Profile Requests"), &["[data-testid='tab-Profile Requests']"], "Personal information changes", "Workers' changes to their own details wait here for approval."));
            }
        }
        None => {}
    }
    v
}

/// Starts Getting started ("Show me around", and the portal's User Guide).
pub fn start() {
    start_tour(Tour { id: WELCOME, version: 1, title: "Getting started", about: "", steps: vec![] });
}

pub fn start_tour(t: Tour) {
    *TOUR.write() = Some(t);
}

/// The User Guide button: the library where the app shell hosts it, otherwise Getting started.
/// For a menu that has just closed: the library opens once the menu is gone (on the root scope, which outlives it).
pub fn open_user_guide_soon() {
    dioxus::core::spawn_forever(async {
        TimeoutFuture::new(60).await;
        open_user_guide();
    });
}
pub fn open_user_guide() {
    if *HOSTED.peek() > 0 {
        *LIBRARY.write() = true;
    } else {
        start();
    }
}

fn here() -> String {
    crate::util::window().location().pathname().unwrap_or_default()
}

fn here_full() -> String {
    let l = crate::util::window().location();
    format!("{}{}", l.pathname().unwrap_or_default(), l.search().unwrap_or_default())
}

/// The first element matching `sel` that is on screen (hidden copies, such as print-only titles, are passed over).
fn visible(sel: &str) -> Option<web_sys::Element> {
    let all = crate::util::window().document()?.query_selector_all(sel).ok()?;
    (0..all.length()).filter_map(|i| all.item(i)?.dyn_into::<web_sys::Element>().ok()).find(|el| {
        let r = el.get_bounding_client_rect();
        r.width() > 0.0 && r.height() > 0.0
    })
}

fn find(s: &Step) -> Option<web_sys::Element> {
    s.targets.iter().find_map(|t| visible(t))
}

fn measure(el: &web_sys::Element) -> (f64, f64, f64, f64) {
    let r = el.get_bounding_client_rect();
    (r.left(), r.top(), r.width(), r.height())
}

fn reveal(el: &web_sys::Element) {
    let o = web_sys::ScrollIntoViewOptions::new();
    o.set_block(web_sys::ScrollLogicalPosition::Center);
    o.set_inline(web_sys::ScrollLogicalPosition::Nearest);
    el.scroll_into_view_with_scroll_into_view_options(&o);
}

/// The first-sign-in offer, shown on the overview (and the portal) until the guide is finished or set aside.
#[component]
pub fn GuideOffer() -> Element {
    let app = use_app();
    let mut gone = use_signal(|| false);
    if gone() || TOUR().is_some() || seen(app) || steps(app).is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "card p-4 mb-5 flex flex-wrap items-center gap-3 no-print", role: "region", "aria-label": "Guide", "data-testid": "guide-offer",
            Icon { name: "map" }
            p { class: "text-sm flex-1 min-w-[12rem]", "New here? A short guide points out what you can do. Nothing is changed while it runs." }
            button { class: "btn-primary", "data-testid": "guide-start", onclick: move |_| start(), "Show me around" }
            button {
                class: "btn-ghost",
                "data-testid": "guide-later",
                onclick: move |_| {
                    remember(app, "dismissed");
                    gone.set(true);
                },
                "Not now"
            }
        }
    }
}

/// The overlay, mounted once in the app shell and once in the portal. `routed`: inside the router,
/// so steps on other pages can be opened.
#[component]
pub fn Guide(#[props(default)] routed: bool) -> Element {
    let Some(t) = TOUR() else {
        return rsx! {};
    };
    rsx! { GuideRun { key: "{t.id}", routed, tour: t } }
}

#[component]
fn GuideRun(routed: bool, tour: Tour) -> Element {
    use_dialog_focus();
    let app = use_app();
    let nav = if routed { Some(use_navigator()) } else { None };
    let (id, version) = (tour.id, tour.version);
    let list = use_hook(|| if tour.id == WELCOME { steps(app) } else { tour.steps.clone() });
    let total = list.len();
    let mut at = use_signal(|| 0usize);
    // Steps shown so far (Back returns through these) and steps found missing (left out of the count).
    let mut shown = use_signal(Vec::<usize>::new);
    let mut missing = use_signal(Vec::<usize>::new);
    // The highlighted control's box, with the step it belongs to (never drawn for another step).
    let mut rect = use_signal(|| None::<(usize, (f64, f64, f64, f64))>);

    // Getting started remembers its answer (the overview offer); a page tour remembers only that it was finished.
    let close = move |how: &'static str| {
        if id == WELCOME {
            remember(app, how);
        } else if how == "done" {
            if let Some(k) = done_key(app, id) {
                crate::util::storage_set(&k, &version.to_string());
            }
        }
        *TOUR.write() = None;
    };

    // Each step: open its page or tab, wait for its control, then highlight it (or move on without it).
    let steps_for_effect = list.clone();
    use_effect(move || {
        let i = at();
        let Some(s) = steps_for_effect.get(i).cloned() else {
            return;
        };
        rect.set(None);
        match s.go.clone() {
            Go::Stay => {}
            Go::Tab(page, tab) => {
                PAGE_TABS.write().insert(page, tab);
            }
            Go::Nav(r) => {
                if let Some(n) = nav {
                    if here_full() != r.to_string() {
                        n.push(r);
                    }
                }
            }
            Go::Operations(tab) => {
                PAGE_TABS.write().insert("operations", tab);
                if let Some(n) = nav {
                    if here() != "/operations" {
                        n.push(Route::Operations {});
                    }
                }
            }
            Go::Workforce(tab) => {
                PAGE_TABS.write().insert("workforce", tab);
                if let Some(n) = nav {
                    if here() != "/workforce" {
                        n.push(Route::Workforce {});
                    }
                }
            }
            Go::Portal(tab) => {
                PAGE_TABS.write().insert("portal", tab);
            }
            Go::FirstProject => {
                let id = crate::util::window()
                    .document()
                    .and_then(|d| d.query_selector("[data-testid='capital-card']").ok().flatten())
                    .and_then(|a| a.get_attribute("href"))
                    .and_then(|h| h.trim_start_matches("/projects/").parse::<uuid::Uuid>().ok());
                if let (Some(n), Some(id)) = (nav, id) {
                    n.push(Route::Project { id });
                }
            }
        }
        // A page tour's first step waits longer: the library may have just opened its page. Getting started
        // runs on a loaded page, where several steps in a row may be absent (nothing waiting, no workspaces).
        let tries = if i == 0 && id != WELCOME { 40 } else { 14 };
        spawn(async move {
            for k in 0..tries {
                TimeoutFuture::new(120).await;
                if *at.peek() != i {
                    return;
                }
                // A page with no heading (an empty state) still gets its introduction, on the page's main area.
                let fallback = || if k + 1 == tries && i == 0 && id != WELCOME { visible("#main-content") } else { None };
                if let Some(el) = find(&s).or_else(fallback) {
                    reveal(&el);
                    TimeoutFuture::new(160).await;
                    if *at.peek() == i {
                        rect.set(Some((i, measure(&el))));
                        if shown.peek().last() != Some(&i) {
                            shown.write().push(i);
                        }
                    }
                    return;
                }
            }
            // Not on screen: leave it out and move on.
            if *at.peek() != i {
                return;
            }
            if !missing.peek().contains(&i) {
                missing.write().push(i);
            }
            if i + 1 >= total {
                close("done");
            } else {
                at.set(i + 1);
            }
        });
    });

    // Follow the control when the page scrolls or the window is resized.
    let steps_for_follow = list.clone();
    use_future(move || {
        let steps = steps_for_follow.clone();
        async move {
            loop {
                TimeoutFuture::new(300).await;
                if rect.peek().is_none() {
                    continue;
                }
                let i = *at.peek();
                if let Some(el) = steps.get(i).and_then(find) {
                    let r = Some((i, measure(&el)));
                    if r != *rect.peek() {
                        rect.set(r);
                    }
                }
            }
        }
    });

    if total == 0 {
        return rsx! {};
    }
    let i = at().min(total - 1);
    let s = list[i].clone();
    let last = i + 1 == total;
    // Back returns to the step shown before this one; Next moves on (skipping what isn't on screen).
    let prev = shown().iter().rev().find(|&&k| k != i).copied();
    let mut go = move |d: i32| {
        // A button that just became disabled (Back on the first step) drops focus: keep it in the guide.
        document::eval("setTimeout(() => { const d = document.querySelector('[data-testid=guide]'); if (d && !d.contains(document.activeElement)) d.focus(); }, 0)");
        if d < 0 {
            if let Some(p) = prev {
                let keep = shown.peek().iter().position(|&k| k == p).map_or(0, |n| n + 1);
                shown.write().truncate(keep);
                at.set(p);
            }
        } else if i + 1 >= total {
            close("done");
        } else {
            at.set(i + 1);
        }
    };
    let count = total - missing().len().min(total);
    let n = shown().iter().position(|&k| k == i).map_or(shown().len() + 1, |p| p + 1).min(count.max(1));
    let win = crate::util::window();
    let vw = win.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1024.0);
    let vh = win.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(768.0);
    // Below the control when there's room, otherwise above it; a control taller than the window gets the card
    // at the window's foot, over it. Phones get a full-width card.
    let spot = rect().filter(|(k, _)| *k == i).map(|(_, r)| r);
    let tip_style = match spot {
        Some((x, y, w, h)) => {
            let vertical = if y + h + 240.0 < vh {
                format!("top:{}px;bottom:auto;", y + h + 14.0)
            } else if y > 240.0 {
                format!("top:auto;bottom:{}px;", vh - y + 14.0)
            } else {
                "top:auto;bottom:12px;".to_string()
            };
            if vw < 640.0 {
                format!("{vertical}left:12px;right:12px;width:auto;transform:none;")
            } else {
                let tw = 352.0_f64.min(vw - 24.0);
                let left = (x + w / 2.0 - tw / 2.0).clamp(12.0, (vw - tw - 12.0).max(12.0));
                format!("{vertical}left:{left}px;right:auto;width:{tw}px;transform:none;")
            }
        }
        // Every branch sets all six properties: Dioxus updates a style declaration by declaration,
        // so one left out would keep its old value (a stale transform pushed the card off a phone's screen).
        None => "left:50%;right:auto;top:50%;bottom:auto;transform:translate(-50%,-50%);width:min(22rem,calc(100vw - 24px));".to_string(),
    };
    rsx! {
        div {
            class: "fixed inset-0 z-[80] no-print",
            role: "dialog",
            "aria-modal": "true",
            "aria-labelledby": "guide-title",
            "aria-describedby": "guide-body",
            tabindex: "-1",
            "data-testid": "guide",
            onmounted: move |e| {
                if let Some(el) = e.data().downcast::<web_sys::Element>().and_then(|el| el.clone().dyn_into::<web_sys::HtmlElement>().ok()) {
                    let _ = el.focus();
                }
            },
            onkeydown: move |e: KeyboardEvent| {
                match e.key() {
                    Key::Escape => close("dismissed"),
                    Key::ArrowRight => go(1),
                    Key::ArrowLeft => go(-1),
                    _ => trap_tab(&e),
                }
            },
            // Catches clicks so nothing on the page is changed while the guide runs.
            div { class: "absolute inset-0" }
            if let Some((x, y, w, h)) = spot {
                div { class: "guide-spot absolute rounded-lg pointer-events-none", "data-testid": "guide-spot",
                    style: "left:{x - 6.0}px;top:{y - 6.0}px;width:{w + 12.0}px;height:{h + 12.0}px;" }
            } else {
                div { class: "absolute inset-0 bg-scrim/40" }
            }
            div { class: "card absolute p-4 pt-3 space-y-2 shadow-pop", style: "{tip_style}", "data-testid": "guide-tip", "aria-live": "polite",
                div { class: "flex items-center gap-2",
                    p { class: "eyebrow flex-1", "data-testid": "guide-count", "Step {n} of {count}" }
                    button { class: "btn-icon btn-ghost h-8 w-8", "aria-label": "Close the guide", title: "Close (Esc)", "data-testid": "guide-dismiss",
                        onclick: move |_| close("dismissed"), Icon { name: "x" } }
                }
                h2 { id: "guide-title", class: "font-semibold text-ink", "{s.title}" }
                p { id: "guide-body", class: "text-sm text-muted", "{s.body}" }
                div { class: "flex gap-1 py-1", "aria-hidden": "true",
                    for k in 0..count {
                        span { key: "{k}", class: if k + 1 == n { "h-1.5 w-4 rounded-full bg-accent" } else { "h-1.5 w-1.5 rounded-full bg-line" } }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    button { class: "btn-ghost", "data-testid": "guide-skip", onclick: move |_| close("skipped"), "Skip tour" }
                    span { class: "flex-1" }
                    // aria-disabled, not disabled: a disabled button would drop the keyboard focus out of the guide.
                    button { class: if prev.is_none() { "btn-secondary opacity-50 cursor-not-allowed" } else { "btn-secondary" }, "data-testid": "guide-back",
                        "aria-disabled": if prev.is_none() { "true" } else { "false" }, onclick: move |_| go(-1), "Back" }
                    // One button that becomes Finish, so the focus stays on it.
                    button { class: "btn-primary", "data-testid": if last { "guide-finish" } else { "guide-next" },
                        onclick: move |_| if last { close("done") } else { go(1) }, if last { "Finish" } else { "Next" } }
                }
            }
        }
    }
}

/// Starts the open page's tutorial. Shown only where the registry has one; `compact` is the icon form
/// (folded sidebar, phone top bar), with the same accessible name.
#[component]
pub fn PageGuideButton(#[props(default)] compact: bool) -> Element {
    let route = use_route::<Route>();
    let Some(t) = crate::components::tutorials::for_route(&route) else {
        return rsx! {};
    };
    let tip = format!("Page guide: {}", t.title);
    if compact {
        return rsx! {
            button { class: "btn-icon btn-ghost", title: "{tip}", "aria-label": "Page guide", "data-testid": "page-guide-open",
                onclick: move |_| start_tour(t.clone()), Icon { name: "info" } }
        };
    }
    rsx! {
        button { class: "btn-ghost h-9 px-2 w-full justify-start", title: "{tip}", "data-testid": "page-guide-open",
            onclick: move |_| start_tour(t.clone()),
            Icon { name: "info" }
            "Page guide"
        }
    }
}

/// Hosts the User Guide library in the app shell (mounted once). While it is mounted, User Guide opens the
/// library; the portal has none, so its User Guide starts Getting started.
#[component]
pub fn GuideLibrary() -> Element {
    use_hook(|| *HOSTED.write() += 1);
    use_drop(|| *HOSTED.write() -= 1);
    let nav = use_navigator();
    // Runs in this (lasting) scope: the library closes first, so its focus returns to User Guide, then the
    // page opens and the tour starts on the next tick, remembering User Guide as where Escape goes back to.
    let begin = use_callback(move |(t, to): (Tour, Option<Route>)| {
        *LIBRARY.write() = false;
        if let Some(r) = to {
            if here_full() != r.to_string() {
                nav.push(r);
            }
        }
        spawn(async move {
            TimeoutFuture::new(80).await;
            start_tour(t);
        });
    });
    if !LIBRARY() {
        return rsx! {};
    }
    rsx! { LibraryModal { begin } }
}

#[component]
fn LibraryModal(begin: Callback<(Tour, Option<Route>)>) -> Element {
    let app = use_app();
    let mut query = use_signal(String::new);
    let q = query().trim().to_lowercase();
    let groups: Vec<(String, Vec<crate::components::tutorials::Entry>)> = crate::components::tutorials::library(app)
        .into_iter()
        .map(|(g, list)| {
            let list = list.into_iter().filter(|e| q.is_empty() || format!("{} {} {}", g, e.tour.title, e.tour.about).to_lowercase().contains(&q)).collect::<Vec<_>>();
            (g, list)
        })
        .filter(|(_, list)| !list.is_empty())
        .collect();
    let welcome = Tour { id: WELCOME, version: 1, title: "Getting started", about: "", steps: vec![] };
    rsx! {
        crate::components::ui::Modal { title: "User Guide", wide: true, on_close: move |_| *LIBRARY.write() = false,
            div { class: "space-y-4", "data-testid": "guide-library",
                div { class: "card p-3 flex flex-wrap items-center gap-3",
                    div { class: "flex-1 min-w-[12rem]",
                        p { class: "font-medium text-ink", "Getting started" }
                        p { class: "text-sm text-muted", "A short tour of what you can do, built from your own access." }
                    }
                    button { class: "btn-primary", "data-testid": "guide-lib-welcome", onclick: move |_| begin.call((welcome.clone(), None)), "Start" }
                }
                p { class: "text-sm text-muted",
                    "Each page also has a Page guide: open the page and press Page guide. Guides only point at controls; they never save or change anything. Other workspaces' guides appear after you switch to them."
                }
                input { class: "field w-full", r#type: "search", placeholder: "Find a page guide", "aria-label": "Find a page guide", "data-testid": "guide-lib-search",
                    value: "{query}", oninput: move |e| query.set(e.value()) }
                if groups.is_empty() {
                    p { class: "text-sm text-muted", "data-testid": "guide-lib-none", "No page guide matches." }
                }
                for (group, list) in groups {
                    section { key: "{group}", "data-testid": "guide-lib-group",
                        h3 { class: "eyebrow mb-1", "{group}" }
                        ul { class: "divide-y divide-line",
                            for e in list {
                                li { key: "{e.tour.id}", class: "py-2 flex flex-wrap items-center gap-3", "data-testid": "guide-lib-item", "data-id": e.tour.id,
                                    div { class: "flex-1 min-w-[12rem]",
                                        p { class: "text-sm font-medium text-ink", "{e.tour.title}" }
                                        p { class: "text-xs text-muted", "{e.tour.about}" }
                                        if e.open.is_none() {
                                            p { class: "text-xs text-muted", "{e.note}" }
                                        }
                                    }
                                    if finished(app, e.tour.id, e.tour.version) {
                                        span { class: "pill", "data-testid": "guide-lib-done", "Done" }
                                    }
                                    if let Some(to) = e.open.clone() {
                                        button { class: "btn-secondary", "data-testid": "guide-lib-{e.tour.id}", "aria-label": "Start the {e.tour.title} guide",
                                            onclick: {
                                                let t = e.tour.clone();
                                                move |_| begin.call((t.clone(), Some(to.clone())))
                                            },
                                            "Start"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

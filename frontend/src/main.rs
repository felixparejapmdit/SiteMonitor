//! SiteMonitor — the estate's two-sided Progressive Web App.
//!
//! * Side A "The Showcase": a calm, document-like portal for the owner.
//! * Side B "The Engine": a fast field tool for the office and site team.

mod api;
mod components;
#[cfg(test)]
mod design_guard;
mod services;
mod shortcuts;
mod state;
mod util;
mod views;

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use shared::*;
use uuid::Uuid;

use components::dialog_focus::{trap_tab, use_dialog_focus};
use components::toast::ToastHost;
use std::collections::{HashMap, HashSet};

use components::ui::{current_tab, Avatar, Icon, Modal, PAGE_TABS};
use services::{live, sync};
use state::{use_app, AppState};
use views::{
    access::AccessView, auth::{AccountActions, ForcedPasswordChange, LoginPage},
    admin_map_studio::MapStudio, agenda_view::AgendaView, archive::ArchiveView, home::HomeView, people::PeopleView, settings::SettingsView,
    staff::{asset_ops::EquipmentView, decision_pipeline::DecisionsView, manpower_manager::CrewView},
    vip::handover_page::HandoverPage, vip::project_document::{ProjectPage, ZonePage},
};

const TAILWIND: dioxus::prelude::Asset = asset!("/assets/tailwind.css");

#[rustfmt::skip]
#[derive(Routable, Clone, PartialEq, Debug)]
pub enum Route {
    #[layout(Shell)]
        #[route("/")]
        Home {},
        #[route("/zones/:id")]
        Zone { id: Uuid },
        #[route("/projects/:id")]
        Project { id: Uuid },
        #[route("/projects/:id/reports/:pid")]
        ProjectReport { id: Uuid, pid: Uuid },
        #[route("/construction/projects")]
        ConstructionProjects {},
        #[route("/construction/daily")]
        ConstructionDaily {},
        #[route("/construction/projects/:id/daily/:date")]
        ConstructionDay { id: Uuid, date: chrono::NaiveDate },
        #[route("/construction/projects/:id/daily/:date/form")]
        ConstructionPaperForm { id: Uuid, date: chrono::NaiveDate },
        #[route("/construction/reports")]
        ConstructionReports {},
        #[route("/construction/materials")]
        ConstructionMaterials {},
        #[route("/construction/projects/:id/schedule")]
        ConstructionSchedule { id: Uuid },
        #[route("/construction/reports/print/:period/:day")]
        ConstructionReportsPrint { period: String, day: chrono::NaiveDate },
        #[route("/construction/publications/:id/print")]
        ConstructionPublicationPrint { id: Uuid },
        #[route("/handover/:id")]
        Handover { id: Uuid },
        #[route("/agenda")]
        Agenda {},
        #[route("/crew")]
        Crew {},
        #[route("/equipment")]
        Equipment {},
        #[route("/decisions")]
        Decisions {},
        #[route("/map-studio")]
        Studio {},
        #[route("/people")]
        People {},
        #[route("/assignments")]
        Assignments {},
        #[route("/personnel")]
        Personnel {},
        #[route("/workforce")]
        Workforce {},
        #[route("/workforce/dashboard")]
        WorkforceDashboard {},
        #[route("/infractions?:tab")]
        Infractions { tab: String },
        #[route("/infractions/cases/:id")]
        InfractionCase { id: Uuid },
        #[route("/infractions/statements/:id")]
        InfractionStatement { id: Uuid },
        #[route("/infractions/people/:id")]
        InfractionPerson { id: Uuid },
        #[route("/infractions/print/cases/:id")]
        InfractionPrintCase { id: Uuid },
        #[route("/infractions/print/people/:id")]
        InfractionPrintPerson { id: Uuid },
        #[route("/infractions/print/statements/:id")]
        InfractionPrintStatement { id: Uuid },
        #[route("/operations")]
        Operations {},
        #[route("/clinic")]
        Clinic {},
        #[route("/access")]
        Access {},
        #[route("/settings")]
        Settings {},
        #[route("/archive")]
        Archive {},
        #[route("/financial")]
        Financial {},
        #[route("/financial/projects/:id")]
        FinancialProject { id: Uuid },
        #[route("/financial/projects/:id/costing")]
        FinancialCosting { id: Uuid },
        #[route("/financial/open/:section")]
        FinancialOpen { section: String },
        #[route("/financial/encode?:project")]
        FinancialEncode { project: String },
        #[route("/financial/review?:kind")]
        FinancialReview { kind: String },
        #[route("/financial/audit?:project")]
        FinancialAudit { project: String },
        #[route("/financial/import")]
        FinancialImport {},
        #[route("/maintenance/dashboard")]
        MaintDashboard {},
        #[route("/maintenance/monitors")]
        MaintMonitors {},
        #[route("/maintenance/forms")]
        MaintForms {},
        #[route("/maintenance/inspections")]
        MaintInspections {},
        #[route("/maintenance/concerns")]
        MaintConcerns {},
        #[route("/maintenance/work-orders")]
        MaintWorkOrders {},
        #[route("/maintenance/equipment-care")]
        MaintEquipmentCare {},
        #[route("/maintenance/emergency")]
        MaintEmergency {},
        #[route("/maintenance/alerts-reports")]
        MaintAlertsReports {},
        #[route("/maintenance/residential")]
        MaintResidential {},
        #[route("/maintenance/residential/items?:kpi&:zone&:window")]
        MaintResidentialItems { kpi: String, zone: String, window: String },
        #[route("/maintenance/residential/zones/:id")]
        MaintResidentialZone { id: Uuid },
        #[route("/maintenance/residential/review")]
        MaintResidentialReview {},
        #[route("/maintenance/residential/alerts")]
        MaintResidentialAlerts {},
        #[route("/maintenance/residential/work")]
        MaintResidentialWork {},
        #[route("/maintenance/residential/work/:id")]
        MaintResidentialOrder { id: Uuid },
        #[route("/maintenance/residential/plans")]
        MaintResidentialPlans {},
        #[route("/maintenance/residential/monitoring")]
        MaintResidentialMonitoring {},
        #[route("/maintenance/residential/reports")]
        MaintResidentialReports {},
        #[route("/maintenance/residential/equipment")]
        MaintResidentialEquipment {},
        #[route("/maintenance/residential/equipment/:id")]
        MaintResidentialEquipmentItem { id: Uuid },
        #[route("/maintenance/residential/access?:zone&:order")]
        MaintResidentialAccess { zone: String, order: String },
        #[route("/maintenance/residential/replacements")]
        MaintResidentialReplacements {},
        #[route("/maintenance/residential/replacements/:id")]
        MaintResidentialReplacement { id: Uuid },
        #[route("/:..segments")]
        NotFound { segments: Vec<String> },
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let app = use_context_provider(AppState::new);
    use_future(move || bootstrap(app));
    use_future(move || sync::connectivity_loop(app));
    use_future(move || live::live_loop(app));
    // Keeps "2 min ago" moving everywhere it's shown.
    use_future(|| async {
        loop {
            TimeoutFuture::new(30_000).await;
            *components::live_feed::TICK.write() += 1;
        }
    });
    let ready = (app.auth_ready)();
    let user = app.current_user.read().clone();
    rsx! {
        document::Stylesheet { href: TAILWIND }
        if !ready {
            div {}
        } else if let Some(u) = user {
            if u.must_change_password {
                ForcedPasswordChange {}
            } else if u.role == UserRole::Maytungkulin {
                // Their own portal only: no sidebar, workspaces or estate pages.
                views::portal::PortalApp {}
            } else {
                Router::<Route> {}
            }
        } else {
            LoginPage {}
        }
        ToastHost {}
        SignOutPrompt {}
    }
}

/// Asks the server who is signed in (the session cookie), then warms the cache.
async fn bootstrap(app: AppState) {
    let mut ready = app.auth_ready;
    // A 401 anywhere means the session ended: drop back to the sign-in page.
    api::on_signed_out(move || signed_out(app));
    match api::get::<Option<User>>("/auth/me").await {
        Ok(Some(me)) => start_session(app, me).await,
        // Nobody is signed in: offline copies left by an earlier session go.
        Ok(None) => {
            spawn(forget_private_files());
        }
        Err(_) => {}
    }
    ready.set(true);
    // Give the stylesheet a frame to apply before revealing the app.
    TimeoutFuture::new(60).await;
    util::mark_app_ready();
}

/// Called after sign-in (or when an existing session is found). Loads the
/// estate *before* setting the user: setting it swaps the sign-in screen for
/// the app, which would cancel this task if it were still running.
pub async fn start_session(app: AppState, user: User) {
    services::appearance::apply(user.appearance);
    let mut current = app.current_user;
    let mut details = app.details;
    let mut parent = app.active_parent_area;
    details.write().clear();
    parent.set(None);
    if !user.must_change_password {
        sync::load_many(app, &sync::scopes_for(Some(&user))).await;
    }
    current.set(Some(user));
}

/// Set by `sign_out`: this tab reloads itself, so the 401s and the closed live
/// connection that follow the logout must not start a second reload.
static SIGNING_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Changes saved on this device when the person pressed Sign out (0: no question open).
static SIGNOUT_ASK: GlobalSignal<usize> = Signal::global(|| 0);

/// The Sign out buttons: asks first when the device holds changes not yet sent, because
/// signing out deletes them all, another person's left here included (D-102).
pub async fn request_sign_out(app: AppState) {
    let saved = app.pending_offline_mutations.peek().len();
    if saved > 0 {
        *SIGNOUT_ASK.write() = saved;
    } else {
        sign_out().await;
    }
}

#[component]
fn SignOutPrompt() -> Element {
    let n = SIGNOUT_ASK();
    if n == 0 {
        return rsx! {};
    }
    let what = util::plural(n, "change");
    rsx! {
        Modal { title: "Sign out?", on_close: move |_| *SIGNOUT_ASK.write() = 0,
            div { class: "space-y-4", "data-testid": "signout-ask",
                p { class: "text-sm", "{what} saved on this device haven't been sent. Signing out deletes them. Sign out anyway?" }
                div { class: "flex flex-wrap justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "signout-stay", onclick: move |_| *SIGNOUT_ASK.write() = 0, "Stay signed in" }
                    button { class: "btn-danger", "data-testid": "signout-discard", onclick: move |_| { spawn(sign_out()); }, "Sign out and delete" }
                }
            }
        }
    }
}

/// Ends the session on the server and reloads to a clean sign-in page. The person chose this,
/// so whatever is still queued on this device goes with the private files.
pub async fn sign_out() {
    SIGNING_OUT.store(true, std::sync::atomic::Ordering::Relaxed);
    views::financial_undo::clear();
    views::financial_encode::clear_tape();
    // Before the logout, so the gap between the session ending and the reload stays as short as before Phase 18.
    let _ = services::offline_queue::clear().await;
    let _ = api::post::<_, serde_json::Value>("/auth/logout", &()).await;
    forget_private_files().await;
    let _ = util::window().location().set_href("/");
}

/// The session ended without this tab signing out (signed out elsewhere, deactivated,
/// password reset): reload to a clean sign-in page like `sign_out`, so nothing kept for
/// this person (notices, lists, open pages) is shown to whoever signs in next.
pub fn signed_out(app: AppState) {
    let mut current = app.current_user;
    if current.peek().is_none() || SIGNING_OUT.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    current.set(None);
    views::financial_undo::clear();
    views::financial_encode::clear_tape();
    // On the root scope: the page whose request was refused goes away with the user.
    dioxus::core::spawn_forever(async {
        forget_private_files().await;
        let _ = util::window().location().set_href("/");
    });
}

/// Narrowed access also invalidates page-local resources and private upload copies:
/// start a clean app with the still-valid session and new grants. Wider access and
/// module switches only update the signed-in user (D-47).
pub fn refresh_identity(app: AppState, me: User) {
    // A reply that arrives after sign-out (or the reload it started) signs nobody back in.
    let Some(narrowed) = app.current_user.peek().as_ref().map(|old| old.access_narrowed(&me)) else { return };
    if narrowed {
        signed_out(app);
    } else {
        let mut current = app.current_user;
        current.set(Some(me));
    }
}

/// Removes the site photos and maps the service worker kept for offline use,
/// so they don't outlive the session on a shared device.
async fn forget_private_files() {
    let mut done = document::eval(
        "try {
           if (self.caches) {
             for (const name of await caches.keys()) {
               const cache = await caches.open(name);
               for (const req of await cache.keys()) {
                 if (new URL(req.url).pathname.startsWith('/uploads/')) await cache.delete(req);
               }
             }
           }
         } finally { dioxus.send(true); }",
    );
    let _ = done.recv::<bool>().await;
}

#[derive(Clone, PartialEq)]
struct NavItem {
    route: Route,
    label: &'static str,
    icon: &'static str,
    /// Sidebar section heading ("" = none).
    group: &'static str,
    hue: Hue,
    /// Tabbed pages: the key of their tabs (`views::page_tabs`), shown as sub-items.
    page: &'static str,
}

/// One quick search result.
#[derive(Clone, PartialEq)]
enum Hit {
    Page { route: Route, page: &'static str, tab: &'static str, label: String, icon: &'static str },
    Person(Worker),
    /// A Financial record: where it opens, and the row or supplier to show there (Phase 16D).
    Fin { group: &'static str, label: String, detail: String, project: Uuid, focus: Option<views::financial_keys::Focus> },
    /// A `>` action.
    Action { act: shortcuts::QAct, label: &'static str },
}

/// Ctrl+K quick search: every page and tab you can open, and the people (by
/// name, A# or trade) for whoever may read the workers list. Arrows move,
/// Enter opens, Esc closes.
#[component]
fn QuickSearch(on_close: EventHandler<()>) -> Element {
    // The workers list is the workforce modules'; nobody else asks for it.
    if views::reads_workforce(use_app()) {
        rsx! { QuickSearchPeople { on_close } }
    } else {
        rsx! { QuickSearchBox { on_close, people: None } }
    }
}

#[component]
fn QuickSearchPeople(on_close: EventHandler<()>) -> Element {
    let workers = views::workforce_ops::use_workers();
    rsx! { QuickSearchBox { on_close, people: Some(workers) } }
}

/// The Financial hits the server answered, after the pages and people: materials, sellers (with spend), BOQ items, projects.
fn fin_hits(f: &shared::financial_search::FinancialSearch) -> Vec<Hit> {
    use views::financial_keys::Focus;
    let focus = |project, tab, row, supplier| Some(Focus { project, tab, row, supplier });
    let mut v = vec![];
    for m in &f.materials {
        let detail = format!("{} \u{b7} {} \u{b7} {}", m.supplier.clone().unwrap_or_default(), m.project_name, m.price.text);
        v.push(Hit::Fin { group: "Material", label: m.item.clone(), detail, project: m.project, focus: focus(m.project, "Purchases", Some(m.id), None) });
    }
    for s in &f.sellers {
        let detail = format!("{} \u{b7} {} purchases", s.spend.text, s.purchases);
        v.push(Hit::Fin { group: "Seller", label: s.supplier.clone(), detail, project: s.project, focus: focus(s.project, "Purchases", None, Some(s.supplier.clone())) });
    }
    for b in &f.boq {
        v.push(Hit::Fin { group: "BOQ", label: b.item.clone(), detail: b.project_name.clone(), project: b.project, focus: focus(b.project, "BOQ", Some(b.id), None) });
    }
    for p in &f.projects {
        v.push(Hit::Fin { group: "Project", label: p.name.clone(), detail: p.status.clone().unwrap_or_default(), project: p.id, focus: None });
    }
    v
}

/// The pages and tabs matching `q`, then the people; a leading `>` lists the actions instead.
fn quick_hits(app: AppState, q: &str, people: &[Worker]) -> Vec<Hit> {
    if let Some(rest) = q.trim_start().strip_prefix('>') {
        let rest = rest.trim().to_lowercase();
        let ctx = shortcuts::QuickCtx::of(app, views::financial_keys::PROJECT.peek().is_some());
        return shortcuts::quick_actions(&ctx).into_iter().filter(|(_, label)| rest.is_empty() || label.to_lowercase().contains(&rest)).map(|(act, label)| Hit::Action { act, label }).collect();
    }
    let ql = q.trim().to_lowercase();
    let mut hits: Vec<Hit> = vec![];
    for item in nav_for(app) {
        if ql.is_empty() || item.label.to_lowercase().contains(&ql) {
            hits.push(Hit::Page { route: item.route.clone(), page: item.page, tab: "", label: item.label.to_string(), icon: item.icon });
        }
        if !item.page.is_empty() {
            for t in views::page_tabs(app, item.page) {
                if !ql.is_empty() && (t.to_lowercase().contains(&ql) || item.label.to_lowercase().contains(&ql)) {
                    hits.push(Hit::Page { route: item.route.clone(), page: item.page, tab: t, label: format!("{} › {}", item.label, t), icon: item.icon });
                }
            }
        }
    }
    hits.truncate(if ql.is_empty() { 12 } else { 10 });
    if !ql.is_empty() {
        hits.extend(
            people
                .iter()
                .filter(|w| [&w.name, &w.a_number, &w.trade, &w.project_group].iter().any(|f| f.to_lowercase().contains(&ql)))
                .take(10)
                .cloned()
                .map(Hit::Person),
        );
    }
    hits
}

#[component]
fn QuickSearchBox(on_close: EventHandler<()>, people: Option<Resource<Vec<Worker>>>) -> Element {
    use_dialog_focus();
    let app = use_app();
    let router = use_navigator();
    // What is typed, and what the list shows: the list follows a short pause in the typing.
    let mut typed = use_signal(String::new);
    let mut shown = use_signal(String::new);
    let mut sel = use_signal(|| 0usize);
    let mut profile = use_signal(|| None::<Worker>);
    // Financial records come from the server after the same short pause, and only for those who may read them.
    let fin_on = views::financial::can_view(app);
    let fin = use_resource(move || async move {
        let q = shown().trim().to_string();
        if !fin_on || q.is_empty() || q.starts_with('>') {
            return None;
        }
        let enc = String::from(js_sys::encode_uri_component(&q));
        let project = (*views::financial_keys::PROJECT.peek()).map(|p| format!("&project={p}")).unwrap_or_default();
        api::get::<shared::financial_search::FinancialSearch>(&format!("/financial/search?q={enc}{project}")).await.ok()
    });
    let search = move |q: &str| {
        let mut hits = match people {
            Some(r) => quick_hits(app, q, r.read().as_deref().unwrap_or_default()),
            None => quick_hits(app, q, &[]),
        };
        // What the server answered belongs to what was shown when it asked.
        if *shown.peek() == q {
            if let Some(Some(f)) = fin.read().as_ref() {
                hits.extend(fin_hits(f));
            }
        }
        hits
    };
    let hits = search(&shown());
    let route_now: Route = use_route();
    let n = hits.len();
    let cur = sel().min(n.saturating_sub(1));
    let can_profile = app.can(Permission::ManageWorkforce);
    let open = Callback::new(move |h: Hit| match h {
        Hit::Page { route, page, tab, .. } => {
            if !tab.is_empty() {
                PAGE_TABS.write().insert(page, tab);
            }
            router.push(route);
            on_close.call(());
        }
        Hit::Person(w) => {
            if can_profile {
                profile.set(Some(w));
            } else {
                router.push(Route::Personnel {});
                on_close.call(());
            }
        }
        Hit::Fin { project, focus, .. } => {
            *views::financial_keys::FOCUS.write() = focus;
            router.push(Route::FinancialProject { id: project });
            on_close.call(());
        }
        Hit::Action { act, .. } => {
            use shortcuts::QAct;
            let project = (*views::financial_keys::PROJECT.peek()).map(|p| p.to_string()).unwrap_or_default();
            let on_financial = matches!(
                route_now,
                Route::Financial {} | Route::FinancialProject { .. } | Route::FinancialCosting { .. } | Route::FinancialEncode { .. } | Route::FinancialReview { .. } | Route::FinancialAudit { .. } | Route::FinancialImport {}
            );
            match act {
                QAct::Tab { tab, table } => views::financial_keys::send(shortcuts::Cmd::Tab { tab, table }),
                QAct::New(kind) => views::financial_keys::send(shortcuts::Cmd::New(kind)),
                QAct::Encode => { router.push(Route::FinancialEncode { project }); }
                QAct::Review => { router.push(Route::FinancialReview { kind: String::new() }); }
                QAct::Audit => { router.push(Route::FinancialAudit { project }); }
                QAct::Import => { router.push(Route::FinancialImport {}); }
                QAct::Help => {
                    // The help is part of the Financial pages, so the person lands on one first.
                    *views::financial_keys::HELP.write() = true;
                    if !on_financial {
                        router.push(Route::Financial {});
                    }
                }
                QAct::Replay => {
                    views::financial_onboarding::replay();
                    router.push(Route::Financial {});
                }
                QAct::Backup => {
                    PAGE_TABS.write().insert("settings", "Backup DB");
                    router.push(Route::Settings {});
                }
            }
            on_close.call(());
        }
    });
    if let Some(w) = profile() {
        return rsx! { views::profile::ProfileModal { worker: w, on_close: move |_| on_close.call(()) } };
    }
    rsx! {
        div { class: "fixed inset-0 z-50 bg-scrim/30 flex items-start justify-center pt-[12vh] px-4", "data-testid": "quick-search",
            onclick: move |_| on_close.call(()),
            div { class: "card shadow-pop w-full max-w-xl overflow-hidden", role: "dialog", "aria-label": "Quick search",
                onclick: move |e| e.stop_propagation(),
                onkeydown: move |e: KeyboardEvent| trap_tab(&e),
                div { class: "flex items-center gap-2 px-4 border-b border-line",
                    Icon { name: "search" }
                    input { class: "flex-1 h-12 bg-transparent outline-none text-[15px]", autofocus: true, "data-testid": "quick-search-input",
                        onmounted: move |e| { spawn(async move { let _ = e.set_focus(true).await; }); },
                        placeholder: "Search pages, tabs and people…", "aria-label": "Quick search",
                        oninput: move |e| {
                            let text = e.value();
                            typed.set(text.clone());
                            spawn(async move {
                                TimeoutFuture::new(150).await;
                                // Only the latest typing is shown: a pause that more typing followed is dropped.
                                if *typed.peek() == text && *shown.peek() != text {
                                    shown.set(text);
                                    sel.set(0);
                                }
                            });
                        },
                        onkeydown: move |e: KeyboardEvent| match e.key() {
                                Key::ArrowDown => { e.prevent_default(); sel.set((cur + 1).min(n.saturating_sub(1))); }
                                Key::ArrowUp => { e.prevent_default(); sel.set(cur.saturating_sub(1)); }
                                Key::Enter => {
                                    // Enter during the pause opens the first match for what is typed.
                                    let q = typed.peek().clone();
                                    let i = if *shown.peek() == q { cur } else { 0 };
                                    if let Some(h) = search(&q).into_iter().nth(i) {
                                        open.call(h);
                                    }
                                }
                                Key::Escape => on_close.call(()),
                                _ => {}
                        }
                    }
                    kbd { class: "text-xs text-muted border border-line rounded px-1.5", "Esc" }
                }
                ul { class: "max-h-[60vh] overflow-y-auto p-1.5", "data-testid": "quick-search-results",
                    if n == 0 { li { class: "px-3 py-6 text-center text-sm text-muted", "Nothing matches." } }
                    for (i, h) in hits.into_iter().enumerate() {
                        {
                            let pick = h.clone();
                            rsx! {
                                li { key: "{i}",
                                    button { class: if i == cur { "w-full flex items-center gap-3 px-3 py-2 rounded text-left text-sm bg-accent-soft" } else { "w-full flex items-center gap-3 px-3 py-2 rounded text-left text-sm hover:bg-hover" },
                                        "data-testid": "quick-search-hit",
                                        onmouseenter: move |_| sel.set(i),
                                        onclick: move |_| open.call(pick.clone()),
                                        match h {
                                            Hit::Page { label, icon, .. } => rsx! { Icon { name: icon } span { class: "flex-1", "{label}" } span { class: "text-xs text-muted", "Page" } },
                                            Hit::Person(w) => rsx! {
                                                views::workforce_ops::WorkerPhoto { id: w.id, name: w.name.clone(), has_photo: w.has_photo, size: 24 }
                                                span { class: "flex-1 truncate", "{w.name}" span { class: "text-muted ml-2", "A# {w.a_number} · {w.trade}" } }
                                                span { class: "text-xs text-muted", "Person" }
                                            },
                                            Hit::Fin { group, label, detail, .. } => rsx! {
                                                Icon { name: "layers" }
                                                span { class: "flex-1 truncate", "data-group": "{group}", "{label}" span { class: "text-muted ml-2", "data-testid": "quick-search-detail", "{detail}" } }
                                                span { class: "text-xs text-muted", "{group}" }
                                            },
                                            Hit::Action { label, .. } => rsx! { Icon { name: "chevron-right" } span { class: "flex-1", "{label}" } span { class: "text-xs text-muted", "Action" } },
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

/// Each menu item has its own colour, so it's recognisable at a glance.
#[derive(Clone, Copy, PartialEq)]
enum Hue {
    Emerald,
    Sky,
    Amber,
    Rose,
    Violet,
    Teal,
    Stone,
    Blue,
    Indigo,
    Slate,
}

impl Hue {
    /// The icon colour (phone tab bar).
    fn ink(self) -> &'static str {
        match self {
            Hue::Emerald => "nav-hue hue-emerald",
            Hue::Sky => "nav-hue hue-sky",
            Hue::Amber => "nav-hue hue-amber",
            Hue::Rose => "nav-hue hue-rose",
            Hue::Violet => "nav-hue hue-violet",
            Hue::Teal => "nav-hue hue-teal",
            Hue::Stone => "nav-hue hue-stone",
            Hue::Blue => "nav-hue hue-blue",
            Hue::Indigo => "nav-hue hue-indigo",
            Hue::Slate => "nav-hue hue-slate",
        }
    }
}

const SIDEBAR_KEY: &str = "sm-sidebar";
const NAV_CLOSED_KEY: &str = "sm-nav-closed";

/// Collapsed sidebar categories (remembered on this device), shared by the
/// desktop sidebar and the phone drawer.
static NAV_CLOSED: GlobalSignal<HashSet<String>> =
    Signal::global(|| util::storage_get(NAV_CLOSED_KEY).unwrap_or_default().split('|').filter(|s| !s.is_empty()).map(String::from).collect());
/// Tabbed pages whose tabs were shown or hidden by hand (otherwise: shown while on that page).
static TABS_OPEN: GlobalSignal<HashMap<&'static str, bool>> = Signal::global(HashMap::new);

fn nav_groups(nav: &[NavItem]) -> Vec<(&'static str, Vec<NavItem>)> {
    let mut groups: Vec<(&'static str, Vec<NavItem>)> = vec![];
    for it in nav.iter().cloned() {
        match groups.last_mut() {
            Some((g, items)) if *g == it.group => items.push(it),
            _ => groups.push((it.group, vec![it])),
        }
    }
    groups
}

/// The menu: each role's everyday pages, plus admin pages for whoever the
/// access matrix allows.
fn nav_for(app: AppState) -> Vec<NavItem> {
    let item = |route: Route, label: &'static str, icon: &'static str, group: &'static str, hue: Hue| {
        let page = match route {
            Route::Workforce {} => "workforce",
            Route::Operations {} => "operations",
            Route::Clinic {} => "clinic",
            Route::Settings {} => "settings",
            Route::ConstructionProjects {} => views::construction_projects::PAGE,
            Route::ConstructionMaterials {} => views::construction_materials::PAGE,
            Route::Infractions { .. } => views::infractions::PAGE,
            Route::MaintForms {} => views::maint::forms::PAGE,
            Route::MaintInspections {} => views::maint::inspections::PAGE,
            Route::MaintEquipmentCare {} => views::maint::assets::PAGE,
            Route::MaintEmergency {} => views::maint::incidents::PAGE,
            // Section pages (`views::route_sections`); the key only remembers whether the item is open.
            Route::Financial {} => "financial",
            Route::MaintResidential {} => "maint-residential",
            _ => "",
        };
        NavItem { route, label, icon, group, hue, page }
    };
    let mut v = vec![];
    match app.role() {
        Some(_) if app.current_workspace() == Some(Domain::Financial) => {
            v.push(item(Route::Financial {}, "Financial records", "layers", "Financial", Hue::Emerald));
            const SHARED: &str = "Shared services";
            if app.can(Permission::ManageWorkforce) || app.can(Permission::ManageCrew) {
                v.push(item(Route::Personnel {}, "Personnel", "users", SHARED, Hue::Teal));
            }
            if views::reads_workforce(app) {
                v.push(item(Route::Crew {}, "Crew", "hard-hat", SHARED, Hue::Sky));
            }
            if app.can(Permission::ManageCrew) && !app.can(Permission::ManageWorkforce) {
                v.push(item(Route::Assignments {}, "Assignments", "check", SHARED, Hue::Emerald));
            }
            // The workforce pages belong to Construction (D-43); only someone without it keeps them here.
            if !app.can(Permission::AccessConstruction) {
                if app.can(views::tab_permission("Dashboard")) {
                    v.push(item(Route::WorkforceDashboard {}, "Workforce dashboard", "dashboard", SHARED, Hue::Emerald));
                }
                if !views::page_tabs(app, "workforce").is_empty() {
                    v.push(item(Route::Workforce {}, "Workforce records", "layers", SHARED, Hue::Indigo));
                }
                if !views::page_tabs(app, "operations").is_empty() {
                    v.push(item(Route::Operations {}, "Operations", "clock", SHARED, Hue::Blue));
                }
            }
            if app.can(Permission::ManageClinic) {
                v.push(item(Route::Clinic {}, "Clinic ledger", "info", SHARED, Hue::Rose));
            }
            if app.can(Permission::ViewInfractions) {
                v.push(item(Route::Infractions { tab: String::new() }, "Infractions", "alert", SHARED, Hue::Rose));
            }
        }
        Some(UserRole::VipClient) | None => {
            v.push(item(Route::Home {}, "Overview", "home", "", Hue::Emerald));
            v.push(item(Route::Agenda {}, "Agenda", "calendar", "Your estate", Hue::Violet));
            if app.can(Permission::ManageMap) {
                v.push(item(Route::Studio {}, "Map Studio", "pen-tool", "Your estate", Hue::Teal));
            }
            v.push(item(Route::Archive {}, "History", "archive", "Your estate", Hue::Stone));
            // The owner keeps the Showcase and reaches Financial from here (D-46).
            if app.settings.read().workspaces_enabled && app.can(Permission::AccessFinancial) {
                v.push(item(Route::Financial {}, "Financial", "layers", "Your estate", Hue::Blue));
            }
            // An owner holding the read grants reaches the cases here (they never hold the write ones).
            if app.can(Permission::ViewInfractions) {
                v.push(item(Route::Infractions { tab: String::new() }, "Infractions", "alert", "Your estate", Hue::Rose));
            }
        }
        // Construction / Maintenance: the open workspace's own pages, then the shared
        // services both workspaces use. (While workspaces are off, the branch below applies.)
        Some(r) if app.workspaces_on() => {
            let admin = r == UserRole::OfficeAdmin;
            let here: &'static str = app.current_workspace().map(|d| d.label()).unwrap_or("Construction");
            v.push(item(Route::Home {}, if admin { "Overview" } else { "Today" }, "home", "", Hue::Emerald));
            // Maintenance's dashboard, its own page right below the overview.
            if app.current_workspace() == Some(Domain::Maintenance) && views::maint::can_read(app) {
                v.push(item(Route::MaintDashboard {}, "Dashboard", "dashboard", "", Hue::Emerald));
            }
            // Construction's dashboard (the workforce's), its own page right below the overview.
            if app.current_workspace() == Some(Domain::Construction) && app.can(views::tab_permission("Dashboard")) {
                v.push(item(Route::WorkforceDashboard {}, "Dashboard", "dashboard", "", Hue::Emerald));
            }
            // Construction's project list (D4), for people granted construction progress.
            if app.current_workspace() == Some(Domain::Construction) && app.can(Permission::ViewConstructionProgress) {
                v.push(item(Route::ConstructionProjects {}, "Projects", "layers", here, Hue::Emerald));
                v.push(item(Route::ConstructionDaily {}, "Daily updates", "clock", here, Hue::Emerald));
                v.push(item(Route::ConstructionReports {}, "Reports", "clipboard", here, Hue::Emerald));
                v.push(item(Route::ConstructionMaterials {}, "Materials", "truck", here, Hue::Emerald));
            }
            // Workforce records and Operations belong to Construction (D-43).
            if app.current_workspace() == Some(Domain::Construction) {
                if !views::page_tabs(app, "workforce").is_empty() {
                    v.push(item(Route::Workforce {}, "Workforce records", "layers", here, Hue::Indigo));
                }
                if !views::page_tabs(app, "operations").is_empty() {
                    v.push(item(Route::Operations {}, "Operations", "clock", here, Hue::Blue));
                }
            }
            v.push(item(Route::Decisions {}, if admin { "Issues" } else { "Report" }, "flag", here, Hue::Rose));
            v.push(item(Route::Agenda {}, "Schedule", "calendar", here, Hue::Violet));
            v.push(item(Route::Archive {}, "History", "archive", here, Hue::Stone));
            // Maintenance's own pages, for people with a maintenance permission;
            // Emergency response also for people with only the incident permissions.
            if app.current_workspace() == Some(Domain::Maintenance) {
                if views::maint::can_read(app) {
                    v.push(item(Route::MaintAlertsReports {}, "Alerts & reports", "bell", here, Hue::Rose));
                    v.push(item(Route::MaintMonitors {}, "Monitor assignments", "users", here, Hue::Teal));
                    v.push(item(Route::MaintForms {}, "Paper forms", "archive", here, Hue::Indigo));
                    v.push(item(Route::MaintInspections {}, "Inspections", "check", here, Hue::Emerald));
                    v.push(item(Route::MaintConcerns {}, "Concerns", "alert", here, Hue::Rose));
                    v.push(item(Route::MaintWorkOrders {}, "Work orders", "wrench", here, Hue::Amber));
                    v.push(item(Route::MaintEquipmentCare {}, "Equipment care", "battery", here, Hue::Sky));
                }
                if app.can(Permission::ViewResidential) {
                    v.push(item(Route::MaintResidential {}, "Residential", "home", here, Hue::Teal));
                }
                if views::maint::can_see_incidents(app) {
                    v.push(item(Route::MaintEmergency {}, "Emergency response", "shield", here, Hue::Rose));
                }
            }
            const SHARED: &str = "Shared services";
            if app.can(Permission::ManageMap) {
                v.push(item(Route::Studio {}, "Map Studio", "pen-tool", SHARED, Hue::Teal));
            }
            v.push(item(Route::Equipment {}, "Equipment", "truck", SHARED, Hue::Amber));
            if app.can(Permission::ManageWorkforce) || app.can(Permission::ManageCrew) {
                v.push(item(Route::Personnel {}, "Personnel", "users", SHARED, Hue::Teal));
            }
            // Crew and Assignments list every worker, whichever workspace is open.
            if views::reads_workforce(app) {
                v.push(item(Route::Crew {}, "Crew", "hard-hat", SHARED, Hue::Sky));
            }
            if app.can(Permission::ManageCrew) && !app.can(Permission::ManageWorkforce) {
                v.push(item(Route::Assignments {}, "Assignments", "check", SHARED, Hue::Emerald));
            }
            // The workforce pages belong to Construction (D-43); only someone without it keeps them here.
            if app.current_workspace() != Some(Domain::Construction) && !app.can(Permission::AccessConstruction) {
                if app.can(views::tab_permission("Dashboard")) {
                    v.push(item(Route::WorkforceDashboard {}, "Workforce dashboard", "dashboard", SHARED, Hue::Emerald));
                }
                if !views::page_tabs(app, "workforce").is_empty() {
                    v.push(item(Route::Workforce {}, "Workforce records", "layers", SHARED, Hue::Indigo));
                }
                if !views::page_tabs(app, "operations").is_empty() {
                    v.push(item(Route::Operations {}, "Operations", "clock", SHARED, Hue::Blue));
                }
            }
            if app.can(Permission::ManageClinic) {
                v.push(item(Route::Clinic {}, "Clinic ledger", "info", SHARED, Hue::Rose));
            }
            if app.can(Permission::ViewInfractions) {
                v.push(item(Route::Infractions { tab: String::new() }, "Infractions", "alert", SHARED, Hue::Rose));
            }
        }
        Some(r) => {
            // One platform: the estate, the workforce, operations, and the system.
            let admin = r == UserRole::OfficeAdmin;
            v.push(item(Route::Home {}, if admin { "Overview" } else { "Today" }, "home", "", Hue::Emerald));
            if app.can(views::tab_permission("Dashboard")) {
                v.push(item(Route::WorkforceDashboard {}, "Dashboard", "dashboard", "", Hue::Emerald));
            }
            const ESTATE: &str = "Estate command";
            // The estate's pages need a workspace (the server refuses the map and equipment without one).
            if !app.lacks_workspace() {
                if app.can(Permission::ManageMap) {
                    v.push(item(Route::Studio {}, "Map Studio", "pen-tool", ESTATE, Hue::Teal));
                }
                if app.can(Permission::ViewConstructionProgress) {
                    v.push(item(Route::ConstructionProjects {}, "Projects", "layers", ESTATE, Hue::Emerald));
                    v.push(item(Route::ConstructionDaily {}, "Daily updates", "clock", ESTATE, Hue::Emerald));
                    v.push(item(Route::ConstructionReports {}, "Reports", "clipboard", ESTATE, Hue::Emerald));
                    v.push(item(Route::ConstructionMaterials {}, "Materials", "truck", ESTATE, Hue::Emerald));
                }
                v.push(item(Route::Decisions {}, if admin { "Issues" } else { "Report" }, "flag", ESTATE, Hue::Rose));
                v.push(item(Route::Agenda {}, "Schedule", "calendar", ESTATE, Hue::Violet));
                v.push(item(Route::Equipment {}, "Equipment", "truck", ESTATE, Hue::Amber));
                v.push(item(Route::Archive {}, "History", "archive", ESTATE, Hue::Stone));
            }
            const CREW: &str = "Workforce & crew";
            if views::reads_workforce(app) {
                v.push(item(Route::Crew {}, "Crew", "hard-hat", CREW, Hue::Sky));
            }
            // Assignments sits in Workforce records (its first tab); crew-only managers keep a direct link.
            if app.can(Permission::ManageCrew) && !app.can(Permission::ManageWorkforce) {
                v.push(item(Route::Assignments {}, "Assignments", "check", CREW, Hue::Emerald));
            }
            if app.can(Permission::ManageWorkforce) || app.can(Permission::ManageCrew) {
                v.push(item(Route::Personnel {}, "Personnel", "users", CREW, Hue::Teal));
            }
            if !views::page_tabs(app, "workforce").is_empty() {
                v.push(item(Route::Workforce {}, "Workforce records", "layers", CREW, Hue::Indigo));
            }
            if !views::page_tabs(app, "operations").is_empty() {
                v.push(item(Route::Operations {}, "Operations", "clock", "Operations & duty", Hue::Blue));
            }
            if app.can(Permission::ManageClinic) {
                v.push(item(Route::Clinic {}, "Clinic ledger", "info", "Operations & duty", Hue::Rose));
            }
            if app.can(Permission::ViewInfractions) {
                v.push(item(Route::Infractions { tab: String::new() }, "Infractions", "alert", CREW, Hue::Rose));
            }
        }
    }
    const ADMIN: &str = "System & admin";
    if app.can(Permission::ManagePeople) {
        v.push(item(Route::People {}, "People", "key", ADMIN, Hue::Blue));
    }
    if app.can(Permission::ManageAccess) {
        v.push(item(Route::Access {}, "Access", "shield", ADMIN, Hue::Indigo));
    }
    // Everyone reaches Settings for their own Appearance; the estate tabs still need the permission.
    let group = if app.can(Permission::ManageSettings) { ADMIN } else { "Account" };
    v.push(item(Route::Settings {}, "Settings", "settings", group, Hue::Slate));
    v
}

/// The page a detail or print page opens from, so the sidebar lights it up.
fn section_of(r: &Route) -> Route {
    match r {
        Route::Zone { .. } | Route::Project { .. } | Route::ProjectReport { .. } | Route::Handover { .. } => Route::Home {},
        Route::ConstructionDay { .. } | Route::ConstructionPaperForm { .. } => Route::ConstructionDaily {},
        Route::ConstructionSchedule { .. } => Route::ConstructionProjects {},
        Route::ConstructionReportsPrint { .. } | Route::ConstructionPublicationPrint { .. } => Route::ConstructionReports {},
        Route::InfractionCase { .. }
        | Route::InfractionStatement { .. }
        | Route::InfractionPerson { .. }
        | Route::InfractionPrintCase { .. }
        | Route::InfractionPrintPerson { .. }
        | Route::InfractionPrintStatement { .. } => Route::Infractions { tab: String::new() },
        Route::FinancialProject { .. } | Route::FinancialCosting { .. } => Route::Financial {},
        Route::MaintResidentialItems { .. } | Route::MaintResidentialZone { .. } => Route::MaintResidential {},
        Route::MaintResidentialOrder { .. } => Route::MaintResidentialWork {},
        Route::MaintResidentialEquipmentItem { .. } => Route::MaintResidentialEquipment {},
        Route::MaintResidentialReplacement { .. } => Route::MaintResidentialReplacements {},
        r => r.clone(),
    }
}

/// The sidebar item a section page sits under (`views::route_sections`).
fn item_of(r: Route) -> Route {
    match r {
        Route::FinancialReview { .. } | Route::FinancialAudit { .. } | Route::FinancialEncode { .. } | Route::FinancialImport {} | Route::FinancialOpen { .. } => Route::Financial {},
        Route::MaintResidentialReview {}
        | Route::MaintResidentialAlerts {}
        | Route::MaintResidentialWork {}
        | Route::MaintResidentialPlans {}
        | Route::MaintResidentialMonitoring {}
        | Route::MaintResidentialReports {}
        | Route::MaintResidentialEquipment {}
        | Route::MaintResidentialAccess { .. }
        | Route::MaintResidentialReplacements {} => Route::MaintResidential {},
        r => r,
    }
}

fn same_page(a: &Route, b: &Route) -> bool {
    match (a, b) {
        // Ledger, BOQ, Purchases and Costing share one route; each is its own sidebar entry.
        (Route::FinancialOpen { section: x }, Route::FinancialOpen { section: y }) => x == y,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

fn is_active(current: &Route, target: &Route) -> bool {
    same_page(&item_of(section_of(current)), target)
}

#[component]
fn Shell() -> Element {
    let app = use_app();
    let route: Route = use_route();
    let nav = nav_for(app);
    views::workspaces::use_workspace_reload();
    // Sidebar open (names) or folded to an icon strip; remembered on this device.
    let mut folded = use_signal(|| util::storage_get(SIDEBAR_KEY).as_deref() == Some("folded"));
    let fold = folded();
    let side_w = if fold { "72px" } else { "240px" };
    let toggle_icon = if fold { "chevron-right" } else { "chevron-left" };
    let toggle_label = if fold { "Open the menu" } else { "Fold the menu" };
    let live_class = if fold { "justify-center pb-2 text-xs text-muted" } else { "px-4 pb-2 text-xs text-muted" };
    // The category holding the open page starts open.
    let active_group = nav.iter().find(|i| is_active(&route, &i.route)).map(|i| i.group).unwrap_or("");
    use_hook(move || {
        NAV_CLOSED.write().remove(active_group);
    });
    // Phone: the slide-out menu and the "More" sheet.
    let mut drawer = use_signal(|| false);
    let mut more = use_signal(|| false);
    let pending = sync::waiting_count(app);
    let user = app.current_user.read().clone();
    let bar: Vec<NavItem> = nav.iter().take(4).cloned().collect();
    let more_active = !bar.iter().any(|i| is_active(&route, &i.route));

    // Ctrl+K (⌘K) on every page opens quick search; the Service 5 page frames pass it up.
    // J opens job orders, except while typing, with a modifier, or in a dialog.
    let mut quick = use_signal(|| false);
    let jo_nav = navigator();
    use_future(move || async move {
        let mut keys = document::eval(
            "document.addEventListener('keydown', e => {
               if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); dioxus.send('open'); }
               else if (e.key.toLowerCase() === 'j' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && !e.repeat
                        && !e.target.isContentEditable && !(e.target.closest && e.target.closest('input, textarea, select'))
                        && !document.querySelector('[aria-modal=true]') && !document.body.dataset.finChord) { e.preventDefault(); dioxus.send('jo'); }
             });
             window.addEventListener('message', e => {
               if (e.origin === location.origin && e.data === 's5-quick-search') dioxus.send('open');
             });",
        );
        while let Ok(key) = keys.recv::<String>().await {
            if key != "jo" {
                quick.set(true);
            } else if views::job_orders::prints(app) {
                jo_nav.push(views::job_orders::page(app));
            }
        }
    });

    // Scroll to the top whenever the page changes.
    let mut last_route = use_signal(|| route.clone());
    if *last_route.peek() != route {
        last_route.set(route.clone());
        util::scroll_top();
        if NAV_CLOSED.peek().contains(active_group) {
            NAV_CLOSED.write().remove(active_group);
        }
        drawer.set(false);
        more.set(false);
    }

    rsx! {
        components::guide::Guide { routed: true }
        components::guide::GuideLibrary {}
        div { class: "app-shell min-h-screen flex flex-col", style: "--sidebar-w: {side_w}",
            a {
                href: "#main-content",
                class: "sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-[70] focus:px-3 focus:py-2 focus:rounded-md focus:bg-surface focus:text-ink focus:border focus:border-line",
                "data-testid": "skip-link",
                onclick: move |e: MouseEvent| {
                    e.prevent_default();
                    components::dialog_focus::focus_main();
                },
                "Skip to content"
            }
            if let Some(d) = app.current_workspace() {
                // The page and its workspace, e.g. "Work orders · Maintenance · SiteMonitor".
                if let Some(page) = nav.iter().find(|i| i.route == route).map(|i| i.label) {
                    document::Title { "{page} \u{b7} {d.label()} \u{b7} Service 5 Management" }
                } else {
                    document::Title { "{d.label()} \u{b7} Service 5 Management" }
                }
            }
            MobileTopBar { menu_open: drawer(), on_menu: move |_| drawer.set(true) }
            if drawer() {
                MobileDrawer { on_close: move |_| drawer.set(false) }
            }
            if quick() {
                QuickSearch { on_close: move |_| quick.set(false) }
            }
            if more() {
                MoreSheet { on_close: move |_| more.set(false) }
            }
            div { class: "flex flex-1 min-h-0",
                // ---------------------------------------------- sidebar
                aside {
                    class: if fold { "hidden md:flex w-[72px] shrink-0 flex-col bg-sidebar border-r border-line sticky top-0 h-screen transition-[width] duration-200" } else { "hidden md:flex w-60 shrink-0 flex-col bg-sidebar border-r border-line sticky top-0 h-screen transition-[width] duration-200" },
                    "data-testid": "sidebar",
                    div { class: if fold { "pt-4 pb-1 flex flex-col items-center gap-2" } else { "pl-4 pr-2 pt-4 pb-1 flex items-center gap-2.5" },
                        div { class: "w-8 h-8 rounded-lg chip-on flex items-center justify-center font-serif text-sm shrink-0", "S" }
                        if !fold {
                            p { class: "text-sm font-semibold truncate flex-1", "Service 5 Management" }
                        }
                        button {
                            class: "btn-icon btn-ghost h-8 w-8",
                            title: "{toggle_label}",
                            "aria-label": "{toggle_label}",
                            "aria-expanded": !fold,
                            "data-testid": "sidebar-toggle",
                            onclick: move |_| {
                                let next = !folded();
                                folded.set(next);
                                util::storage_set(SIDEBAR_KEY, if next { "folded" } else { "open" });
                            },
                            Icon { name: toggle_icon }
                        }
                    }
                    views::job_orders::QuickButton { fold }
                    // The workspace list and its pages scroll as one, so a page never shows under the wrong workspace.
                    div { class: "flex-1 min-h-0 overflow-y-auto no-scrollbar",
                        crate::views::workspaces::WorkspaceSwitcher { fold }
                        NavTree { fold, prefix: "nav" }
                    }
                    LiveStatus { class: live_class, compact: fold }
                    if let Some(u) = user.clone() {
                        if fold {
                            div { class: "p-2 mb-2 flex flex-col items-center gap-1", title: "{u.name} · {u.role.label()}",
                                components::guide::PageGuideButton { compact: true }
                                Avatar { name: u.name.clone(), size: 34 }
                                AccountActions { compact: true }
                            }
                        } else {
                            div { class: "px-2", components::guide::PageGuideButton {} }
                            div { class: "p-2 m-2 rounded-lg border border-line space-y-2",
                                div { class: "flex items-center gap-2.5 px-1 pt-1",
                                    Avatar { name: u.name.clone(), size: 34 }
                                    div { class: "min-w-0 flex-1",
                                        p { class: "text-sm font-medium truncate", "data-testid": "signed-in-as", "{u.name}" }
                                        p { class: "text-xs text-muted", "{u.role.label()}" }
                                    }
                                }
                                AccountActions {}
                            }
                        }
                    }
                }
                // ---------------------------------------------- page
                main { id: "main-content", tabindex: "-1", class: "flex-1 min-w-0 focus:outline-none",
                    if app.is_staff() && (pending > 0 || !(app.is_online)()) {
                        OfflineBanner {}
                    }
                    if app.is_staff() {
                        UnsentBanner {}
                    }
                    if app.is_staff() && user.is_some() {
                        views::settings::BackupWarning {}
                        views::maint::CriticalAlertsBanner {}
                        views::job_orders::ApprovalsBanner {}
                    }
                    div { class: "w-full px-4 sm:px-6 lg:px-10 pt-6 pb-28 md:pb-16",
                        if user.is_some() {
                            if matches!(route, Route::Home {}) {
                                components::guide::GuideOffer {}
                            }
                            Outlet::<Route> {}
                        } else {
                            components::ui::SkeletonPage {}
                        }
                    }
                }
            }
            // ---------------------------------------------- mobile tabs
            nav {
                class: "md:hidden fixed bottom-0 inset-x-0 z-40 bg-surface/95 backdrop-blur border-t border-line safe-bottom",
                "aria-label": "Quick",
                "data-testid": "bottom-bar",
                div { class: "flex h-16",
                    for item in bar {
                        Link {
                            key: "{item.label}",
                            to: item.route.clone(),
                            class: if is_active(&route, &item.route) { "tab-link active" } else { "tab-link" },
                            Icon { name: item.icon, size: 20, class: item.hue.ink().to_string() }
                            span { class: "truncate max-w-full px-1", "{item.label}" }
                        }
                    }
                    // The last slot opens every other page, in the sidebar's categories.
                    button {
                        class: if more_active || more() { "tab-link active" } else { "tab-link" },
                        "aria-haspopup": "dialog",
                        "aria-expanded": more(),
                        "data-testid": "bottom-more",
                        onclick: move |_| more.toggle(),
                        Icon { name: "more", size: 20 }
                        span { "More" }
                    }
                }
            }
        }
    }
}

/// The sidebar's menu: categories as dropdowns, tabbed pages opening into their tabs.
/// Used by the desktop sidebar and the phone drawer.
#[component]
fn NavTree(fold: bool, prefix: &'static str, #[props(default)] on_navigate: Option<EventHandler<()>>) -> Element {
    let app = use_app();
    let route: Route = use_route();
    let nav = nav_for(app);
    let decisions = app.decisions.read().clone().unwrap_or_default();
    let me = app.user_id();
    let draft_count = decisions.iter().filter(|d| d.status == DecisionStatus::DraftInAdminQueue).count();
    // Reports the office sent back to me for more details.
    let asked_me = decisions.iter().filter(|d| d.status == DecisionStatus::NeedsDetails && d.reported_by == me).count();
    rsx! {
        nav { class: "px-2 pb-2", "aria-label": "Main",
            for (gi, (group, items)) in nav_groups(&nav).into_iter().enumerate() {
                div { key: "{gi}",
                    if group.is_empty() || fold {
                        if fold && !group.is_empty() {
                            div { class: "h-px bg-line mx-2 my-2" }
                        }
                        div { class: "space-y-0.5",
                            for item in items {
                                {
                                    let (badge, badge_tone) = nav_badge(item.label, draft_count, asked_me);
                                    let active = is_active(&route, &item.route);
                                    rsx! { NavLink { key: "{item.label}", item, active, folded: fold, badge, badge_tone, on_navigate } }
                                }
                            }
                        }
                    } else {
                        {
                            let open = !NAV_CLOSED.read().contains(group);
                            rsx! {
                                // A category: a dropdown row whose chevron turns, over its pages.
                                button {
                                    class: "nav-parent mt-1",
                                    "aria-expanded": open,
                                    "aria-controls": "{prefix}-group-{gi}",
                                    "data-testid": "nav-group",
                                    onclick: move |_| {
                                        let mut c = NAV_CLOSED.write();
                                        if !c.remove(group) {
                                            c.insert(group.to_string());
                                        }
                                        util::storage_set(NAV_CLOSED_KEY, &c.iter().cloned().collect::<Vec<_>>().join("|"));
                                    },
                                    Icon { name: group_icon(group), size: 17, class: "text-muted".to_string() }
                                    span { class: "flex-1 truncate", "{group}" }
                                    Icon { name: "chevron-down", size: 14, class: if open { "nav-chev open".to_string() } else { "nav-chev".to_string() } }
                                }
                                if open {
                                    ul { id: "{prefix}-group-{gi}", class: "nav-sub",
                                        for item in items {
                                            {
                                                let (badge, badge_tone) = nav_badge(item.label, draft_count, asked_me);
                                                let active = is_active(&route, &item.route);
                                                let page = item.page;
                                                let open = TABS_OPEN.read().get(page).copied().unwrap_or(active);
                                                rsx! {
                                                    SubItem { key: "{item.label}", item, active, badge, badge_tone, open, on_navigate,
                                                        on_toggle: move |_| { TABS_OPEN.write().insert(page, !open); } }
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
    }
}

/// Moves focus into a just-opened panel so Escape closes it straight away.
fn focus_panel(id: &str) {
    document::eval(&format!("setTimeout(() => document.getElementById('{id}')?.focus(), 0)"));
}

/// Phone and small tablet: the whole sidebar as a slide-out panel.
#[component]
fn MobileDrawer(on_close: EventHandler<()>) -> Element {
    use_dialog_focus();
    let app = use_app();
    let user = app.current_user.read().clone();
    rsx! {
        div {
            id: "mobile-drawer",
            class: "md:hidden fixed inset-0 z-50",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "Menu",
            tabindex: "-1",
            "data-testid": "mobile-drawer",
            onmounted: move |_| focus_panel("mobile-drawer"),
            onkeydown: move |e: KeyboardEvent| { if e.key() == Key::Escape { on_close.call(()); } trap_tab(&e); },
            div { class: "absolute inset-0 bg-scrim/30 fade-in", onclick: move |_| on_close.call(()) }
            aside { class: "absolute inset-y-0 left-0 w-[290px] max-w-[85vw] bg-sidebar border-r border-line shadow-pop flex flex-col drawer-in",
                div { class: "pl-4 pr-2 pt-4 pb-1 flex items-center gap-2.5",
                    div { class: "w-8 h-8 rounded-lg chip-on flex items-center justify-center font-serif text-sm shrink-0", "S" }
                    p { class: "text-sm font-semibold truncate flex-1", "Service 5 Management" }
                    button { class: "btn-icon btn-ghost h-9 w-9", "aria-label": "Close the menu", "data-testid": "menu-close", onclick: move |_| on_close.call(()), Icon { name: "x" } }
                }
                views::job_orders::QuickButton { fold: false }
                div { class: "flex-1 min-h-0 overflow-y-auto no-scrollbar",
                    crate::views::workspaces::WorkspaceSwitcher { fold: false }
                    NavTree { fold: false, prefix: "drawer", on_navigate: move |_| on_close.call(()) }
                }
                LiveStatus { class: "px-4 pb-2 text-xs text-muted" }
                if let Some(u) = user {
                    div { class: "p-2 m-2 rounded-lg border border-line space-y-2 safe-bottom",
                        div { class: "flex items-center gap-2.5 px-1 pt-1",
                            Avatar { name: u.name.clone(), size: 34 }
                            div { class: "min-w-0 flex-1",
                                p { class: "text-sm font-medium truncate", "{u.name}" }
                                p { class: "text-xs text-muted", "{u.role.label()}" }
                            }
                        }
                        // The drawer closes first (its focus returns to the menu button), then the library opens.
                        AccountActions { on_guide: move |_| { on_close.call(()); components::guide::open_user_guide_soon(); } }
                    }
                }
            }
        }
    }
}

/// The bottom bar's "More": every page, in the same categories as the sidebar.
#[component]
fn MoreSheet(on_close: EventHandler<()>) -> Element {
    use_dialog_focus();
    let app = use_app();
    let route: Route = use_route();
    let nav = nav_for(app);
    rsx! {
        div {
            id: "more-sheet",
            class: "md:hidden fixed inset-0 z-50",
            role: "dialog",
            "aria-modal": "true",
            "aria-label": "More pages",
            tabindex: "-1",
            "data-testid": "more-sheet",
            onmounted: move |_| focus_panel("more-sheet"),
            onkeydown: move |e: KeyboardEvent| { if e.key() == Key::Escape { on_close.call(()); } trap_tab(&e); },
            div { class: "absolute inset-0 bg-scrim/30 fade-in", onclick: move |_| on_close.call(()) }
            div { class: "absolute inset-x-0 bottom-0 max-h-[80vh] overflow-y-auto bg-surface rounded-t-2xl shadow-pop sheet-in safe-bottom",
                div { class: "sticky top-0 bg-surface/95 backdrop-blur flex items-center justify-between px-5 h-14 border-b border-line",
                    p { class: "font-semibold", "All pages" }
                    button { class: "btn-icon btn-ghost", "aria-label": "Close", "data-testid": "more-close", onclick: move |_| on_close.call(()), Icon { name: "x" } }
                }
                div { class: "px-4 pt-2 pb-24 space-y-4",
                    for (group, items) in nav_groups(&nav) {
                        section { key: "{group}", "data-testid": "more-group",
                            p { class: "flex items-center gap-2 px-1 pt-2 pb-1.5 text-xs font-semibold uppercase tracking-wide text-muted",
                                Icon { name: if group.is_empty() { "home" } else { group_icon(group) }, size: 14 }
                                if group.is_empty() { "Start" } else { "{group}" }
                            }
                            div { class: "grid grid-cols-3 gap-2",
                                for item in items {
                                    Link {
                                        key: "{item.label}",
                                        to: item.route.clone(),
                                        class: if is_active(&route, &item.route) { "more-tile active" } else { "more-tile" },
                                        "data-testid": "more-link",
                                        onclick: move |_| on_close.call(()),
                                        Icon { name: item.icon, size: 20, class: item.hue.ink().to_string() }
                                        span { class: "text-xs text-center leading-tight", "{item.label}" }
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

/// "Offline Mode — X Updates Queued" (Phase 3 §4).
#[component]
fn OfflineBanner() -> Element {
    let app = use_app();
    let pending = sync::waiting_count(app);
    let online = (app.is_online)();
    let syncing = (app.syncing)();
    let text = if !online {
        format!("You're offline — {} saved on this device", util::plural(pending, "update"))
    } else if syncing {
        format!("Back online — sending {}…", util::plural(pending, "update"))
    } else {
        format!("{} waiting to send", util::plural(pending, "update"))
    };
    rsx! {
        div {
            class: "sticky top-12 md:top-0 z-30 bg-tag-amber-bg text-tag-amber-text border-b border-tag-amber-text/20 fade-in",
            "data-testid": "offline-badge",
            div { class: "w-full px-4 sm:px-6 lg:px-10 h-10 flex items-center gap-2 text-sm font-medium",
                Icon { name: match online { true => "refresh", false => "wifi-off" } }
                span { class: "flex-1", "{text}" }
                if !online {
                    span { class: "hidden sm:inline font-normal opacity-80", "Keep working — everything syncs automatically." }
                } else if pending > 0 && !syncing {
                    button {
                        class: "btn h-7 bg-surface/60 hover:bg-surface text-tag-amber-text",
                        onclick: move |_| { spawn(async move { sync::flush(app).await; }); },
                        "Send now"
                    }
                }
            }
        }
    }
}

/// Changes the server refused when they were sent: kept, with its words, until the person decides (D-103).
#[component]
fn UnsentBanner() -> Element {
    let app = use_app();
    let mut open = use_signal(|| false);
    let list = sync::refused_mine(app);
    if list.is_empty() {
        return rsx! {};
    }
    let last = list.len() == 1;
    rsx! {
        div {
            class: "bg-tag-amber-bg text-tag-amber-text border-b border-tag-amber-text/20 fade-in",
            "data-testid": "unsent-badge",
            div { class: "w-full px-4 sm:px-6 lg:px-10 h-10 flex items-center gap-2 text-sm font-medium",
                Icon { name: "alert" }
                span { class: "flex-1", "{list.len()} couldn't be sent" }
                button { class: "btn h-7 bg-surface/60 hover:bg-surface text-tag-amber-text", "data-testid": "unsent-open", onclick: move |_| open.set(true), "Review" }
            }
        }
        if open() {
            Modal { title: "Couldn't send", on_close: move |_| open.set(false),
                div { class: "space-y-3", "data-testid": "unsent-modal",
                    for (m, key) in list.into_iter().map(|m| (m.clone(), m.key)) {
                        div { key: "{key}", class: "card p-3 space-y-2", "data-testid": "unsent-item",
                            p { class: "text-sm font-medium", "{m.label}" }
                            p { class: "text-xs text-muted", "Saved " {util::local(m.queued_at).format("%b %-d, %-I:%M %p").to_string()} }
                            p { class: "text-sm", "data-testid": "unsent-reason", "{m.refused.clone().unwrap_or_default()}" }
                            div { class: "flex flex-wrap gap-2",
                                button { class: "btn-secondary h-9", "data-testid": "unsent-retry",
                                    onclick: move |_| { let m = m.clone(); if last { open.set(false); } spawn(async move { sync::retry(app, m).await; }); },
                                    "Try again"
                                }
                                button { class: "btn-ghost h-9", "data-testid": "unsent-discard",
                                    onclick: move |_| { if last { open.set(false); } spawn(async move { sync::discard(app, key).await; }); },
                                    "Discard"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Phone header: estate name, live status and the account menu.
#[component]
fn MobileTopBar(menu_open: bool, on_menu: EventHandler<()>) -> Element {
    let app = use_app();
    let mut open = use_signal(|| false);
    let user = app.current_user.read().clone();
    rsx! {
        div { class: "md:hidden sticky top-0 z-40 h-12 glass rounded-none border-x-0 border-t-0 shadow-none",
            div { class: "h-full px-2 flex items-center gap-2",
                button { class: "btn-icon btn-ghost h-10 w-10", "aria-label": "Open the menu", "aria-expanded": menu_open, "aria-haspopup": "dialog", "data-testid": "menu-open",
                    onclick: move |_| on_menu.call(()),
                    svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.75", stroke_linecap: "round", "aria-hidden": "true",
                        path { d: "M4 7h16M4 12h16M4 17h16" }
                    }
                }
                div { class: "w-7 h-7 rounded-md chip-on flex items-center justify-center font-serif text-sm shrink-0", "S" }
                p { class: "text-sm font-semibold truncate flex-1", "Service 5 Management" }
                crate::views::workspaces::WorkspaceChip {}
                LiveStatus { class: "text-xs text-muted" }
                components::guide::PageGuideButton { compact: true }
                button { class: "btn-icon btn-ghost", "aria-label": "Account", "data-testid": "account-menu", onclick: move |_| open.toggle(),
                    Avatar { name: user.as_ref().map(|u| u.name.clone()).unwrap_or_default(), size: 26 }
                }
            }
            if open() {
                div { class: "absolute right-3 top-12 w-64 card shadow-pop p-3 space-y-2 scale-in",
                    if let Some(u) = user {
                        div { class: "px-1",
                            p { class: "text-sm font-medium truncate", "{u.name}" }
                            p { class: "text-xs text-muted", "{u.role.label()}" }
                        }
                    }
                    AccountActions { on_guide: move |_| { open.set(false); components::guide::open_user_guide(); } }
                }
            }
        }
    }
}

/// "Live" / "Offline" dot for the live-update connection.
#[component]
fn LiveStatus(class: &'static str, #[props(default)] compact: bool) -> Element {
    let app = use_app();
    let connected = (app.ws_connected)();
    let online = (app.is_online)();
    rsx! {
        span {
            class: "flex items-center gap-1.5 {class}",
            title: if connected { "Live updates are on" } else { "Reconnecting to live updates…" },
            span { class: if !online { "w-1.5 h-1.5 rounded-full status-dot-offline" } else if connected { "w-1.5 h-1.5 rounded-full status-dot-live" } else { "w-1.5 h-1.5 rounded-full bg-muted/50 animate-pulse" }, "aria-hidden": "true" }
            // The state is words too, never colour alone (hidden visually in the compact form).
            span { class: if compact { "sr-only" } else { "" },
                if !online { "Offline" } else if connected { "Live" } else { "Connecting…" }
            }
        }
    }
}

/// One menu entry: a coloured icon tile, the name, and a count if something is waiting.
#[component]
fn NavLink(item: NavItem, active: bool, folded: bool, badge: usize, badge_tone: &'static str, #[props(default)] on_navigate: Option<EventHandler<()>>) -> Element {
    let class = match (active, folded) {
        (true, true) => "nav-link active h-10 justify-center px-0",
        (false, true) => "nav-link h-10 justify-center px-0",
        (true, false) => "nav-link active h-9",
        (false, false) => "nav-link h-9",
    };
    let name = if badge > 0 { format!("{}, {badge} new", item.label) } else { item.label.to_string() };
    rsx! {
        Link {
            to: item.route.clone(),
            class,
            onclick: move |_| { if let Some(h) = on_navigate { h.call(()) } },
            title: if folded { name.clone() } else { String::new() },
            "aria-label": "{name}",
            "data-testid": if item.label == "Infractions" { Some("nav-infractions") } else { None },
            span { class: "relative w-5 h-5 flex items-center justify-center shrink-0",
                Icon { name: item.icon, size: 17 }
                if folded && badge > 0 {
                    span { class: "absolute -top-1.5 -right-1.5 min-w-[16px] h-4 px-1 rounded-full badge-count text-[10px] leading-4 font-semibold text-center", "{badge}" }
                }
            }
            if !folded {
                span { class: "flex-1 truncate", "{item.label}" }
                if badge > 0 {
                    span { class: "pill {badge_tone}", "data-testid": "nav-badge", "{badge}" }
                }
            }
        }
    }
}

fn nav_badge(label: &str, drafts: usize, asked: usize) -> (usize, &'static str) {
    match label {
        "Issues" => (drafts, "bg-tag-amber-bg text-tag-amber-text"),
        "Report" => (asked, "bg-tag-blue-bg text-tag-blue-text"),
        _ => (0, ""),
    }
}

fn group_icon(group: &str) -> &'static str {
    match group {
        "Workforce & crew" => "users",
        "Operations & duty" => "clock",
        "System & admin" => "settings",
        _ => "map",
    }
}

/// A page inside a sidebar category. A page with tabs opens into those tabs,
/// which match the tab bar on the page: pick either one and both follow.
#[component]
fn SubItem(item: NavItem, active: bool, badge: usize, badge_tone: &'static str, open: bool, on_toggle: EventHandler<()>, #[props(default)] on_navigate: Option<EventHandler<()>>) -> Element {
    let app = use_app();
    let page = item.page;
    let route: Route = use_route();
    let here = section_of(&route);
    let tabs = views::page_tabs(app, page);
    let sections = views::route_sections(app, &item.route);
    let tab = current_tab(page, &tabs);
    let nested = !tabs.is_empty() || !sections.is_empty();
    let name = if badge > 0 { format!("{}, {badge} new", item.label) } else { item.label.to_string() };
    let class = match (active, !nested) {
        (true, true) => "nav-sub-link active",
        (true, false) => "nav-sub-link current",
        _ => "nav-sub-link",
    };
    rsx! {
        li { class: "relative",
            Link { to: item.route.clone(), class, "aria-label": "{name}", "data-testid": if item.label == "Infractions" { Some("nav-infractions") } else { None }, onclick: move |_| { if let Some(h) = on_navigate { h.call(()) } },
                span { class: "flex-1 truncate", "{item.label}" }
                if badge > 0 {
                    span { class: "pill {badge_tone}", "data-testid": "nav-badge", "{badge}" }
                }
                if nested {
                    span { class: "w-5 shrink-0" }
                }
            }
            if nested {
                button {
                    class: "nav-chev-btn",
                    "aria-label": if open { format!("Hide the {} sections", item.label) } else { format!("Show the {} sections", item.label) },
                    "aria-expanded": open,
                    "data-testid": "nav-expand",
                    onclick: move |_| on_toggle.call(()),
                    Icon { name: "chevron-down", size: 14, class: if open { "nav-chev open".to_string() } else { "nav-chev".to_string() } }
                }
                if open {
                    ul { class: "nav-sub",
                        for t in tabs.iter().copied() {
                            li { key: "{t}",
                                Link {
                                    to: item.route.clone(),
                                    class: if active && tab == t { "nav-sub-link active" } else { "nav-sub-link" },
                                    // Named apart from top-level pages of the same name (Paper forms' Inspections tab).
                                    "aria-label": "{t} tab",
                                    // Every tab shares the page's address; only the open one is the current page.
                                    "aria-current": if active && tab == t { "page" } else { "false" },
                                    "data-testid": "nav-tab-{t}",
                                    onclick: move |_| {
                                        PAGE_TABS.write().insert(page, t);
                                        if let Some(h) = on_navigate { h.call(()) }
                                    },
                                    "{t}"
                                }
                            }
                        }
                        for (label, to) in sections {
                            li { key: "{label}",
                                Link {
                                    class: if same_page(&here, &to) { "nav-sub-link active" } else { "nav-sub-link" },
                                    "aria-label": "{label} section",
                                    "aria-current": if same_page(&here, &to) { "page" } else { "false" },
                                    "data-testid": "nav-section-{label}",
                                    onclick: move |_| { if let Some(h) = on_navigate { h.call(()) } },
                                    to,
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------- route views

#[component]
fn Home() -> Element {
    let app = use_app();
    if app.current_workspace() == Some(Domain::Financial) {
        return rsx! { views::financial::FinancialView {} };
    }
    rsx! { HomeView {} }
}

#[component]
fn Zone(id: Uuid) -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { ZonePage { key: "{id}", id } }
}

/// A published progress report opened from a project page (D9: the owner reads it here; the server
/// decides who may).
#[component]
fn ProjectReport(id: Uuid, pid: Uuid) -> Element {
    rsx! { views::construction_daily::PublicationPrintView { id: pid, back: Route::Project { id } } }
}

#[component]
fn Project(id: Uuid) -> Element {
    // A link to a project opens the workspace it belongs to (when this person may enter it).
    let app = use_app();
    use_effect(move || {
        let domain = app.details.read().get(&id).and_then(|d| d.item.domain);
        if let Some(d) = domain {
            if app.workspaces_on() && app.current_workspace() != Some(d) && app.can(d.permission()) {
                views::workspaces::switch_workspace(app, d);
            }
        }
    });
    if app.lacks_workspace() {
        return no_workspace();
    }
    rsx! { ProjectPage { key: "{id}", id } }
}

#[component]
fn Handover(id: Uuid) -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { HandoverPage { key: "{id}", id } }
}

#[component]
fn Agenda() -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { AgendaView {} }
}

#[component]
fn Crew() -> Element {
    let app = use_app();
    // The crew list is the workers list, which the server gives only to the workforce modules.
    if app.is_staff() && !views::reads_workforce(app) {
        return no_access("hard-hat", "Crew", "Move crew between jobs");
    }
    rsx! { StaffOnly { CrewView {} } }
}

#[component]
fn Equipment() -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { StaffOnly { EquipmentView {} } }
}

#[component]
fn Decisions() -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { StaffOnly { DecisionsView {} } }
}

/// Construction progress pages need a workspace and the grant (the server refuses them otherwise).
fn construction_gate() -> Option<Element> {
    let app = use_app();
    if app.lacks_workspace() {
        return Some(no_workspace());
    }
    if !app.can(Permission::ViewConstructionProgress) {
        return Some(rsx! { components::ui::EmptyState { icon: "layers", title: "You can't see construction progress yet", body: "Ask the Office Admin to give you \u{201c}See construction progress\u{201d}." } });
    }
    None
}

#[component]
fn ConstructionProjects() -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_projects::ConstructionProjectsView {} })
}

#[component]
fn ConstructionDaily() -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::DailyUpdatesView {} })
}

#[component]
fn ConstructionDay(id: Uuid, date: chrono::NaiveDate) -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::DailyDayView { key: "{id}-{date}", id, date } })
}

#[component]
fn ConstructionPaperForm(id: Uuid, date: chrono::NaiveDate) -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::PaperFormView { id, date } })
}

#[component]
fn ConstructionSchedule(id: Uuid) -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_schedule::ScheduleView { key: "{id}", id } })
}

#[component]
fn ConstructionMaterials() -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_materials::MaterialsView {} })
}

#[component]
fn ConstructionReports() -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::ConstructionReportsView {} })
}

#[component]
fn ConstructionReportsPrint(period: String, day: chrono::NaiveDate) -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::ReportsPrintView { period: period.clone(), day } })
}

#[component]
fn ConstructionPublicationPrint(id: Uuid) -> Element {
    construction_gate().unwrap_or_else(|| rsx! { views::construction_daily::PublicationPrintView { id } })
}

#[component]
fn Studio() -> Element {
    let app = use_app();
    if app.lacks_workspace() {
        return no_workspace();
    }
    if !app.can(Permission::ManageMap) {
        return rsx! { components::ui::EmptyState { icon: "pen-tool", title: "You don't have access to Map Studio", body: "Ask the Office Admin to give you \u{201c}Edit the estate map\u{201d}." } };
    }
    rsx! { MapStudio {} }
}

#[component]
fn People() -> Element {
    let app = use_app();
    if !app.can(Permission::ManagePeople) {
        return rsx! { components::ui::EmptyState { icon: "users", title: "You don't have access to People", body: "Ask the Office Admin to give you \u{201c}Add people & reset passwords\u{201d}." } };
    }
    rsx! { PeopleView {} }
}

#[component]
fn Personnel() -> Element {
    let app = use_app();
    if !app.can(Permission::ManageWorkforce) && !app.can(Permission::ManageCrew) {
        return rsx! { components::ui::EmptyState { icon: "users", title: "You don't have access to Personnel", body: "Ask the Office Admin to give you \u{201c}Manage workers & volunteers\u{201d}." } };
    }
    rsx! { views::personnel::PersonnelView {} }
}

#[component]
fn Assignments() -> Element {
    let app = use_app();
    if !app.can(Permission::ManageWorkforce) && !app.can(Permission::ManageCrew) {
        return no_access("users", "Assignments", "Manage workers & volunteers");
    }
    rsx! { views::assignments::AssignmentsView {} }
}

fn no_access(icon: &'static str, page: &str, permission: &str) -> Element {
    rsx! { components::ui::EmptyState { icon, title: format!("You don't have access to {page}"), body: format!("Ask the Office Admin to give you \u{201c}{permission}\u{201d}.") } }
}

/// The estate's pages for staff with neither workspace (`AppState::lacks_workspace`).
fn no_workspace() -> Element {
    rsx! {
        components::ui::EmptyState {
            icon: "map",
            title: "You don't have a workspace yet",
            body: "Ask the Office Admin to give you \u{201c}Construction workspace\u{201d} or \u{201c}Maintenance workspace\u{201d}.",
        }
    }
}

#[component]
fn Financial() -> Element {
    rsx! { views::financial::FinancialView {} }
}

#[component]
fn FinancialProject(id: Uuid) -> Element {
    rsx! { views::financial::ProjectPage { id } }
}

#[component]
fn FinancialCosting(id: Uuid) -> Element {
    rsx! { views::financial_costing::CostingPage { id } }
}

#[component]
fn FinancialOpen(section: String) -> Element {
    rsx! { views::financial::OpenSection { section } }
}

#[component]
fn FinancialEncode(project: String) -> Element {
    rsx! { views::financial_encode::EncodePage { project } }
}

#[component]
fn FinancialReview(kind: String) -> Element {
    rsx! { views::financial::ReviewPage { kind } }
}

#[component]
fn FinancialAudit(project: String) -> Element {
    rsx! { views::financial_audit::AuditPage { project } }
}

#[component]
fn FinancialImport() -> Element {
    rsx! { views::financial::ImportPage {} }
}

#[component]
fn Workforce() -> Element {
    views::workspaces::use_construction_entry(use_app());
    if views::page_tabs(use_app(), "workforce").is_empty() {
        return no_access("layers", "workforce records", "Assignments, personnel & project groups");
    }
    rsx! { views::workforce_ops::WorkforceView {} }
}

/// The workforce dashboard: counts and birthdays, the paired panels and stale tasks, then the charts.
#[component]
fn WorkforceDashboard() -> Element {
    views::workspaces::use_construction_entry(use_app());
    if !use_app().can(views::tab_permission("Dashboard")) {
        return no_access("dashboard", "the workforce dashboard", "Workforce reports");
    }
    rsx! { views::workforce_ops::WorkforceDashboardView {} }
}

#[component]
fn Infractions(tab: String) -> Element {
    if !use_app().can(Permission::ViewInfractions) {
        return no_access("alert", "infractions", "See infraction cases");
    }
    rsx! { views::infractions::InfractionsView { tab } }
}

#[component]
fn InfractionCase(id: Uuid) -> Element {
    rsx! { views::infractions::detail::CasePage { id } }
}

#[component]
fn InfractionStatement(id: Uuid) -> Element {
    rsx! { views::infractions::workspace::StatementPage { id } }
}

#[component]
fn InfractionPerson(id: Uuid) -> Element {
    rsx! { views::infractions::history::PersonPage { id } }
}

#[component]
fn InfractionPrintCase(id: Uuid) -> Element {
    rsx! { views::infractions::print::PrintCasePage { id } }
}

#[component]
fn InfractionPrintPerson(id: Uuid) -> Element {
    rsx! { views::infractions::print::PrintPersonPage { id } }
}

#[component]
fn InfractionPrintStatement(id: Uuid) -> Element {
    rsx! { views::infractions::print::PrintStatementPage { id } }
}

#[component]
fn Operations() -> Element {
    views::workspaces::use_construction_entry(use_app());
    if views::page_tabs(use_app(), "operations").is_empty() {
        return no_access("clock", "operations", "Overnight duty");
    }
    rsx! { views::workforce_ops::OperationsView {} }
}

#[component]
fn Clinic() -> Element {
    if !use_app().can(Permission::ManageClinic) {
        return no_access("info", "the clinic ledger", "Clinic ledger (medical records)");
    }
    rsx! { views::clinic::ClinicView {} }
}

#[component]
fn MaintDashboard() -> Element {
    rsx! { views::maint::dashboard::DashboardPage {} }
}

#[component]
fn MaintMonitors() -> Element {
    rsx! { views::maint::monitors::MonitorsPage {} }
}

#[component]
fn MaintForms() -> Element {
    rsx! { views::maint::forms::FormsPage {} }
}

#[component]
fn MaintInspections() -> Element {
    rsx! { views::maint::inspections::InspectionsPage {} }
}

#[component]
fn MaintConcerns() -> Element {
    rsx! { views::maint::concerns::ConcernsPage {} }
}

#[component]
fn MaintWorkOrders() -> Element {
    rsx! { views::maint::work::WorkOrdersPage {} }
}

#[component]
fn MaintEquipmentCare() -> Element {
    rsx! { views::maint::assets::EquipmentCarePage {} }
}

#[component]
fn MaintResidential() -> Element {
    rsx! { views::maint::residential::OverviewPage {} }
}

#[component]
fn MaintResidentialItems(kpi: String, zone: String, window: String) -> Element {
    rsx! { views::maint::residential::RecordsPage { kpi, zone, window } }
}

#[component]
fn MaintResidentialZone(id: Uuid) -> Element {
    rsx! { views::maint::residential::ZonePage { id } }
}

#[component]
fn MaintResidentialReview() -> Element {
    rsx! { views::maint::residential::ReviewPage {} }
}

#[component]
fn MaintResidentialAlerts() -> Element {
    rsx! { views::maint::residential_work::AlertsPage {} }
}

#[component]
fn MaintResidentialWork() -> Element {
    rsx! { views::maint::residential_work::WorkPage {} }
}

#[component]
fn MaintResidentialOrder(id: Uuid) -> Element {
    rsx! { views::maint::residential_work::OrderPage { id } }
}

#[component]
fn MaintResidentialPlans() -> Element {
    rsx! { views::maint::residential_plans::PlansPage {} }
}

#[component]
fn MaintResidentialMonitoring() -> Element {
    rsx! { views::maint::residential_watch::MonitoringPage {} }
}

#[component]
fn MaintResidentialReports() -> Element {
    rsx! { views::maint::residential_watch::ReportsPage {} }
}

#[component]
fn MaintResidentialEquipment() -> Element {
    rsx! { views::maint::residential_assets::EquipmentPage {} }
}

#[component]
fn MaintResidentialEquipmentItem(id: Uuid) -> Element {
    rsx! { views::maint::residential_assets::EquipmentItemPage { id } }
}

#[component]
fn MaintResidentialAccess(zone: String, order: String) -> Element {
    rsx! { views::maint::residential_access::AccessPage { zone, order } }
}

#[component]
fn MaintResidentialReplacements() -> Element {
    rsx! { views::maint::residential_replace::ReplacementsPage {} }
}

#[component]
fn MaintResidentialReplacement(id: Uuid) -> Element {
    rsx! { views::maint::residential_replace::ReplacementPage { id } }
}

#[component]
fn MaintEmergency() -> Element {
    rsx! { views::maint::incidents::EmergencyPage {} }
}

#[component]
fn MaintAlertsReports() -> Element {
    rsx! { views::maint::overview::AlertsReportsPage {} }
}

#[component]
fn Settings() -> Element {
    // Everyone may open Settings: without "Change estate settings" only the
    // personal Appearance tab is offered (views::settings_tabs), and the
    // server still refuses estate changes.
    rsx! { SettingsView {} }
}

#[component]
fn Access() -> Element {
    let app = use_app();
    if !app.can(Permission::ManageAccess) {
        return rsx! { components::ui::EmptyState { icon: "shield", title: "You don't have access to the access matrix", body: "Ask the Office Admin to give you \u{201c}Change access\u{201d}." } };
    }
    rsx! { AccessView {} }
}

#[component]
fn Archive() -> Element {
    if use_app().lacks_workspace() {
        return no_workspace();
    }
    rsx! { ArchiveView {} }
}

#[component]
fn NotFound(segments: Vec<String>) -> Element {
    rsx! {
        div { class: "py-16",
            components::ui::EmptyState { icon: "map", title: "This page doesn't exist", body: "It may have moved. Head back to the overview." }
            div { class: "flex justify-center",
                Link { to: Route::Home {}, class: "btn-secondary", "Back to overview" }
            }
        }
    }
}

#[component]
fn StaffOnly(children: Element) -> Element {
    let app = use_app();
    if app.is_staff() {
        return children;
    }
    rsx! {
        div { class: "py-16",
            components::ui::EmptyState {
                icon: "hard-hat",
                title: "This page is for the site team",
                body: "It's for the Office Admin and Site Monitors. Sign in with a staff account to use it.",
            }
            div { class: "flex justify-center",
                Link { to: Route::Home {}, class: "btn-secondary", "Back to overview" }
            }
        }
    }
}

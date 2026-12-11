//! Construction → Projects (Phase 27 / B2): every construction project this person reaches as flat rows
//! with a thin bar, in one request (`GET /api/construction/portfolio`). A row opens in place (its plan
//! is fetched only then) and keeps its own link to the project. Figures a later phase brings (materials,
//! a baseline and forecast) say "Not available yet" instead of being guessed.

use std::collections::HashSet;

use dioxus::prelude::*;
use shared::construction::*;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{current_tab, Disclosure, EmptyState, Icon, PageTabs, Pill, ProgressBar, SkeletonPage, PAGE_TABS};
use crate::services::sync::CONSTRUCTION_EPOCH;
use crate::state::{use_app, ToastTone};
use crate::util;
use crate::Route;

pub const PAGE: &str = "construction-projects";
pub const TABS: [&str; 4] = ["All", "Construction", "Renovation", "Remediation"];

fn category_of(tab: &str) -> Option<ProjectCategory> {
    ProjectCategory::ALL.into_iter().find(|c| c.label() == tab)
}

/// A percentage kept in ten-thousandths, shown with one decimal (rounded down, like every bar).
pub fn pct_e4(v: i32) -> String {
    let v = v.clamp(0, 1_000_000);
    format!("{}.{}%", v / 10_000, (v % 10_000) / 1_000)
}

/// What the page shows of `rows`: the tab, the search (name, zone or current phase), the filters, then the sort.
#[derive(Clone, Copy)]
pub struct Filter<'a> {
    pub category: Option<ProjectCategory>,
    pub query: &'a str,
    pub show: PortfolioShow,
    pub favorites: Option<&'a [Uuid]>,
    pub sort: PortfolioSort,
}

pub fn visible(rows: &[PortfolioRow], f: &Filter, zone: impl Fn(Uuid) -> String) -> Vec<PortfolioRow> {
    let q = f.query.trim().to_lowercase();
    let mut out: Vec<PortfolioRow> = rows
        .iter()
        .filter(|r| f.category.is_none_or(|c| r.category == c))
        .filter(|r| f.show.keeps(r.status))
        .filter(|r| f.favorites.is_none_or(|fav| fav.contains(&r.id)))
        .filter(|r| {
            q.is_empty()
                || r.title.to_lowercase().contains(&q)
                || zone(r.area_id).to_lowercase().contains(&q)
                || r.current_phase.as_deref().is_some_and(|p| p.to_lowercase().contains(&q))
        })
        .cloned()
        .collect();
    match f.sort {
        PortfolioSort::Updated => out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.title.cmp(&b.title))),
        PortfolioSort::Name => out.sort_by_key(|r| r.title.to_lowercase()),
        PortfolioSort::Progress => out.sort_by(|a, b| b.progress.cmp(&a.progress).then_with(|| a.title.cmp(&b.title))),
        PortfolioSort::Deadline => out.sort_by(|a, b| a.deadline.cmp(&b.deadline).then_with(|| a.title.cmp(&b.title))),
    }
    out
}

#[component]
pub fn ConstructionProjectsView() -> Element {
    let app = use_app();
    let mut rows = use_signal(|| None::<Result<Vec<PortfolioRow>, String>>);
    let mut prefs = use_signal(PortfolioPrefs::default);
    let mut query = use_signal(String::new);
    let mut sort = use_signal(PortfolioSort::default);
    let mut show = use_signal(PortfolioShow::default);
    let mut favorites_only = use_signal(|| false);
    let mut open = use_signal(HashSet::<Uuid>::new);
    let mut naming = use_signal(|| None::<String>);
    let mut saving = use_signal(|| false);

    // One request, again whenever construction data or the project list changes. A reload keeps the
    // rows on screen (and so the scroll and the open rows) until the new ones arrive.
    use_effect(move || {
        let _ = CONSTRUCTION_EPOCH();
        let _ = app.work_items.read().as_ref().map(|w| w.len());
        spawn(async move {
            match api::get::<Portfolio>("/construction/portfolio").await {
                Ok(p) => {
                    prefs.set(p.prefs);
                    rows.set(Some(Ok(p.rows)));
                }
                Err(e) if !matches!(*rows.peek(), Some(Ok(_))) => rows.set(Some(Err(e.message()))),
                Err(_) => {}
            }
        });
    });

    // Favourites and views are saved whole; the screen changes at once and goes back if the save fails.
    let mut save = move |next: PortfolioPrefs| {
        if *saving.peek() {
            return;
        }
        saving.set(true);
        let before = prefs.peek().clone();
        prefs.set(next.clone());
        spawn(async move {
            let answer = api::put::<_, PortfolioPrefs>("/construction/portfolio/prefs", &next).await;
            saving.set(false);
            match answer {
                Ok(saved) => prefs.set(saved),
                Err(e) => {
                    prefs.set(before);
                    if matches!(e, api::ApiFail::Server(409, _)) {
                        *CONSTRUCTION_EPOCH.write() += 1;
                    }
                    app.toast(ToastTone::Error, "Couldn't save your favourites", Some(e.message()));
                }
            }
        });
    };

    let tab = current_tab(PAGE, &TABS);
    let flat = app.flat_areas();
    let zone = |id: Uuid| util::area_path_label(&flat, id);
    let current = prefs();
    let typed = query();
    let filter = Filter {
        category: category_of(tab),
        query: &typed,
        show: show(),
        favorites: if favorites_only() { Some(&current.favorites) } else { None },
        sort: sort(),
    };

    let body = match &*rows.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the projects", body: e.clone() } },
        Some(Ok(all)) => {
            let list = visible(all, &filter, zone);
            let total = all.len();
            if list.is_empty() {
                rsx! {
                    div { class: "card p-6",
                        EmptyState {
                            icon: "search",
                            title: if total == 0 { "No construction projects yet" } else { "No projects match" },
                            body: if total == 0 { "Projects you can see appear here." } else { "Try another tab, search or filter." },
                        }
                    }
                }
            } else {
                let shown = list.len();
                rsx! {
                    p { class: "text-sm text-muted", "data-testid": "project-count", "{shown} of {total} projects" }
                    ul { class: "project-list", "data-testid": "project-list",
                        for r in list {
                            {
                                let id = r.id;
                                let is_open = open.read().contains(&id);
                                let favourite = current.favorites.contains(&id);
                                let zone_label = zone(r.area_id);
                                rsx! {
                                    li { key: "{id}", class: "project-row", "data-testid": "project-row", "data-id": "{id}",
                                        div { class: "flex items-start gap-2",
                                            Disclosure {
                                                open: is_open,
                                                controls: format!("project-details-{id}"),
                                                label: if is_open { format!("Hide details of {}", r.title) } else { format!("Show details of {}", r.title) },
                                                on_toggle: move |_| {
                                                    let mut o = open.write();
                                                    if !o.remove(&id) {
                                                        o.insert(id);
                                                    }
                                                },
                                            }
                                            div { class: "flex-1 min-w-0 pt-1",
                                                div { class: "flex items-baseline gap-3 mb-1.5",
                                                    Link { to: Route::Project { id }, class: "text-[15px] font-medium truncate hover:underline", "data-testid": "project-open", "{r.title}" }
                                                    span { class: "ml-auto text-sm font-medium tabular", "data-testid": "project-progress", "{r.progress}%" }
                                                }
                                                ProgressBar { value: r.progress, label: format!("{}: {}% complete", r.title, r.progress) }
                                                div { class: "project-row-meta mt-1.5",
                                                    Pill { tone: r.status.tone(), text: r.status.label() }
                                                    span { "{r.category.label()}" }
                                                    span { "aria-hidden": "true", "\u{b7}" }
                                                    span { "{zone_label}" }
                                                    span { "aria-hidden": "true", "\u{b7}" }
                                                    span { class: "tabular", "{r.phases_done} of {r.phases_total} phases done" }
                                                    if let Some(p) = &r.current_phase {
                                                        span { "aria-hidden": "true", "\u{b7}" }
                                                        span { "Now: {p}" }
                                                    }
                                                    span { "aria-hidden": "true", "\u{b7}" }
                                                    span { class: "tabular", "Target {util::day(r.deadline)}" }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: if favourite { "btn-icon btn-ghost h-8 w-8 shrink-0 text-accent-ink" } else { "btn-icon btn-ghost h-8 w-8 shrink-0 text-muted" },
                                                "aria-pressed": favourite,
                                                disabled: saving(),
                                                "aria-label": if favourite { format!("Remove {} from favourites", r.title) } else { format!("Add {} to favourites", r.title) },
                                                "data-testid": "project-favourite",
                                                onclick: move |_| {
                                                    let mut next = prefs.peek().clone();
                                                    if favourite {
                                                        next.favorites.retain(|f| *f != id);
                                                    } else {
                                                        next.favorites.push(id);
                                                    }
                                                    save(next);
                                                },
                                                Icon { name: "star", size: 16, class: if favourite { "fill-current".to_string() } else { String::new() } }
                                            }
                                        }
                                        if is_open {
                                            div { id: "project-details-{id}", class: "pl-10 pr-2 pt-3", "data-testid": "project-details",
                                                ProjectDetails { row: r.clone() }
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
    };

    let views = current.views.clone();
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                nav { "aria-label": "Breadcrumb", class: "text-xs text-muted",
                    ol { class: "flex items-center gap-1.5",
                        li { Link { to: Route::Home {}, class: "hover:text-ink", "Construction" } }
                        li { "aria-hidden": "true", "/" }
                        li { "aria-current": "page", class: "text-ink", "Projects" }
                    }
                }
                h1 { class: "doc-title", "Projects" }
                p { class: "text-[15px] text-muted", "Every construction project you can see, with its progress. Open a row for its phases." }
            }
            PageTabs { page: PAGE, tabs: TABS.to_vec() }
            div { class: "flex flex-wrap items-center gap-2",
                div { class: "relative flex-1 min-w-[14rem]",
                    span { class: "absolute left-3 top-1/2 -translate-y-1/2 text-muted", Icon { name: "search" } }
                    input {
                        class: "field pl-9 h-10",
                        r#type: "search",
                        "aria-label": "Search projects",
                        "data-testid": "project-search",
                        placeholder: "Search by name, zone or phase",
                        value: "{query}",
                        oninput: move |e| query.set(e.value()),
                    }
                }
                label { class: "sr-only", r#for: "project-show", "Show" }
                select {
                    id: "project-show",
                    class: "field h-10 w-auto",
                    "data-testid": "project-show",
                    onchange: move |e| show.set(PortfolioShow::ALL.into_iter().find(|s| s.label() == e.value()).unwrap_or_default()),
                    for s in PortfolioShow::ALL {
                        option { value: s.label(), selected: show() == s, "{s.label()}" }
                    }
                }
                label { class: "sr-only", r#for: "project-sort", "Sort by" }
                select {
                    id: "project-sort",
                    class: "field h-10 w-auto",
                    "data-testid": "project-sort",
                    onchange: move |e| sort.set(PortfolioSort::ALL.into_iter().find(|s| s.label() == e.value()).unwrap_or_default()),
                    for s in PortfolioSort::ALL {
                        option { value: s.label(), selected: sort() == s, "{s.label()}" }
                    }
                }
                label { class: "flex items-center gap-2 text-sm h-10 px-1",
                    input { r#type: "checkbox", class: "accent-accent", "data-testid": "project-favourites-only", checked: favorites_only(), onchange: move |e| favorites_only.set(e.checked()) }
                    "Favourites only"
                }
            }
            div { class: "flex flex-wrap items-center gap-2", "data-testid": "saved-views",
                span { class: "text-xs text-muted", "Saved views" }
                for (i, v) in views.iter().cloned().enumerate() {
                    span { key: "{v.name}", class: "pill h-8 pl-3 pr-1 bg-hover text-ink gap-1",
                        button {
                            r#type: "button",
                            class: "hover:underline",
                            "data-testid": "saved-view",
                            onclick: {
                                let v = v.clone();
                                move |_| {
                                    PAGE_TABS.write().insert(PAGE, v.category.map(|c| c.label()).unwrap_or("All"));
                                    query.set(v.query.clone());
                                    sort.set(v.sort);
                                    show.set(v.show);
                                    favorites_only.set(v.favorites_only);
                                }
                            },
                            "{v.name}"
                        }
                        button {
                            r#type: "button",
                            class: "btn-icon btn-ghost h-6 w-6",
                            "aria-label": "Remove the view {v.name}",
                            onclick: move |_| {
                                let mut next = prefs.peek().clone();
                                if i < next.views.len() {
                                    next.views.remove(i);
                                }
                                save(next);
                            },
                            Icon { name: "x", size: 12 }
                        }
                    }
                }
                match naming() {
                    None => rsx! {
                        button { r#type: "button", class: "btn-ghost h-8 px-2 text-sm", "data-testid": "save-view", onclick: move |_| naming.set(Some(String::new())), "Save this view" }
                    },
                    Some(name) => rsx! {
                        form {
                            class: "flex items-center gap-1",
                            onsubmit: move |e| {
                                e.prevent_default();
                                let name = naming().unwrap_or_default();
                                if name.trim().is_empty() {
                                    return;
                                }
                                let mut next = prefs.peek().clone();
                                next.views.push(SavedView {
                                    name: name.trim().to_string(),
                                    category: category_of(current_tab(PAGE, &TABS)),
                                    query: query().trim().to_string(),
                                    sort: sort(),
                                    show: show(),
                                    favorites_only: favorites_only(),
                                });
                                naming.set(None);
                                save(next);
                            },
                            input { class: "field h-8 w-44", "aria-label": "Name of the view", "data-testid": "view-name", maxlength: "60", value: "{name}", oninput: move |e| naming.set(Some(e.value())) }
                            button { r#type: "submit", class: "btn-primary h-8 px-3 text-sm", "data-testid": "view-save", disabled: saving(), "Save" }
                            button { r#type: "button", class: "btn-ghost h-8 px-2 text-sm", onclick: move |_| naming.set(None), "Cancel" }
                        }
                    },
                }
            }
            {body}
        }
    }
}

/// A row's details, fetched when it is first opened (and again when construction data changes,
/// keeping the last answer on screen meanwhile).
#[component]
fn ProjectDetails(row: PortfolioRow) -> Element {
    let id = row.id;
    let app = use_app();
    let mut plan = use_signal(|| None::<Result<ProjectPlan, String>>);
    let mut latest = use_signal(|| None::<Publication>);
    use_effect(move || {
        let _ = CONSTRUCTION_EPOCH();
        spawn(async move {
            match api::get::<ProjectPlan>(&format!("/construction/projects/{id}/activities")).await {
                Ok(p) => plan.set(Some(Ok(p))),
                Err(e) if !matches!(*plan.peek(), Some(Ok(_))) => plan.set(Some(Err(e.message()))),
                Err(_) => {}
            }
            // The newest publication carries the last three completed activities.
            if let Ok(list) = api::get::<Vec<Publication>>(&format!("/construction/projects/{id}/publications")).await {
                latest.set(list.into_iter().max_by_key(|p| p.published_at));
            }
        });
    });
    let can_switch = app.can(shared::Permission::ManageConstructionSchedule) && (app.can(shared::Permission::ManageProjects) || row.role.is_some_and(|r| r >= ProjectRole::Manager));
    let today = shared::residential::manila_today(chrono::Utc::now());
    let completed = latest().map(|p| p.snapshot.completed).unwrap_or_default();
    let line = |what: &'static str, value: String| {
        rsx! {
            div { class: "flex items-baseline justify-between gap-3 py-1",
                span { class: "text-muted", "{what}" }
                span { class: "tabular", "{value}" }
            }
        }
    };
    let unavailable = |what: &'static str| {
        rsx! {
            div { class: "flex items-baseline justify-between gap-3 py-1", "data-testid": "not-available",
                span { class: "text-muted", "{what}" }
                span { class: "text-xs text-muted", "Not available yet" }
            }
        }
    };
    let counted = if row.mode == ProgressMode::Phases { "Finished phases" } else { "Activities" };
    rsx! {
        div { class: "grid gap-4 md:grid-cols-2 text-sm",
            section { "aria-label": "Phases",
                h3 { class: "label mb-2", "Phases" }
                match &*plan.read() {
                    None => rsx! { div { class: "skeleton h-16 w-full" } },
                    Some(Err(e)) => rsx! { p { class: "text-muted", "{e}" } },
                    Some(Ok(p)) => rsx! {
                        ul { class: "space-y-1.5",
                            for ph in p.phases.clone() {
                                li { key: "{ph.phase_id}", class: "flex items-baseline gap-2", "data-testid": "detail-phase",
                                    span { class: if ph.completed { "text-accent-ink w-3.5" } else { "text-muted w-3.5" }, "aria-hidden": "true",
                                        if ph.completed { Icon { name: "check", size: 14 } }
                                    }
                                    span { class: "flex-1 min-w-0 truncate", "{ph.phase_name}" }
                                    span { class: "text-xs text-muted tabular", "{ph.weight_percentage}% of the project" }
                                    span { class: "text-xs text-muted tabular", "{ph.activities.iter().filter(|a| !a.archived).count()} activities" }
                                    span { class: "sr-only", if ph.completed { "finished" } else { "not finished" } }
                                }
                            }
                        }
                    },
                }
            }
            section { "aria-label": "Progress",
                h3 { class: "label mb-2", "Progress" }
                {line("Recorded", pct_e4(row.physical_e4))}
                {line("Verified", pct_e4(row.verified_e4))}
                {line("Accepted", pct_e4(row.accepted_e4))}
                {line("Counted by", counted.to_string())}
                {unavailable("Planned by now")}
                {unavailable("Forecast finish")}
                {unavailable("Materials")}
                if !completed.is_empty() {
                    h3 { class: "label mt-3 mb-1", "Last completed" }
                    ul { class: "space-y-1", "data-testid": "detail-completed",
                        for q in completed {
                            li { key: "{q.code}", class: "flex items-baseline gap-2",
                                span { class: "text-muted tabular", "{q.code}" }
                                span { class: "flex-1 min-w-0 truncate", "{q.name}" }
                                span { class: "text-xs text-muted tabular", "{q.qty} {q.unit}" }
                            }
                        }
                    }
                }
                div { class: "flex flex-wrap gap-2 mt-3",
                    Link { to: Route::Project { id }, class: "btn-secondary h-9 px-3 inline-flex items-center", "Open project" }
                    Link { to: Route::ConstructionSchedule { id }, class: "btn-ghost h-9 px-3 inline-flex items-center", "data-testid": "detail-schedule", "Schedule" }
                    if row.mode == ProgressMode::Activities {
                        Link { to: Route::ConstructionDay { id, date: today }, class: "btn-ghost h-9 px-3 inline-flex items-center", "data-testid": "detail-daily", "Today's update" }
                    }
                }
                if can_switch {
                    if let Some(Ok(p)) = plan() {
                        div { class: "mt-4 pt-3 border-t border-line",
                            crate::views::construction_daily::ModeSwitch { id, mode: p.mode, version: p.version }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use shared::WorkStatus;

    fn row(title: &str, category: ProjectCategory, status: WorkStatus, progress: u8, days: i64) -> PortfolioRow {
        PortfolioRow {
            // A fixed id per title: the native test build has no random UUIDs.
            id: Uuid::from_u128(title.bytes().fold(1u128, |h, b| h.wrapping_mul(31).wrapping_add(b as u128))),
            area_id: Uuid::nil(),
            title: title.into(),
            category,
            status,
            progress,
            mode: ProgressMode::Phases,
            physical_e4: 0,
            verified_e4: 0,
            accepted_e4: 0,
            phases_total: 2,
            phases_done: 1,
            current_phase: Some("Roofing".into()),
            deadline: Utc::now() + Duration::days(days),
            updated_at: Utc::now() - Duration::days(days),
            role: None,
        }
    }

    #[test]
    fn tabs_search_filters_and_sorts_compose() {
        let rows = vec![
            row("Chapel", ProjectCategory::Construction, WorkStatus::InProgress, 40, 3),
            row("Annex", ProjectCategory::Renovation, WorkStatus::InProgress, 80, 1),
            row("Wall", ProjectCategory::Remediation, WorkStatus::CompletedAndArchived, 100, 2),
        ];
        let zone = |_| "North gate".to_string();
        let names = |f: &Filter| visible(&rows, f, zone).into_iter().map(|r| r.title).collect::<Vec<_>>();
        let base = Filter { category: None, query: "", show: PortfolioShow::Active, favorites: None, sort: PortfolioSort::Name };
        assert_eq!(names(&base), ["Annex", "Chapel"], "finished projects leave the active list");
        assert_eq!(names(&Filter { show: PortfolioShow::All, sort: PortfolioSort::Progress, ..base }), ["Wall", "Annex", "Chapel"]);
        assert_eq!(names(&Filter { category: Some(ProjectCategory::Renovation), ..base }), ["Annex"]);
        assert_eq!(names(&Filter { query: "roof", sort: PortfolioSort::Deadline, ..base }), ["Annex", "Chapel"], "the current phase is searched");
        assert_eq!(names(&Filter { query: "north", ..base }).len(), 2, "so is the zone");
        let fav = [rows[0].id];
        assert_eq!(names(&Filter { favorites: Some(&fav), ..base }), ["Chapel"]);
        assert_eq!(names(&Filter { sort: PortfolioSort::Updated, ..base }), ["Annex", "Chapel"]);
    }

    #[test]
    fn ten_thousandths_show_one_decimal_rounded_down() {
        assert_eq!(pct_e4(455_999), "45.5%");
        assert_eq!(pct_e4(1_000_000), "100.0%");
        assert_eq!(pct_e4(-3), "0.0%");
    }
}

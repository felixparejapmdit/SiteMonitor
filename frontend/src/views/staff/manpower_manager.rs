//! Morning roster reset & manpower reallocator.
//!
//! The physical crew carry no phones, so the office allocates them here:
//! fast −5 / −1 / +1 / +5 steppers for the morning roster, and a mid-day
//! reshuffle that moves people between jobs with a quick reason.

use std::collections::HashMap;

use dioxus::prelude::*;
use shared::api::*;
use shared::ws::DataScope;
use shared::*;
use uuid::Uuid;

use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::services::sync::{self, Outcome};
use crate::state::use_app;
use crate::util;

/// Unsaved crew numbers survive leaving the page (or a reload) for the rest of the day.
const CREW_DRAFT_KEY: &str = "sm-crew-draft";

fn today_key() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn restore_draft() -> HashMap<Uuid, u32> {
    util::storage_get(CREW_DRAFT_KEY)
        .and_then(|s| serde_json::from_str::<(String, HashMap<Uuid, u32>)>(&s).ok())
        .filter(|(day, _)| *day == today_key())
        .map(|(_, d)| d)
        .unwrap_or_default()
}

#[component]
pub fn CrewView() -> Element {
    let app = use_app();
    let mut draft = use_signal(restore_draft);
    let restored = use_hook(|| !draft.peek().is_empty());
    use_effect(move || {
        let d = draft.read();
        let value = if d.is_empty() { String::new() } else { serde_json::to_string(&(today_key(), &*d)).unwrap_or_default() };
        util::storage_set(CREW_DRAFT_KEY, &value);
    });
    let mut busy = use_signal(|| false);
    let mut show_move = use_signal(|| false);
    let is_admin = app.is_admin();

    // Every job, whichever workspace is open: Crew spans Construction and Maintenance.
    let all_jobs = use_resource(move || async move {
        let _ = app.detail_epoch.read();
        crate::api::get::<Vec<WorkItem>>("/work-items").await.unwrap_or_default()
    });
    let items: Vec<WorkItem> = all_jobs
        .read()
        .clone()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| matches!(w.status, WorkStatus::Planning | WorkStatus::InProgress | WorkStatus::Halted) && app.can_work_in(w.area_id))
        .collect();
    let flat = app.flat_areas();
    // Merged Service 5 workforce: today's attendance and project groups linked to jobs.
    let workers = crate::views::workforce_ops::use_workers();
    let groups = use_resource(|| async {
        let _ = crate::views::personnel::REFRESH();
        crate::api::get::<Vec<shared::api::WorkGroup>>("/workforce/groups").await.unwrap_or_default()
    });
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    let count = |s: WorkerStatus| people.iter().filter(|w| w.status == s).count();
    let (present_n, absent_n, pass_n) = (count(WorkerStatus::Present), count(WorkerStatus::Absent), count(WorkerStatus::OnPass));
    let linked = groups.read().clone().unwrap_or_default();
    let roster_for = move |job: Uuid| -> Option<u32> {
        let g: Vec<_> = linked.iter().filter(|g| g.work_item_id == Some(job)).collect();
        (!g.is_empty()).then(|| g.iter().map(|g| g.present).sum())
    };
    let roster_prompt = app.notifications.read().iter().find(|n| n.kind == NotificationKind::MorningRosterPrompt).cloned();
    let saved: HashMap<Uuid, u32> = items.iter().map(|w| (w.id, w.active_worker_count)).collect();
    let current = |id: Uuid| -> u32 { draft.read().get(&id).copied().unwrap_or_else(|| saved.get(&id).copied().unwrap_or(0)) };
    let total: u32 = items.iter().map(|w| current(w.id)).sum();
    let changes: Vec<HeadcountAllocation> = items
        .iter()
        .filter_map(|w| {
            let v = current(w.id);
            (v != w.active_worker_count).then_some(HeadcountAllocation { work_item_id: w.id, headcount: v })
        })
        .collect();
    let change_count = changes.len();
    let saved_total: u32 = items.iter().map(|w| w.active_worker_count).sum();

    let save = move |_| {
        let changes = changes.clone();
        async move {
            busy.set(true);
            let req = ReallocateRequest { allocations: changes, transfers: vec![], reason: Some("Morning crew".into()) };
            let outcome: Outcome<Vec<WorkItem>> = sync::mutate(app, "Today's crew", "POST", "/manpower/reallocate", &req).await;
            match outcome {
                Outcome::Saved(_) => {
                    app.success("Today's crew is saved");
                    sync::load_many(app, &[DataScope::WorkItems, DataScope::Notifications]).await;
                    draft.write().clear();
                }
                Outcome::Queued => {}
                Outcome::Failed(e) => app.error(e),
            }
            busy.set(false);
        }
    };

    rsx! {
        div { class: "space-y-6 rise-in pb-20",
            header { class: "flex flex-wrap items-end justify-between gap-3",
                div {
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Crew" }
                    p { class: "text-[15px] text-muted mt-1", "{saved_total} workers on site today across {util::plural(items.len(), \"job\")}." }
                }
                button { class: "btn-secondary", "data-testid": "open-move-workers", onclick: move |_| show_move.set(true), Icon { name: "move" } "Move workers mid-day" }
            }

            if is_admin {
                if let Some(p) = roster_prompt {
                    div { class: "rounded-xl bg-tag-amber-bg border border-tag-amber-text/20 px-5 py-4", "data-testid": "roster-banner",
                        p { class: "font-semibold text-tag-amber-text", "Morning Roster Reset: Allocate Today's Crew" }
                        p { class: "text-sm text-tag-amber-text/90 mt-0.5", "{p.body} Use the + and − buttons below, then press Save." }
                    }
                }
            }

            if !people.is_empty() {
                div { class: "card px-4 py-3 flex flex-wrap gap-x-8 gap-y-2 text-sm", "data-testid": "workforce-today",
                    span { class: "text-muted", "Workforce today" }
                    for (label, n) in [("Total active", people.len()), ("Present", present_n), ("Absent", absent_n), ("On pass", pass_n)] {
                        span { key: "{label}", b { class: "tabular", "{n}" } " {label}" }
                    }
                }
            }

            if restored && change_count > 0 {
                div { class: "rounded-xl bg-tag-blue-bg px-5 py-3 text-sm text-tag-blue-text", "data-testid": "crew-draft-restored",
                    "Your unsaved crew changes were kept. Press Save today's crew to keep them, or Undo to drop them."
                }
            }
            if items.is_empty() {
                EmptyState { icon: "users", title: "No active jobs", body: "Jobs appear here once they're planned or in progress." }
            }

            for stream in WorkStream::ALL {
                {
                    let rows: Vec<WorkItem> = items.iter().filter(|w| w.stream == stream).cloned().collect();
                    let flat = flat.clone();
                    rsx! {
                        if !rows.is_empty() {
                            section { key: "{stream:?}",
                                p { class: "eyebrow mb-2", "{stream.label()}" }
                                div { class: "card divide-y divide-line overflow-hidden",
                                    for w in rows {
                                        {
                                            let id = w.id;
                                            let value = current(id);
                                            let changed = value != w.active_worker_count;
                                            let place = util::area_name(&flat, w.area_id);
                                            rsx! {
                                                div { key: "{id}", class: if changed { "flex flex-col sm:flex-row sm:items-center gap-3 px-4 py-3 bg-tag-amber-bg/40" } else { "flex flex-col sm:flex-row sm:items-center gap-3 px-4 py-3" }, "data-testid": "crew-row",
                                                    div { class: "flex-1 min-w-0",
                                                        p { class: "text-[15px] font-medium truncate", "{w.title}" }
                                                        p { class: "text-xs text-muted truncate",
                                                            "{place}"
                                                            if changed { " · was {w.active_worker_count}" }
                                                        }
                                                        if let Some(n) = roster_for(id) {
                                                            p { class: "text-xs text-accent-ink flex items-center gap-2", "data-testid": "crew-roster",
                                                                "Roster: {n} present in linked groups"
                                                                if n != value {
                                                                    button { class: "underline", "data-testid": "crew-use-roster", onclick: move |_| { draft.write().insert(id, n); }, "Use {n}" }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    div { class: "flex items-center gap-1.5 self-end sm:self-auto",
                                                        for step in [-5i32, -1] {
                                                            button {
                                                                key: "{step}",
                                                                class: "btn-secondary h-11 w-12 px-0 tabular",
                                                                disabled: value == 0,
                                                                "aria-label": "Remove {-step} from {w.title}",
                                                                onclick: move |_| {
                                                                    let next = (value as i32 + step).max(0) as u32;
                                                                    draft.write().insert(id, next);
                                                                },
                                                                "{step}"
                                                            }
                                                        }
                                                        span { class: "w-12 text-center text-xl font-semibold tabular", "data-testid": "crew-count", "{value}" }
                                                        for step in [1i32, 5] {
                                                            button {
                                                                key: "{step}",
                                                                class: "btn-secondary h-11 w-12 px-0 tabular",
                                                                "aria-label": "Add {step} to {w.title}",
                                                                "data-testid": "crew-plus-{step}",
                                                                onclick: move |_| {
                                                                    draft.write().insert(id, value + step as u32);
                                                                },
                                                                "+{step}"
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
        }

        // ------------------------------------------------ sticky save bar
        if change_count > 0 {
            div { class: "fixed bottom-16 md:bottom-0 inset-x-0 md:left-[var(--sidebar-w)] z-30 border-t border-line bg-surface/95 backdrop-blur rise-in",
                div { class: "w-full px-4 sm:px-6 lg:px-10 h-16 flex items-center gap-3",
                    p { class: "flex-1 text-sm",
                        span { class: "font-semibold tabular", "{total} workers" }
                        span { class: "text-muted", " · {util::plural(change_count, \"change\")}" }
                    }
                    button { class: "btn-ghost", onclick: move |_| draft.write().clear(), "Undo" }
                    button { class: "btn-primary btn-lg", disabled: busy(), "data-testid": "save-allocation", onclick: save,
                        if busy() { Spinner {} }
                        "Save today's crew"
                    }
                }
            }
        }

        if show_move() {
            MoveWorkersModal { items: items.clone(), on_close: move |_| show_move.set(false) }
        }
    }
}

#[component]
fn MoveWorkersModal(items: Vec<WorkItem>, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let with_crew: Vec<WorkItem> = items.iter().filter(|w| w.active_worker_count > 0).cloned().collect();
    let mut source = use_signal(|| with_crew.first().map(|w| w.id));
    let mut dest = use_signal(|| None::<Uuid>);
    let mut count = use_signal(|| 1u32);
    // Quick reasons come from Settings, so the office can tailor them.
    let reasons = app.settings.read().crew_move_reasons.clone();
    let mut reason = use_signal(|| reasons.first().cloned().unwrap_or_default());
    let mut busy = use_signal(|| false);

    let available = source().and_then(|s| items.iter().find(|w| w.id == s)).map(|w| w.active_worker_count).unwrap_or(0);
    let n = count().min(available.max(1));
    let can_submit = source().is_some() && dest().is_some() && source() != dest() && available > 0 && !reason().trim().is_empty();

    rsx! {
        Modal { title: "Move workers between jobs", on_close: move |_| on_close.call(()),
            div { class: "space-y-5",
                div {
                    label { class: "label", r#for: "move-from", "From" }
                    select {
                        id: "move-from",
                        class: "field",
                        "data-testid": "move-from",
                        onchange: move |e| {
                            source.set(Uuid::parse_str(&e.value()).ok());
                            count.set(1);
                        },
                        for w in with_crew.iter() {
                            option { key: "{w.id}", value: "{w.id}", selected: source() == Some(w.id), "{w.title} — {w.active_worker_count} on site" }
                        }
                    }
                    if with_crew.is_empty() {
                        p { class: "hint", "No job has workers yet. Allocate today's crew first." }
                    }
                }
                div {
                    label { class: "label", r#for: "move-to", "To" }
                    select {
                        id: "move-to",
                        class: "field",
                        "data-testid": "move-to",
                        onchange: move |e| dest.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", selected: dest().is_none(), "Choose a job…" }
                        for w in items.iter().filter(|w| Some(w.id) != source()) {
                            option { key: "{w.id}", value: "{w.id}", selected: dest() == Some(w.id), "{w.title} — {w.active_worker_count} on site" }
                        }
                    }
                }
                div {
                    p { class: "label", "How many people?" }
                    div { class: "flex items-center gap-2",
                        button { class: "btn-secondary h-11 w-12 px-0", disabled: n <= 1, onclick: move |_| count.set(n.saturating_sub(1).max(1)), Icon { name: "minus" } }
                        span { class: "w-14 text-center text-2xl font-semibold tabular", "data-testid": "move-count", "{n}" }
                        button { class: "btn-secondary h-11 w-12 px-0", "data-testid": "move-plus", disabled: n >= available, onclick: move |_| count.set((n + 1).min(available)), Icon { name: "plus" } }
                        span { class: "text-sm text-muted ml-2", "of {available} available" }
                    }
                }
                div {
                    p { class: "label", "Why?" }
                    div { class: "flex flex-wrap gap-2 mb-2",
                        for r in reasons {
                            button {
                                key: "{r}",
                                class: if reason() == r { "pill h-8 px-3 chip-on" } else { "pill h-8 px-3 bg-hover text-ink hover:bg-line" },
                                onclick: {
                                    let r = r.clone();
                                    move |_| reason.set(r.clone())
                                },
                                "{r}"
                            }
                        }
                    }
                    input { class: "field", placeholder: "Or type a reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                div { class: "modal-actions",
                    button { class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button {
                        class: "btn-primary",
                        disabled: !can_submit || busy(),
                        "data-testid": "confirm-move-workers",
                        onclick: move |_| async move {
                            let (Some(s), Some(d)) = (source(), dest()) else { return };
                            busy.set(true);
                            let req = ReallocateRequest {
                                allocations: vec![],
                                transfers: vec![CrewTransfer { source_work_item_id: s, destination_work_item_id: d, headcount: n, reason: reason() }],
                                reason: None,
                            };
                            let outcome: Outcome<Vec<WorkItem>> = sync::mutate(app, format!("Move {n} workers"), "POST", "/manpower/reallocate", &req).await;
                            match outcome {
                                Outcome::Saved(_) => {
                                    app.success(format!("Moved {}", util::plural(n as usize, "worker")));
                                    sync::load_many(app, &[DataScope::WorkItems]).await;
                                    on_close.call(());
                                }
                                Outcome::Queued => on_close.call(()),
                                Outcome::Failed(e) => app.error(e),
                            }
                            busy.set(false);
                        },
                        if busy() { Spinner {} }
                        "Move {util::plural(n as usize, \"worker\")}"
                    }
                }
            }
        }
    }
}

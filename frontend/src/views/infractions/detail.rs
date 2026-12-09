//! One case: its facts, the moves it may make, its people (each with their own finding and actions), its statements
//! and its history.

use dioxus::prelude::*;
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::cases::CaseFormModal;
use super::{case_pill, epoch, gate, offline, severity_pill, words, NeedsConnection, Problem, ReasonModal};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Pill, SkeletonPage};
use crate::state::use_app;
use crate::util;
use crate::Route;

#[component]
pub fn CasePage(id: Uuid) -> Element {
    let app = use_app();
    let detail = use_resource(move || async move {
        let _ = epoch();
        api::get::<CaseDetail>(&format!("/infractions/cases/{id}")).await.map_err(|e| words(&e))
    });
    let catalogs = use_resource(move || async move {
        let _ = epoch();
        api::get::<Catalogs>("/infractions/catalogs").await.unwrap_or_default()
    });
    if let Some(denied) = gate(app, "infractions") {
        return denied;
    }
    let cats = catalogs.read().clone().unwrap_or_default();
    let out = match &*detail.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! {
            div { class: "space-y-3",
                Link { to: Route::Infractions { tab: String::new() }, class: "btn-ghost", Icon { name: "chevron-left" } "Cases" }
                EmptyState { icon: "alert", title: "Couldn't open the case", body: e.clone() }
            }
        },
        Some(Ok(c)) => {
            let evidence = app.can(Permission::ViewInfractionEvidence);
            rsx! {
                div { class: "space-y-5", "data-testid": "case-detail", "data-id": "{c.id}", "data-version": "{c.version}",
                    Link { to: Route::Infractions { tab: String::new() }, class: "btn-ghost -ml-3", Icon { name: "chevron-left" } "Cases" }
                    CaseHeader { case: c.clone(), categories: cats.categories.clone() }
                    super::people::PeopleSection { case: c.clone(), action_types: cats.action_types.clone() }
                    if evidence { super::statements::StatementsSection { case: c.clone() } }
                    AuditSection { id: c.id }
                }
            }
        }
    };
    out
}

#[component]
fn CaseHeader(case: CaseDetail, categories: Vec<Category>) -> Element {
    let app = use_app();
    let id = case.id;
    let status = case.status;
    let problem = use_signal(|| None::<String>);
    let mut editing = use_signal(|| false);
    let mut reason_for = use_signal(|| None::<CaseStatus>);
    let mut archiving = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let record = app.can(Permission::RecordInfractions);
    let decide = app.can(Permission::DecideFindings);
    let version = case.version;
    let outcomes = case.outcomes();
    let moves: Vec<(CaseStatus, bool, Option<&'static str>)> = status
        .next()
        .iter()
        .copied()
        .filter(|to| if status.is_decision(*to) { decide } else { record })
        .map(|to| (to, status.needs_reason(to), transition_blocker(to, &outcomes)))
        .collect();
    let blockers: Vec<&'static str> = moves.iter().filter_map(|(_, _, b)| *b).collect();
    let go = move |to: CaseStatus, reason: String| async move {
        busy.set(true);
        let r = api::post::<_, CaseDetail>(&format!("/infractions/cases/{id}/transition"), &TransitionInput { to, reason, version }).await;
        busy.set(false);
        if super::settle(r, problem).is_some() {
            reason_for.set(None);
        }
    };
    let archive = move |reason: String| async move {
        busy.set(true);
        let r = api::post::<_, CaseDetail>(&format!("/infractions/cases/{id}/archive"), &ArchiveInput { archived: !case.archived, reason, version }).await;
        busy.set(false);
        if super::settle(r, problem).is_some() {
            archiving.set(false);
        }
    };
    let can_edit = record && status.is_open();
    rsx! {
        section { class: "card p-4 sm:p-5 space-y-4",
            div { class: "flex flex-wrap items-center gap-2",
                h2 { class: "text-xl font-semibold mr-2", "data-testid": "case-reference", "{case.reference}" }
                span { "data-testid": "case-status", "data-status": "{status.as_str()}", {case_pill(status)} }
                {severity_pill(case.severity)}
                if case.archived { Pill { tone: shared::Tone::Gray, text: "Archived" } }
                div { class: "ml-auto flex flex-wrap gap-2",
                    if can_edit { button { class: "btn-secondary", "data-testid": "case-edit", disabled: offline(), onclick: move |_| editing.set(true), Icon { name: "edit" } "Edit" } }
                    if app.can(Permission::PrintInfractions) {
                        Link { to: Route::InfractionPrintCase { id }, class: "btn-secondary", "data-testid": "print-case", Icon { name: "clipboard" } "Print" }
                    }
                }
            }
            dl { class: "grid sm:grid-cols-2 lg:grid-cols-3 gap-x-6 gap-y-3 text-sm",
                Fact { label: "Category", value: case.category.clone() }
                Fact { label: "Incident date", value: case.incident_date.to_string() }
                Fact { label: "Reported on", value: case.reported_date.to_string() }
                Fact { label: "Location", value: case.location.clone() }
                Fact { label: "Reporter", value: case.reporter.clone() }
                Fact { label: "Opened by", value: format!("{}, {}", case.created_by, util::day(case.created_at)) }
            }
            div {
                h3 { class: "text-sm font-semibold", "Description" }
                p { class: "text-sm whitespace-pre-wrap mt-1", "{case.description}" }
            }
            if !case.remarks.is_empty() {
                div {
                    h3 { class: "text-sm font-semibold", "Remarks" }
                    p { class: "text-sm whitespace-pre-wrap mt-1", "{case.remarks}" }
                }
            }
            if !moves.is_empty() || (!status.is_open() && record) {
                div { class: "space-y-2",
                    h3 { class: "text-sm font-semibold", "Move this case" }
                    div { class: "flex flex-wrap gap-2",
                        for (to, needs, blocker) in moves.iter().copied() {
                            button { key: "{to.as_str()}", class: "btn-secondary", "data-testid": "case-transition-{to.as_str()}", disabled: busy() || offline() || blocker.is_some(), title: blocker.unwrap_or(""),
                                onclick: move |_| if needs { reason_for.set(Some(to)) } else { spawn(go(to, String::new())); },
                                "{to.label()}"
                            }
                        }
                        if !status.is_open() && record {
                            button { class: "btn-secondary", "data-testid": "case-archive", disabled: busy() || offline(), onclick: move |_| archiving.set(true),
                                Icon { name: "archive" }
                                if case.archived { "Restore from archive" } else { "Archive" }
                            }
                        }
                    }
                    for b in blockers { p { key: "{b}", class: "hint", "{b}" } }
                    NeedsConnection {}
                }
            }
            Problem { problem }
        }
        if editing() {
            CaseFormModal { categories, existing: Some(case.clone()), on_close: move |_| editing.set(false), on_saved: move |_| editing.set(false) }
        }
        if let Some(to) = reason_for() {
            ReasonModal { title: format!("Move to {}", to.label()), confirm: "Confirm", busy: busy(), on_close: move |_| reason_for.set(None), on_confirm: move |r: String| { spawn(go(to, r)); } }
        }
        if archiving() {
            ReasonModal { title: if case.archived { "Restore from archive" } else { "Archive this case" }, confirm: "Confirm", busy: busy(), on_close: move |_| archiving.set(false), on_confirm: move |r: String| { spawn(archive(r)); } }
        }
    }
}

#[component]
fn Fact(label: &'static str, value: String) -> Element {
    rsx! {
        div {
            dt { class: "text-muted", "{label}" }
            dd { class: "font-medium", if value.is_empty() { "Not given" } else { "{value}" } }
        }
    }
}

/// The history, loaded when opened.
#[component]
fn AuditSection(id: Uuid) -> Element {
    let mut open = use_signal(|| false);
    let rows = use_resource(move || async move {
        let _ = epoch();
        if !open() {
            return None;
        }
        Some(api::get::<Vec<AuditRow>>(&format!("/infractions/cases/{id}/audit")).await.map_err(|e| words(&e)))
    });
    rsx! {
        section { class: "card p-4 sm:p-5", "data-testid": "audit-history",
            button { class: "flex w-full items-center justify-between text-left", "aria-expanded": open(), "data-testid": "audit-toggle", onclick: move |_| open.set(!open()),
                span { class: "text-base font-semibold", "History" }
                Icon { name: match open() { true => "chevron-up", false => "chevron-down" } }
            }
            if open() {
                match &*rows.read() {
                    Some(Some(Err(e))) => rsx! { p { class: "text-sm text-tag-red-text mt-3", role: "alert", "{e}" } },
                    Some(Some(Ok(list))) if list.is_empty() => rsx! { p { class: "text-sm text-muted mt-3", "Nothing recorded yet." } },
                    Some(Some(Ok(list))) => rsx! {
                        ol { class: "mt-3 divide-y divide-line",
                            for r in list.iter() {
                                li { key: "{r.id}", class: "py-2 text-sm", "data-testid": "audit-row",
                                    span { class: "text-muted tabular", "{util::day_time(r.at)}" }
                                    " "
                                    span { class: "font-medium", "{r.actor}" }
                                    " \u{2014} {r.summary}"
                                    if !r.reason.is_empty() { span { class: "block text-muted", "Reason: {r.reason}" } }
                                }
                            }
                        }
                    },
                    _ => rsx! { p { class: "text-sm text-muted mt-3", "Loading\u{2026}" } },
                }
            }
        }
    }
}

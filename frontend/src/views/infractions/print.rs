//! Print pages: a case summary, a person's history and a statement's transcription. Each is fetched from the print
//! endpoint (which needs `PrintInfractions` and logs the print), then printed with the browser's print dialog, which
//! can also save a PDF. Every page says "Confidential" and who printed it and when.

use dioxus::prelude::*;
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::history::{CountsBlock, HistoryTable};
use super::{epoch, finding_label, words};
use crate::api;
use crate::components::ui::{EmptyState, Icon, SkeletonPage};
use crate::state::use_app;
use crate::util;
use crate::Route;

fn tx_label(t: Option<TranscriptionStatus>) -> &'static str {
    t.map(|t| t.label()).unwrap_or("not transcribed")
}

fn denied() -> Element {
    rsx! { EmptyState { icon: "alert", title: "You don't have access to print infraction records", body: "Ask the Office Admin to give you \u{201c}Print infraction records\u{201d}." } }
}

#[component]
fn Sheet(kind: &'static str, title: String, back: Route, printed_by: String, printed_at: chrono::DateTime<chrono::Utc>, children: Element) -> Element {
    rsx! {
        div { class: "space-y-4 fin-print", "data-testid": "print-page", "data-kind": "{kind}",
            div { class: "flex flex-wrap items-center gap-2 no-print",
                Link { to: back, class: "btn-ghost -ml-3", Icon { name: "chevron-left" } "Back" }
                button { class: "btn-primary ml-auto", "data-testid": "print-now", onclick: move |_| { let _ = document::eval("window.print()"); }, Icon { name: "clipboard" } "Print or save as PDF" }
            }
            article { class: "card print-sheet p-6 space-y-4",
                header { class: "space-y-1 border-b border-line pb-3",
                    p { class: "text-xs font-semibold uppercase tracking-wide", "Confidential" }
                    h1 { class: "text-xl font-semibold", "{title}" }
                    p { class: "text-sm text-muted", "data-testid": "printed-by", "Printed by {printed_by} on {util::day_time(printed_at)}" }
                }
                {children}
            }
        }
    }
}

#[component]
pub fn PrintCasePage(id: Uuid) -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<CasePrint>(&format!("/infractions/print/cases/{id}")).await.map_err(|e| words(&e))
    });
    if !app.can(Permission::PrintInfractions) {
        return denied();
    }
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the print", body: e.clone() } },
        Some(Ok(p)) => {
            let c = &p.case;
            rsx! {
                Sheet { kind: "case", title: format!("Case {}", c.reference), back: Route::InfractionCase { id }, printed_by: p.printed_by.clone(), printed_at: p.printed_at,
                    dl { class: "grid grid-cols-2 gap-x-6 gap-y-2 text-sm",
                        div { dt { class: "text-muted", "Status" } dd { class: "font-medium", "{c.status.label()}" } }
                        div { dt { class: "text-muted", "Severity" } dd { class: "font-medium", "{c.severity.label()}" } }
                        div { dt { class: "text-muted", "Category" } dd { class: "font-medium", "{c.category}" } }
                        div { dt { class: "text-muted", "Location" } dd { class: "font-medium", "{c.location}" } }
                        div { dt { class: "text-muted", "Incident date" } dd { class: "font-medium", "{c.incident_date}" } }
                        div { dt { class: "text-muted", "Reported on" } dd { class: "font-medium", "{c.reported_date}" } }
                        div { dt { class: "text-muted", "Reporter" } dd { class: "font-medium", "{c.reporter}" } }
                        div { dt { class: "text-muted", "Opened by" } dd { class: "font-medium", "{c.created_by}" } }
                    }
                    section {
                        h2 { class: "text-sm font-semibold", "Description" }
                        p { class: "text-sm whitespace-pre-wrap", "{c.description}" }
                    }
                    if !c.remarks.is_empty() {
                        section {
                            h2 { class: "text-sm font-semibold", "Remarks" }
                            p { class: "text-sm whitespace-pre-wrap", "{c.remarks}" }
                        }
                    }
                    section { class: "space-y-3",
                        h2 { class: "text-sm font-semibold", "People" }
                        for p in c.people.iter() {
                            div { key: "{p.id}", class: "border border-line rounded-md p-3 space-y-1 break-inside-avoid", "data-testid": "print-person-block",
                                p { class: "text-sm font-medium", "{p.name} ({p.a_number}), {p.role.label()}" }
                                if p.role == PersonRole::Respondent {
                                    p { class: "text-sm", "Finding: {finding_label(p.finding.as_ref().map(|f| f.status))}"
                                        if let Some(f) = &p.finding { " (by {f.decided_by}, {util::day(f.decided_at)})" if !f.reason.is_empty() { ". Reason: {f.reason}" } }
                                    }
                                    if p.actions.is_empty() { p { class: "text-sm text-muted", "No disciplinary actions." } }
                                    for a in p.actions.iter() {
                                        p { key: "{a.id}", class: "text-sm", "Action: {a.action_type}, {a.status.label()}"
                                            if let Some(f) = a.effective_from { ", from {f}" if let Some(t) = a.effective_to { " to {t}" } }
                                            if !a.reason.is_empty() { ". {a.reason}" }
                                            if !a.step_reason.is_empty() { ". Decision reason: {a.step_reason}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !c.statements.is_empty() {
                        section { class: "space-y-1",
                            h2 { class: "text-sm font-semibold", "Statements" }
                            for s in c.statements.iter() {
                                p { key: "{s.id}", class: "text-sm", "{s.title}, {s.statement_date}" if !s.person.is_empty() { ", {s.person}" } ". Transcription: {tx_label(s.transcription)}." }
                            }
                        }
                    }
                }
            }
        }
    };
    out
}

#[component]
pub fn PrintPersonPage(id: Uuid) -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<PersonPrint>(&format!("/infractions/print/workers/{id}")).await.map_err(|e| words(&e))
    });
    if !app.can(Permission::PrintInfractions) {
        return denied();
    }
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the print", body: e.clone() } },
        Some(Ok(p)) => {
            let h = &p.history;
            rsx! {
                Sheet { kind: "person", title: format!("Infraction history: {} ({})", h.name, h.a_number), back: Route::InfractionPerson { id }, printed_by: p.printed_by.clone(), printed_at: p.printed_at,
                    if !h.counts.is_empty() { CountsBlock { counts: h.counts.clone(), alerts: h.alerts.clone() } }
                    if h.rows.is_empty() { p { class: "text-sm text-muted", "No infraction history." } } else { HistoryTable { rows: h.rows.clone(), print: true } }
                    if h.total > h.rows.len() as u64 { p { class: "hint", "Showing the first {h.rows.len()} of {h.total} rows." } }
                }
            }
        }
    };
    out
}

#[component]
pub fn PrintStatementPage(id: Uuid) -> Element {
    let app = use_app();
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<StatementPrint>(&format!("/infractions/print/statements/{id}")).await.map_err(|e| words(&e))
    });
    if !app.can(Permission::PrintInfractions) {
        return denied();
    }
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't prepare the print", body: e.clone() } },
        Some(Ok(p)) => {
            let t = &p.transcription;
            let s = &t.statement;
            let text = t.current.as_ref().map(|c| c.text.clone()).unwrap_or_default();
            let rev = t.current.as_ref().map(|c| c.revision).unwrap_or(0);
            rsx! {
                Sheet { kind: "statement", title: format!("Statement: {}", s.title), back: Route::InfractionStatement { id }, printed_by: p.printed_by.clone(), printed_at: p.printed_at,
                    p { class: "text-sm", "Case {t.case_reference}, {s.statement_date}" if !s.person.is_empty() { ", given by {s.person}" } }
                    p { class: "text-sm font-semibold", "data-testid": "print-verification",
                        if p.verified {
                            if let (Some(by), Some(at)) = (&t.verified_by, t.verified_at) { "Verified by {by} on {util::day(at)} (revision {t.verified_revision.unwrap_or(rev)})" } else { "Verified" }
                        } else {
                            "NOT VERIFIED \u{2014} draft transcription"
                        }
                    }
                    p { class: "hint", "Revision {rev}. {t.unreadable_marks} {UNREADABLE} marks." }
                    pre { class: "text-sm whitespace-pre-wrap font-mono", "data-testid": "print-transcription", "{text}" }
                }
            }
        }
    };
    out
}

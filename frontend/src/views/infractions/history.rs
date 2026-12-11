//! A person's infraction history and the Repeat tab. Counts are confirmed findings only, in cases not dismissed.

use dioxus::prelude::*;
use shared::infractions::*;
use shared::{Permission, Tone};
use uuid::Uuid;

use super::{case_pill, epoch, finding_pill, gate, severity_pill, words};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Pill, SkeletonPage};
use crate::state::use_app;
use crate::Route;

pub const COUNT_NOTE: &str = "Counts confirmed findings only, in cases not dismissed, within the window of calendar days including today. A count is a reason to review, never a penalty by itself.";

/// Every role in every case; the cases that count toward the repeat total are marked.
#[component]
pub fn HistoryTable(rows: Vec<HistoryRow>, #[props(default)] print: bool) -> Element {
    rsx! {
        div { class: if print { "overflow-visible" } else { "card overflow-x-auto" },
            table { class: "w-full min-w-[56rem] text-sm text-left", "data-testid": "history-table",
                thead {
                    tr { class: "text-muted",
                        th { class: "py-2 px-3 font-medium", "Case" }
                        th { class: "py-2 px-3 font-medium", "Incident" }
                        th { class: "py-2 px-3 font-medium", "Category" }
                        th { class: "py-2 px-3 font-medium", "Severity" }
                        th { class: "py-2 px-3 font-medium", "Case status" }
                        th { class: "py-2 px-3 font-medium", "Role" }
                        th { class: "py-2 px-3 font-medium", "Finding" }
                        th { class: "py-2 px-3 font-medium", "Actions" }
                        th { class: "py-2 px-3 font-medium", "Counted" }
                    }
                }
                tbody {
                    for r in rows {
                        tr { key: "{r.case_id}-{r.role.as_str()}", class: "align-top border-t border-line", "data-testid": "history-row", "data-case": "{r.case_id}", "data-counted": "{r.counted}",
                            td { class: "py-2 px-3 font-medium",
                                if print { "{r.reference}" } else { Link { to: Route::InfractionCase { id: r.case_id }, class: "underline", "{r.reference}" } }
                            }
                            td { class: "py-2 px-3 whitespace-nowrap tabular", "{r.incident_date}" }
                            td { class: "py-2 px-3", "{r.category}" }
                            td { class: "py-2 px-3", {severity_pill(r.severity)} }
                            td { class: "py-2 px-3", {case_pill(r.case_status)} }
                            td { class: "py-2 px-3", "{r.role.label()}" }
                            td { class: "py-2 px-3", if r.role == PersonRole::Respondent { {finding_pill(r.finding)} } else { span { class: "text-muted", "Not a respondent" } } }
                            td { class: "py-2 px-3",
                                if r.actions.is_empty() { span { class: "text-muted", "None" } }
                                for (i, a) in r.actions.iter().enumerate() { div { key: "{i}", "{a.action_type}: {a.status.label()}" } }
                            }
                            td { class: "py-2 px-3", if r.counted { Pill { tone: Tone::Amber, text: "\u{2713} Counted" } } else { span { class: "text-muted", "No" } } }
                        }
                    }
                }
            }
        }
    }
}

/// The window counts and any threshold alerts of one person.
#[component]
pub fn CountsBlock(counts: Vec<WindowCount>, alerts: Vec<ThresholdAlert>) -> Element {
    rsx! {
        div { class: "space-y-3",
            div { class: "grid grid-cols-2 sm:grid-cols-4 gap-3",
                for c in counts {
                    div { key: "{c.days}", class: "card p-3", "data-testid": "window-count-{c.days}", "data-count": "{c.confirmed_cases}",
                        p { class: "text-2xl font-semibold tabular", "{c.confirmed_cases}" }
                        p { class: "hint", "confirmed in {c.days} days" }
                    }
                }
            }
            for a in alerts {
                p { key: "{a.threshold_id}", class: "text-sm", "data-testid": "threshold-alert", Pill { tone: Tone::Red, text: "Review" } " {a.label}: {a.count} confirmed cases in {a.window_days} days (threshold {a.min_cases})." }
            }
            p { class: "hint", "{COUNT_NOTE}" }
        }
    }
}

#[component]
pub fn PersonPage(id: Uuid) -> Element {
    let app = use_app();
    let mut page = use_signal(|| 1u64);
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<PersonHistory>(&format!("/infractions/workers/{id}/history?page={}", page())).await.map_err(|e| words(&e))
    });
    if let Some(denied) = gate(app, "infraction history") {
        return denied;
    }
    let out = match &*data.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't open the history", body: e.clone() } },
        Some(Ok(h)) => {
            let last = h.total.div_ceil(h.page_size.max(1)).max(1);
            let current = h.page;
            let repeat = app.can(Permission::ViewRepeatInfractions);
            rsx! {
                div { class: "space-y-4", "data-testid": "person-history", "data-worker": "{id}",
                    Link { to: Route::Infractions { tab: String::new() }, class: "btn-ghost -ml-3", Icon { name: "chevron-left" } "Cases" }
                    div { class: "flex flex-wrap items-center gap-3",
                        div {
                            h1 { class: "text-2xl font-semibold tracking-tight", "{h.name}" }
                            p { class: "text-sm text-muted", "{h.a_number}" }
                        }
                        if app.can(Permission::PrintInfractions) {
                            Link { to: Route::InfractionPrintPerson { id }, class: "btn-secondary ml-auto", "data-testid": "print-person", Icon { name: "clipboard" } "Print" }
                        }
                    }
                    if repeat { CountsBlock { counts: h.counts.clone(), alerts: h.alerts.clone() } }
                    if h.rows.is_empty() { div { class: "card", EmptyState { icon: "check", title: "No infraction history", body: "This person isn't tagged in any case." } } }
                    else { HistoryTable { rows: h.rows.clone() } }
                    div { class: "flex items-center justify-between gap-3",
                        button { class: "btn-secondary", "data-testid": "history-prev", disabled: current <= 1, onclick: move |_| page.set(current.saturating_sub(1).max(1)), "Previous" }
                        span { class: "text-sm text-muted tabular", "Page {current} of {last}" }
                        button { class: "btn-secondary", "data-testid": "history-next", disabled: current >= last, onclick: move |_| page.set(current + 1), "Next" }
                    }
                }
            }
        }
    };
    out
}

#[component]
pub fn RepeatTab() -> Element {
    let mut window = use_signal(|| WINDOWS[0]);
    let mut page = use_signal(|| 1u64);
    let mut drill = use_signal(|| None::<Uuid>);
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<RepeatPage>(&format!("/infractions/repeat?window={}&page={}", window(), page())).await.map_err(|e| words(&e))
    });
    rsx! {
        div { class: "space-y-4", "data-testid": "repeat-tab",
            div { class: "flex flex-wrap items-end gap-3",
                div {
                    label { class: "label", r#for: "repeat-window", "Window" }
                    select { id: "repeat-window", class: "field", "data-testid": "repeat-window", onchange: move |e| { if let Ok(d) = e.value().parse::<i64>() { window.set(d); page.set(1); } },
                        for d in WINDOWS { option { key: "{d}", value: "{d}", selected: window() == d, "Last {d} days" } }
                    }
                }
            }
            p { class: "hint", "Counts confirmed findings only, in cases not dismissed, within {window} days including today." }
            match &*data.read() {
                None => rsx! { SkeletonPage {} },
                Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the repeat list", body: e.clone() } },
                Some(Ok(p)) if p.rows.is_empty() => rsx! { div { class: "card", EmptyState { icon: "check", title: "Nobody has a confirmed case in this window", body: "" } } },
                Some(Ok(p)) => {
                    let last = p.total.div_ceil(p.page_size.max(1)).max(1);
                    let current = p.page;
                    let days = p.window_days;
                    rsx! {
                        div { class: "card overflow-x-auto",
                            table { class: "w-full min-w-[40rem] text-sm text-left", "data-testid": "repeat-table",
                                thead {
                                    tr { class: "text-muted",
                                        th { class: "py-2 px-3 font-medium", "Person" }
                                        th { class: "py-2 px-3 font-medium", "Confirmed in {days} days" }
                                        th { class: "py-2 px-3 font-medium", "Review alerts" }
                                        th { class: "py-2 px-3 font-medium", "" }
                                    }
                                }
                                tbody {
                                    for r in p.rows.iter().cloned() {
                                        {
                                            let wid = r.worker_id;
                                            let n = r.counts.iter().find(|c| c.days == days).map(|c| c.confirmed_cases).unwrap_or(0);
                                            rsx! {
                                                tr { key: "{wid}", class: "align-top border-t border-line", "data-testid": "repeat-row", "data-worker": "{wid}", "data-count": "{n}",
                                                    td { class: "py-2 px-3", span { class: "font-medium", "{r.name}" } span { class: "hint block", "{r.a_number}" } }
                                                    td { class: "py-2 px-3 tabular", "{n}" }
                                                    td { class: "py-2 px-3",
                                                        if r.alerts.is_empty() { span { class: "text-muted", "None" } }
                                                        for a in r.alerts.iter() { div { key: "{a.threshold_id}", Pill { tone: Tone::Red, text: format!("{} ({}/{})", a.label, a.count, a.min_cases) } } }
                                                    }
                                                    td { class: "py-2 px-3 text-right whitespace-nowrap",
                                                        button { class: "btn-secondary h-8", "data-testid": "repeat-drill-open", onclick: move |_| drill.set(Some(wid)), "Show cases" }
                                                        Link { to: Route::InfractionPerson { id: wid }, class: "btn-ghost h-8", "History" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "flex items-center justify-between gap-3",
                            button { class: "btn-secondary", disabled: current <= 1, onclick: move |_| page.set(current.saturating_sub(1).max(1)), "Previous" }
                            span { class: "text-sm text-muted tabular", "Page {current} of {last}" }
                            button { class: "btn-secondary", disabled: current >= last, onclick: move |_| page.set(current + 1), "Next" }
                        }
                    }
                }
            }
            if let Some(w) = drill() { DrillModal { worker: w, window: window(), on_close: move |_| drill.set(None) } }
        }
    }
}

/// The cases behind one person's count: exactly the cases that were counted.
#[component]
fn DrillModal(worker: Uuid, window: i64, on_close: EventHandler<()>) -> Element {
    let data = use_resource(move || async move { api::get::<RepeatDrill>(&format!("/infractions/repeat/{worker}?window={window}")).await.map_err(|e| words(&e)) });
    rsx! {
        Modal { title: "Cases behind the count", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-3", "data-testid": "repeat-drill",
                match &*data.read() {
                    None => rsx! { p { class: "text-sm text-muted", "Loading\u{2026}" } },
                    Some(Err(e)) => rsx! { p { class: "text-sm text-tag-red-text", role: "alert", "{e}" } },
                    Some(Ok(d)) => rsx! {
                        p { class: "text-sm", span { class: "font-medium", "{d.name}" } ": {d.count} confirmed in {d.window_days} days ({d.from} to {d.to})" }
                        HistoryTable { rows: d.cases.clone() }
                    },
                }
            }
        }
    }
}

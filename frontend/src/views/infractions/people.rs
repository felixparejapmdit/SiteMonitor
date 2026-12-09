//! A case's people: tagging, roles, and for each respondent their own finding and their own actions. Each person's
//! card stands alone; one person's outcome never touches another's.

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use shared::infractions::*;
use shared::Permission;
use uuid::Uuid;

use super::{action_tone, encode, finding_pill, offline, parse_day, settle, words, NeedsConnection, Problem, ReasonModal};
use crate::api;
use crate::components::ui::{Icon, Modal, Pill};
use crate::state::use_app;
use crate::util;
use crate::Route;

#[component]
pub fn PeopleSection(case: CaseDetail, action_types: Vec<ActionType>) -> Element {
    let app = use_app();
    let mut tagging = use_signal(|| false);
    let record = app.can(Permission::RecordInfractions);
    let mut people = case.people.clone();
    let rank = |r: PersonRole| PersonRole::ALL.iter().position(|x| *x == r).unwrap_or(9);
    people.sort_by_key(|p| rank(p.role));
    rsx! {
        section { class: "space-y-3", "data-testid": "case-people",
            div { class: "flex items-center justify-between gap-3",
                h2 { class: "text-lg font-semibold", "People" }
                if record {
                    button { class: "btn-secondary", "data-testid": "tag-person", disabled: offline(), onclick: move |_| tagging.set(true), Icon { name: "plus" } "Tag person" }
                }
            }
            if people.is_empty() { p { class: "text-sm text-muted", "Nobody is tagged yet. Tag the respondents, witnesses and the reporter." } }
            div { class: "grid gap-3 lg:grid-cols-2",
                for p in people {
                    PersonCard { key: "{p.id}", person: p.clone(), case_id: case.id, status: case.status, action_types: action_types.clone() }
                }
            }
        }
        if tagging() { TagModal { case_id: case.id, on_close: move |_| tagging.set(false) } }
    }
}

/// Search the personnel (two characters or more), pick one, choose the role.
#[component]
fn TagModal(case_id: Uuid, on_close: EventHandler<()>) -> Element {
    let mut term = use_signal(String::new);
    let mut chosen = use_signal(|| None::<WorkerHit>);
    let mut role = use_signal(|| PersonRole::Respondent);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let hits = use_resource(move || async move {
        let q = term().trim().to_string();
        if q.chars().count() < 2 {
            return None;
        }
        // A new keystroke drops this future, so only a pause in typing sends the search.
        TimeoutFuture::new(250).await;
        Some(api::get::<Vec<WorkerHit>>(&format!("/infractions/people?q={}", encode(&q))).await.map_err(|e| words(&e)))
    });
    let save = move |_| async move {
        let Some(w) = chosen() else { return };
        busy.set(true);
        let r = api::post::<_, CaseDetail>(&format!("/infractions/cases/{case_id}/people"), &TagInput { worker_id: w.id, role: role() }).await;
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: "Tag a person", on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "person-search", "Find a person (name or A-number)" }
                    input { id: "person-search", class: "field", r#type: "search", "data-testid": "person-search", autocomplete: "off", value: "{term}", oninput: move |e| term.set(e.value()) }
                    if term().trim().chars().count() < 2 { p { class: "hint", "Type at least two characters." } }
                }
                match &*hits.read() {
                    Some(Some(Err(e))) => rsx! { p { class: "text-sm text-tag-red-text", role: "alert", "{e}" } },
                    Some(Some(Ok(list))) if list.is_empty() => rsx! { p { class: "text-sm text-muted", "Nobody found." } },
                    Some(Some(Ok(list))) => rsx! {
                        ul { class: "divide-y divide-line border border-line rounded-md max-h-56 overflow-y-auto",
                            for w in list.iter().cloned() {
                                li { key: "{w.id}",
                                    button { r#type: "button", class: "w-full text-left px-3 py-2 text-sm hover:bg-hover", "data-testid": "person-hit", "data-worker": "{w.id}",
                                        "aria-pressed": chosen().as_ref().is_some_and(|c| c.id == w.id),
                                        onclick: { let w = w.clone(); move |_| chosen.set(Some(w.clone())) },
                                        span { class: "font-medium", "{w.name}" }
                                        span { class: "text-muted", " {w.a_number}" }
                                        if !w.department.is_empty() { span { class: "text-muted", " \u{2014} {w.department}" } }
                                        if chosen().as_ref().is_some_and(|c| c.id == w.id) { Pill { tone: shared::Tone::Blue, text: "Selected" } }
                                    }
                                }
                            }
                        }
                    },
                    _ => rsx! {},
                }
                div {
                    label { class: "label", r#for: "tag-role", "Role in this case" }
                    select { id: "tag-role", class: "field", "data-testid": "tag-role", onchange: move |e| if let Some(r) = PersonRole::parse(&e.value()) { role.set(r) },
                        for r in PersonRole::ALL { option { key: "{r.as_str()}", value: "{r.as_str()}", selected: role() == *r, "{r.label()}" } }
                    }
                }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "tag-save", disabled: chosen().is_none() || busy() || offline(), onclick: save, "Tag person" }
                }
            }
        }
    }
}

/// What a card is asking a reason or details for.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Role(PersonRole),
    Remove,
    Finding(FindingStatus),
    Step(Uuid, ActionStatus, i32),
    Propose,
}

#[component]
fn PersonCard(person: CasePerson, case_id: Uuid, status: CaseStatus, action_types: Vec<ActionType>) -> Element {
    let app = use_app();
    let id = person.id;
    let mut ask = use_signal(|| None::<Ask>);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let mut new_role = use_signal(|| person.role);
    let record = app.can(Permission::RecordInfractions);
    let decide = app.can(Permission::DecideFindings);
    let approve = app.can(Permission::ApproveDiscipline);
    let me = app.user_id();
    let current = person.finding.as_ref().map(|f| f.status);
    let respondent = person.role == PersonRole::Respondent;
    let open = status.is_open();
    let cur_str = current.map(|c| c.as_str()).unwrap_or("None");
    // One write: the reply is the whole case, so the page reloads from it.
    let run = move |put: bool, path: String, body: serde_json::Value| async move {
        busy.set(true);
        let r = if put { api::put::<_, CaseDetail>(&path, &body).await } else { api::post::<_, CaseDetail>(&path, &body).await };
        busy.set(false);
        if settle(r, problem).is_some() {
            ask.set(None);
        }
    };
    let finding_moves: Vec<(FindingStatus, bool)> = FindingStatus::ALL
        .iter()
        .copied()
        .filter_map(|to| current.unwrap_or(FindingStatus::Pending).change(to).ok().map(|needs| (to, needs)))
        .filter(|(to, _)| current.is_some() || *to != FindingStatus::Pending)
        .collect();
    rsx! {
        article { class: "card p-4 space-y-3", "data-testid": "person-card", "data-worker": "{person.worker_id}", "data-role": "{person.role.as_str()}",
            div { class: "flex flex-wrap items-start gap-2",
                div { class: "min-w-0",
                    p { class: "font-semibold", "data-testid": "person-name", "{person.name}" }
                    p { class: "hint", "{person.a_number}" }
                }
                Pill { tone: shared::Tone::Gray, text: person.role.label() }
                Link { to: Route::InfractionPerson { id: person.worker_id }, class: "btn-ghost ml-auto h-8", "data-testid": "person-history-link", "History" }
            }
            if respondent {
                div { class: "space-y-2",
                    div { class: "flex flex-wrap items-center gap-2",
                        h3 { class: "text-sm font-semibold", "Finding" }
                        span { "data-testid": "finding-status", "data-status": "{cur_str}", {finding_pill(current)} }
                    }
                    if let Some(f) = &person.finding {
                        p { class: "hint", "By {f.decided_by}, {util::day(f.decided_at)}" if !f.reason.is_empty() { ". Reason: {f.reason}" } }
                    }
                    if decide && open {
                        div { class: "flex flex-wrap gap-2",
                            for (to, needs) in finding_moves {
                                button { key: "{to.as_str()}", class: "btn-secondary h-8", "data-testid": "finding-{to.as_str()}", disabled: busy() || offline(),
                                    onclick: move |_| if needs { ask.set(Some(Ask::Finding(to))) } else {
                                        let body = serde_json::to_value(FindingInput { status: to, reason: String::new(), expected: current }).unwrap_or_default();
                                        spawn(run(false, format!("/infractions/case-people/{id}/finding"), body));
                                    },
                                    "{to.label()}"
                                }
                            }
                        }
                    }
                    if person.finding_history.len() > 1 {
                        details { class: "text-sm",
                            summary { class: "cursor-pointer text-muted", "Earlier findings ({person.finding_history.len() - 1})" }
                            ul { class: "mt-1 space-y-1",
                                for (i, f) in person.finding_history.iter().enumerate() {
                                    li { key: "{i}", class: "hint", "{f.status.label()} \u{2014} {f.decided_by}, {util::day(f.decided_at)}" if !f.reason.is_empty() { ". {f.reason}" } }
                                }
                            }
                        }
                    }
                }
                div { class: "space-y-2",
                    div { class: "flex items-center justify-between gap-2",
                        h3 { class: "text-sm font-semibold", "Disciplinary actions" }
                        if record && open && current == Some(FindingStatus::Confirmed) {
                            button { class: "btn-secondary h-8", "data-testid": "action-propose", disabled: offline(), onclick: move |_| ask.set(Some(Ask::Propose)), "Propose action" }
                        }
                    }
                    if person.actions.is_empty() { p { class: "hint", "No actions proposed." } }
                    for a in person.actions.iter().cloned() {
                        {
                            let steps: Vec<ActionStatus> = a.status.next().iter().copied()
                                .filter(|to| if ActionStatus::is_decision(*to) { approve && me != Some(a.proposed_by_id) } else { record })
                                .collect();
                            let own = approve && me == Some(a.proposed_by_id) && a.status == ActionStatus::Proposed;
                            let (aid, version) = (a.id, a.version);
                            rsx! {
                                div { key: "{aid}", class: "border border-line rounded-md p-3 space-y-2", "data-testid": "action-row", "data-status": "{a.status.as_str()}",
                                    div { class: "flex flex-wrap items-center gap-2",
                                        span { class: "font-medium text-sm", "{a.action_type}" }
                                        Pill { tone: action_tone(a.status), text: a.status.label() }
                                    }
                                    p { class: "hint",
                                        "Proposed by {a.proposed_by}, {util::day(a.proposed_at)}"
                                        if let (Some(f), t) = (a.effective_from, a.effective_to) { ". From {f}" if let Some(t) = t { " to {t}" } }
                                    }
                                    if !a.reason.is_empty() { p { class: "text-sm", "{a.reason}" } }
                                    if !a.step_reason.is_empty() { p { class: "hint", "Reason: {a.step_reason}" } }
                                    if open && !steps.is_empty() {
                                        div { class: "flex flex-wrap gap-2",
                                            for to in steps {
                                                button { key: "{to.as_str()}", class: "btn-secondary h-8", "data-testid": "action-step-{to.as_str()}", disabled: busy() || offline(),
                                                    onclick: move |_| if ActionStatus::needs_reason(to) { ask.set(Some(Ask::Step(aid, to, version))) } else {
                                                        let body = serde_json::to_value(ActionStep { to, reason: String::new(), version }).unwrap_or_default();
                                                        spawn(run(false, format!("/infractions/actions/{aid}/step"), body));
                                                    },
                                                    "{to.label()}"
                                                }
                                            }
                                        }
                                    }
                                    if own { p { class: "hint", "Another person must approve or reject this action." } }
                                }
                            }
                        }
                    }
                }
            } else {
                p { class: "hint", "Findings and actions apply to respondents only." }
            }
            if record && open {
                div { class: "flex flex-wrap items-end gap-2 pt-2 border-t border-line",
                    div {
                        label { class: "label", r#for: "role-{id}", "Role" }
                        select { id: "role-{id}", class: "field h-9", "data-testid": "person-role", onchange: move |e| if let Some(r) = PersonRole::parse(&e.value()) { new_role.set(r) },
                            for r in PersonRole::ALL { option { key: "{r.as_str()}", value: "{r.as_str()}", selected: new_role() == *r, "{r.label()}" } }
                        }
                    }
                    button { class: "btn-secondary h-9", "data-testid": "role-change", disabled: new_role() == person.role || offline(), onclick: move |_| ask.set(Some(Ask::Role(new_role()))), "Change role" }
                    button { class: "btn-ghost h-9", "data-testid": "person-remove", disabled: offline(), onclick: move |_| ask.set(Some(Ask::Remove)), Icon { name: "trash" } "Remove" }
                }
            }
            Problem { problem }
            NeedsConnection {}
        }
        match ask() {
            Some(Ask::Role(r)) => rsx! {
                ReasonModal { title: format!("Change role to {}", r.label()), confirm: "Change role", busy: busy(), on_close: move |_| ask.set(None),
                    on_confirm: move |reason: String| {
                        let body = serde_json::to_value(RoleChange { role: r, reason }).unwrap_or_default();
                        spawn(run(true, format!("/infractions/case-people/{id}"), body));
                    } }
            },
            Some(Ask::Remove) => rsx! {
                ReasonModal { title: format!("Remove {} from the case", person.name), confirm: "Remove", busy: busy(), on_close: move |_| ask.set(None),
                    on_confirm: move |reason: String| { spawn(run(false, format!("/infractions/case-people/{id}/remove"), serde_json::json!({ "reason": reason }))); } }
            },
            Some(Ask::Finding(to)) => rsx! {
                ReasonModal { title: format!("Change the finding to {}", to.label()), confirm: "Confirm", busy: busy(), on_close: move |_| ask.set(None),
                    on_confirm: move |reason: String| {
                        let body = serde_json::to_value(FindingInput { status: to, reason, expected: current }).unwrap_or_default();
                        spawn(run(false, format!("/infractions/case-people/{id}/finding"), body));
                    } }
            },
            Some(Ask::Step(aid, to, version)) => rsx! {
                ReasonModal { title: format!("Move the action to {}", to.label()), confirm: "Confirm", busy: busy(), on_close: move |_| ask.set(None),
                    on_confirm: move |reason: String| {
                        let body = serde_json::to_value(ActionStep { to, reason, version }).unwrap_or_default();
                        spawn(run(false, format!("/infractions/actions/{aid}/step"), body));
                    } }
            },
            Some(Ask::Propose) => rsx! {
                ProposeModal { person_id: id, name: person.name.clone(), action_types: action_types.clone(), on_close: move |_| ask.set(None) }
            },
            None => rsx! {},
        }
    }
}

/// A proposed disciplinary action: an active type, the reason, and when it would apply.
#[component]
fn ProposeModal(person_id: Uuid, name: String, action_types: Vec<ActionType>, on_close: EventHandler<()>) -> Element {
    let usable: Vec<ActionType> = action_types.into_iter().filter(|t| t.active).collect();
    let mut kind = use_signal(|| usable.first().map(|t| t.id.to_string()).unwrap_or_default());
    let mut reason = use_signal(String::new);
    let mut from = use_signal(String::new);
    let mut to = use_signal(String::new);
    let mut tried = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let (f, t) = (parse_day(&from()), parse_day(&to()));
    let error = if Uuid::parse_str(&kind()).is_err() {
        Some("Choose an action type.")
    } else if reason().trim().is_empty() {
        Some("Say why this action is proposed.")
    } else if (!from().is_empty() && f.is_none()) || (!to().is_empty() && t.is_none()) {
        Some("Use valid dates.")
    } else if matches!((f, t), (Some(a), Some(b)) if b < a) {
        Some("The end date can't be before the start date.")
    } else {
        None
    };
    let save = move |_| async move {
        tried.set(true);
        let Ok(action_type_id) = Uuid::parse_str(&kind()) else { return };
        if error.is_some() {
            return;
        }
        busy.set(true);
        let body = ActionInput { action_type_id, reason: reason().trim().to_string(), effective_from: f, effective_to: t };
        let r = api::post::<_, CaseDetail>(&format!("/infractions/case-people/{person_id}/actions"), &body).await;
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: format!("Propose an action for {name}"), on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "action-type", "Action type" }
                    select { id: "action-type", class: "field", "data-testid": "action-type", onchange: move |e| kind.set(e.value()),
                        for t in usable.iter() { option { key: "{t.id}", value: "{t.id}", selected: kind() == t.id.to_string(), "{t.name}" } }
                    }
                    if usable.is_empty() { p { class: "hint", "No active action types. Add one in Settings." } }
                }
                div {
                    label { class: "label", r#for: "action-reason", "Reason" }
                    textarea { id: "action-reason", class: "field", rows: "3", "data-testid": "action-reason", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "action-from", "Effective from (optional)" }
                        input { id: "action-from", class: "field", r#type: "date", "data-testid": "action-from", value: "{from}", oninput: move |e| from.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "action-to", "Effective to (optional)" }
                        input { id: "action-to", class: "field", r#type: "date", "data-testid": "action-to", value: "{to}", oninput: move |e| to.set(e.value()) }
                    }
                }
                p { class: "hint", "Another person with approval rights decides it. Nothing is applied automatically." }
                if tried() { if let Some(m) = error { p { class: "text-sm text-tag-red-text", role: "alert", "{m}" } } }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "action-save", disabled: busy() || offline(), onclick: save, "Propose" }
                }
            }
        }
    }
}

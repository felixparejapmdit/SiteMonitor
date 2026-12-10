//! Inspections: encode returned SM-F01 forms exactly as written, then review.
//! The screen follows the paper line by line; a blank line stays blank.

use std::collections::HashMap;

use dioxus::prelude::*;
use shared::maintenance::*;
use shared::*;
use uuid::Uuid;

use super::{worker_name, MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner, current_tab, PAGE_TABS};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

/// Page key of the tab bar (`ui::PAGE_TABS`), shared with the sidebar.
pub const PAGE: &str = "maint-inspections";
pub const TABS: [&str; 3] = ["To encode", "Review", "All encoded"];

#[derive(serde::Deserialize, Clone, PartialEq)]
struct ForForm {
    form: PaperForm,
    template: ChecklistTemplate,
    area_label: String,
    sheet: Option<InspectionSheet>,
}

/// The list a tab shows, filtered on the server before its cap.
fn list_path(tab: &str) -> &'static str {
    match tab {
        "Review" => "/maintenance/inspections?status=Submitted",
        "All encoded" => "/maintenance/inspections",
        _ => "/maintenance/inspections?pending=true",
    }
}

#[component]
pub fn InspectionsPage() -> Element {
    rsx! { MaintGate { InspectionsView {} } }
}

#[component]
fn InspectionsView() -> Element {
    let app = use_app();
    let tab = move || current_tab(PAGE, &TABS);
    let mut open = use_signal(|| None::<Uuid>);
    let mut reload = use_signal(|| 0u32);
    let returned = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<FormRow>>("/maintenance/forms?status=Returned").await.ok()
    });
    // Each tab's rows, filtered on the server before its cap. "To encode" also
    // lists forms whose latest revision is a draft or was returned for correction.
    let inspections = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        let t = tab();
        api::get::<Vec<InspectionRow>>(list_path(t)).await.ok().map(|rows| (t, rows))
    });
    // None while another tab's rows are still showing.
    let listed: Option<Vec<InspectionRow>> = inspections().flatten().filter(|(t, _)| *t == tab()).map(|(_, rows)| rows);
    let can_encode = app.can(Permission::EncodeInspections);
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Inspections" }
                p { class: "text-[15px] text-muted", "Encode each returned SM-F01 exactly as written: the inspector's own times and marks. A blank line stays blank; it never counts as Maayos." }
            }
            div { class: "page-tabs no-scrollbar", role: "tablist", "aria-label": "Inspections",
                for t in TABS {
                    button { key: "{t}", role: "tab", "aria-selected": tab() == t, "data-testid": "in-tab-{t}",
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| { PAGE_TABS.write().insert(PAGE, t); }, "{t}" }
                }
            }
            match tab() {
                "To encode" => rsx! {
                    section { class: "card p-4 space-y-3", "data-testid": "to-encode",
                        match returned().flatten().zip(listed) {
                            None => rsx! { Spinner {} },
                            Some((forms, pending)) => {
                                let mut rows: Vec<(Uuid, String, String, String)> = forms.iter().map(|f| (f.form.id, f.form.serial.clone(), f.area_label.clone(), "Returned".to_string())).collect();
                                for r in pending.iter() {
                                    // One row per form: a returned form with a draft shows the draft's status.
                                    match rows.iter_mut().find(|x| x.0 == r.inspection.form_id) {
                                        Some(x) => x.3 = r.inspection.status.label().to_string(),
                                        None => rows.push((r.inspection.form_id, r.serial.clone(), r.area_label.clone(), r.inspection.status.label().to_string())),
                                    }
                                }
                                if rows.is_empty() {
                                    rsx! { EmptyState { icon: "check", title: "Nothing to encode", body: "Forms appear here once they are recorded as returned to the office." } }
                                } else {
                                    rsx! {
                                        ul { class: "divide-y divide-line",
                                            for (form_id, serial, area, status) in rows {
                                                li { key: "{form_id}-{status}", class: "py-2 flex flex-wrap items-center gap-3", "data-testid": "encode-row", "data-serial": "{serial}",
                                                    span { class: "font-mono", "{serial}" }
                                                    span { class: "flex-1 min-w-[10rem]", "{area}" }
                                                    span { class: "pill text-xs", "{status}" }
                                                    if can_encode {
                                                        button { class: "btn-primary", "data-testid": "encode-open", onclick: move |_| open.set(Some(form_id)), "Encode" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                _ => match listed {
                    None => rsx! { section { class: "card p-4", Spinner {} } },
                    Some(rows) => rsx! { InspectionList { rows, on_open: move |f| open.set(Some(f)) } },
                },
            }
        }
        if let Some(form_id) = open() {
            Encoder { form_id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

#[component]
fn InspectionList(rows: Vec<InspectionRow>, on_open: EventHandler<Uuid>) -> Element {
    if rows.is_empty() {
        return rsx! { section { class: "card p-4", p { class: "text-sm text-muted", "Nothing here." } } };
    }
    rsx! {
        section { class: "card p-4 overflow-x-auto",
            table { class: "w-full text-sm", "data-testid": "inspection-list",
                thead { tr { class: "text-left text-muted",
                    th { class: "py-2 pr-3", "Serial" } th { class: "py-2 pr-3", "Zone" } th { class: "py-2 pr-3", "Rev." }
                    th { class: "py-2 pr-3", "Defects" } th { class: "py-2 pr-3", "Blank" } th { class: "py-2 pr-3", "Status" } th { class: "py-2" }
                } }
                tbody { class: "divide-y divide-line",
                    for r in rows {
                        tr { key: "{r.inspection.id}", "data-testid": "inspection-row", "data-status": "{r.inspection.status:?}",
                            td { class: "py-2 pr-3 font-mono", "{r.serial}" }
                            td { class: "py-2 pr-3", "{r.area_label}" }
                            td { class: "py-2 pr-3", "{r.inspection.revision}" }
                            td { class: "py-2 pr-3", "{r.defects}" }
                            td { class: "py-2 pr-3", if r.blanks > 0 { span { class: "text-danger", "{r.blanks}" } } else { "0" } }
                            td { class: "py-2 pr-3",
                                span { class: "pill text-xs", "{r.inspection.status.label()}" }
                                if r.inspection.late { span { class: "pill text-xs ml-1", "Late" } }
                                if !r.inspection.correction_reason.is_empty() { span { class: "block text-xs text-muted", "{r.inspection.correction_reason}" } }
                            }
                            td { class: "py-2 text-right",
                                button { class: "btn-ghost text-sm", "data-testid": "inspection-open", onclick: { let f = r.inspection.form_id; move |_| on_open.call(f) }, "Open" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The encoder: one line per checklist item, as on the paper.
#[component]
fn Encoder(form_id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let workers = use_workers();
    let mut epoch = use_signal(|| 0u32);
    let data = use_resource(move || async move {
        let _ = epoch();
        api::get::<ForForm>(&format!("/maintenance/inspections/form/{form_id}")).await.ok()
    });
    let mut answers = use_signal(HashMap::<String, AnswerInput>::new);
    let mut inspector = use_signal(|| None::<Uuid>);
    let mut inspector_name = use_signal(String::new);
    let mut reviewer = use_signal(String::new);
    let mut started = use_signal(String::new);
    let mut ended = use_signal(String::new);
    let mut loaded = use_signal(|| None::<Uuid>);
    let mut busy = use_signal(|| false);
    let mut return_reason = use_signal(String::new);
    // Possible duplicates: open concerns at the same place (a person picks one, or none).
    let suggestions = use_resource(move || async move {
        let _ = EPOCH();
        let Some(area) = data().flatten().map(|d| d.form.area_id) else { return vec![] };
        api::get::<Vec<Concern>>(&format!("/maintenance/concerns/suggest?area_id={area}")).await.unwrap_or_default()
    });
    // Fill the fields once from the saved encoding.
    use_effect(move || {
        let Some(d) = data().flatten() else { return };
        let sheet_id = d.sheet.as_ref().map(|s| s.inspection.id).or(Some(Uuid::nil()));
        if *loaded.peek() == sheet_id {
            return;
        }
        loaded.set(sheet_id);
        if let Some(s) = &d.sheet {
            answers.set(s.answers.iter().map(|a| (a.item_key.clone(), a.clone())).collect());
            inspector.set(s.inspection.inspector_worker_id);
            inspector_name.set(s.inspection.inspector_name.clone());
            reviewer.set(s.inspection.reviewer_name.clone());
            started.set(s.inspection.started_at.map(crate::util::to_input).unwrap_or_default());
            ended.set(s.inspection.ended_at.map(crate::util::to_input).unwrap_or_default());
        }
    });
    let Some(d) = data().flatten() else {
        return rsx! { Modal { title: "Encode form", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let status = d.sheet.as_ref().map(|s| s.inspection.status);
    let editable = matches!(status, None | Some(InspectionStatus::Draft) | Some(InspectionStatus::ReturnedForCorrection)) && app.can(Permission::EncodeInspections);
    let version = d.sheet.as_ref().filter(|s| s.inspection.status == InspectionStatus::Draft).map(|s| s.inspection.version).unwrap_or(0);
    let existing = suggestions().unwrap_or_default();
    let body = move || {
        let list: Vec<AnswerInput> = answers.read().values().filter(|a| a.result.is_some()).cloned().collect();
        serde_json::json!({
            "form_id": form_id, "inspector_worker_id": inspector(), "inspector_name": inspector_name(), "reviewer_name": reviewer(),
            "started_at": crate::util::from_input(&started()), "ended_at": crate::util::from_input(&ended()), "answers": list, "version": version
        })
    };
    let save = move |submit: bool| async move {
        busy.set(true);
        match api::post::<_, InspectionSheet>("/maintenance/inspections/encode", &body()).await {
            Ok(s) => {
                if submit {
                    match api::post::<_, InspectionSheet>(&format!("/maintenance/inspections/{}/submit", s.inspection.id), &serde_json::json!({ "version": s.inspection.version })).await {
                        Ok(_) => {
                            app.success("Submitted; defects are recorded on concerns");
                            on_close.call(());
                        }
                        Err(e) => {
                            app.error(e.message());
                            epoch += 1;
                        }
                    }
                } else {
                    app.success("Draft saved");
                    epoch += 1;
                }
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    let review = move |accept: bool| async move {
        let Some(s) = data().flatten().and_then(|d| d.sheet) else { return };
        let body = serde_json::json!({ "accept": accept, "reason": return_reason(), "version": s.inspection.version });
        match api::post::<_, InspectionSheet>(&format!("/maintenance/inspections/{}/review", s.inspection.id), &body).await {
            Ok(_) => {
                app.success(if accept { "Accepted" } else { "Returned for correction" });
                on_close.call(());
            }
            Err(e) => app.error(e.message()),
        }
    };
    let people = workers.read().clone().unwrap_or_default();
    let equipment: Vec<shared::Asset> = app.assets.read().as_ref().map(|a| a.assets.iter().filter(|a| !a.is_retired).cloned().collect()).unwrap_or_default();
    rsx! {
        Modal { title: "SM-F01 {d.form.serial}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-4", "data-testid": "encoder",
                p { class: "text-sm text-muted", "{d.area_label} \u{b7} checklist version {d.template.version}"
                    if let Some(s) = status { " \u{b7} {s.label()}" }
                }
                if let Some(s) = d.sheet.as_ref().filter(|s| !s.inspection.correction_reason.is_empty()) {
                    p { class: "text-sm text-danger", "Returned for correction: {s.inspection.correction_reason}" }
                }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "enc-inspector", "Inspector (from the form)" }
                        select { id: "enc-inspector", class: "field", "data-testid": "enc-inspector", disabled: !editable,
                            onchange: move |e| inspector.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Not in Personnel / type below" }
                            for w in people.iter().filter(|w| !w.archived) { option { key: "{w.id}", value: "{w.id}", selected: inspector() == Some(w.id), "{w.name}" } }
                        }
                        input { class: "field mt-1", placeholder: "Name as written", disabled: !editable, value: "{inspector_name}", oninput: move |e| inspector_name.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "enc-reviewer", "Zone monitor who reviewed (signature)" }
                        input { id: "enc-reviewer", class: "field", "data-testid": "enc-reviewer", disabled: !editable, value: "{reviewer}", oninput: move |e| reviewer.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "enc-start", "Actual start" }
                        input { id: "enc-start", r#type: "datetime-local", class: "field", "data-testid": "enc-start", disabled: !editable, value: "{started}", oninput: move |e| started.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "enc-end", "Actual end" }
                        input { id: "enc-end", r#type: "datetime-local", class: "field", disabled: !editable, value: "{ended}", oninput: move |e| ended.set(e.value()) }
                    }
                }
                div { class: "divide-y divide-line border-y border-line",
                    for (n, item) in d.template.items.iter().enumerate() {
                        {
                            let key = item.key.clone();
                            let a = answers.read().get(&key).cloned().unwrap_or(AnswerInput { item_key: key.clone(), ..Default::default() });
                            rsx! {
                                div { key: "{key}", class: "py-2 space-y-2", "data-testid": "enc-item", "data-key": "{key}",
                                    div { class: "flex flex-wrap items-center gap-2",
                                        span { class: "w-6 text-muted tabular", "{n + 1}" }
                                        span { class: "flex-1 min-w-[10rem] text-sm", "{item.label}" }
                                        div { class: "flex flex-wrap gap-1", role: "radiogroup", "aria-label": "{item.label}",
                                            for r in Answer::ALL {
                                                button {
                                                    key: "{r.as_str()}",
                                                    role: "radio",
                                                    "aria-checked": a.result == Some(r),
                                                    "data-testid": "ans-{r.as_str()}",
                                                    disabled: !editable,
                                                    class: if a.result == Some(r) { "chip-on rounded-md px-2 py-1 text-xs font-semibold" } else { "rounded-md px-2 py-1 text-xs border border-line hover:bg-hover" },
                                                    onclick: { let key = key.clone(); move |_| {
                                                        let mut map = answers.write();
                                                        let e = map.entry(key.clone()).or_insert_with(|| AnswerInput { item_key: key.clone(), ..Default::default() });
                                                        // Clicking the chosen mark again clears it back to blank.
                                                        e.result = if e.result == Some(r) { None } else { Some(r) };
                                                    } },
                                                    "{r.label()}"
                                                }
                                            }
                                        }
                                    }
                                    if matches!(a.result, Some(Answer::NotApplicable | Answer::NotInspected)) {
                                        input { class: "field text-sm", "data-testid": "ans-reason", placeholder: "Dahilan (reason written on the form)", disabled: !editable, value: "{a.reason}",
                                            oninput: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.reason = e.value(); } } } }
                                    }
                                    if a.result == Some(Answer::Defect) {
                                        div { class: "grid sm:grid-cols-2 gap-2",
                                            input { class: "field text-sm sm:col-span-2", "data-testid": "ans-observation", placeholder: "Obserbasyon (what was seen, as written)", disabled: !editable, value: "{a.observation}",
                                                oninput: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.observation = e.value(); } } } }
                                            input { class: "field text-sm", placeholder: "Exact location", disabled: !editable, value: "{a.location_detail}",
                                                oninput: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.location_detail = e.value(); } } } }
                                            input { class: "field text-sm", "data-testid": "ans-f02", placeholder: "SM-F02 serial (if written)", disabled: !editable, value: "{a.f02_ref}",
                                                oninput: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.f02_ref = e.value(); } } } }
                                            select { class: "field text-sm", "data-testid": "ans-asset", "aria-label": "Equipment", disabled: !editable,
                                                onchange: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.asset_id = Uuid::parse_str(&e.value()).ok(); } } },
                                                option { value: "", "Equipment (if any)" }
                                                for eq in equipment.iter() { option { key: "{eq.id}", value: "{eq.id}", selected: a.asset_id == Some(eq.id), "{eq.name}" } }
                                            }
                                            select { class: "field text-sm", "data-testid": "ans-priority", disabled: !editable,
                                                onchange: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.priority = Priority::ALL.into_iter().find(|p| p.as_str() == e.value()); } } },
                                                option { value: "", "Suggested priority\u{2026} (P3 if blank)" }
                                                for p in Priority::ALL { option { key: "{p.as_str()}", value: "{p.as_str()}", selected: a.priority == Some(p), "{p.label()}" } }
                                            }
                                            select { class: "field text-sm", "data-testid": "ans-link", disabled: !editable,
                                                onchange: { let key = key.clone(); move |e: dioxus::prelude::FormEvent| { if let Some(x) = answers.write().get_mut(&key) { x.link_issue = Uuid::parse_str(&e.value()).ok(); } } },
                                                option { value: "", "New concern" }
                                                for c in existing.iter() { option { key: "{c.id}", value: "{c.id}", selected: a.link_issue == Some(c.id), "Same as: {c.title}" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if editable {
                    div { class: "flex justify-end gap-2",
                        button { class: "btn-secondary", "data-testid": "enc-save", disabled: busy(), onclick: move |_| save(false), "Save draft" }
                        button { class: "btn-primary", "data-testid": "enc-submit", disabled: busy(), onclick: move |_| save(true), "Submit" }
                    }
                } else if status == Some(InspectionStatus::Submitted) && app.can(Permission::ReviewInspections) {
                    div { class: "flex flex-wrap items-end justify-end gap-2",
                        input { class: "field flex-1 min-w-[14rem]", "data-testid": "rev-reason", placeholder: "What needs correcting (to return it)", value: "{return_reason}", oninput: move |e| return_reason.set(e.value()) }
                        button { class: "btn-secondary", "data-testid": "rev-return", onclick: move |_| review(false), "Return for correction" }
                        button { class: "btn-primary", "data-testid": "rev-accept", onclick: move |_| review(true), "Accept" }
                    }
                }
                p { class: "text-xs text-muted", "Inspector on paper: {worker_name(&people, inspector())}. Encoded under your own account; the paper serial is kept with every line." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tab_asks_the_server_for_its_own_rows() {
        assert_eq!(list_path("To encode"), "/maintenance/inspections?pending=true");
        assert_eq!(list_path("Review"), "/maintenance/inspections?status=Submitted");
        assert_eq!(list_path("All encoded"), "/maintenance/inspections");
    }
}

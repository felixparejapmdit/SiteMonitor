//! Settings: the categories, the disciplinary action types and the repeat-infraction thresholds. Nothing is deleted:
//! an entry is switched off and stays in the cases that used it.

use dioxus::prelude::*;
use shared::infractions::*;
use shared::Tone;
use uuid::Uuid;

use super::{epoch, offline, settle, words, NeedsConnection, Problem};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Pill, SkeletonPage};

fn active_pill(on: bool) -> Element {
    if on {
        rsx! { Pill { tone: Tone::Green, text: "Active" } }
    } else {
        rsx! { Pill { tone: Tone::Gray, text: "Off" } }
    }
}

#[component]
pub fn SettingsTab() -> Element {
    let catalogs = use_resource(move || async move {
        let _ = epoch();
        api::get::<Catalogs>("/infractions/catalogs").await.map_err(|e| words(&e))
    });
    let out = match &*catalogs.read() {
        None => rsx! { SkeletonPage {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the settings", body: e.clone() } },
        Some(Ok(c)) => rsx! {
            div { class: "grid gap-4 lg:grid-cols-2 items-start", "data-testid": "infractions-settings",
                CategoriesCard { items: c.categories.clone() }
                ActionTypesCard { items: c.action_types.clone() }
                ThresholdsCard { items: c.thresholds.clone() }
            }
        },
    };
    out
}

#[component]
fn CategoriesCard(items: Vec<Category>) -> Element {
    let mut editing = use_signal(|| None::<Option<Category>>);
    let problem = use_signal(|| None::<String>);
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "settings-categories",
            div { class: "flex items-center justify-between gap-3",
                h2 { class: "text-base font-semibold", "Categories" }
                button { class: "btn-secondary", "data-testid": "category-add", disabled: offline(), onclick: move |_| editing.set(Some(None)), "Add category" }
            }
            if items.is_empty() { p { class: "text-sm text-muted", "No categories yet. A case needs one." } }
            ul { class: "divide-y divide-line",
                for c in items {
                    li { key: "{c.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "category-row",
                        div { class: "min-w-0 grow",
                            p { class: "text-sm font-medium", "{c.name}" }
                            p { class: "hint", "Default severity: {c.default_severity.label()}" if !c.description.is_empty() { ". {c.description}" } }
                        }
                        {active_pill(c.active)}
                        button { class: "btn-ghost h-8", disabled: offline(), onclick: { let c = c.clone(); move |_| editing.set(Some(Some(c.clone()))) }, "Edit" }
                        button { class: "btn-ghost h-8", "data-testid": "category-toggle", disabled: offline(),
                            onclick: { let c = c.clone(); move |_| {
                                let body = CategoryInput { name: c.name.clone(), description: c.description.clone(), default_severity: c.default_severity, active: !c.active };
                                let id = c.id;
                                spawn(async move { settle(api::put::<_, serde_json::Value>(&format!("/infractions/categories/{id}"), &body).await, problem); });
                            } },
                            if c.active { "Turn off" } else { "Turn on" }
                        }
                    }
                }
            }
            Problem { problem }
            NeedsConnection {}
        }
        if let Some(e) = editing() { CategoryModal { existing: e, on_close: move |_| editing.set(None) } }
    }
}

#[component]
fn CategoryModal(existing: Option<Category>, on_close: EventHandler<()>) -> Element {
    let id = existing.as_ref().map(|c| c.id);
    let mut name = use_signal(|| existing.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let mut description = use_signal(|| existing.as_ref().map(|c| c.description.clone()).unwrap_or_default());
    let mut severity = use_signal(|| existing.as_ref().map(|c| c.default_severity).unwrap_or(Severity::Light));
    let mut active = use_signal(|| existing.as_ref().map(|c| c.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut tried = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let save = move |_| async move {
        tried.set(true);
        if name().trim().is_empty() {
            return;
        }
        let body = CategoryInput { name: name().trim().to_string(), description: description().trim().to_string(), default_severity: severity(), active: active() };
        busy.set(true);
        let r = match id {
            Some(id) => api::put::<_, serde_json::Value>(&format!("/infractions/categories/{id}"), &body).await,
            None => api::post::<_, serde_json::Value>("/infractions/categories", &body).await,
        };
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: if id.is_some() { "Edit category" } else { "Add category" }, on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "category-name", "Name" }
                    input { id: "category-name", class: "field", "data-testid": "category-name", value: "{name}", oninput: move |e| name.set(e.value()) }
                    if tried() && name().trim().is_empty() { p { class: "text-sm text-tag-red-text", role: "alert", "Give the category a name." } }
                }
                div {
                    label { class: "label", r#for: "category-description", "Description" }
                    textarea { id: "category-description", class: "field", rows: "2", value: "{description}", oninput: move |e| description.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "category-severity", "Default severity" }
                    select { id: "category-severity", class: "field", "data-testid": "category-severity", onchange: move |e| if let Some(s) = Severity::parse(&e.value()) { severity.set(s) },
                        for s in Severity::ALL { option { key: "{s.as_str()}", value: "{s.as_str()}", selected: severity() == *s, "{s.label()}" } }
                    }
                }
                label { class: "flex items-center gap-2 text-sm",
                    input { r#type: "checkbox", class: "w-4 h-4 accent-accent", checked: active(), onchange: move |e| active.set(e.checked()) }
                    "Active (offered for new cases)"
                }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "category-save", disabled: busy() || offline(), onclick: save, "Save" }
                }
            }
        }
    }
}

#[component]
fn ActionTypesCard(items: Vec<ActionType>) -> Element {
    let mut editing = use_signal(|| None::<Option<ActionType>>);
    let problem = use_signal(|| None::<String>);
    rsx! {
        section { class: "card p-4 space-y-3", "data-testid": "settings-action-types",
            div { class: "flex items-center justify-between gap-3",
                h2 { class: "text-base font-semibold", "Disciplinary action types" }
                button { class: "btn-secondary", "data-testid": "action-type-add", disabled: offline(), onclick: move |_| editing.set(Some(None)), "Add action type" }
            }
            if items.is_empty() { p { class: "text-sm text-muted", "No action types yet. Proposing an action needs one." } }
            ul { class: "divide-y divide-line",
                for t in items {
                    li { key: "{t.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "action-type-row",
                        div { class: "min-w-0 grow",
                            p { class: "text-sm font-medium", "{t.name}" }
                            if !t.description.is_empty() { p { class: "hint", "{t.description}" } }
                        }
                        {active_pill(t.active)}
                        button { class: "btn-ghost h-8", disabled: offline(), onclick: { let t = t.clone(); move |_| editing.set(Some(Some(t.clone()))) }, "Edit" }
                        button { class: "btn-ghost h-8", "data-testid": "action-type-toggle", disabled: offline(),
                            onclick: { let t = t.clone(); move |_| {
                                let body = ActionTypeInput { name: t.name.clone(), description: t.description.clone(), active: !t.active };
                                let id = t.id;
                                spawn(async move { settle(api::put::<_, serde_json::Value>(&format!("/infractions/action-types/{id}"), &body).await, problem); });
                            } },
                            if t.active { "Turn off" } else { "Turn on" }
                        }
                    }
                }
            }
            Problem { problem }
            NeedsConnection {}
        }
        if let Some(e) = editing() { ActionTypeModal { existing: e, on_close: move |_| editing.set(None) } }
    }
}

#[component]
fn ActionTypeModal(existing: Option<ActionType>, on_close: EventHandler<()>) -> Element {
    let id = existing.as_ref().map(|c| c.id);
    let mut name = use_signal(|| existing.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let mut description = use_signal(|| existing.as_ref().map(|c| c.description.clone()).unwrap_or_default());
    let mut active = use_signal(|| existing.as_ref().map(|c| c.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut tried = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let save = move |_| async move {
        tried.set(true);
        if name().trim().is_empty() {
            return;
        }
        let body = ActionTypeInput { name: name().trim().to_string(), description: description().trim().to_string(), active: active() };
        busy.set(true);
        let r = match id {
            Some(id) => api::put::<_, serde_json::Value>(&format!("/infractions/action-types/{id}"), &body).await,
            None => api::post::<_, serde_json::Value>("/infractions/action-types", &body).await,
        };
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: if id.is_some() { "Edit action type" } else { "Add action type" }, on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "action-type-name", "Name" }
                    input { id: "action-type-name", class: "field", "data-testid": "action-type-name", value: "{name}", oninput: move |e| name.set(e.value()) }
                    if tried() && name().trim().is_empty() { p { class: "text-sm text-tag-red-text", role: "alert", "Give the action type a name." } }
                }
                div {
                    label { class: "label", r#for: "action-type-description", "Description" }
                    textarea { id: "action-type-description", class: "field", rows: "2", value: "{description}", oninput: move |e| description.set(e.value()) }
                }
                label { class: "flex items-center gap-2 text-sm",
                    input { r#type: "checkbox", class: "w-4 h-4 accent-accent", checked: active(), onchange: move |e| active.set(e.checked()) }
                    "Active (offered when proposing an action)"
                }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "action-type-save", disabled: busy() || offline(), onclick: save, "Save" }
                }
            }
        }
    }
}

#[component]
fn ThresholdsCard(items: Vec<Threshold>) -> Element {
    let mut editing = use_signal(|| None::<Option<Threshold>>);
    let problem = use_signal(|| None::<String>);
    rsx! {
        section { class: "card p-4 space-y-3 lg:col-span-2", "data-testid": "settings-thresholds",
            div { class: "flex items-center justify-between gap-3",
                h2 { class: "text-base font-semibold", "Repeat-infraction thresholds" }
                button { class: "btn-secondary", "data-testid": "threshold-add", disabled: offline(), onclick: move |_| editing.set(Some(None)), "Add threshold" }
            }
            p { class: "hint", "An alert to review when a person has this many confirmed cases in the window. It never applies a penalty by itself." }
            if items.is_empty() { p { class: "text-sm text-muted", "No thresholds yet." } }
            ul { class: "divide-y divide-line",
                for t in items {
                    li { key: "{t.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "threshold-row",
                        div { class: "min-w-0 grow",
                            p { class: "text-sm font-medium", "{t.label}" }
                            p { class: "hint", "{t.min_cases} or more confirmed cases in {t.window_days} days" }
                        }
                        {active_pill(t.active)}
                        button { class: "btn-ghost h-8", disabled: offline(), onclick: { let t = t.clone(); move |_| editing.set(Some(Some(t.clone()))) }, "Edit" }
                        button { class: "btn-ghost h-8", "data-testid": "threshold-toggle", disabled: offline(),
                            onclick: { let t = t.clone(); move |_| {
                                let body = ThresholdInput { label: t.label.clone(), window_days: t.window_days, min_cases: t.min_cases, active: !t.active };
                                let id = t.id;
                                spawn(async move { settle(api::put::<_, serde_json::Value>(&format!("/infractions/thresholds/{id}"), &body).await, problem); });
                            } },
                            if t.active { "Turn off" } else { "Turn on" }
                        }
                    }
                }
            }
            Problem { problem }
            NeedsConnection {}
        }
        if let Some(e) = editing() { ThresholdModal { existing: e, on_close: move |_| editing.set(None) } }
    }
}

#[component]
fn ThresholdModal(existing: Option<Threshold>, on_close: EventHandler<()>) -> Element {
    let id: Option<Uuid> = existing.as_ref().map(|c| c.id);
    let mut label = use_signal(|| existing.as_ref().map(|c| c.label.clone()).unwrap_or_default());
    let mut window = use_signal(|| existing.as_ref().map(|c| c.window_days.to_string()).unwrap_or_else(|| WINDOWS[0].to_string()));
    let mut min = use_signal(|| existing.as_ref().map(|c| c.min_cases.to_string()).unwrap_or_else(|| "2".into()));
    let mut active = use_signal(|| existing.as_ref().map(|c| c.active).unwrap_or(true));
    let mut busy = use_signal(|| false);
    let mut tried = use_signal(|| false);
    let problem = use_signal(|| None::<String>);
    let (w, m) = (window().trim().parse::<i64>().ok().filter(|d| (1..=3650).contains(d)), min().trim().parse::<i64>().ok().filter(|n| *n >= 1));
    let error = if label().trim().is_empty() { Some("Give the threshold a label.") } else if w.is_none() { Some("The window is a number of days, from 1 to 3650.") } else if m.is_none() { Some("The number of cases is at least 1.") } else { None };
    let save = move |_| async move {
        tried.set(true);
        let (Some(window_days), Some(min_cases)) = (w, m) else { return };
        if error.is_some() {
            return;
        }
        let body = ThresholdInput { label: label().trim().to_string(), window_days, min_cases, active: active() };
        busy.set(true);
        let r = match id {
            Some(id) => api::put::<_, serde_json::Value>(&format!("/infractions/thresholds/{id}"), &body).await,
            None => api::post::<_, serde_json::Value>("/infractions/thresholds", &body).await,
        };
        busy.set(false);
        if settle(r, problem).is_some() {
            on_close.call(());
        }
    };
    rsx! {
        Modal { title: if id.is_some() { "Edit threshold" } else { "Add threshold" }, on_close: move |_| on_close.call(()),
            form { class: "space-y-4", onsubmit: move |e| e.prevent_default(),
                div {
                    label { class: "label", r#for: "threshold-label", "Label" }
                    input { id: "threshold-label", class: "field", "data-testid": "threshold-label", value: "{label}", oninput: move |e| label.set(e.value()) }
                }
                div { class: "grid grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "threshold-window", "Window (days)" }
                        input { id: "threshold-window", class: "field", r#type: "number", min: "1", "data-testid": "threshold-window", value: "{window}", oninput: move |e| window.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "threshold-min", "Confirmed cases (at least)" }
                        input { id: "threshold-min", class: "field", r#type: "number", min: "1", "data-testid": "threshold-min", value: "{min}", oninput: move |e| min.set(e.value()) }
                    }
                }
                label { class: "flex items-center gap-2 text-sm",
                    input { r#type: "checkbox", class: "w-4 h-4 accent-accent", checked: active(), onchange: move |e| active.set(e.checked()) }
                    "Active"
                }
                if tried() { if let Some(msg) = error { p { class: "text-sm text-tag-red-text", role: "alert", "{msg}" } } }
                Problem { problem }
                NeedsConnection {}
                div { class: "modal-actions",
                    button { r#type: "button", class: "btn-ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn-primary", "data-testid": "threshold-save", disabled: busy() || offline(), onclick: save, "Save" }
                }
            }
        }
    }
}

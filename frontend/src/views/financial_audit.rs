//! The Financial audit trail (Phase 16B; D-88, D-89; BMP-334-03): who changed what, newest first, 50 at a time,
//! for one project or all of them. Approvers see "Restore" on a row whose delete can be undone.

use chrono::{DateTime, FixedOffset, Utc};
use dioxus::prelude::*;
use shared::financial::ProjectList;
use shared::financial_ledger::{AuditPage as Page, AuditRow, RestoreReply, RestoreRequest};
use shared::{Permission, Tone};
use uuid::Uuid;

use super::financial::{can_view, denied, refresh, use_entry, EPOCH};
use super::financial::FinNav;
use crate::api;
use crate::components::ui::{EmptyState, Pill, SkeletonPage};
use crate::state::use_app;

/// The kinds of change the server filters on (stored upper-case), with the words shown.
const ACTIONS: [(&str, &str); 7] = [
    ("CREATE", "Create"),
    ("UPDATE", "Update"),
    ("DELETE", "Delete"),
    ("IMPORT", "Import"),
    ("RESOLVE", "Resolve"),
    ("CLOSEOUT", "Closeout"),
    ("REOPEN", "Reopen"),
];

/// A moment in Manila time, e.g. `Mar 5, 2026 3:07 PM`.
fn manila_time(dt: DateTime<Utc>) -> String {
    dt.with_timezone(&FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")).format("%b %-d, %Y %-I:%M %p").to_string()
}

fn action_words(action: &str) -> String {
    ACTIONS.iter().find(|(a, _)| *a == action).map(|(_, w)| w.to_string()).unwrap_or_else(|| action.to_string())
}

fn action_tone(action: &str) -> Tone {
    match action {
        "DELETE" => Tone::Red,
        "CREATE" | "IMPORT" => Tone::Green,
        "CLOSEOUT" | "REOPEN" => Tone::Blue,
        "UPDATE" | "RESOLVE" => Tone::Amber,
        _ => Tone::Gray,
    }
}

/// `purchase` as "Purchase".
fn record_words(entity: &str) -> String {
    let mut c = entity.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The query of one page: a project, an action and the cursor of the page before, each only when set.
fn query(project: Option<Uuid>, action: &str, before: Option<&str>) -> String {
    let mut parts = vec![];
    if let Some(p) = project {
        parts.push(format!("project={p}"));
    }
    if !action.is_empty() {
        parts.push(format!("action={action}"));
    }
    if let Some(b) = before {
        // The cursor holds a time and an id joined by `|`, which a query string must have escaped.
        parts.push(format!("before={}", String::from(js_sys::encode_uri_component(b))));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

#[component]
pub fn AuditPage(project: String) -> Element {
    let app = use_app();
    use_entry(app);
    let mut chosen = use_signal(|| project.clone());
    // The page stays mounted when a link changes only `?project=`: follow it.
    use_effect(use_reactive!(|project| if *chosen.peek() != project {
        chosen.set(project);
    }));
    let mut action = use_signal(String::new);
    let mut more = use_signal(Vec::<AuditRow>::new);
    let mut cursor = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);
    let projects = use_resource(move || async move {
        let _ = EPOCH();
        if can_view(app) {
            api::get::<ProjectList>("/financial/projects?status=all").await.ok()
        } else {
            None
        }
    });
    let first = use_resource(move || async move {
        let _ = EPOCH();
        if !can_view(app) {
            return None;
        }
        let q = query(Uuid::parse_str(&chosen()).ok(), &action(), None);
        Some(api::get::<Page>(&format!("/financial/audit{q}")).await.map_err(|e| e.message()))
    });
    // A fresh first page starts the list again.
    use_effect(move || {
        if let Some(Some(Ok(p))) = &*first.read() {
            more.set(vec![]);
            cursor.set(p.next.clone());
        }
    });
    if !can_view(app) {
        return denied("fin-denied", "Financial records aren't open to you", "Ask the Office Admin for \u{201c}See Financial records\u{201d} in Access.");
    }
    if first.read().is_none() {
        return rsx! { SkeletonPage {} };
    }
    let approve = app.can(Permission::ApproveFinancial);
    let load_more = move |_| async move {
        let Some(before) = cursor() else { return };
        loading.set(true);
        problem.set(None);
        let q = query(Uuid::parse_str(&chosen()).ok(), &action(), Some(&before));
        match api::get::<Page>(&format!("/financial/audit{q}")).await {
            Ok(p) => {
                more.write().extend(p.rows);
                cursor.set(p.next);
            }
            Err(e) => problem.set(Some(e.message())),
        }
        loading.set(false);
    };
    let restore = move |id: Uuid| async move {
        problem.set(None);
        match api::post::<RestoreRequest, RestoreReply>("/financial/audit/restore", &RestoreRequest { events: vec![id], records: vec![] }).await {
            Ok(_) => {
                app.success("Restored");
                refresh();
            }
            Err(e) => problem.set(Some(e.message())),
        }
    };
    let body = match &*first.read() {
        Some(Some(Err(e))) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the audit trail", body: e.clone() } },
        Some(Some(Ok(p))) => {
            let rows: Vec<AuditRow> = p.rows.iter().cloned().chain(more.read().iter().cloned()).collect();
            rsx! {
                p { class: "text-sm text-muted", "data-testid": "fin-aud-count", "data-count": "{rows.len()}", "Showing {rows.len()} changes" }
                if rows.is_empty() {
                    div { class: "card p-6", "data-testid": "fin-aud-empty", EmptyState { icon: "check", title: "No changes recorded", body: "Nothing matches these filters." } }
                } else {
                    div { class: "card overflow-x-auto",
                        table { class: "w-full min-w-[60rem] text-sm text-left", "data-testid": "fin-aud-table",
                            thead {
                                tr { class: "text-muted",
                                    th { class: "py-2 px-3 font-medium", "When (Manila)" }
                                    th { class: "py-2 px-3 font-medium", "Who" }
                                    th { class: "py-2 px-3 font-medium", "Project" }
                                    th { class: "py-2 px-3 font-medium", "Record" }
                                    th { class: "py-2 px-3 font-medium", "Change" }
                                    th { class: "py-2 px-3 font-medium", "Reason" }
                                    th { class: "py-2 px-3 font-medium", "" }
                                }
                            }
                            tbody {
                                for r in rows.iter().cloned() {
                                    {
                                        let id = r.id;
                                        rsx! {
                                            tr { key: "{id}", class: "align-top border-t border-line", "data-testid": "fin-aud-row", "data-id": "{id}", "data-action": "{r.action}", "data-entity": "{r.entity_type}",
                                                td { class: "py-2 px-3 whitespace-nowrap", "data-testid": "fin-aud-time", "{manila_time(r.at)}" }
                                                td { class: "py-2 px-3", "data-testid": "fin-aud-actor", "{r.actor.clone().unwrap_or_default()}" }
                                                td { class: "py-2 px-3", "data-testid": "fin-aud-project", "{r.project.clone().unwrap_or_default()}" }
                                                td { class: "py-2 px-3", "data-testid": "fin-aud-record", "{record_words(&r.entity_type)} {r.label.clone().unwrap_or_default()}" }
                                                td { class: "py-2 px-3", span { "data-testid": "fin-aud-action", Pill { tone: action_tone(&r.action), text: action_words(&r.action) } } }
                                                td { class: "py-2 px-3", "data-testid": "fin-aud-reason", "{r.reason.clone().unwrap_or_default()}" }
                                                td { class: "py-2 px-3 text-right",
                                                    if approve && r.restorable {
                                                        button { class: "btn-secondary text-xs", "data-testid": "fin-aud-restore", onclick: move |_| { spawn(restore(id)); }, "Restore" }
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
                if cursor().is_some() {
                    div { class: "flex justify-center",
                        button { class: "btn-secondary", "data-testid": "fin-aud-more", disabled: loading(), onclick: load_more, "Load more" }
                    }
                }
            }
        }
        _ => rsx! {},
    };
    let names: Vec<(Uuid, String)> = match &*projects.read() {
        Some(Some(l)) => l.items.iter().map(|p| (p.id, p.name.clone())).collect(),
        _ => vec![],
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "fin-audit-page",
            FinNav { current: "audit" }
            h1 { class: "text-2xl font-semibold tracking-tight", "Audit trail" }
            p { class: "text-sm text-muted", "Every change to the Financial records, newest first. Deleted records can be restored by an approver." }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "fin-aud-project-filter", "Project" }
                    // `selected` on each option: a `value` on the select is set before the looped options exist.
                    select { id: "fin-aud-project-filter", class: "field", "data-testid": "fin-aud-project-filter", onchange: move |e| chosen.set(e.value()),
                        option { value: "", selected: chosen().is_empty(), "All projects" }
                        for (id, name) in names.iter() {
                            option { key: "{id}", value: "{id}", selected: chosen() == id.to_string(), "{name}" }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "fin-aud-action-filter", "Change" }
                    select { id: "fin-aud-action-filter", class: "field", "data-testid": "fin-aud-action-filter", onchange: move |e| action.set(e.value()),
                        option { value: "", selected: action().is_empty(), "All" }
                        for (a, w) in ACTIONS {
                            option { key: "{a}", value: "{a}", selected: action() == a, "{w}" }
                        }
                    }
                }
            }
            if let Some(p) = problem() {
                p { class: "text-sm text-tag-red-text", role: "alert", "data-testid": "fin-aud-error", "{p}" }
            }
            {body}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn the_time_is_shown_in_manila() {
        let t = Utc.with_ymd_and_hms(2026, 3, 5, 23, 7, 0).unwrap();
        assert_eq!(manila_time(t), "Mar 6, 2026 7:07 AM", "UTC+8 crosses midnight");
    }

    #[test]
    fn the_query_names_only_what_is_set() {
        let p = Uuid::from_u128(1);
        assert_eq!(query(None, "", None), "");
        assert_eq!(query(Some(p), "", None), format!("?project={p}"));
        assert_eq!(query(None, "DELETE", None), "?action=DELETE");
        assert_eq!(query(Some(p), "DELETE", None), format!("?project={p}&action=DELETE"));
    }

    #[test]
    fn every_action_has_words_and_a_tone() {
        assert_eq!(action_words("DELETE"), "Delete");
        assert_eq!(action_words("REOPEN"), "Reopen");
        assert_eq!(action_words("ODD"), "ODD", "an unknown action is shown as stored");
        assert_eq!(action_tone("DELETE"), Tone::Red);
        assert_eq!(record_words("purchase"), "Purchase");
        assert_eq!(ACTIONS.len(), 7);
    }
}

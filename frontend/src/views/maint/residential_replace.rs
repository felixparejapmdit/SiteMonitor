//! Residential replacement requests (Phase 12B): from a person's request to a verified installation.
//! Each stage is its own line: Approved is not purchased, and PO confirmed is not installed. The server checks
//! every move (`check_replacement_move` is the same rule the buttons follow); imported requests read "Imported".

use chrono::{DateTime, Utc};
use dioxus::prelude::*;
use shared::residential::*;
use shared::residential_assets::*;
use shared::Permission;
use uuid::Uuid;

use super::residential::BASE;
use super::residential_assets::{day, from_local, local_now, moment, opt, qs, tone, Pager, PAGE};
use super::residential_work::{active_people, fail, looked, use_lookups, ResidentialNav};
use super::{MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::{use_app, AppState};
use crate::Route;

/// The stage as a pill. An imported request reads "Imported" first: its stage is derived from the export.
pub(super) fn stage_pill(stage: Option<ReplacementStage>, origin: &str) -> Element {
    let imported = origin == "import";
    let (label, t) = match stage {
        Some(s) => (s.label().to_string(), match s {
            ReplacementStage::Verified => "green",
            ReplacementStage::Rejected | ReplacementStage::Cancelled => "red",
            ReplacementStage::Installed | ReplacementStage::PoConfirmed => "amber",
            ReplacementStage::Submitted | ReplacementStage::Approved | ReplacementStage::Forwarded => "blue",
        }),
        None => ("Decision not recognised".to_string(), ""),
    };
    let text = if imported { format!("Imported, {label}") } else { label };
    rsx! { span { class: "pill {tone(t)}", "data-testid": "res-rep-stage", "data-stage": "{stage.map(|s| s.key()).unwrap_or(\"\")}", "{text}" } }
}

/// When the request entered its current stage (the API holds no cancellation time, so a cancelled one has none).
fn stage_since(r: &ReplacementRow) -> Option<DateTime<Utc>> {
    match r.stage? {
        ReplacementStage::Submitted => r.submitted_at,
        ReplacementStage::Approved | ReplacementStage::Rejected => r.responded_at,
        ReplacementStage::Forwarded => r.forwarded_at,
        ReplacementStage::PoConfirmed => r.po_confirmed_at,
        ReplacementStage::Installed => r.installed_at,
        ReplacementStage::Verified => r.verified_at,
        ReplacementStage::Cancelled => None,
    }
}

fn scope_words(r: &ReplacementRow) -> String {
    match (r.scope.as_deref(), r.part_name.as_deref()) {
        (Some("Part"), Some(p)) => format!("Part: {p}"),
        (Some("Part"), None) => "One part".into(),
        (Some("Whole"), _) => "Whole device".into(),
        _ => "Scope not recorded".into(),
    }
}

// ------------------------------------------------------------------ the list

#[component]
pub fn ReplacementsPage() -> Element {
    rsx! { MaintGate { residential: true, ListView {} } }
}

#[component]
fn ListView() -> Element {
    let lookups = use_lookups();
    let mut stage = use_signal(String::new);
    let mut zone = use_signal(String::new);
    let offset = use_signal(|| 0_i64);
    let data = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Paged<ReplacementRow>>(&format!("{BASE}/replacements{}", qs(&[("stage", stage()), ("zone", zone()), ("limit", PAGE.to_string()), ("offset", offset().to_string())]))).await.map_err(|e| e.message())
    });
    let l = looked(lookups);
    let now = Utc::now();
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the replacements", body: e.clone() } },
        Some(Ok(p)) if p.items.is_empty() => rsx! { EmptyState { icon: "refresh", title: "No replacement requests", body: "Nothing matches these filters. A request starts from a piece of equipment." } },
        Some(Ok(p)) => rsx! {
            p { class: "text-sm text-muted", "data-testid": "res-rep-count", "data-total": "{p.total}", "Showing {p.items.len()} of {p.total}" }
            ul { class: "card divide-y divide-line", "data-testid": "res-rep-list",
                for r in p.items.iter() {
                    {
                        let imported = r.origin == "import";
                        let open = r.stage.is_some_and(|s| !s.is_closed());
                        let days = stage_since(r).map(|t| format!("{} days in this stage", (now - t).num_days().max(0))).unwrap_or_else(|| "Time in stage not recorded".into());
                        rsx! {
                            li { key: "{r.id}", class: "px-4 py-3 text-sm flex flex-wrap items-baseline gap-x-3 gap-y-1", "data-testid": "res-rep-row", "data-id": "{r.id}", "data-origin": "{r.origin}",
                                if let Some(dev) = r.device_id {
                                    Link { to: Route::MaintResidentialEquipmentItem { id: dev }, class: "font-medium underline-offset-2 hover:underline", "data-testid": "res-rep-device", "{r.device_label.clone().unwrap_or_else(|| \"Unnamed equipment\".into())}" }
                                } else {
                                    span { class: "font-medium", "No equipment" }
                                }
                                span { class: "text-muted", "{scope_words(r)}" }
                                {stage_pill(r.stage, &r.origin)}
                                if imported {
                                    span { class: "text-muted", "Imported, read-only" }
                                } else if open {
                                    span { class: "text-muted tabular", "data-testid": "res-rep-days", "{days}" }
                                    span { class: "text-muted", "Next: {r.stage.map(|s| s.next_milestone()).unwrap_or_default()}" }
                                }
                                span { class: "text-muted", "{r.zone_id.map(|z| l.zone(Some(z))).unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                                span { class: "flex-1" }
                                Link { to: Route::MaintResidentialReplacement { id: r.id }, class: "btn-ghost text-sm", "data-testid": "res-rep-open", "Open" }
                            }
                        }
                    }
                }
            }
            Pager { offset, total: p.total }
        },
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-rep-page",
            ResidentialNav { current: "replacements" }
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Replacements" }
                p { class: "text-[15px] text-muted", "Approved is not purchased, and a confirmed purchase order is not installed: each stage is its own step. A request starts from a piece of equipment." }
            }
            div { class: "flex flex-wrap items-end gap-3 no-print",
                div {
                    label { class: "label", r#for: "res-rep-filter-stage", "Stage" }
                    select { id: "res-rep-filter-stage", class: "field", "data-testid": "res-rep-filter-stage", value: "{stage}", onchange: move |e| stage.set(e.value()),
                        option { value: "", "All stages" }
                        for s in ReplacementStage::ALL { option { key: "{s.key()}", value: "{s.key()}", "{s.label()}" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-rep-filter-zone", "Zone" }
                    select { id: "res-rep-filter-zone", class: "field", "data-testid": "res-rep-filter-zone", value: "{zone}", onchange: move |e| zone.set(e.value()),
                        option { value: "", "All zones" }
                        for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                    }
                }
            }
            {body}
        }
    }
}

// ------------------------------------------------------------------ one request

#[component]
pub fn ReplacementPage(id: Uuid) -> Element {
    rsx! { MaintGate { residential: true, DetailView { id } } }
}

/// One line of the stage list.
#[component]
fn StageLine(name: String, when: Option<DateTime<Utc>>, extra: Option<String>) -> Element {
    let shown = if when.is_some() { moment(when) } else { "Not yet".to_string() };
    rsx! {
        li { class: "flex flex-wrap items-baseline gap-x-3 py-1.5", "data-testid": "res-rep-stage-line", "data-done": "{when.is_some()}",
            span { class: "w-40 font-medium", "{name}" }
            span { class: if when.is_some() { "tabular" } else { "tabular text-muted" }, "{shown}" }
            if let Some(x) = extra { span { class: "text-muted", "{x}" } }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Approve,
    Reject,
    Po,
    Installed,
    Cancel,
    Followup,
}

#[component]
fn DetailView(id: Uuid) -> Element {
    let app = use_app();
    let mut data = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<ReplacementDetail>(&format!("{BASE}/replacements/{id}")).await.map_err(|e| fail(&e))
    }));
    let mut step = use_signal(|| None::<Step>);
    let mut busy = use_signal(|| false);
    let mut linking = use_signal(|| false);
    let mut error = use_signal(String::new);
    let me = app.user_id().unwrap_or_default();
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't open this request", body: e.clone() } },
        Some(Ok(d)) => {
            let r = &d.request;
            let native = r.origin == "native";
            let version = r.version;
            let (work, manage) = (app.can(Permission::WorkResidential), app.can(Permission::ManageResidential));
            // What this person may do next: the shared rule, and the permission each step needs.
            let installer = r.installed_by;
            let may = |to: ReplacementStage, needs: bool| native && needs && r.stage.is_some_and(|from| check_replacement_move(from, to, "x", me, installer).is_ok());
            let (approve, reject, forward, po, installed, verify, cancel) = (
                may(ReplacementStage::Approved, manage),
                may(ReplacementStage::Rejected, manage),
                may(ReplacementStage::Forwarded, work),
                may(ReplacementStage::PoConfirmed, work),
                may(ReplacementStage::Installed, work),
                may(ReplacementStage::Verified, manage),
                may(ReplacementStage::Cancelled, work),
            );
            let post = move |verb: &'static str, ok: &'static str| {
                spawn(async move {
                    busy.set(true);
                    error.set(String::new());
                    match api::post::<_, ReplacementRow>(&format!("{BASE}/replacements/{id}/{verb}"), &StepRequest { version }).await {
                        Ok(_) => {
                            app.success(ok);
                            data.restart();
                        }
                        Err(e) => {
                            let m = fail(&e);
                            error.set(m.clone());
                            app.error(m);
                        }
                    }
                    busy.set(false);
                });
            };
            let decision = if r.stage == Some(ReplacementStage::Rejected) { "Rejected" } else { "Approved" };
            let today = manila_today(Utc::now());
            let can_followup = native && work && r.stage != Some(ReplacementStage::Cancelled);
            rsx! {
                div { class: "flex flex-wrap items-center gap-3",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "data-testid": "res-rep-title", "Replacement of {r.device_label.clone().unwrap_or_else(|| \"unnamed equipment\".into())}" }
                    {stage_pill(r.stage, &r.origin)}
                }
                p { class: "text-sm text-muted", "data-testid": "res-rep-facts",
                    "{scope_words(r)} \u{b7} {r.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())} \u{b7} Submitted {moment(r.submitted_at)}"
                }
                if let Some(dev) = r.device_id { Link { to: Route::MaintResidentialEquipmentItem { id: dev }, class: "btn-ghost text-sm w-fit", "data-testid": "res-rep-device", "Open the equipment" } }
                if !native { p { class: "card px-4 py-2 text-sm", "data-testid": "res-rep-imported", "Imported history. Its stage comes from the export and can't be changed here." } }
                if !r.reason.trim().is_empty() { p { class: "card px-4 py-2 text-sm", "data-testid": "res-rep-reason", "Reason: {r.reason}" } }
                if !error().is_empty() { p { class: "card px-4 py-2 text-sm text-ink", role: "alert", "data-testid": "res-rep-error", "{error}" } }
                section { class: "card p-4", "data-testid": "res-rep-stages",
                    p { class: "font-semibold pb-1", "Stages" }
                    ul { class: "divide-y divide-line text-sm",
                        StageLine { name: "Submitted", when: r.submitted_at }
                        StageLine { name: decision, when: r.responded_at }
                        StageLine { name: "Forwarded", when: r.forwarded_at, extra: "Forwarded for purchase: this is not a purchase yet." }
                        StageLine { name: "PO confirmed", when: r.po_confirmed_at, extra: r.po_reference.clone().map(|p| format!("PO reference {p}. A confirmed order is not an installation.")) }
                        StageLine { name: "Installed", when: r.installed_at }
                        StageLine { name: "Verified", when: r.verified_at }
                    }
                    if r.stage == Some(ReplacementStage::Cancelled) { p { class: "text-sm pt-2", "data-testid": "res-rep-cancelled", "This request was cancelled." } }
                    if let Some(n) = r.new_equipment_id { p { class: "text-sm pt-2", "The new unit is on the register: " Link { to: Route::MaintResidentialEquipmentItem { id: n }, class: "underline", "data-testid": "res-rep-new-unit", "open it" } } }
                    if let Some(p) = r.purchase_ref.clone() { p { class: "text-sm pt-2", "Purchase reference {p}" } }
                    if work && r.stage != Some(ReplacementStage::Cancelled) && crate::views::financial::can_link(app) {
                        button { class: "btn-secondary text-sm mt-2 no-print", "data-testid": "res-rep-link", onclick: move |_| linking.set(true), "Link purchase" }
                    }
                }
                if linking() {
                    LinkPurchaseModal { id, current: r.purchase_id, on_close: move |changed: bool| { linking.set(false); if changed { data.restart(); } } }
                }
                if approve || reject || forward || po || installed || verify || cancel {
                    section { class: "card p-4 space-y-2 no-print", "data-testid": "res-rep-steps",
                        p { class: "font-semibold", "Next steps" }
                        div { class: "flex flex-wrap gap-2",
                            if approve { button { class: "btn-secondary", "data-testid": "res-rep-approve", disabled: busy(), onclick: move |_| step.set(Some(Step::Approve)), "Approve" } }
                            if reject { button { class: "btn-secondary", "data-testid": "res-rep-reject", disabled: busy(), onclick: move |_| step.set(Some(Step::Reject)), "Reject" } }
                            if forward { button { class: "btn-secondary", "data-testid": "res-rep-forward", disabled: busy(), onclick: move |_| post("forward", "Forwarded for purchase. Nothing is bought yet."), "Forward for purchase" } }
                            if po { button { class: "btn-secondary", "data-testid": "res-rep-po", disabled: busy(), onclick: move |_| step.set(Some(Step::Po)), "PO confirmed" } }
                            if installed { button { class: "btn-secondary", "data-testid": "res-rep-installed", disabled: busy(), onclick: move |_| step.set(Some(Step::Installed)), "Installed" } }
                            if verify { button { class: "btn-secondary", "data-testid": "res-rep-verify", disabled: busy(), onclick: move |_| post("verify", "Verified"), "Verify the installation" } }
                            if cancel { button { class: "btn-danger", "data-testid": "res-rep-cancel", disabled: busy(), onclick: move |_| step.set(Some(Step::Cancel)), "Cancel the request" } }
                        }
                    }
                }
                section { class: "card p-4 space-y-2", "data-testid": "res-rep-followups",
                    div { class: "flex items-center gap-2",
                        p { class: "font-semibold flex-1", "Follow-ups" }
                        if can_followup { button { class: "btn-secondary text-sm no-print", "data-testid": "res-followup-add", onclick: move |_| step.set(Some(Step::Followup)), Icon { name: "plus", size: 14 } "Add follow-up" } }
                    }
                    if d.followups.is_empty() { p { class: "text-sm text-muted", "No follow-ups yet." } }
                    ul { class: "divide-y divide-line text-sm",
                        for f in d.followups.iter() {
                            {
                                let (fid, fv) = (f.id, f.version);
                                let done = f.done_at.is_some();
                                let overdue = followup_overdue(f.due_date, done, today);
                                rsx! {
                                    li { key: "{f.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-followup", "data-done": "{done}", "data-overdue": "{overdue}",
                                        span { class: "font-medium", "{f.responsible_user_id.map(|u| app.user_name(u)).unwrap_or_else(|| \"Nobody named\".into())}" }
                                        span { class: "tabular text-muted", "Due {day(f.due_date)}" }
                                        if overdue { span { class: "pill bg-tag-red-bg text-tag-red-text", "data-testid": "res-followup-overdue", "Overdue" } }
                                        if done { span { class: "pill bg-tag-green-bg text-tag-green-text", "data-testid": "res-followup-done", "Done {moment(f.done_at)}" } }
                                        span { "{f.note}" }
                                        if work && !done && native {
                                            button { class: "btn-ghost text-sm no-print", "data-testid": "res-followup-mark", disabled: busy(), onclick: move |_| {
                                                spawn(async move {
                                                    busy.set(true);
                                                    match api::post::<_, FollowupRow>(&format!("{BASE}/followups/{fid}/done"), &StepRequest { version: fv }).await {
                                                        Ok(_) => { app.success("Marked done"); data.restart(); }
                                                        Err(e) => { let m = fail(&e); error.set(m.clone()); app.error(m); }
                                                    }
                                                    busy.set(false);
                                                });
                                            }, "Mark done" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(s) = step() {
                    StepModal { id, version, step: s, whole: r.scope.as_deref() == Some("Whole"), on_close: move |changed: bool| { step.set(None); if changed { data.restart(); } } }
                }
            }
        }
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-rep-detail",
            ResidentialNav { current: "replacements" }
            Link { to: Route::MaintResidentialReplacements {}, class: "btn-ghost text-sm no-print", "data-testid": "res-rep-back", Icon { name: "chevron-left", size: 14 } "All replacements" }
            {body}
        }
    }
}

// ------------------------------------------------------------------ the forms behind the steps

/// Link this request to a Financial purchase (Phase 17): pick a project, then one of its purchases. Links only; no figure changes.
#[component]
fn LinkPurchaseModal(id: Uuid, current: Option<Uuid>, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut project = use_signal(|| None::<Uuid>);
    let mut purchase = use_signal(|| None::<Uuid>);
    let mut busy = use_signal(|| false);
    let projects = use_resource(|| async { api::get::<shared::financial::ProjectList>("/financial/projects?status=all").await.map(|l| l.items).unwrap_or_default() });
    let purchases = use_resource(move || async move {
        match project() {
            Some(p) => api::get::<shared::financial::PurchaseBoard>(&format!("/financial/projects/{p}/purchases")).await.map(|b| b.purchases).unwrap_or_default(),
            None => Vec::new(),
        }
    });
    let send = move |target: Option<Uuid>, ok: &'static str| async move {
        busy.set(true);
        let body = serde_json::json!({ "purchase_id": target });
        match api::send_raw("PUT", &format!("{BASE}/replacements/{id}/purchase-link"), Some(&body)).await {
            Ok(_) => {
                app.success(ok);
                on_close.call(true);
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };
    rsx! {
        Modal { title: "Link a Financial purchase", on_close: move |_| on_close.call(false),
            div { class: "space-y-4",
                div {
                    label { class: "label", r#for: "res-rep-link-project", "Financial project" }
                    select { id: "res-rep-link-project", class: "field", "data-testid": "res-rep-link-project",
                        onchange: move |e| { project.set(Uuid::parse_str(&e.value()).ok()); purchase.set(None); },
                        option { value: "", selected: project().is_none(), "Choose a project\u{2026}" }
                        for p in projects.read().clone().unwrap_or_default() {
                            option { key: "{p.id}", value: "{p.id}", selected: project() == Some(p.id), "{p.name}" }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "res-rep-link-purchase", "Purchase" }
                    select { id: "res-rep-link-purchase", class: "field", "data-testid": "res-rep-link-purchase", disabled: project().is_none(),
                        onchange: move |e| purchase.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", selected: purchase().is_none(), "Choose a purchase\u{2026}" }
                        for r in purchases.read().clone().unwrap_or_default() {
                            option { key: "{r.id}", value: "{r.id}", selected: purchase() == Some(r.id),
                                "{r.item_name} \u{b7} {r.stage.map(crate::views::financial_purchases::stage_label).unwrap_or(\"No stage\")}" }
                        }
                    }
                    p { class: "hint", "Shown only to people who can see Financial records. It never changes a figure." }
                }
                div { class: "modal-actions",
                    if current.is_some() {
                        button { class: "btn-danger mr-auto", "data-testid": "res-rep-unlink", disabled: busy(), onclick: move |_| send(None, "Unlinked"), "Unlink" }
                    }
                    button { class: "btn-ghost", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-rep-link-save", disabled: busy() || purchase().is_none(), onclick: move |_| send(purchase(), "Purchase linked"), "Link" }
                }
            }
        }
    }
}

fn done(app: AppState, ok: &str, on_close: EventHandler<bool>) {
    app.success(ok.to_string());
    on_close.call(true);
}

#[component]
fn StepModal(id: Uuid, version: i32, step: Step, whole: bool, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let people = active_people(app);
    let mut notes = use_signal(String::new);
    let mut po_ref = use_signal(String::new);
    let mut when = use_signal(local_now);
    let mut add_unit = use_signal(|| false);
    let mut label = use_signal(String::new);
    let mut status = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut brand = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let mut quantity = use_signal(String::new);
    let mut eol = use_signal(String::new);
    let mut unit_notes = use_signal(String::new);
    let mut who = use_signal(String::new);
    let mut due = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let at = from_local(&when());
    let unit_ready = !add_unit() || (!label().trim().is_empty() && !status().trim().is_empty());
    let (title, ready) = match step {
        Step::Approve => ("Approve the request", true),
        Step::Reject => ("Reject the request", !notes().trim().is_empty()),
        Step::Po => ("Purchase order confirmed", !po_ref().trim().is_empty() && at.is_some()),
        Step::Installed => ("Record the installation", at.is_some() && unit_ready),
        Step::Cancel => ("Cancel the request", !notes().trim().is_empty()),
        Step::Followup => ("Add a follow-up", !notes().trim().is_empty()),
    };
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            let at = from_local(&when()).unwrap_or_else(Utc::now);
            let out: Result<(), crate::api::ApiFail> = match step {
                Step::Approve | Step::Reject => api::post::<_, ReplacementRow>(&format!("{BASE}/replacements/{id}/decide"), &ReplacementDecide { approve: step == Step::Approve, notes: notes(), version }).await.map(|_| ()),
                Step::Po => api::post::<_, ReplacementRow>(&format!("{BASE}/replacements/{id}/po"), &PoRequest { po_reference: po_ref().trim().to_string(), confirmed_at: at, version }).await.map(|_| ()),
                Step::Installed => {
                    let new_equipment = (add_unit() && whole).then(|| EquipmentSpec {
                        label: label().trim().to_string(),
                        category: opt(&category()),
                        brand: opt(&brand()),
                        serial_or_batch: opt(&serial()),
                        quantity: quantity().trim().parse().ok(),
                        status: status().trim().to_string(),
                        eol_date: eol().parse().ok(),
                        notes: unit_notes(),
                        ..Default::default()
                    });
                    api::post::<_, ReplacementRow>(&format!("{BASE}/replacements/{id}/installed"), &InstalledRequest { installed_at: at, new_equipment, version }).await.map(|_| ())
                }
                Step::Cancel => api::post::<_, ReplacementRow>(&format!("{BASE}/replacements/{id}/cancel"), &CancelRequest { reason: notes().trim().to_string(), version }).await.map(|_| ()),
                Step::Followup => api::post::<_, FollowupRow>(&format!("{BASE}/replacements/{id}/followups"), &FollowupNew { responsible_user_id: who().parse().ok(), due_date: due().parse().ok(), note: notes().trim().to_string() }).await.map(|_| ()),
            };
            match out {
                Ok(()) => done(
                    app,
                    match step {
                        Step::Approve => "Approved. Nothing is bought yet.",
                        Step::Reject => "Rejected",
                        Step::Po => "Purchase order recorded. Nothing is installed yet.",
                        Step::Installed => "Installation recorded. Someone else has to verify it.",
                        Step::Cancel => "Request cancelled",
                        Step::Followup => "Follow-up added",
                    },
                    on_close,
                ),
                Err(e) => {
                    let m = fail(&e);
                    error.set(m.clone());
                    app.error(m);
                }
            }
            busy.set(false);
        });
    };
    rsx! {
        Modal { title, wide: step == Step::Installed, on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-step-form",
                match step {
                    Step::Approve | Step::Reject | Step::Cancel | Step::Followup => rsx! {
                        div {
                            label { class: "label", r#for: "res-step-notes", if step == Step::Cancel { "Why is it cancelled" } else if step == Step::Followup { "What has to be followed up" } else { "Notes" } }
                            textarea { id: "res-step-notes", class: "field", rows: "3", "data-testid": "res-step-notes", placeholder: if step == Step::Approve { "Optional" } else { "Required" }, value: "{notes}", oninput: move |e| notes.set(e.value()) }
                            if step == Step::Approve { p { class: "hint", "Approving is not buying: it still has to be forwarded, ordered and installed." } }
                        }
                        if step == Step::Followup {
                            div {
                                label { class: "label", r#for: "res-followup-who", "Responsible person" }
                                select { id: "res-followup-who", class: "field", "data-testid": "res-followup-who", value: "{who}", onchange: move |e| who.set(e.value()),
                                    option { value: "", "Nobody named" }
                                    for (uid, name) in people.clone() { option { key: "{uid}", value: "{uid}", "{name}" } }
                                }
                            }
                            div {
                                label { class: "label", r#for: "res-followup-due", "Due date" }
                                input { id: "res-followup-due", r#type: "date", class: "field", "data-testid": "res-followup-due", value: "{due}", oninput: move |e| due.set(e.value()) }
                            }
                        }
                    },
                    Step::Po => rsx! {
                        div {
                            label { class: "label", r#for: "res-po-ref", "PO reference" }
                            input { id: "res-po-ref", class: "field", "data-testid": "res-po-ref", value: "{po_ref}", oninput: move |e| po_ref.set(e.value()) }
                        }
                        div {
                            label { class: "label", r#for: "res-po-when", "Confirmed on" }
                            input { id: "res-po-when", r#type: "datetime-local", class: "field", "data-testid": "res-po-when", value: "{when}", oninput: move |e| when.set(e.value()) }
                            p { class: "hint", "A confirmed order is not an installation." }
                        }
                    },
                    Step::Installed => rsx! {
                        div {
                            label { class: "label", r#for: "res-inst-when", "Installed on" }
                            input { id: "res-inst-when", r#type: "datetime-local", class: "field", "data-testid": "res-inst-when", value: "{when}", oninput: move |e| when.set(e.value()) }
                        }
                        if whole {
                            label { class: "flex items-center gap-2 text-sm",
                                input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "res-inst-add", checked: add_unit(), onchange: move |e| add_unit.set(e.checked()) }
                                "Add the new unit to the register"
                            }
                            if add_unit() {
                                fieldset { class: "grid grid-cols-1 sm:grid-cols-2 gap-3", "data-testid": "res-inst-unit",
                                    legend { class: "hint", "The new unit takes the old one's zone and room. The old record is retired and keeps its history." }
                                    div {
                                        label { class: "label", r#for: "res-inst-label", "Label" }
                                        input { id: "res-inst-label", class: "field", "data-testid": "res-inst-label", value: "{label}", oninput: move |e| label.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-status", "Status" }
                                        input { id: "res-inst-status", class: "field", "data-testid": "res-inst-status", value: "{status}", oninput: move |e| status.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-category", "Category" }
                                        input { id: "res-inst-category", class: "field", "data-testid": "res-inst-category", value: "{category}", oninput: move |e| category.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-brand", "Brand" }
                                        input { id: "res-inst-brand", class: "field", "data-testid": "res-inst-brand", value: "{brand}", oninput: move |e| brand.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-serial", "Serial or batch number" }
                                        input { id: "res-inst-serial", class: "field", "data-testid": "res-inst-serial", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-quantity", "Quantity" }
                                        input { id: "res-inst-quantity", r#type: "number", min: "1", class: "field tabular", "data-testid": "res-inst-quantity", value: "{quantity}", oninput: move |e| quantity.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-eol", "End of life" }
                                        input { id: "res-inst-eol", r#type: "date", class: "field", "data-testid": "res-inst-eol", value: "{eol}", oninput: move |e| eol.set(e.value()) }
                                    }
                                    div {
                                        label { class: "label", r#for: "res-inst-notes", "Notes" }
                                        input { id: "res-inst-notes", class: "field", "data-testid": "res-inst-notes", value: "{unit_notes}", oninput: move |e| unit_notes.set(e.value()) }
                                    }
                                }
                            }
                        } else {
                            p { class: "hint", "A part replacement adds no new equipment record." }
                        }
                    },
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-step-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Close" }
                    button { class: "btn-primary", "data-testid": "res-step-save", disabled: busy() || !ready, onclick: save, "Save" }
                }
            }
        }
    }
}

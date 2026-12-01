//! Phase 4: equipment care (pools, elevators, UPS, gensets, water
//! purification) and preventive maintenance plans. Readings are recorded as
//! written and flagged against limits a qualified operator approved; nothing
//! here controls equipment.

use chrono::{Duration, Local, NaiveDate};
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::{Permission, Worker};
use uuid::Uuid;

use super::{worker_name, zone_choices, MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner};
use crate::state::use_app;
use crate::views::workforce_ops::use_workers;

const TABS: [&str; 2] = ["Equipment", "Preventive plans"];

#[component]
pub fn EquipmentCarePage() -> Element {
    rsx! { MaintGate { EquipmentCareView {} } }
}

#[component]
fn EquipmentCareView() -> Element {
    let mut tab = use_signal(|| "Equipment");
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Equipment care" }
                p { class: "text-[15px] text-muted", "Service, certificates and readings for specialized equipment, and preventive plans. Readings are flagged against approved limits; nothing here controls equipment." }
            }
            div { class: "page-tabs no-scrollbar", role: "tablist", "aria-label": "Equipment care",
                for t in TABS {
                    button { key: "{t}", role: "tab", "aria-selected": tab() == t, "data-testid": "ec-tab-{t}",
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| tab.set(t), "{t}" }
                }
            }
            if tab() == "Equipment" { EquipmentTab {} } else { PlansTab {} }
        }
    }
}

fn soon(d: Option<NaiveDate>) -> &'static str {
    let today = Local::now().date_naive();
    match d {
        Some(d) if d < today => "text-danger font-semibold",
        Some(d) if d <= today + Duration::days(30) => "text-amber-600 font-semibold",
        _ => "",
    }
}

#[component]
fn EquipmentTab() -> Element {
    let mut reload = use_signal(|| 0u32);
    let mut open = use_signal(|| None::<Uuid>);
    let list = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<AssetCard>>("/maintenance/assets").await.ok()
    });
    rsx! {
        section { class: "card p-4",
            match list().flatten() {
                None => rsx! { Spinner {} },
                Some(rows) if rows.is_empty() => rsx! { EmptyState { icon: "truck", title: "No equipment", body: "Equipment is added under Shared services \u{b7} Equipment." } },
                Some(rows) => rsx! {
                    div { class: "overflow-x-auto",
                        table { class: "w-full text-sm", "data-testid": "ec-assets",
                            thead { tr { class: "text-left text-muted",
                                th { class: "py-2 pr-3", "Equipment" } th { class: "py-2 pr-3", "Kind" } th { class: "py-2 pr-3", "Zone" }
                                th { class: "py-2 pr-3", "Next service" } th { class: "py-2 pr-3", "Certificate" } th { class: "py-2 pr-3", "Last reading" } th { class: "py-2" }
                            } }
                            tbody { class: "divide-y divide-line",
                                for c in rows {
                                    tr { key: "{c.asset.id}", "data-testid": "ec-asset", "data-name": "{c.asset.name}",
                                        td { class: "py-2 pr-3 font-medium", "{c.asset.name}"
                                            if c.profile.as_ref().is_some_and(|p| p.out_of_service) { span { class: "pill text-xs text-danger ml-2", "data-testid": "ec-oos", "Out of service" } }
                                        }
                                        td { class: "py-2 pr-3", {c.profile.as_ref().map(|p| p.kind.label()).unwrap_or("\u{2014}")} }
                                        td { class: "py-2 pr-3", "{c.area_label}" }
                                        td { class: "py-2 pr-3 tabular {soon(c.profile.as_ref().and_then(|p| p.next_service_due))}", {c.profile.as_ref().and_then(|p| p.next_service_due).map(|d| d.to_string()).unwrap_or_default()} }
                                        td { class: "py-2 pr-3 tabular {soon(c.profile.as_ref().and_then(|p| p.certificate_expiry))}", {c.profile.as_ref().and_then(|p| p.certificate_expiry).map(|d| d.to_string()).unwrap_or_default()} }
                                        td { class: "py-2 pr-3",
                                            if let Some(r) = c.readings.first() {
                                                span { class: "tabular", {crate::util::day_time(r.taken_at)} }
                                                if !r.out_of_limit.is_empty() { span { class: "block text-xs text-danger", "Outside limits: {r.out_of_limit.join(\", \")}" } }
                                            }
                                        }
                                        td { class: "py-2 text-right", button { class: "btn-ghost text-sm", "data-testid": "ec-open", onclick: { let id = c.asset.id; move |_| open.set(Some(id)) }, "Open" } }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        if let Some(id) = open() {
            AssetModal { id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

#[component]
fn AssetModal(id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let mut epoch = use_signal(|| 0u32);
    let data = use_resource(move || async move {
        let _ = (EPOCH(), epoch());
        api::get::<AssetCard>(&format!("/maintenance/assets/{id}")).await.ok()
    });
    let Some(c) = data().flatten() else {
        return rsx! { Modal { title: "Equipment", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let name = c.asset.name.clone();
    rsx! {
        Modal { title: "{name}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-5 text-sm", "data-testid": "ec-card",
                p { class: "text-muted", "{c.area_label}"
                    if let Some(p) = c.profile.as_ref().filter(|p| p.out_of_service) { span { class: "text-danger font-semibold", " \u{b7} Out of service: {p.out_of_service_reason}" } }
                }
                ProfileForm { card: c.clone(), on_saved: move |_| epoch += 1 }
                if c.profile.is_some() {
                    LimitsSection { card: c.clone(), on_saved: move |_| epoch += 1 }
                    if app.can(Permission::RecordReadings) {
                        ReadingForm { card: c.clone(), on_saved: move |_| epoch += 1 }
                        ServiceForm { card: c.clone(), on_saved: move |_| epoch += 1 }
                    }
                }
                div { class: "border-t border-line pt-3 space-y-1",
                    p { class: "eyebrow", "Readings" }
                    if c.readings.is_empty() { p { class: "text-muted", "None recorded." } }
                    ul { "data-testid": "ec-readings",
                        for r in c.readings.iter() {
                            li { key: "{r.id}", class: if r.out_of_limit.is_empty() { "" } else { "text-danger" },
                                {crate::util::day_time(r.taken_at)} " \u{b7} {r.operator_name} \u{b7} "
                                {r.values.as_object().map(|m| m.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ")).unwrap_or_default()}
                                if !r.out_of_limit.is_empty() { " \u{b7} outside limits: {r.out_of_limit.join(\", \")} (retest and follow up)" }
                                if r.retest_of.is_some() { " \u{b7} retest" }
                            }
                        }
                    }
                    p { class: "eyebrow pt-2", "Service history" }
                    if c.services.is_empty() { p { class: "text-muted", "None recorded." } }
                    ul { "data-testid": "ec-services",
                        for s in c.services.iter() {
                            li { key: "{s.id}", "{s.on_date} \u{b7} {s.kind.label()} \u{b7} {s.description}"
                                if !s.provider.is_empty() { " \u{b7} {s.provider}" }
                                if !s.authorized_by_name.is_empty() { " \u{b7} authorized by {s.authorized_by_name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ProfileForm(card: AssetCard, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let id = card.asset.id;
    let base = card.profile.clone();
    let mut kind = use_signal(|| base.as_ref().map(|p| p.kind).unwrap_or(AssetKind::Other));
    let mut indoor = use_signal(|| base.as_ref().is_some_and(|p| p.indoor));
    let mut model = use_signal(|| base.as_ref().map(|p| p.model.clone()).unwrap_or_default());
    let mut contractor = use_signal(|| base.as_ref().map(|p| p.contractor.clone()).unwrap_or_default());
    let mut next = use_signal(|| base.as_ref().and_then(|p| p.next_service_due).map(|d| d.to_string()).unwrap_or_default());
    let version = base.as_ref().map(|p| p.version).unwrap_or(0);
    let can = app.can(Permission::ManagePlans);
    // Certificates change through certificate records; the profile form keeps them.
    let cert_no = base.as_ref().map(|p| p.certificate_no.clone()).unwrap_or_default();
    let cert_exp = base.as_ref().and_then(|p| p.certificate_expiry);
    let save = move |_| {
        let cert_no = cert_no.clone();
        async move {
        let body = serde_json::json!({
            "asset_id": id, "kind": kind(), "indoor": indoor(), "model": model(), "contractor": contractor(),
            "next_service_due": NaiveDate::parse_from_str(&next(), "%Y-%m-%d").ok(), "version": version,
            "certificate_no": cert_no, "certificate_expiry": cert_exp,
        });
        match api::put::<_, AssetCard>(&format!("/maintenance/assets/{id}/profile"), &body).await {
            Ok(_) => {
                app.success("Profile saved");
                on_saved.call(());
            }
            Err(e) => app.error(e.message()),
        }
        }
    };
    rsx! {
        div { class: "grid sm:grid-cols-4 gap-2 items-end", "data-testid": "ec-profile",
            div {
                label { class: "label", r#for: "ec-kind", "Kind" }
                select { id: "ec-kind", class: "field", "data-testid": "ec-kind", disabled: !can,
                    onchange: move |e| if let Some(k) = AssetKind::ALL.into_iter().find(|k| format!("{k:?}") == e.value()) { kind.set(k) },
                    for k in AssetKind::ALL { option { key: "{k:?}", value: "{k:?}", selected: kind() == k, "{k.label()}" } }
                }
            }
            if kind() == AssetKind::Pool {
                label { class: "flex items-center gap-2",
                    input { r#type: "checkbox", disabled: !can, checked: indoor(), onchange: move |e| indoor.set(e.checked()) }
                    "Indoor pool"
                }
            }
            div {
                label { class: "label", r#for: "ec-model", "Model" }
                input { id: "ec-model", class: "field", disabled: !can, value: "{model}", oninput: move |e| model.set(e.value()) }
            }
            div {
                label { class: "label", r#for: "ec-contractor", "Service contractor" }
                input { id: "ec-contractor", class: "field", disabled: !can, value: "{contractor}", oninput: move |e| contractor.set(e.value()) }
            }
            div {
                label { class: "label", r#for: "ec-next", "Next service due" }
                input { id: "ec-next", r#type: "date", class: "field", disabled: !can, value: "{next}", oninput: move |e| next.set(e.value()) }
            }
            if can {
                button { class: "btn-secondary", "data-testid": "ec-profile-save", onclick: save, if card.profile.is_some() { "Save profile" } else { "Set up maintenance profile" } }
            }
        }
    }
}

#[component]
fn LimitsSection(card: AssetCard, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let id = card.asset.id;
    let start: Vec<(String, String, String, String)> = if card.limits.is_empty() {
        let p = card.profile.as_ref();
        p.map(|p| p.kind.suggested_parameters(p.indoor).into_iter().map(|(n, u)| (n.to_string(), u.to_string(), String::new(), String::new())).collect()).unwrap_or_default()
    } else {
        card.limits.iter().map(|l| (l.parameter.clone(), l.unit.clone(), l.min.map(|v| v.to_string()).unwrap_or_default(), l.max.map(|v| v.to_string()).unwrap_or_default())).collect()
    };
    let mut rows = use_signal(move || start);
    let mut approver = use_signal(String::new);
    let mut editing = use_signal(|| false);
    let save = move |_| async move {
        let limits: Vec<serde_json::Value> = rows()
            .into_iter()
            .map(|(p, u, lo, hi)| serde_json::json!({ "parameter": p, "unit": u, "min": lo.trim().parse::<f64>().ok(), "max": hi.trim().parse::<f64>().ok() }))
            .collect();
        match api::post::<_, AssetCard>(&format!("/maintenance/assets/{id}/limits"), &serde_json::json!({ "approved_by_name": approver(), "limits": limits })).await {
            Ok(_) => {
                app.success("New limits recorded");
                editing.set(false);
                on_saved.call(());
            }
            Err(e) => app.error(e.message()),
        }
    };
    let version = card.limits.first().map(|l| l.version);
    rsx! {
        div { class: "border-t border-line pt-3 space-y-2", "data-testid": "ec-limits",
            div { class: "flex items-center gap-2",
                p { class: "eyebrow flex-1", "Approved limits" if let Some(v) = version { " (version {v})" } }
                if app.can(Permission::ManagePlans) && !editing() {
                    button { class: "btn-ghost text-sm", "data-testid": "ec-limits-edit", onclick: move |_| editing.set(true), "New limits" }
                }
            }
            if card.limits.is_empty() && !editing() { p { class: "text-muted", "No limits approved yet; readings are recorded without flags." } }
            if !editing() {
                ul {
                    for l in card.limits.iter() {
                        li { key: "{l.id}", "{l.parameter}: "
                            {match (l.min, l.max) { (Some(a), Some(b)) => format!("{a}\u{2013}{b}"), (Some(a), None) => format!("at least {a}"), (None, Some(b)) => format!("at most {b}"), _ => String::new() }}
                            " {l.unit} \u{b7} approved by {l.approved_by_name}"
                        }
                    }
                }
            } else {
                p { class: "text-muted", "Enter the values the qualified operator approved. They apply to readings from now on." }
                for (i, (p, u, lo, hi)) in rows().into_iter().enumerate() {
                    div { key: "{i}", class: "grid grid-cols-4 gap-2", "data-testid": "ec-limit-row",
                        input { class: "field", placeholder: "Parameter", value: "{p}", oninput: move |e| rows.write()[i].0 = e.value() }
                        input { class: "field", placeholder: "Unit", value: "{u}", oninput: move |e| rows.write()[i].1 = e.value() }
                        input { class: "field", "data-testid": "ec-limit-min", placeholder: "Min", inputmode: "decimal", value: "{lo}", oninput: move |e| rows.write()[i].2 = e.value() }
                        input { class: "field", "data-testid": "ec-limit-max", placeholder: "Max", inputmode: "decimal", value: "{hi}", oninput: move |e| rows.write()[i].3 = e.value() }
                    }
                }
                div { class: "flex flex-wrap gap-2 items-end",
                    button { class: "btn-ghost text-sm", onclick: move |_| rows.write().push(Default::default()), "Add parameter" }
                    input { class: "field flex-1 min-w-[12rem]", "data-testid": "ec-approver", placeholder: "Approved by (qualified operator)", value: "{approver}", oninput: move |e| approver.set(e.value()) }
                    button { class: "btn-primary", "data-testid": "ec-limits-save", onclick: save, "Record limits" }
                }
            }
        }
    }
}

#[component]
fn ReadingForm(card: AssetCard, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let id = card.asset.id;
    let params: Vec<String> = if card.limits.is_empty() {
        card.profile.as_ref().map(|p| p.kind.suggested_parameters(p.indoor).into_iter().map(|(n, _)| n.to_string()).collect()).unwrap_or_default()
    } else {
        card.limits.iter().map(|l| l.parameter.clone()).collect()
    };
    let mut values = use_signal(|| vec![String::new(); params.len()]);
    let mut taken = use_signal(|| crate::util::to_input(chrono::Utc::now()));
    let mut operator = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let mut notes = use_signal(String::new);
    let mut chemicals = use_signal(String::new);
    let names = params.clone();
    let save = move |_| {
        let names = names.clone();
        async move {
            let mut map = serde_json::Map::new();
            for (n, v) in names.iter().zip(values()) {
                if let Ok(x) = v.trim().parse::<f64>() {
                    map.insert(n.clone(), x.into());
                }
            }
            let body = serde_json::json!({
                "taken_at": crate::util::from_input(&taken()), "operator_name": operator(), "form_serial": serial(),
                "values": map, "observations": notes(), "chemical_additions": chemicals()
            });
            match api::post::<_, Reading>(&format!("/maintenance/assets/{id}/readings"), &body).await {
                Ok(r) => {
                    if r.out_of_limit.is_empty() { app.success("Reading recorded") } else { app.error(format!("Recorded. Outside approved limits: {}. Retest and follow up.", r.out_of_limit.join(", "))) }
                    values.set(vec![String::new(); names.len()]);
                    on_saved.call(());
                }
                Err(e) => app.error(e.message()),
            }
        }
    };
    let code = card.profile.as_ref().map(|p| p.kind.form_code()).unwrap_or("SM-F10");
    rsx! {
        div { class: "border-t border-line pt-3 space-y-2", "data-testid": "ec-reading-form",
            p { class: "eyebrow", "Record a reading ({code})" }
            div { class: "grid sm:grid-cols-3 gap-2",
                input { class: "field", r#type: "datetime-local", "data-testid": "rd-taken", value: "{taken}", oninput: move |e| taken.set(e.value()) }
                input { class: "field", "data-testid": "rd-operator", placeholder: "Operator (as written)", value: "{operator}", oninput: move |e| operator.set(e.value()) }
                input { class: "field", placeholder: "Form serial (if any)", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                for (i, p) in params.iter().enumerate() {
                    input { key: "{p}", class: "field", "data-testid": "rd-value", "data-param": "{p}", inputmode: "decimal", placeholder: "{p}", value: "{values()[i]}",
                        oninput: move |e| values.write()[i] = e.value() }
                }
                input { class: "field sm:col-span-2", placeholder: "Observations", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                if card.profile.as_ref().is_some_and(|p| p.kind == AssetKind::Pool) {
                    input { class: "field", placeholder: "Chemicals added", value: "{chemicals}", oninput: move |e| chemicals.set(e.value()) }
                }
            }
            div { class: "flex justify-end", button { class: "btn-secondary", "data-testid": "rd-save", onclick: save, "Record reading" } }
        }
    }
}

#[component]
fn ServiceForm(card: AssetCard, on_saved: EventHandler<()>) -> Element {
    let app = use_app();
    let id = card.asset.id;
    let mut kind = use_signal(|| ServiceKind::Service);
    let mut on = use_signal(|| Local::now().date_naive().to_string());
    let mut provider = use_signal(String::new);
    let mut what = use_signal(String::new);
    let mut authorized = use_signal(String::new);
    let mut cert_no = use_signal(String::new);
    let mut cert_exp = use_signal(String::new);
    let mut next = use_signal(String::new);
    let date = |s: String| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok();
    let save = move |_| async move {
        let body = serde_json::json!({
            "id": Uuid::nil(), "asset_id": id, "kind": kind(), "on_date": on(), "provider": provider(), "description": what(),
            "authorized_by_name": authorized(), "certificate_no": cert_no(), "certificate_expiry": date(cert_exp()), "next_service_due": date(next())
        });
        match api::post::<_, AssetCard>(&format!("/maintenance/assets/{id}/services"), &body).await {
            Ok(_) => {
                app.success("Recorded");
                what.set(String::new());
                on_saved.call(());
            }
            Err(e) => app.error(e.message()),
        }
    };
    rsx! {
        div { class: "border-t border-line pt-3 space-y-2", "data-testid": "ec-service-form",
            p { class: "eyebrow", "Service, breakdown or certificate" }
            div { class: "grid sm:grid-cols-3 gap-2",
                select { class: "field", "data-testid": "sv-kind", onchange: move |e| if let Some(k) = ServiceKind::ALL.into_iter().find(|k| format!("{k:?}") == e.value()) { kind.set(k) },
                    for k in ServiceKind::ALL { option { key: "{k:?}", value: "{k:?}", selected: kind() == k, "{k.label()}" } }
                }
                input { class: "field", r#type: "date", value: "{on}", oninput: move |e| on.set(e.value()) }
                input { class: "field", placeholder: "Provider / technician", value: "{provider}", oninput: move |e| provider.set(e.value()) }
                input { class: "field sm:col-span-3", "data-testid": "sv-what", placeholder: "What was done or found", value: "{what}", oninput: move |e| what.set(e.value()) }
                if kind() == ServiceKind::ReturnToService {
                    input { class: "field sm:col-span-2", "data-testid": "sv-authorized", placeholder: "Authorized by (name)", value: "{authorized}", oninput: move |e| authorized.set(e.value()) }
                }
                if kind() == ServiceKind::Certificate {
                    input { class: "field", placeholder: "Certificate number", value: "{cert_no}", oninput: move |e| cert_no.set(e.value()) }
                    input { class: "field", r#type: "date", "aria-label": "Certificate expiry", value: "{cert_exp}", oninput: move |e| cert_exp.set(e.value()) }
                }
                input { class: "field", r#type: "date", "aria-label": "Next service due", value: "{next}", oninput: move |e| next.set(e.value()) }
            }
            div { class: "flex justify-end", button { class: "btn-secondary", "data-testid": "sv-save", onclick: save, "Record" } }
        }
    }
}

// ------------------------------------------------------------------ preventive plans

#[component]
fn PlansTab() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let plans = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<PmPlan>>("/maintenance/pm/plans").await.unwrap_or_default()
    });
    let occurrences = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<PmOccurrence>>("/maintenance/pm/occurrences").await.unwrap_or_default()
    });
    let zones = zone_choices(app);
    let can_plan = app.can(Permission::ManagePlans);
    let can_record = app.can(Permission::RecordReadings);
    let mut title = use_signal(String::new);
    let mut area = use_signal(|| None::<Uuid>);
    let mut every = use_signal(|| "30".to_string());
    let mut window = use_signal(|| "3".to_string());
    let mut disruptive = use_signal(|| false);
    let mut starts = use_signal(|| Local::now().date_naive().to_string());
    let mut done_by = use_signal(|| None::<Uuid>);
    let mut defer_reason = use_signal(String::new);
    let add = move |_| async move {
        let body = serde_json::json!({
            "id": Uuid::nil(), "title": title(), "area_id": area(), "every_days": every().trim().parse::<i32>().unwrap_or(0),
            "window_days": window().trim().parse::<i32>().unwrap_or(0), "disruptive": disruptive(), "starts_on": starts()
        });
        if area().is_none() {
            app.error("Pick the zone or sub-zone.");
            return;
        }
        match api::post::<_, PmPlan>("/maintenance/pm/plans", &body).await {
            Ok(_) => {
                app.success("Plan added");
                title.set(String::new());
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let generate = move |_| async move {
        match api::post::<_, serde_json::Value>("/maintenance/pm/generate", &serde_json::json!({})).await {
            Ok(v) => {
                app.success(format!("{} task(s) generated; {} fall on a Quiet Day", v["created"], v["quiet_day_conflicts"]));
                reload += 1;
            }
            Err(e) => app.error(e.message()),
        }
    };
    let plan_list = plans().unwrap_or_default();
    let title_of = |id: Uuid| plan_list.iter().find(|p| p.id == id).map(|p| p.title.clone()).unwrap_or_default();
    rsx! {
        if can_plan {
            section { class: "card p-4 space-y-3", "data-testid": "pm-form",
                p { class: "font-semibold", "Add a preventive plan" }
                div { class: "grid sm:grid-cols-3 gap-3",
                    input { class: "field sm:col-span-3", "data-testid": "pm-title", placeholder: "What (e.g. Genset monthly test run)", value: "{title}", oninput: move |e| title.set(e.value()) }
                    select { class: "field", "data-testid": "pm-area", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Zone or sub-zone\u{2026}" }
                        for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                    }
                    input { class: "field", "data-testid": "pm-every", inputmode: "numeric", "aria-label": "Every (days)", value: "{every}", oninput: move |e| every.set(e.value()) }
                    input { class: "field", inputmode: "numeric", "aria-label": "Window (days)", value: "{window}", oninput: move |e| window.set(e.value()) }
                    input { class: "field", r#type: "date", "aria-label": "Starts on", value: "{starts}", oninput: move |e| starts.set(e.value()) }
                    label { class: "flex items-center gap-2 text-sm",
                        input { r#type: "checkbox", checked: disruptive(), onchange: move |e| disruptive.set(e.checked()) }
                        "Disruptive (noise, shutdown): avoid Quiet Days"
                    }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "pm-generate", onclick: generate, "Generate next 30 days" }
                    button { class: "btn-primary", "data-testid": "pm-save", onclick: add, "Add plan" }
                }
            }
        }
        section { class: "card p-4 space-y-3",
            p { class: "font-semibold", "Tasks" }
            if can_record {
                div { class: "flex flex-wrap gap-2",
                    select { class: "field", "data-testid": "pm-done-by", onchange: move |e| done_by.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Done by\u{2026}" }
                        for w in people.iter().filter(|w| !w.archived) { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                    }
                    input { class: "field flex-1 min-w-[12rem]", placeholder: "Reason to defer", value: "{defer_reason}", oninput: move |e| defer_reason.set(e.value()) }
                }
            }
            match occurrences() {
                None => rsx! { Spinner {} },
                Some(list) if list.is_empty() => rsx! { EmptyState { icon: "calendar", title: "No tasks", body: "Add a plan, then generate its tasks." } },
                Some(list) => rsx! {
                    div { class: "overflow-x-auto",
                        table { class: "w-full text-sm", "data-testid": "pm-tasks",
                            thead { tr { class: "text-left text-muted",
                                th { class: "py-2 pr-3", "Due" } th { class: "py-2 pr-3", "Plan" } th { class: "py-2 pr-3", "Status" } th { class: "py-2" }
                            } }
                            tbody { class: "divide-y divide-line",
                                for o in list {
                                    tr { key: "{o.id}", "data-testid": "pm-task", "data-status": "{o.status:?}",
                                        td { class: "py-2 pr-3 tabular", "{o.due_on}" span { class: "block text-xs text-muted", "by {o.window_end}" } }
                                        td { class: "py-2 pr-3", {title_of(o.plan_id)}
                                            if o.quiet_day_conflict { span { class: "block text-xs text-danger", "data-testid": "pm-quiet", "Falls on a Quiet Day: pick another date" } }
                                        }
                                        td { class: "py-2 pr-3", "{o.status:?}"
                                            if let Some(at) = o.done_at { span { class: "block text-xs text-muted", {crate::util::day_time(at)} " \u{b7} " {worker_name(&people, o.done_by_worker_id)} } }
                                            if !o.notes.is_empty() { span { class: "block text-xs text-muted", "{o.notes}" } }
                                        }
                                        td { class: "py-2 text-right space-x-1",
                                            if can_record && matches!(o.status, PmStatus::Due | PmStatus::Missed | PmStatus::Deferred) {
                                                button { class: "btn-ghost text-sm", "data-testid": "pm-done", onclick: { let id = o.id; move |_| async move {
                                                    match api::post::<_, PmOccurrence>(&format!("/maintenance/pm/occurrences/{id}/done"), &serde_json::json!({ "done_by_worker_id": done_by() })).await {
                                                        Ok(_) => { app.success("Recorded as done"); reload += 1; }
                                                        Err(e) => app.error(e.message()),
                                                    }
                                                } }, "Done" }
                                            }
                                            if can_plan && o.status == PmStatus::Due {
                                                button { class: "btn-ghost text-sm", "data-testid": "pm-defer", onclick: { let id = o.id; move |_| async move {
                                                    match api::post::<_, PmOccurrence>(&format!("/maintenance/pm/occurrences/{id}/defer"), &serde_json::json!({ "reason": defer_reason() })).await {
                                                        Ok(_) => { app.success("Deferred"); reload += 1; }
                                                        Err(e) => app.error(e.message()),
                                                    }
                                                } }, "Defer" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

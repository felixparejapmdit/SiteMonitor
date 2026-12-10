//! Phase 4: equipment care (pools, elevators, UPS, gensets, water
//! purification) and preventive maintenance plans. Readings are recorded as
//! written and flagged against limits a qualified operator approved; nothing
//! here controls equipment.

use std::collections::HashMap;

use chrono::{Duration, Local, NaiveDate};
use dioxus::prelude::*;
use shared::maintenance::*;
use shared::{Asset, AssetHealth, Permission, Worker};
use uuid::Uuid;

use super::{esc, print_foot, print_head, worker_name, zone_choices, MaintGate, PrintPreview, EPOCH, PRINT_CSS};
use crate::api;
use crate::components::ui::{EmptyState, Modal, Spinner, current_tab, PAGE_TABS};
use crate::state::{use_app, AppState};
use crate::views::personnel::{ShowMore, ROWS_AT_ONCE};
use crate::views::workforce_ops::use_workers;

/// Page key of the tab bar (`ui::PAGE_TABS`), shared with the sidebar.
pub const PAGE: &str = "maint-equipment-care";
pub const TABS: [&str; 2] = ["Equipment", "Preventive plans"];
const CHECK_RESULTS: [&str; 3] = ["OK", "Not OK", "N/A"];

#[component]
pub fn EquipmentCarePage() -> Element {
    rsx! { MaintGate { EquipmentCareView {} } }
}

#[component]
fn EquipmentCareView() -> Element {
    let tab = move || current_tab(PAGE, &TABS);
    rsx! {
        div { class: "space-y-5 rise-in",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Equipment care" }
                p { class: "text-[15px] text-muted", "Service, certificates and readings for specialized equipment, and preventive plans. Readings are flagged against approved limits; nothing here controls equipment. General monitors check visually only: no opening panels, entering shafts or rescuing passengers." }
            }
            div { class: "page-tabs no-scrollbar", role: "tablist", "aria-label": "Equipment care",
                for t in TABS {
                    button { key: "{t}", role: "tab", "aria-selected": tab() == t, "data-testid": "ec-tab-{t}",
                        class: if tab() == t { "page-tab active" } else { "page-tab" }, onclick: move |_| { PAGE_TABS.write().insert(PAGE, t); }, "{t}" }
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
        Some(d) if d <= today + Duration::days(30) => "warn-ink font-semibold",
        _ => "",
    }
}

fn value_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[component]
fn EquipmentTab() -> Element {
    let mut reload = use_signal(|| 0u32);
    let mut open = use_signal(|| super::take_open("equipment"));
    // Rows drawn at once (S5 keeps about 900 machines).
    let limit = use_signal(|| ROWS_AT_ONCE);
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
                                for c in rows.iter().take(limit()) {
                                    tr { key: "{c.asset.id}", "data-testid": "ec-asset", "data-name": "{c.asset.name}",
                                        td { class: "py-2 pr-3 font-medium", "{c.asset.name}"
                                            if c.profile.as_ref().is_some_and(|p| p.out_of_service) { span { class: "pill text-xs text-danger ml-2", "data-testid": "ec-oos", "Out of service" } }
                                            if c.asset.health != AssetHealth::Operational { span { class: "pill text-xs ml-2 {c.asset.health.tone().pill_class()}", "data-testid": "ec-health", "{c.asset.health.label()}" } }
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
                    ShowMore { total: rows.len(), limit, testid: "ec-show-more" }
                },
            }
        }
        if let Some(id) = open() {
            AssetModal { id, on_close: move |_| { open.set(None); reload += 1; } }
        }
    }
}

/// The log sheet's status: Equipment Care's out-of-service record, else the
/// registry's own health, which a breakdown report on Equipment sets (read, not copied).
fn print_status(p: &AssetProfile, a: &Asset) -> String {
    let note = esc(a.active_issue_report.as_deref().unwrap_or_default());
    match a.health {
        _ if p.out_of_service => format!("OUT OF SERVICE: {}", esc(&p.out_of_service_reason)),
        AssetHealth::BrokenDown => format!("BROKEN DOWN: {note}"),
        AssetHealth::NeedsMaintenance => format!("In service, needs service: {note}"),
        AssetHealth::Operational => "In service".into(),
    }
}

/// SM-F08 (pool), SM-F09 (elevator) or SM-F10 (utility) log sheet: the
/// approved limits in force, then rows for readings written by hand.
fn log_html(app: AppState, c: &AssetCard) -> String {
    let Some(p) = &c.profile else { return String::new() };
    let params: Vec<(String, String)> = if c.limits.is_empty() {
        p.kind.suggested_parameters(p.indoor).into_iter().map(|(n, u)| (n.to_string(), u.to_string())).collect()
    } else {
        c.limits.iter().map(|l| (l.parameter.clone(), l.unit.clone())).collect()
    };
    let mut checks = p.kind.suggested_checks(p.indoor);
    // Same entries as the reading form: a check named like a numeric parameter is the number's column.
    checks.retain(|c| !params.iter().any(|(n, _)| n == c));
    let limits: String = if c.limits.is_empty() {
        "<tr><td colspan=3>No limits approved yet. Record values as measured.</td></tr>".into()
    } else {
        c.limits
            .iter()
            .map(|l| {
                let range = match (l.min, l.max) {
                    (Some(a), Some(b)) => format!("{a} to {b}"),
                    (Some(a), None) => format!("at least {a}"),
                    (None, Some(b)) => format!("at most {b}"),
                    _ => String::new(),
                };
                format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", esc(&l.parameter), esc(&range), esc(&l.unit))
            })
            .collect()
    };
    let head_cells: String = params.iter().map(|(n, u)| format!("<th>{}{}</th>", esc(n), if u.is_empty() { String::new() } else { format!(" ({})", esc(u)) })).collect::<String>()
        + &checks.iter().map(|c| format!("<th>{}</th>", esc(c))).collect::<String>();
    let blank: String = (0..params.len() + checks.len()).map(|_| "<td></td>").collect();
    let rows: String = (0..10).map(|_| format!("<tr><td>&nbsp;</td>{blank}<td></td><td></td><td></td></tr>")).collect();
    let code = p.kind.form_code();
    let title = match p.kind {
        AssetKind::Pool => if p.indoor { "Pool Log (indoor)" } else { "Pool Log (outdoor)" },
        AssetKind::Elevator => "Elevator Log",
        _ => "Utility Log",
    };
    let extra = match p.kind {
        AssetKind::Pool => "<th>Chemicals added</th><th>Retest of</th><th>Operator / lagda</th>",
        AssetKind::Elevator => "<th>Abnormal signs</th><th>Provider / service</th><th>Monitor / lagda</th>",
        _ => "<th>Alarms / actions</th><th>Qualified operator</th><th>Lagda</th>",
    };
    let version = c.limits.first().map(|l| format!("v{} approved by {}", l.version, esc(&l.approved_by_name))).unwrap_or_else(|| "none".into());
    let status = print_status(p, &c.asset);
    let serial = format!("{code} {}", c.asset.name);
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>{code}</title><style>@page {{ size: A4 landscape; margin: 10mm; }} {PRINT_CSS}</style></head><body><div class=page>{head}\
         <table class=meta><tr><td class=k>Equipment</td><td>{name}</td><td class=k>Zone</td><td>{area}</td></tr>\
         <tr><td class=k>Model / serial</td><td>{model} {serial_no}</td><td class=k>Status</td><td>{status}</td></tr>\
         <tr><td class=k>Approved limits</td><td colspan=3>{version}</td></tr></table>\
         <table><tr><th>Parameter</th><th>Approved range</th><th>Unit</th></tr>{limits}</table>\
         <p class=note>Isulat ang aktuwal na sukat at oras. Kapag lumabas sa limit: i-report, ayusin ayon sa approved procedure, at mag-retest. Visual checks lang ang general monitors: huwag buksan ang panels, pumasok sa shaft o mag-rescue ng pasahero.</p>\
         <table><tr><th>Petsa / oras</th>{head_cells}{extra}</tr>{rows}</table>\
         <table class=sig><tr><td>Restriction / release approved by (pangalan / lagda)</td><td>Reviewed by (lagda / oras)</td></tr></table>{foot}</div></body></html>",
        head = print_head(code, "1", title, &c.asset.name),
        foot = print_foot(app, &serial, 1, 1),
        name = esc(&c.asset.name),
        area = esc(&c.area_label),
        model = esc(&p.model),
        serial_no = esc(&p.serial_no),
    )
}

#[component]
fn AssetModal(id: Uuid, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let mut epoch = use_signal(|| 0u32);
    let mut preview = use_signal(|| None::<String>);
    let data = use_resource(move || async move {
        let _ = (EPOCH(), epoch());
        api::get::<AssetCard>(&format!("/maintenance/assets/{id}")).await.ok()
    });
    let Some(c) = data().flatten() else {
        return rsx! { Modal { title: "Equipment", wide: true, on_close: move |_| on_close.call(()), Spinner {} } };
    };
    let name = c.asset.name.clone();
    // Each form is rebuilt when its record changes, so it never resends stale values.
    let profile_key = c.profile.as_ref().map(|p| p.version).unwrap_or(-1);
    let limits_key = c.limits.first().map(|l| l.version).unwrap_or(0);
    let print = log_html(app, &c);
    rsx! {
        Modal { title: "{name}", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-5 text-sm", "data-testid": "ec-card",
                div { class: "flex flex-wrap items-center gap-2",
                    p { class: "text-muted flex-1", "{c.area_label}"
                        if let Some(p) = c.profile.as_ref().filter(|p| p.out_of_service) { span { class: "text-danger font-semibold", " \u{b7} Out of service: {p.out_of_service_reason}" } }
                        if c.asset.health != AssetHealth::Operational {
                            span { class: "pill text-xs ml-2 {c.asset.health.tone().pill_class()}", "data-testid": "ec-card-health", "{c.asset.health.label()}" }
                            if let Some(r) = c.asset.active_issue_report.as_ref() { span { class: "text-ink", " {r}" } }
                        }
                    }
                    if c.profile.is_some() {
                        button { class: "btn-secondary", "data-testid": "ec-print-log", onclick: move |_| preview.set(Some(print.clone())), "Print log sheet" }
                    }
                }
                for k in std::iter::once(profile_key) {
                    ProfileForm { key: "{k}", card: c.clone(), on_saved: move |_| epoch += 1 }
                }
                if c.profile.is_some() {
                    for k in std::iter::once(limits_key) {
                        LimitsSection { key: "l{k}", card: c.clone(), on_saved: move |_| epoch += 1 }
                    }
                    if app.can(Permission::RecordReadings) {
                        for k in std::iter::once(limits_key) {
                            ReadingForm { key: "r{k}", card: c.clone(), on_saved: move |_| epoch += 1 }
                        }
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
                                {r.values.as_object().map(|m| m.iter().map(|(k, v)| format!("{k} {}", value_text(v))).collect::<Vec<_>>().join(", ")).unwrap_or_default()}
                                if !r.out_of_limit.is_empty() { " \u{b7} outside limits: {r.out_of_limit.join(\", \")} (retest and follow up)" }
                                if r.retest_of.is_some() { " \u{b7} retest" }
                                if !r.chemical_additions.is_empty() { " \u{b7} chemicals: {r.chemical_additions}" }
                                if !r.observations.is_empty() { " \u{b7} {r.observations}" }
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
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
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
    let mut serial_no = use_signal(|| base.as_ref().map(|p| p.serial_no.clone()).unwrap_or_default());
    let mut contractor = use_signal(|| base.as_ref().map(|p| p.contractor.clone()).unwrap_or_default());
    let mut next = use_signal(|| base.as_ref().and_then(|p| p.next_service_due).map(|d| d.to_string()).unwrap_or_default());
    let version = base.as_ref().map(|p| p.version).unwrap_or(0);
    let can = app.can(Permission::ManagePlans);
    let save = move |_| async move {
        let body = serde_json::json!({
            "asset_id": id, "kind": kind(), "indoor": indoor(), "model": model(), "serial_no": serial_no(), "contractor": contractor(),
            "next_service_due": NaiveDate::parse_from_str(&next(), "%Y-%m-%d").ok(), "version": version,
        });
        match api::put::<_, AssetCard>(&format!("/maintenance/assets/{id}/profile"), &body).await {
            Ok(_) => {
                app.success("Profile saved");
                on_saved.call(());
            }
            Err(e) => app.error(e.message()),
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
                label { class: "label", r#for: "ec-serial", "Serial number" }
                input { id: "ec-serial", class: "field", disabled: !can, value: "{serial_no}", oninput: move |e| serial_no.set(e.value()) }
            }
            div {
                label { class: "label", r#for: "ec-contractor", "Service contractor" }
                input { id: "ec-contractor", class: "field", disabled: !can, value: "{contractor}", oninput: move |e| contractor.set(e.value()) }
            }
            div {
                label { class: "label", r#for: "ec-next", "Next service due" }
                input { id: "ec-next", r#type: "date", class: "field", disabled: !can, value: "{next}", oninput: move |e| next.set(e.value()) }
            }
            if let Some(p) = card.profile.as_ref().filter(|p| !p.certificate_no.is_empty() || p.certificate_expiry.is_some()) {
                p { class: "text-muted", "Certificate {p.certificate_no} " {p.certificate_expiry.map(|d| format!("until {d}")).unwrap_or_default()} }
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
        card.profile
            .as_ref()
            .map(|p| p.kind.suggested_parameters(p.indoor).into_iter().map(|(n, u)| (n.to_string(), u.to_string(), String::new(), String::new())).collect())
            .unwrap_or_default()
    } else {
        card.limits.iter().map(|l| (l.parameter.clone(), l.unit.clone(), l.min.map(|v| v.to_string()).unwrap_or_default(), l.max.map(|v| v.to_string()).unwrap_or_default())).collect()
    };
    let mut rows = use_signal(move || start);
    let mut approver = use_signal(String::new);
    let mut editing = use_signal(|| false);
    let save = move |_| async move {
        let mut limits = vec![];
        for (p, u, lo, hi) in rows() {
            if p.trim().is_empty() {
                continue;
            }
            let parse = |s: &str| if s.trim().is_empty() { Ok(None) } else { s.trim().parse::<f64>().map(Some) };
            let (Ok(min), Ok(max)) = (parse(&lo), parse(&hi)) else {
                app.error(format!("{}: write the limits as numbers.", p.trim()));
                return;
            };
            limits.push(serde_json::json!({ "parameter": p, "unit": u, "min": min, "max": max }));
        }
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
                p { class: "text-muted", "Enter the values the qualified operator approved. They apply to readings taken from now on." }
                for (i, (p, u, lo, hi)) in rows().into_iter().enumerate() {
                    div { key: "{i}", class: "grid grid-cols-4 gap-2", "data-testid": "ec-limit-row",
                        input { class: "field", placeholder: "Parameter", value: "{p}", oninput: move |e| { if let Some(r) = rows.write().get_mut(i) { r.0 = e.value(); } } }
                        input { class: "field", placeholder: "Unit", value: "{u}", oninput: move |e| { if let Some(r) = rows.write().get_mut(i) { r.1 = e.value(); } } }
                        input { class: "field", "data-testid": "ec-limit-min", placeholder: "Min", inputmode: "decimal", value: "{lo}", oninput: move |e| { if let Some(r) = rows.write().get_mut(i) { r.2 = e.value(); } } }
                        input { class: "field", "data-testid": "ec-limit-max", placeholder: "Max", inputmode: "decimal", value: "{hi}", oninput: move |e| { if let Some(r) = rows.write().get_mut(i) { r.3 = e.value(); } } }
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
    let mut checks: Vec<&'static str> = card.profile.as_ref().map(|p| p.kind.suggested_checks(p.indoor)).unwrap_or_default();
    // A check named like a numeric parameter shares its entry and would overwrite the number with text.
    checks.retain(|c| !params.iter().any(|p| p == c));
    let mut values = use_signal(HashMap::<String, String>::new);
    let mut taken = use_signal(|| crate::util::to_input(chrono::Utc::now()));
    let mut operator = use_signal(String::new);
    let mut serial = use_signal(String::new);
    let mut notes = use_signal(String::new);
    let mut chemicals = use_signal(String::new);
    let mut retest = use_signal(|| None::<Uuid>);
    let to_retest: Vec<Reading> = card.readings.iter().filter(|r| !r.out_of_limit.is_empty()).take(10).cloned().collect();
    let names = params.clone();
    let check_names = checks.clone();
    let save = move |_| {
        let names = names.clone();
        let check_names = check_names.clone();
        async move {
            let mut map = serde_json::Map::new();
            let entered = values();
            for n in names.iter() {
                let v = entered.get(n).map(|s| s.trim().to_string()).unwrap_or_default();
                if v.is_empty() {
                    continue;
                }
                let Ok(x) = v.parse::<f64>() else {
                    app.error(format!("{n}: write the reading as a number."));
                    return;
                };
                map.insert(n.clone(), x.into());
            }
            for c in check_names.iter() {
                if let Some(v) = entered.get(*c).filter(|v| !v.is_empty()) {
                    map.insert(c.to_string(), v.clone().into());
                }
            }
            let body = serde_json::json!({
                "taken_at": crate::util::from_input(&taken()), "operator_name": operator(), "form_serial": serial(),
                "values": map, "observations": notes(), "chemical_additions": chemicals(), "retest_of": retest()
            });
            match api::post::<_, Reading>(&format!("/maintenance/assets/{id}/readings"), &body).await {
                Ok(r) => {
                    if r.out_of_limit.is_empty() { app.success("Reading recorded") } else { app.error(format!("Recorded. Outside approved limits: {}. Retest and follow up.", r.out_of_limit.join(", "))) }
                    values.set(HashMap::new());
                    retest.set(None);
                    on_saved.call(());
                }
                Err(e) => app.error(e.message()),
            }
        }
    };
    let code = card.profile.as_ref().map(|p| p.kind.form_code()).unwrap_or("SM-F10");
    let is_pool = card.profile.as_ref().is_some_and(|p| p.kind == AssetKind::Pool);
    rsx! {
        div { class: "border-t border-line pt-3 space-y-2", "data-testid": "ec-reading-form",
            p { class: "eyebrow", "Record a reading ({code})" }
            div { class: "grid sm:grid-cols-3 gap-2",
                input { class: "field", r#type: "datetime-local", "data-testid": "rd-taken", "aria-label": "Taken at", value: "{taken}", oninput: move |e| taken.set(e.value()) }
                input { class: "field", "data-testid": "rd-operator", placeholder: "Operator (as written)", value: "{operator}", oninput: move |e| operator.set(e.value()) }
                input { class: "field", placeholder: "Form serial (if any)", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                for p in params.iter() {
                    input { key: "{p}", class: "field", "data-testid": "rd-value", "data-param": "{p}", inputmode: "decimal", placeholder: "{p}",
                        value: "{values().get(p).cloned().unwrap_or_default()}",
                        oninput: { let p = p.clone(); move |e: dioxus::prelude::FormEvent| { values.write().insert(p.clone(), e.value()); } } }
                }
                for c in checks.iter() {
                    select { key: "{c}", class: "field", "data-testid": "rd-check", "data-check": "{c}", "aria-label": "{c}",
                        onchange: { let c = c.to_string(); move |e: dioxus::prelude::FormEvent| { values.write().insert(c.clone(), e.value()); } },
                        option { value: "", selected: values().get(*c).is_none_or(|v| v.is_empty()), "{c}\u{2026}" }
                        for r in CHECK_RESULTS { option { key: "{r}", value: "{r}", selected: values().get(*c).map(String::as_str) == Some(r), "{c}: {r}" } }
                    }
                }
                input { class: "field sm:col-span-2", placeholder: "Observations", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                if is_pool {
                    input { class: "field", placeholder: "Chemicals added", value: "{chemicals}", oninput: move |e| chemicals.set(e.value()) }
                }
                if !to_retest.is_empty() {
                    select { class: "field sm:col-span-3", "data-testid": "rd-retest", "aria-label": "Retest of",
                        onchange: move |e| retest.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", selected: retest().is_none(), "Not a retest" }
                        for r in to_retest.iter() {
                            option { key: "{r.id}", value: "{r.id}", selected: retest() == Some(r.id), "Retest of " {crate::util::day_time(r.taken_at)} " (outside: {r.out_of_limit.join(\", \")})" }
                        }
                    }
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
                input { class: "field", r#type: "date", "aria-label": "Date", value: "{on}", oninput: move |e| on.set(e.value()) }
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

/// SM-F11 for one task: plan, checklist, technician, tasks, readings,
/// exceptions, next due and verification (what is recorded is printed).
fn pm_html(app: AppState, plan: &PmPlan, o: &PmOccurrence, people: &[Worker]) -> String {
    let serial = format!("PM {} {}", plan.title, o.due_on);
    let next = o.due_on + Duration::days(plan.every_days as i64);
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>SM-F11</title><style>{PRINT_CSS}</style></head><body><div class=page>{head}\
         <table class=meta><tr><td class=k>Plan</td><td>{title}</td><td class=k>Due</td><td>{due} (by {window})</td></tr>\
         <tr><td class=k>Qualified role</td><td>{role}</td><td class=k>Every</td><td>{every} days</td></tr>\
         <tr><td class=k>Checklist / instructions</td><td colspan=3>{instructions}</td></tr>\
         <tr><td class=k>Technician</td><td>{who}</td><td class=k>Done at</td><td>{done}</td></tr>\
         <tr><td class=k>Tasks done</td><td colspan=3 style='height:60px'>{tasks}</td></tr>\
         <tr><td class=k>Readings</td><td colspan=3 style='height:40px'></td></tr>\
         <tr><td class=k>Exceptions</td><td colspan=3 style='height:40px'>{exceptions}</td></tr>\
         <tr><td class=k>Next due</td><td>{next}</td><td class=k>Verified by</td><td>{verified}</td></tr></table>\
         <table class=sig><tr><td>Technician (lagda / oras)</td><td>Verifier (lagda / oras)</td></tr></table>{foot}</div></body></html>",
        head = print_head("SM-F11", "1", "Preventive Maintenance", &o.due_on.to_string()),
        foot = print_foot(app, &serial, 1, 1),
        title = esc(&plan.title),
        due = o.due_on,
        window = o.window_end,
        role = esc(&plan.qualified_role),
        every = plan.every_days,
        instructions = esc(&plan.instructions),
        who = if o.done_by_worker_id.is_some() { esc(&worker_name(people, o.done_by_worker_id)) } else { String::new() },
        done = o.done_at.map(crate::util::day_time).unwrap_or_default(),
        tasks = esc(&o.tasks),
        exceptions = esc(&o.exceptions),
        verified = esc(&o.verified_by_name),
    )
}

#[component]
fn PlansTab() -> Element {
    let app = use_app();
    let workers = use_workers();
    let people: Vec<Worker> = workers.read().clone().unwrap_or_default();
    let mut reload = use_signal(|| 0u32);
    let mut preview = use_signal(|| None::<String>);
    let plans = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<PmPlan>>("/maintenance/pm/plans").await.unwrap_or_default()
    });
    let occurrences = use_resource(move || async move {
        let _ = (EPOCH(), reload());
        api::get::<Vec<PmOccurrence>>("/maintenance/pm/occurrences").await.unwrap_or_default()
    });
    let equipment = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<AssetCard>>("/maintenance/assets").await.unwrap_or_default()
    });
    let zones = zone_choices(app);
    let can_plan = app.can(Permission::ManagePlans);
    let can_record = app.can(Permission::RecordReadings);
    let mut title = use_signal(String::new);
    let mut area = use_signal(|| None::<Uuid>);
    let mut asset = use_signal(|| None::<Uuid>);
    let mut every = use_signal(|| "30".to_string());
    let mut window = use_signal(|| "3".to_string());
    let mut role = use_signal(String::new);
    let mut instructions = use_signal(String::new);
    let mut disruptive = use_signal(|| false);
    let mut starts = use_signal(|| Local::now().date_naive().to_string());
    let mut done_by = use_signal(|| None::<Uuid>);
    let mut tasks = use_signal(String::new);
    let mut exceptions = use_signal(String::new);
    let mut verified_by = use_signal(String::new);
    let mut defer_reason = use_signal(String::new);
    let mut defer_to = use_signal(|| (Local::now().date_naive() + Duration::days(7)).to_string());
    let add = move |_| async move {
        if area().is_none() {
            app.error("Pick the zone or sub-zone.");
            return;
        }
        let (Ok(e), Ok(w)) = (every().trim().parse::<i32>(), window().trim().parse::<i32>()) else {
            app.error("Write how often and the window as whole days.");
            return;
        };
        let body = serde_json::json!({
            "id": Uuid::nil(), "title": title(), "area_id": area(), "asset_id": asset(), "every_days": e, "window_days": w,
            "qualified_role": role(), "instructions": instructions(), "disruptive": disruptive(), "starts_on": starts()
        });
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
    let plan_of = |id: Uuid| plan_list.iter().find(|p| p.id == id).cloned();
    let equipment_list = equipment().unwrap_or_default();
    let asset_name = |id: Option<Uuid>| id.and_then(|a| equipment_list.iter().find(|c| c.asset.id == a).map(|c| c.asset.name.clone())).unwrap_or_default();
    rsx! {
        if can_plan {
            section { class: "card p-4 space-y-3", "data-testid": "pm-form",
                p { class: "font-semibold", "Add a preventive plan" }
                div { class: "grid sm:grid-cols-3 gap-3",
                    input { class: "field sm:col-span-3", "data-testid": "pm-title", placeholder: "What (e.g. Genset monthly test run)", value: "{title}", oninput: move |e| title.set(e.value()) }
                    select { class: "field", "data-testid": "pm-area", "aria-label": "Zone", onchange: move |e| area.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "Zone or sub-zone\u{2026}" }
                        for (id, label, _) in zones { option { key: "{id}", value: "{id}", "{label}" } }
                    }
                    select { class: "field", "data-testid": "pm-asset", "aria-label": "Equipment", onchange: move |e| asset.set(Uuid::parse_str(&e.value()).ok()),
                        option { value: "", "No specific equipment" }
                        for c in equipment_list.iter() { option { key: "{c.asset.id}", value: "{c.asset.id}", "{c.asset.name}" } }
                    }
                    input { class: "field", placeholder: "Qualified role (e.g. licensed pool operator)", value: "{role}", oninput: move |e| role.set(e.value()) }
                    label { class: "text-sm", "Every (days)"
                        input { class: "field", "data-testid": "pm-every", inputmode: "numeric", value: "{every}", oninput: move |e| every.set(e.value()) }
                    }
                    label { class: "text-sm", "Window (days)"
                        input { class: "field", inputmode: "numeric", value: "{window}", oninput: move |e| window.set(e.value()) }
                    }
                    label { class: "text-sm", "Starts on"
                        input { class: "field", r#type: "date", value: "{starts}", oninput: move |e| starts.set(e.value()) }
                    }
                    textarea { class: "field sm:col-span-3", rows: "2", placeholder: "Checklist / instructions (approved)", value: "{instructions}", oninput: move |e| instructions.set(e.value()) }
                    label { class: "flex items-center gap-2 text-sm sm:col-span-3",
                        input { r#type: "checkbox", checked: disruptive(), onchange: move |e| disruptive.set(e.checked()) }
                        "Disruptive (noise, shutdown): avoid Quiet Days"
                    }
                }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", "data-testid": "pm-generate", onclick: generate, "Generate next 30 days" }
                    button { class: "btn-primary", "data-testid": "pm-save", onclick: add, "Add plan" }
                }
                p { class: "text-xs text-muted", "Tasks are also generated automatically every hour (a month ahead, and lapsed periods are kept as missed)." }
            }
        }
        section { class: "card p-4 space-y-2",
            p { class: "font-semibold", "Plans" }
            if plan_list.is_empty() { p { class: "text-sm text-muted", "No plans yet." } }
            ul { class: "divide-y divide-line text-sm", "data-testid": "pm-plans",
                for p in plan_list.iter() {
                    li { key: "{p.id}", class: "py-2 flex flex-wrap items-center gap-2", "data-testid": "pm-plan",
                        span { class: "flex-1",
                            span { class: "font-medium", "{p.title}" }
                            span { class: "block text-xs text-muted",
                                "Every {p.every_days} days, window {p.window_days} \u{b7} from {p.starts_on}"
                                if let Some(e) = p.ended_on { " \u{b7} ended {e}" }
                                if p.asset_id.is_some() { " \u{b7} " {asset_name(p.asset_id)} }
                                if p.disruptive { " \u{b7} disruptive" }
                            }
                        }
                        if can_plan && p.ended_on.is_none() {
                            button { class: "btn-ghost text-sm", "data-testid": "pm-end", onclick: { let id = p.id; move |_| async move {
                                let today = Local::now().date_naive();
                                match api::post::<_, PmPlan>(&format!("/maintenance/pm/plans/{id}/end"), &serde_json::json!({ "ended_on": today })).await {
                                    Ok(_) => { app.success("Plan ended; later tasks removed"); reload += 1; }
                                    Err(e) => app.error(e.message()),
                                }
                            } }, "End today" }
                        }
                    }
                }
            }
        }
        section { class: "card p-4 space-y-3",
            p { class: "font-semibold", "Tasks" }
            if can_record || can_plan {
                div { class: "grid sm:grid-cols-3 gap-2 text-sm",
                    if can_record {
                        select { class: "field", "data-testid": "pm-done-by", "aria-label": "Done by", onchange: move |e| done_by.set(Uuid::parse_str(&e.value()).ok()),
                            option { value: "", "Done by\u{2026}" }
                            for w in people.iter().filter(|w| !w.archived) { option { key: "{w.id}", value: "{w.id}", "{w.name}" } }
                        }
                        input { class: "field", "data-testid": "pm-tasks", placeholder: "Tasks done (SM-F11)", value: "{tasks}", oninput: move |e| tasks.set(e.value()) }
                        input { class: "field", placeholder: "Exceptions found", value: "{exceptions}", oninput: move |e| exceptions.set(e.value()) }
                        input { class: "field", placeholder: "Verified by (name)", value: "{verified_by}", oninput: move |e| verified_by.set(e.value()) }
                    }
                    if can_plan {
                        input { class: "field", "data-testid": "pm-defer-reason", placeholder: "Reason to defer", value: "{defer_reason}", oninput: move |e| defer_reason.set(e.value()) }
                        input { class: "field", r#type: "date", "data-testid": "pm-defer-to", "aria-label": "Defer to", value: "{defer_to}", oninput: move |e| defer_to.set(e.value()) }
                    }
                }
            }
            match occurrences() {
                None => rsx! { Spinner {} },
                Some(list) if list.is_empty() => rsx! { EmptyState { icon: "calendar", title: "No tasks", body: "Add a plan; its tasks are generated automatically." } },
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
                                        td { class: "py-2 pr-3", {plan_of(o.plan_id).map(|p| p.title).unwrap_or_default()}
                                            if o.quiet_day_conflict { span { class: "block text-xs text-danger", "data-testid": "pm-quiet", "Falls on a Quiet Day: pick another date" } }
                                        }
                                        td { class: "py-2 pr-3", "{o.status:?}"
                                            if let Some(at) = o.done_at { span { class: "block text-xs text-muted", {crate::util::day_time(at)} " \u{b7} " {worker_name(&people, o.done_by_worker_id)} } }
                                            if !o.notes.is_empty() { span { class: "block text-xs text-muted", "{o.notes}" } }
                                        }
                                        td { class: "py-2 text-right space-x-1",
                                            if let Some(p) = plan_of(o.plan_id) {
                                                button { class: "btn-ghost text-sm", "data-testid": "pm-print", onclick: { let html = pm_html(app, &p, &o, &people); move |_| preview.set(Some(html.clone())) }, "SM-F11" }
                                            }
                                            if can_record && matches!(o.status, PmStatus::Due | PmStatus::Missed | PmStatus::Deferred) {
                                                button { class: "btn-ghost text-sm", "data-testid": "pm-done", onclick: { let id = o.id; move |_| async move {
                                                    let body = serde_json::json!({ "done_by_worker_id": done_by(), "tasks": tasks(), "exceptions": exceptions(), "verified_by_name": verified_by() });
                                                    match api::post::<_, PmOccurrence>(&format!("/maintenance/pm/occurrences/{id}/done"), &body).await {
                                                        Ok(_) => { app.success("Recorded as done"); reload += 1; }
                                                        Err(e) => app.error(e.message()),
                                                    }
                                                } }, "Done" }
                                            }
                                            if can_plan && o.status == PmStatus::Due {
                                                button { class: "btn-ghost text-sm", "data-testid": "pm-defer", onclick: { let id = o.id; move |_| async move {
                                                    match api::post::<_, PmOccurrence>(&format!("/maintenance/pm/occurrences/{id}/defer"), &serde_json::json!({ "reason": defer_reason(), "to": defer_to() })).await {
                                                        Ok(_) => { app.success("Deferred to the new date"); reload += 1; }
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
        if let Some(html) = preview() {
            PrintPreview { html, on_close: move |_| preview.set(None) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{ImpactLevel, MobilityType};

    /// A breakdown reported on the Equipment page shows on the log sheet from
    /// the registry itself; Equipment Care's own out-of-service record comes first.
    #[test]
    fn the_log_sheet_shows_the_registry_health() {
        let mut p: AssetProfile = serde_json::from_value(serde_json::json!({ "asset_id": Uuid::nil(), "kind": "Pool" })).unwrap();
        let mut a = Asset {
            id: Uuid::nil(),
            name: "Pool pump".into(),
            mobility: MobilityType::FixedInfrastructure,
            current_area_id: Uuid::nil(),
            parent_asset_id: None,
            health: AssetHealth::Operational,
            active_issue_report: None,
            impact_level: ImpactLevel::NoImpact,
            repair_eta: None,
            is_retired: false,
        };
        assert_eq!(print_status(&p, &a), "In service");
        a.health = AssetHealth::BrokenDown;
        a.active_issue_report = Some("Motor <seized>".into());
        assert_eq!(print_status(&p, &a), "BROKEN DOWN: Motor &lt;seized&gt;");
        a.health = AssetHealth::NeedsMaintenance;
        assert_eq!(print_status(&p, &a), "In service, needs service: Motor &lt;seized&gt;");
        p.out_of_service = true;
        p.out_of_service_reason = "Breakdown".into();
        assert_eq!(print_status(&p, &a), "OUT OF SERVICE: Breakdown");
    }
}

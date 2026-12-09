//! Residential equipment (Phase 12B): the register, one record with its history, and the actions on it.
//! The server decides who may do what and what a name shows as; these pages only arrange its answer.
//! Imported records read "Imported" and are read-only; a missing date reads "Not recorded", never a made-up one.
//! Room labels show only on a zone page and on one record's page, never on a list that spans zones.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use dioxus::prelude::*;
use serde::Deserialize;
use shared::residential::*;
use shared::residential_assets::*;
use shared::residential_work::WorkOrderView;
use shared::Permission;
use uuid::Uuid;

use super::residential::{date, BASE};
use super::residential_replace::stage_pill;
use super::residential_work::{fail, looked, use_lookups, ResidentialNav};
use super::{MaintGate, EPOCH};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Modal, Spinner};
use crate::state::use_app;
use crate::Route;

pub(super) const PAGE: i64 = 50;
const NOT_RECORDED: &str = "Not recorded";

// ------------------------------------------------------------------ small helpers shared by the Phase 12B pages

/// `?a=b&c=d` from the pairs with a value (text is percent-encoded).
pub(super) fn qs(pairs: &[(&str, String)]) -> String {
    let parts: Vec<String> = pairs.iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| format!("{k}={}", String::from(js_sys::encode_uri_component(v.trim())))).collect();
    if parts.is_empty() { String::new() } else { format!("?{}", parts.join("&")) }
}

pub(super) fn day(d: Option<NaiveDate>) -> String {
    d.map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|| NOT_RECORDED.into())
}

pub(super) fn moment(t: Option<DateTime<Utc>>) -> String {
    t.map(|t| t.with_timezone(&Local).format("%b %-d, %Y %H:%M").to_string()).unwrap_or_else(|| NOT_RECORDED.into())
}

/// Trimmed text, or nothing when it is empty.
pub(super) fn opt(s: &str) -> Option<String> {
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

/// What a `datetime-local` field holds for the current minute.
pub(super) fn local_now() -> String {
    Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

/// A `datetime-local` value (the person's own time) as the moment it names.
pub(super) fn from_local(s: &str) -> Option<DateTime<Utc>> {
    let n = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M").ok()?;
    Local.from_local_datetime(&n).single().map(|d| d.with_timezone(&Utc))
}

pub(super) fn tone(kind: &str) -> &'static str {
    match kind {
        "red" => "bg-tag-red-bg text-tag-red-text",
        "amber" => "bg-tag-amber-bg text-tag-amber-text",
        "green" => "bg-tag-green-bg text-tag-green-text",
        "blue" => "bg-tag-blue-bg text-tag-blue-text",
        _ => "bg-hover text-muted",
    }
}

/// Previous and next for a paged list (`offset` is the signal the list reads).
#[component]
pub(super) fn Pager(offset: Signal<i64>, total: i64) -> Element {
    let mut offset = offset;
    if total <= PAGE {
        return rsx! {};
    }
    let from = offset();
    let to = (from + PAGE).min(total);
    rsx! {
        div { class: "flex items-center gap-2 no-print",
            button { class: "btn-secondary", "data-testid": "res-prev", disabled: from == 0, onclick: move |_| offset.set((from - PAGE).max(0)), "Previous" }
            span { class: "text-sm text-muted tabular", "{from + 1}\u{2013}{to} of {total}" }
            button { class: "btn-secondary", "data-testid": "res-next", disabled: to >= total, onclick: move |_| offset.set(from + PAGE), "Next" }
        }
    }
}

/// The end-of-life alert of a record, as words: Past, or within the warning days.
fn eol_words(eol: Option<NaiveDate>) -> Option<(String, &'static str)> {
    let today = manila_today(Utc::now());
    match (eol_state(eol, today, EOL_WARNING_DAYS), eol) {
        (Some(EolState::Passed), _) => Some(("End of life passed".into(), tone("red"))),
        (Some(EolState::Soon), Some(d)) => {
            let n = (d - today).num_days();
            Some((if n == 0 { "End of life today".into() } else { format!("End of life within {n} days") }, tone("amber")))
        }
        _ => None,
    }
}

// ------------------------------------------------------------------ the register

#[component]
pub fn EquipmentPage() -> Element {
    rsx! {
        MaintGate { residential: true,
            div { class: "space-y-3 rise-in", "data-testid": "res-eq-page",
                ResidentialNav { current: "equipment" }
                header { class: "space-y-1",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Residential equipment" }
                    p { class: "text-[15px] text-muted", "Every device on the register, imported or entered in SiteMonitor. Imported records are history: they can be retired or replaced, never edited." }
                }
                EquipmentList { zone: None, can_add: true }
            }
        }
    }
}

/// The register, for every zone or pinned to one (the zone page). Room labels show only when pinned.
#[component]
pub fn EquipmentList(zone: Option<Uuid>, can_add: bool) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut zone_f = use_signal(String::new);
    let mut category = use_signal(String::new);
    let mut status = use_signal(String::new);
    let mut eol = use_signal(String::new);
    let mut tracked = use_signal(String::new);
    let mut q = use_signal(String::new);
    let offset = use_signal(|| 0_i64);
    let mut creating = use_signal(|| false);
    let cats = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<Vec<CategoryCount>>(&format!("{BASE}/equipment/categories")).await.unwrap_or_default()
    });
    let data = use_resource(use_reactive!(|zone| async move {
        let _ = EPOCH();
        let z = zone.map(|z| z.to_string()).unwrap_or_else(|| zone_f());
        let args = qs(&[("zone", z), ("equipment_category", category()), ("status", status()), ("eol", eol()), ("tracked", tracked()), ("q", q()), ("limit", PAGE.to_string()), ("offset", offset().to_string())]);
        api::get::<Paged<EquipmentRow>>(&format!("{BASE}/equipment{args}")).await.map_err(|e| e.message())
    }));
    let l = looked(lookups);
    let pinned = zone.is_some();
    let cat_list: Vec<CategoryCount> = (*cats.read()).clone().unwrap_or_default().into_iter().filter(|c| c.category.is_some()).collect();
    let mut data_w = data;
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the equipment", body: e.clone() } },
        Some(Ok(p)) if p.items.is_empty() => rsx! { EmptyState { icon: "wrench", title: "No equipment here", body: "Nothing matches these filters. Imported equipment appears after an import; new equipment can be added by people who work on Residential." } },
        Some(Ok(p)) => rsx! {
            p { class: "text-sm text-muted", "data-testid": "res-eq-count", "data-total": "{p.total}", "Showing {p.items.len()} of {p.total}" }
            ul { class: "card divide-y divide-line", "data-testid": "res-eq-list",
                for e in p.items.iter() {
                    {
                        let eol_line = eol_words(e.eol_date);
                        rsx! {
                            li { key: "{e.id}", class: "px-4 py-2.5 text-sm flex flex-wrap items-baseline gap-x-3 gap-y-1", "data-testid": "res-eq-row", "data-id": "{e.id}", "data-origin": "{e.origin}",
                                Link { to: Route::MaintResidentialEquipmentItem { id: e.id }, class: "font-medium underline-offset-2 hover:underline", "data-testid": "res-eq-open", "{e.label.clone().unwrap_or_else(|| \"Unnamed equipment\".into())}" }
                                span { class: "text-muted", "{e.category.clone().unwrap_or_else(|| \"No category\".into())}" }
                                span { class: "text-muted", "{e.zone_name.clone().unwrap_or_else(|| \"Unmapped / historical\".into())}" }
                                if pinned && !e.room_label.is_empty() { span { class: "text-muted", "data-testid": "res-eq-room", "{e.room_label}" } }
                                span { class: "pill bg-hover text-muted", "data-testid": "res-eq-status", "{e.status.clone().unwrap_or_else(|| \"No status\".into())}" }
                                if let Some((words, t)) = eol_line { span { class: "pill {t}", "data-testid": "res-eq-eol", "{words}" } }
                                span { class: "text-muted tabular", if e.tracked { "Tracked" } else { "Quantity {e.quantity.unwrap_or_default()}" } }
                                if e.origin == "import" { span { class: "pill bg-hover text-muted", "data-testid": "res-eq-imported", "Imported" } }
                                if e.replaced_by.is_some() { span { class: "pill bg-hover text-muted", "data-testid": "res-eq-replaced", "Replaced" } }
                                else if e.retired_at.is_some() { span { class: "pill bg-hover text-muted", "data-testid": "res-eq-retired", "Retired" } }
                            }
                        }
                    }
                }
            }
            Pager { offset, total: p.total }
        },
    };
    rsx! {
        div { class: "space-y-3", "data-testid": "res-eq-register",
            div { class: "flex flex-wrap items-end gap-3 no-print",
                if !pinned {
                    div {
                        label { class: "label", r#for: "res-eq-filter-zone", "Zone" }
                        select { id: "res-eq-filter-zone", class: "field", "data-testid": "res-eq-filter-zone", value: "{zone_f}", onchange: move |e| { zone_f.set(e.value()); offset_reset(offset); },
                            option { value: "", "All zones" }
                            option { value: "unmapped", "Unmapped / historical" }
                            for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", "{name}" } }
                        }
                    }
                }
                div {
                    label { class: "label", r#for: "res-eq-filter-category", "Category" }
                    select { id: "res-eq-filter-category", class: "field", "data-testid": "res-eq-filter-category", value: "{category}", onchange: move |e| { category.set(e.value()); offset_reset(offset); },
                        option { value: "", "All categories" }
                        for c in cat_list.iter() { option { key: "{c.category.clone().unwrap_or_default()}", value: "{c.category.clone().unwrap_or_default()}", "{c.category.clone().unwrap_or_default()} ({c.count})" } }
                    }
                }
                div {
                    label { class: "label", r#for: "res-eq-filter-status", "Status" }
                    input { id: "res-eq-filter-status", class: "field", "data-testid": "res-eq-filter-status", placeholder: "Any status", value: "{status}", oninput: move |e| { status.set(e.value()); offset_reset(offset); } }
                }
                div {
                    label { class: "label", r#for: "res-eq-filter-eol", "End of life" }
                    select { id: "res-eq-filter-eol", class: "field", "data-testid": "res-eq-filter-eol", value: "{eol}", onchange: move |e| { eol.set(e.value()); offset_reset(offset); },
                        option { value: "", "Any" }
                        option { value: "past", "Past" }
                        option { value: "soon", "Within {EOL_WARNING_DAYS} days" }
                        option { value: "none", "No date recorded" }
                    }
                }
                div {
                    label { class: "label", r#for: "res-eq-filter-tracked", "Tracking" }
                    select { id: "res-eq-filter-tracked", class: "field", "data-testid": "res-eq-filter-tracked", value: "{tracked}", onchange: move |e| { tracked.set(e.value()); offset_reset(offset); },
                        option { value: "", "Any" }
                        option { value: "true", "Tracked devices" }
                        option { value: "false", "Batches" }
                    }
                }
                div {
                    label { class: "label", r#for: "res-eq-search", "Search" }
                    input { id: "res-eq-search", r#type: "search", class: "field", "data-testid": "res-eq-search", placeholder: "Label, brand, serial", value: "{q}", oninput: move |e| { q.set(e.value()); offset_reset(offset); } }
                }
                span { class: "flex-1" }
                if can_add && app.can(Permission::WorkResidential) {
                    button { class: "btn-primary", "data-testid": "res-eq-new", onclick: move |_| creating.set(true), "New equipment" }
                }
            }
            {body}
            if creating() {
                EquipmentModal { zone, editing: None, on_close: move |_| { creating.set(false); data_w.restart(); } }
            }
        }
    }
}

fn offset_reset(mut offset: Signal<i64>) {
    offset.set(0);
}

// ------------------------------------------------------------------ new and edit

/// The form for a new record (a zone, optional room) or for editing a native one (`editing`).
#[component]
fn EquipmentModal(zone: Option<Uuid>, editing: Option<EquipmentDetail>, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let lookups = use_lookups();
    let init = editing.clone();
    let text = |f: fn(&EquipmentDetail) -> String| init.as_ref().map(f).unwrap_or_default();
    let mut zone_sel = use_signal(|| editing.as_ref().and_then(|d| d.equipment.zone_id).or(zone).map(|z| z.to_string()).unwrap_or_default());
    let mut room = use_signal(|| editing.as_ref().and_then(|d| d.equipment.room_id).map(|r| r.to_string()).unwrap_or_default());
    let mut label = use_signal(|| text(|d| d.equipment.label.clone().unwrap_or_default()));
    let mut category = use_signal(|| text(|d| d.equipment.category.clone().unwrap_or_default()));
    let mut brand = use_signal(|| text(|d| d.equipment.brand.clone().unwrap_or_default()));
    let mut serial = use_signal(|| text(|d| d.equipment.serial_or_batch.clone().unwrap_or_default()));
    let mut quantity = use_signal(|| text(|d| d.equipment.quantity.map(|q| q.to_string()).unwrap_or_default()));
    let mut status = use_signal(|| text(|d| d.equipment.status.clone().unwrap_or_default()));
    let mut install = use_signal(|| text(|d| d.equipment.install_date.map(|d| d.to_string()).unwrap_or_default()));
    let mut eol = use_signal(|| text(|d| d.equipment.eol_date.map(|d| d.to_string()).unwrap_or_default()));
    let mut lifespan = use_signal(|| text(|d| d.lifespan_days.map(|d| d.to_string()).unwrap_or_default()));
    let mut installed_by = use_signal(|| text(|d| if d.installed_by == "Restricted" || d.installed_by == "\u{2014}" { String::new() } else { d.installed_by.clone() }));
    let mut notes = use_signal(|| text(|d| d.notes.clone()));
    let mut parts = use_signal(|| text(|d| d.parts.iter().filter_map(part_name).collect::<Vec<_>>().join("\n")));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let detail = use_resource(move || async move {
        match zone_sel().parse::<Uuid>() {
            Ok(z) => api::get::<ZoneDetail>(&format!("{BASE}/zones/{z}")).await.ok().map(|d| d.rooms),
            Err(_) => None,
        }
    });
    let l = looked(lookups);
    let rooms = (*detail.read()).clone().flatten().unwrap_or_default();
    let qty = quantity().trim().parse::<i32>().ok();
    let edit_id = editing.as_ref().map(|d| (d.equipment.id, d.equipment.version));
    let chosen = zone_sel().parse::<Uuid>().ok();
    let ready = chosen.is_some() && !label().trim().is_empty() && !status().trim().is_empty();
    let save = move |_| {
        spawn(async move {
            let Some(zone_id) = zone_sel().parse::<Uuid>().ok() else { return };
            busy.set(true);
            error.set(String::new());
            let spec = EquipmentSpec {
                label: label().trim().to_string(),
                category: opt(&category()),
                brand: opt(&brand()),
                serial_or_batch: opt(&serial()),
                quantity: quantity().trim().parse().ok(),
                status: status().trim().to_string(),
                install_date: install().parse().ok(),
                eol_date: eol().parse().ok(),
                lifespan_days: lifespan().trim().parse().ok(),
                installed_by: installed_by(),
                notes: notes(),
                parts: parts().lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            };
            let room_id = room().parse::<Uuid>().ok();
            let done = match edit_id {
                None => api::post::<_, EquipmentRow>(&format!("{BASE}/equipment"), &EquipmentNew { zone_id, room_id, spec }).await,
                Some((id, version)) => {
                    let patch = EquipmentPatch {
                        version,
                        room_id,
                        label: Some(spec.label),
                        category: spec.category,
                        brand: spec.brand,
                        serial_or_batch: spec.serial_or_batch,
                        quantity: spec.quantity,
                        status: Some(spec.status),
                        install_date: spec.install_date,
                        eol_date: spec.eol_date,
                        lifespan_days: spec.lifespan_days,
                        installed_by: opt(&spec.installed_by),
                        notes: opt(&spec.notes),
                        parts: Some(spec.parts),
                    };
                    api::patch::<_, EquipmentRow>(&format!("{BASE}/equipment/{id}"), &patch).await
                }
            };
            match done {
                Ok(row) => {
                    app.success(if edit_id.is_some() { "Saved" } else { "Equipment added" });
                    on_close.call(true);
                    if edit_id.is_none() {
                        nav.push(Route::MaintResidentialEquipmentItem { id: row.id });
                    }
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
    rsx! {
        Modal { title: if edit_id.is_some() { "Edit equipment" } else { "New equipment" }, wide: true, on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-eq-form",
                div { class: "grid grid-cols-1 sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "res-eqf-zone", "Zone" }
                        select { id: "res-eqf-zone", class: "field", "data-testid": "res-eqf-zone", disabled: edit_id.is_some(), value: "{zone_sel}", onchange: move |e| { zone_sel.set(e.value()); room.set(String::new()); },
                            option { value: "", "Choose a zone" }
                            for (id, name) in l.live_zones() { option { key: "{id}", value: "{id}", selected: chosen == Some(id), "{name}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-room", "Room" }
                        select { id: "res-eqf-room", class: "field", "data-testid": "res-eqf-room", value: "{room}", onchange: move |e| room.set(e.value()),
                            option { value: "", "No room" }
                            for r in rooms { option { key: "{r.id}", value: "{r.id}", "{r.label}" } }
                        }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-label", "Label" }
                        input { id: "res-eqf-label", class: "field", "data-testid": "res-eqf-label", value: "{label}", oninput: move |e| label.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-status", "Status" }
                        input { id: "res-eqf-status", class: "field", "data-testid": "res-eqf-status", placeholder: "Required, in your own words", value: "{status}", oninput: move |e| status.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-category", "Category" }
                        input { id: "res-eqf-category", class: "field", "data-testid": "res-eqf-category", value: "{category}", oninput: move |e| category.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-brand", "Brand" }
                        input { id: "res-eqf-brand", class: "field", "data-testid": "res-eqf-brand", value: "{brand}", oninput: move |e| brand.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-serial", "Serial or batch number" }
                        input { id: "res-eqf-serial", class: "field", "data-testid": "res-eqf-serial", value: "{serial}", oninput: move |e| serial.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-quantity", "Quantity" }
                        input { id: "res-eqf-quantity", r#type: "number", min: "1", class: "field tabular", "data-testid": "res-eqf-quantity", value: "{quantity}", oninput: move |e| quantity.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-install", "Install date" }
                        input { id: "res-eqf-install", r#type: "date", class: "field", "data-testid": "res-eqf-install", value: "{install}", oninput: move |e| install.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-eol", "End of life" }
                        input { id: "res-eqf-eol", r#type: "date", class: "field", "data-testid": "res-eqf-eol", value: "{eol}", oninput: move |e| eol.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-lifespan", "Expected lifespan (days)" }
                        input { id: "res-eqf-lifespan", r#type: "number", min: "1", class: "field tabular", "data-testid": "res-eqf-lifespan", value: "{lifespan}", oninput: move |e| lifespan.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "res-eqf-installer", "Installed by" }
                        input { id: "res-eqf-installer", class: "field", "data-testid": "res-eqf-installer", value: "{installed_by}", oninput: move |e| installed_by.set(e.value()) }
                    }
                }
                p { class: "text-sm", "data-testid": "res-eqf-tracked", "data-tracked": "{is_tracked(qty)}",
                    if is_tracked(qty) { "Tracked as one device." } else { "A batch of {qty.unwrap_or_default()}: not tracked as one device." }
                }
                div {
                    label { class: "label", r#for: "res-eqf-parts", "Parts" }
                    textarea { id: "res-eqf-parts", class: "field", rows: "2", "data-testid": "res-eqf-parts", placeholder: "One per line", value: "{parts}", oninput: move |e| parts.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "res-eqf-notes", "Notes" }
                    textarea { id: "res-eqf-notes", class: "field", rows: "2", "data-testid": "res-eqf-notes", value: "{notes}", oninput: move |e| notes.set(e.value()) }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-eq-form-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-eqf-save", disabled: busy() || !ready, onclick: save, "Save" }
                }
            }
        }
    }
}

/// A part as the register holds it: `{ "name": ... }`, plain text, or whatever the import kept.
fn part_name(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(o) => o.get("name").and_then(|n| n.as_str()).map(str::to_string).or_else(|| Some(v.to_string())),
        serde_json::Value::Null => None,
        other => Some(other.to_string()),
    }
}

// ------------------------------------------------------------------ one record

#[component]
pub fn EquipmentItemPage(id: Uuid) -> Element {
    rsx! { MaintGate { residential: true, ItemView { id } } }
}

#[component]
fn ItemView(id: Uuid) -> Element {
    let app = use_app();
    let mut data = use_resource(use_reactive!(|id| async move {
        let _ = EPOCH();
        api::get::<EquipmentDetail>(&format!("{BASE}/equipment/{id}")).await.map_err(|e| e.message())
    }));
    let mut editing = use_signal(|| false);
    let mut logging = use_signal(|| false);
    let mut replacing = use_signal(|| false);
    let mut retiring = use_signal(|| false);
    let body = match &*data.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't open this equipment", body: e.clone() } },
        Some(Ok(d)) => {
            let e = &d.equipment;
            let native = e.origin == "native";
            let retired = e.retired_at.is_some();
            let (work, manage) = (app.can(Permission::WorkResidential), app.can(Permission::ManageResidential));
            let eol_line = eol_words(e.eol_date);
            let reason = if d.retired_reason.trim().is_empty() { "No reason recorded".to_string() } else { d.retired_reason.clone() };
            rsx! {
                div { class: "flex flex-wrap items-center gap-3",
                    h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "data-testid": "res-eq-title", "{e.label.clone().unwrap_or_else(|| \"Unnamed equipment\".into())}" }
                    span { class: "pill bg-hover text-muted", "data-testid": "res-eq-origin", if native { "Entered in SiteMonitor" } else { "Imported" } }
                    if retired { span { class: "pill bg-hover text-muted", "data-testid": "res-eq-retired", "Retired" } }
                    if let Some((words, t)) = eol_line { span { class: "pill {t}", "data-testid": "res-eq-eol", "{words}" } }
                    span { class: "flex-1" }
                    div { class: "flex flex-wrap gap-2 no-print",
                        if native && !retired && work { button { class: "btn-secondary text-sm", "data-testid": "res-eq-edit", onclick: move |_| editing.set(true), Icon { name: "edit", size: 14 } "Edit" } }
                        if !retired && work { button { class: "btn-secondary text-sm", "data-testid": "res-eq-event", onclick: move |_| logging.set(true), "Record event" } }
                        if !retired && work { button { class: "btn-secondary text-sm", "data-testid": "res-eq-replace", onclick: move |_| replacing.set(true), "Request replacement" } }
                        if !retired && manage { button { class: "btn-danger text-sm", "data-testid": "res-eq-retire", onclick: move |_| retiring.set(true), "Retire" } }
                    }
                }
                if !native { p { class: "card px-4 py-2 text-sm", "data-testid": "res-eq-imported", "Imported record: it is history and can't be edited. It can be retired or replaced." } }
                if retired {
                    section { class: "card p-4 space-y-1 text-sm", "data-testid": "res-eq-retired-info",
                        p { class: "font-semibold", "Retired {moment(e.retired_at)}" }
                        p { "data-testid": "res-eq-retired-reason", "Reason: {reason}" }
                        if let Some(next) = e.replaced_by {
                            p { "Replaced by " Link { to: Route::MaintResidentialEquipmentItem { id: next }, class: "underline", "data-testid": "res-eq-replaced-by", "the new record" } }
                        }
                    }
                }
                if let Some(old) = d.replaces { ReplacesLink { old } }
                section { class: "card p-4", "data-testid": "res-eq-facts",
                    dl { class: "grid grid-cols-1 sm:grid-cols-2 gap-x-6 gap-y-2 text-sm",
                        Fact { name: "Zone", value: e.zone_name.clone().unwrap_or_else(|| "Unmapped / historical".into()) }
                        Fact { name: "Room", value: if e.room_label.is_empty() { NOT_RECORDED.to_string() } else { e.room_label.clone() } }
                        Fact { name: "Category", value: e.category.clone().unwrap_or_else(|| NOT_RECORDED.into()) }
                        Fact { name: "Brand", value: e.brand.clone().unwrap_or_else(|| NOT_RECORDED.into()) }
                        Fact { name: "Serial or batch number", value: e.serial_or_batch.clone().unwrap_or_else(|| NOT_RECORDED.into()) }
                        Fact { name: "Status", value: e.status.clone().unwrap_or_else(|| NOT_RECORDED.into()) }
                        Fact { name: "Quantity", value: if e.tracked { "Tracked as one device".to_string() } else { format!("{} (a batch, not tracked as one device)", e.quantity.unwrap_or_default()) } }
                        Fact { name: "Installed", value: day(e.install_date) }
                        Fact { name: "End of life", value: day(e.eol_date) }
                        Fact { name: "Expected lifespan", value: d.lifespan_days.map(|n| format!("{n} days")).unwrap_or_else(|| NOT_RECORDED.into()) }
                        Fact { name: "Installed by", value: d.installed_by.clone() }
                    }
                    if !d.notes.trim().is_empty() { p { class: "text-sm pt-3", "data-testid": "res-eq-notes", "{d.notes}" } }
                }
                section { class: "card p-4 space-y-1", "data-testid": "res-eq-parts",
                    p { class: "font-semibold", "Parts" }
                    if d.parts.is_empty() { p { class: "text-sm text-muted", "No parts are listed." } }
                    ul { class: "list-disc pl-5 text-sm",
                        for (i, p) in d.parts.iter().enumerate() { if let Some(n) = part_name(p) { li { key: "{i}", "{n}" } } }
                    }
                }
                section { class: "card p-4 space-y-2", "data-testid": "res-eq-history",
                    p { class: "font-semibold", "History, newest first" }
                    if d.events.is_empty() { p { class: "text-sm text-muted", "Nothing has been logged for this equipment." } }
                    ul { class: "divide-y divide-line text-sm",
                        for ev in d.events.iter() {
                            li { key: "{ev.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-eq-event-row", "data-origin": "{ev.origin}",
                                span { class: "font-medium", "{event_words(ev)}" }
                                span { class: "tabular text-muted", "{event_when(ev)}" }
                                if ev.origin == "import" { span { class: "pill bg-hover text-muted", "Imported" } }
                                span { class: "text-muted", "{ev.actor}" }
                                if !ev.note.trim().is_empty() { span { class: "text-muted", "{ev.note}" } }
                            }
                        }
                    }
                }
                section { class: "card p-4 space-y-2", "data-testid": "res-eq-tasks",
                    p { class: "font-semibold", "Linked tasks" }
                    if d.tasks.is_empty() { p { class: "text-sm text-muted", "No work tasks are linked to this equipment." } }
                    ul { class: "divide-y divide-line text-sm",
                        for t in d.tasks.iter() {
                            li { key: "{t.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3",
                                span { class: "font-medium", "{t.label.clone().unwrap_or_else(|| \"Task\".into())}" }
                                span { class: "tabular text-muted", "{date(t.order_date)}" }
                                if let Some(s) = t.status.clone() { span { class: "pill bg-hover text-muted", "{s}" } }
                                if let Some(a) = t.equipment_action.clone() { span { class: "text-muted", "{a}" } }
                                if let Some(o) = t.work_order_id { Link { to: Route::MaintResidentialOrder { id: o }, class: "btn-ghost text-sm", "Open the work order" } }
                            }
                        }
                    }
                }
                section { class: "card p-4 space-y-2", "data-testid": "res-eq-replacements",
                    p { class: "font-semibold", "Replacement requests" }
                    if d.replacements.is_empty() { p { class: "text-sm text-muted", "No replacement has been requested." } }
                    ul { class: "divide-y divide-line text-sm",
                        for r in d.replacements.iter() {
                            {
                                let scope = format!("{}{}", r.scope.clone().unwrap_or_else(|| "Scope not recorded".into()), r.part_name.clone().map(|p| format!(" ({p})")).unwrap_or_default());
                                rsx! {
                            li { key: "{r.id}", class: "py-1.5 flex flex-wrap items-baseline gap-x-3", "data-testid": "res-eq-replacement",
                                {stage_pill(r.stage, &r.origin)}
                                span { class: "text-muted", "{scope}" }
                                span { class: "tabular text-muted", "{moment(r.submitted_at)}" }
                                Link { to: Route::MaintResidentialReplacement { id: r.id }, class: "btn-ghost text-sm", "data-testid": "res-eq-replacement-open", "Open" }
                            }
                                }
                            }
                        }
                    }
                }
                if editing() {
                    EquipmentModal { zone: e.zone_id, editing: Some(d.clone()), on_close: move |changed: bool| { editing.set(false); if changed { data.restart(); } } }
                }
                if logging() { EventModal { id, zone: e.zone_id, on_close: move |changed: bool| { logging.set(false); if changed { data.restart(); } } } }
                if replacing() { ReplaceModal { id, on_close: move |_| replacing.set(false) } }
                if retiring() { RetireModal { id, version: e.version, on_close: move |changed: bool| { retiring.set(false); if changed { data.restart(); } } } }
            }
        }
    };
    rsx! {
        div { class: "space-y-3 rise-in", "data-testid": "res-eq-item-page",
            ResidentialNav { current: "equipment" }
            Link { to: Route::MaintResidentialEquipment {}, class: "btn-ghost text-sm no-print", "data-testid": "res-eq-back", Icon { name: "chevron-left", size: 14 } "All equipment" }
            {body}
        }
    }
}

#[component]
fn Fact(name: &'static str, value: String) -> Element {
    rsx! { div { dt { class: "text-muted", "{name}" } dd { "{value}" } } }
}

fn event_words(e: &AssetEventRow) -> String {
    let action = e.action.clone().unwrap_or_else(|| "Action not recorded".into());
    match e.custom_action.as_deref().filter(|c| !c.trim().is_empty()) {
        Some(c) => format!("{action}: {c}"),
        None => action,
    }
}

/// An imported event keeps the date text of the export when it had no usable date.
fn event_when(e: &AssetEventRow) -> String {
    match (e.at, e.at_raw.as_deref().filter(|r| !r.trim().is_empty())) {
        (Some(t), _) => moment(Some(t)),
        (None, Some(raw)) => raw.to_string(),
        (None, None) => NOT_RECORDED.into(),
    }
}

/// A new unit points back to the record it replaced.
#[component]
fn ReplacesLink(old: Uuid) -> Element {
    rsx! {
        p { class: "card px-4 py-2 text-sm", "data-testid": "res-eq-replaces",
            "This unit replaced "
            Link { to: Route::MaintResidentialEquipmentItem { id: old }, class: "underline", "data-testid": "res-eq-replaces-link", "the earlier record" }
        }
    }
}

// ------------------------------------------------------------------ actions

#[derive(Clone, PartialEq, Deserialize)]
struct Orders {
    items: Vec<WorkOrderView>,
}

#[component]
fn EventModal(id: Uuid, zone: Option<Uuid>, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let lookups = use_lookups();
    let mut action = use_signal(|| ASSET_ACTIONS[0].to_string());
    let mut custom = use_signal(String::new);
    let mut note = use_signal(String::new);
    let mut order = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let orders = use_resource(move || async move {
        match zone {
            Some(z) => api::get::<Orders>(&format!("{BASE}/work-orders?zone={z}&origin=native&limit=100")).await.map(|o| o.items).unwrap_or_default(),
            None => vec![],
        }
    });
    let l = looked(lookups);
    let list = (*orders.read()).clone().unwrap_or_default();
    let other = action() == "other";
    let ready = !other || !custom().trim().is_empty();
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            let req = EventNew { action: action(), custom_action: if action() == "other" { custom() } else { String::new() }, note: note(), work_order_id: order().parse().ok() };
            match api::post::<_, AssetEventRow>(&format!("{BASE}/equipment/{id}/events"), &req).await {
                Ok(_) => {
                    app.success("Event recorded");
                    on_close.call(true);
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
    rsx! {
        Modal { title: "Record an event", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-event-form",
                div {
                    label { class: "label", r#for: "res-event-action", "What happened" }
                    select { id: "res-event-action", class: "field", "data-testid": "res-event-action", value: "{action}", onchange: move |e| action.set(e.value()),
                        for a in ASSET_ACTIONS { option { key: "{a}", value: "{a}", "{a}" } }
                    }
                }
                if other {
                    div {
                        label { class: "label", r#for: "res-event-custom", "Describe it" }
                        input { id: "res-event-custom", class: "field", "data-testid": "res-event-custom", value: "{custom}", oninput: move |e| custom.set(e.value()) }
                    }
                }
                div {
                    label { class: "label", r#for: "res-event-note", "Note" }
                    textarea { id: "res-event-note", class: "field", rows: "3", "data-testid": "res-event-note", value: "{note}", oninput: move |e| note.set(e.value()) }
                }
                div {
                    label { class: "label", r#for: "res-event-order", "Work order (optional)" }
                    select { id: "res-event-order", class: "field", "data-testid": "res-event-order", value: "{order}", onchange: move |e| order.set(e.value()),
                        option { value: "", "None" }
                        for o in list { option { key: "{o.id}", value: "{o.id}", "{date(o.scheduled_date)} \u{b7} {l.activity(o.activity_type_id)}" } }
                    }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-event-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-event-save", disabled: busy() || !ready, onclick: save, "Record" }
                }
            }
        }
    }
}

#[component]
fn ReplaceModal(id: Uuid, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let mut scope = use_signal(|| ReplacementScope::Whole.key().to_string());
    let mut part = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let whole = scope() == ReplacementScope::Whole.key();
    let ready = !reason().trim().is_empty() && (whole || !part().trim().is_empty());
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            let whole = scope() == ReplacementScope::Whole.key();
            let req = ReplacementNew { device_id: id, scope: if whole { ReplacementScope::Whole } else { ReplacementScope::Part }, part_name: if whole { None } else { opt(&part()) }, reason: reason().trim().to_string() };
            match api::post::<_, ReplacementRow>(&format!("{BASE}/replacements"), &req).await {
                Ok(r) => {
                    app.success("Replacement requested. It still needs a decision.");
                    on_close.call(true);
                    nav.push(Route::MaintResidentialReplacement { id: r.id });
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
    rsx! {
        Modal { title: "Request a replacement", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-replace-form",
                div {
                    label { class: "label", r#for: "res-replace-scope", "What needs replacing" }
                    select { id: "res-replace-scope", class: "field", "data-testid": "res-replace-scope", value: "{scope}", onchange: move |e| scope.set(e.value()),
                        option { value: "Whole", "The whole device" }
                        option { value: "Part", "One part" }
                    }
                }
                if !whole {
                    div {
                        label { class: "label", r#for: "res-replace-part", "Which part" }
                        input { id: "res-replace-part", class: "field", "data-testid": "res-replace-part", value: "{part}", oninput: move |e| part.set(e.value()) }
                    }
                }
                div {
                    label { class: "label", r#for: "res-replace-reason", "Why" }
                    textarea { id: "res-replace-reason", class: "field", rows: "3", "data-testid": "res-replace-reason", placeholder: "Required", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                    p { class: "hint", "A request is not a purchase: it still needs a decision, a purchase order and an installation." }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-replace-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-primary", "data-testid": "res-replace-save", disabled: busy() || !ready, onclick: save, "Request" }
                }
            }
        }
    }
}

#[component]
fn RetireModal(id: Uuid, version: i32, on_close: EventHandler<bool>) -> Element {
    let app = use_app();
    let mut reason = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(String::new);
    let save = move |_| {
        spawn(async move {
            busy.set(true);
            error.set(String::new());
            match api::post::<_, EquipmentRow>(&format!("{BASE}/equipment/{id}/retire"), &RetireRequest { version, reason: reason().trim().to_string() }).await {
                Ok(_) => {
                    app.success("Retired. The record and its history stay.");
                    on_close.call(true);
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
    rsx! {
        Modal { title: "Retire this equipment", on_close: move |_| on_close.call(false),
            div { class: "space-y-3", "data-testid": "res-retire-form",
                div {
                    label { class: "label", r#for: "res-retire-reason", "Why is it retired" }
                    textarea { id: "res-retire-reason", class: "field", rows: "3", "data-testid": "res-retire-reason", placeholder: "Required", value: "{reason}", oninput: move |e| reason.set(e.value()) }
                    p { class: "hint", "The record stays with its history. It takes no new events afterwards." }
                }
                if !error().is_empty() { p { class: "text-sm text-ink", role: "alert", "data-testid": "res-retire-error", "{error}" } }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(false), "Cancel" }
                    button { class: "btn-danger", "data-testid": "res-retire-save", disabled: busy() || reason().trim().is_empty(), onclick: save, "Retire" }
                }
            }
        }
    }
}

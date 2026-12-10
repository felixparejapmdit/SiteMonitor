//! Service 5's Daily Assignment Encoder: Today (update and re-issue today's job
//! orders mid-day) or Tomorrow (encode the schedule ahead), then encode by Group
//! Slip (one project group's paper slip at a time, with zone quick-fill, progress
//! and job-order printing), Grid (everyone, grouped, 50 per page) or Card (one
//! person at a time).

use std::collections::{BTreeMap, HashMap, HashSet};

use dioxus::prelude::*;
use serde_json::{json, Value};
use shared::api::WorkerStatusRequest;
use shared::*;
use uuid::Uuid;

use crate::api;
use crate::components::ui::{EmptyState, Icon};
use crate::services::sync::{self, Outcome};
use crate::state::{use_app, AppState, ToastTone};
use crate::util;
use crate::views::job_orders;
use crate::views::personnel::REFRESH as WORKERS_CHANGED;
use crate::views::workforce_ops::{s, use_records, use_workers};
use crate::views::workforce_print::PrintTab;

const PAGE: usize = 50;
const FIELDS: [&str; 3] = ["area", "project", "specificTask"];
const KBD: &str = "ml-1 text-[10px] opacity-70";

/// Service 5's names for the three statuses.
pub fn legacy(s: WorkerStatus) -> &'static str {
    match s {
        WorkerStatus::Present => "Present",
        WorkerStatus::Absent => "Absent",
        WorkerStatus::OnPass => "Passes",
    }
}

/// What the encoder shows for a person (Service 5 `getWorkerEncoderState`).
#[derive(Clone, PartialEq, Debug)]
pub struct EncState {
    pub status: String,
    pub reason: String,
    pub area: String,
    pub project: String,
    pub task: String,
    pub assigned: bool,
}

pub fn state_of(w: &Worker, tomorrow: bool) -> EncState {
    if tomorrow {
        if !w.tomorrow_status.is_empty() || !w.tomorrow.is_empty() || !w.tomorrow_area.is_empty() {
            return EncState {
                status: if w.tomorrow_status.is_empty() { "Present".into() } else { w.tomorrow_status.clone() },
                reason: w.tomorrow_reason.clone(),
                area: w.tomorrow_area.clone(),
                project: w.tomorrow_project.clone(),
                task: w.tomorrow.clone(),
                assigned: true,
            };
        }
        return EncState { status: legacy(w.status).into(), reason: w.remarks.clone(), area: w.area.clone(), project: w.project.clone(), task: w.task.clone(), assigned: false };
    }
    EncState { status: legacy(w.status).into(), reason: w.remarks.clone(), area: w.area.clone(), project: w.project.clone(), task: w.task.clone(), assigned: w.assigned_today }
}

fn get(st: &EncState, field: &str) -> String {
    match field {
        "area" => st.area.clone(),
        "project" => st.project.clone(),
        "specificTask" => st.task.clone(),
        "status" => st.status.clone(),
        _ => String::new(),
    }
}

fn next_status(s: &str) -> &'static str {
    match s {
        "Present" => "Absent",
        "Absent" => "Passes",
        _ => "Present",
    }
}

fn tomorrow_iso() -> String {
    (chrono::Local::now() + chrono::Duration::days(1)).format("%Y-%m-%d").to_string()
}

/// Saves fields of one person the way Service 5's `encoderSaveField` does (several
/// at once from quick-fill, so they arrive together).
async fn save_fields(app: AppState, w: Worker, tomorrow: bool, changes: Vec<(&'static str, String)>, current: EncState) -> Result<(), String> {
    if tomorrow {
        let mut plan = json!({
            "date": tomorrow_iso(), "dailyStatus": current.status, "absentReason": current.reason, "area": current.area,
            "project": current.project, "specificTask": current.task, "isAssigned": true, "encodedAt": chrono::Utc::now().to_rfc3339(),
        });
        for (field, val) in &changes {
            plan[if *field == "status" { "dailyStatus" } else { *field }] = json!(val);
        }
        return match sync::mutate::<_, Value>(app, "Tomorrow's schedule", "PUT", format!("/workers/{}/profile", w.id), &json!({ "tomorrowAssignment": plan })).await {
            Outcome::Saved(_) | Outcome::Queued => Ok(()),
            Outcome::Failed(e) => Err(e),
        };
    }
    let mut body = serde_json::Map::new();
    for (field, val) in changes {
        if field == "status" {
            let req = WorkerStatusRequest { status: WorkerStatus::from_legacy(&val), reason: current.reason.clone() };
            api::put::<_, Worker>(&format!("/workers/{}/status", w.id), &req).await.map_err(|e| e.message())?;
        } else {
            body.insert(if field == "specificTask" { "specific_task".into() } else { field.into() }, json!(val));
        }
    }
    if body.is_empty() {
        return Ok(());
    }
    api::put::<_, Worker>(&format!("/workers/{}/assignment", w.id), &Value::Object(body)).await.map(|_| ()).map_err(|e| e.message())
}

/// Quick-fill's zones as (id, full label, name): the map's top-level areas, or
/// the areas inside the estate when the map is drawn as one estate outline.
fn zones_of(flat: &[util::FlatArea]) -> Vec<(Uuid, String, String)> {
    let roots = flat.iter().filter(|a| a.depth == 0 && !a.area.is_archived).count();
    let depth = usize::from(roots == 1);
    flat.iter()
        .filter(|a| a.depth == depth && util::path_to(flat, a.area.id).iter().all(|p| !p.area.is_archived))
        .map(|a| (a.area.id, util::area_path_label(flat, a.area.id), a.area.name.clone()))
        .collect()
}

/// A zone's live sub-zones as (full label, label inside the zone), in map order.
fn sub_zones(flat: &[util::FlatArea], zone: Uuid) -> Vec<(String, String)> {
    flat.iter()
        .filter_map(|a| {
            let path = util::path_to(flat, a.area.id);
            let at = path.iter().position(|p| p.area.id == zone)?;
            (at + 1 < path.len() && path.iter().all(|p| !p.area.is_archived)).then(|| {
                let names: Vec<&str> = path.iter().map(|p| p.area.name.as_str()).collect();
                (names.join(" › "), names[at + 1..].join(" › "))
            })
        })
        .collect()
}

#[component]
pub fn Encoder() -> Element {
    let app = use_app();
    let workers = use_workers();
    let signatories = use_records("signatories");
    // Today: update and re-issue today's job orders mid-day. Tomorrow: encode ahead.
    let mut day = use_signal(|| "today");
    let mut view = use_signal(|| "slip");
    let mut group_filter = use_signal(String::new);
    let mut slip = use_signal(String::new);
    let mut slip_q = use_signal(String::new);
    let mut page = use_signal(|| 0usize);
    let mut card = use_signal(|| 0usize);
    let mut modified = use_signal(HashSet::<Uuid>::new);
    // Edits shown at once, before the list reloads: (person, field) → value.
    let mut local = use_signal(HashMap::<(Uuid, &'static str), String>::new);
    // Typed but not saved yet (the field still has focus); never read while
    // rendering, so typing doesn't redraw the encoder.
    let mut drafts = use_signal(HashMap::<(Uuid, &'static str), (Worker, String)>::new);
    let mut m_zone = use_signal(|| None::<Uuid>);
    let mut m_area = use_signal(String::new);
    let mut m_project = use_signal(String::new);
    let mut m_task = use_signal(String::new);
    let mut overwrite = use_signal(|| false);
    let mut printing = use_signal(|| None::<(&'static str, String, &'static str)>);
    // Edit info: the Personnel editor, for the people the encoder lists (ManageWorkforce, as the editor needs).
    let mut editing = use_signal(|| None::<Worker>);
    let edits = app.can(Permission::ManageWorkforce);

    let tomorrow = day() == "tomorrow";
    let today = chrono::Local::now().date_naive();
    let days = [("today", "Today", today), ("tomorrow", "Tomorrow", today + chrono::Duration::days(1))].map(|(k, l, d)| (k, l, d.format("%a, %b %-d").to_string()));
    let mut people: Vec<Worker> = workers.read().clone().unwrap_or_default().into_iter().filter(|w| !w.archived).collect();
    people.sort_by_key(|w| (w.project_group.to_lowercase(), w.name.to_lowercase()));
    let state = move |w: &Worker| {
        let mut st = state_of(w, tomorrow);
        let l = local.read();
        for f in FIELDS.iter().chain(["status"].iter()) {
            if let Some(v) = l.get(&(w.id, *f)) {
                match *f {
                    "area" => st.area = v.clone(),
                    "project" => st.project = v.clone(),
                    "specificTask" => st.task = v.clone(),
                    _ => st.status = v.clone(),
                }
            }
        }
        st
    };
    let mut save_many = move |w: Worker, changes: Vec<(&'static str, String)>| {
        let current = state(&w);
        let changes: Vec<(&'static str, String)> = changes.into_iter().filter(|(f, v)| get(&current, f) != *v).collect();
        if changes.is_empty() {
            return;
        }
        for (f, v) in &changes {
            local.write().insert((w.id, *f), v.clone());
        }
        modified.write().insert(w.id);
        spawn(async move {
            match save_fields(app, w, tomorrow, changes, current).await {
                Ok(_) => *WORKERS_CHANGED.write() += 1,
                Err(e) => app.error(e),
            }
        });
    };
    let mut save = move |w: Worker, field: &'static str, val: String| save_many(w, vec![(field, val)]);
    // Saves whatever is typed but not saved yet, before moving on.
    let mut flush = move || {
        let pending: Vec<((Uuid, &'static str), (Worker, String))> = drafts.write().drain().collect();
        let mut by: Vec<(Worker, Vec<(&'static str, String)>)> = Vec::new();
        for ((id, f), (w, v)) in pending {
            match by.iter_mut().find(|(x, _)| x.id == id) {
                Some((_, c)) => c.push((f, v)),
                None => by.push((w, vec![(f, v)])),
            }
        }
        for (w, changes) in by {
            save_many(w, changes);
        }
    };
    let mut groups: Vec<String> = people.iter().map(|w| w.project_group.clone()).filter(|g| !g.trim().is_empty()).collect();
    groups.sort_by_key(|g| g.to_lowercase());
    groups.dedup();
    let filtered: Vec<Worker> = people.iter().filter(|w| group_filter().is_empty() || w.project_group == group_filter()).cloned().collect();
    let areas = crate::views::workforce_ops::work_area_choices(app, people.iter().map(|w| w.area.clone()).collect());
    let mut projects: Vec<String> = people.iter().map(|w| w.project.clone()).filter(|x| !x.is_empty()).collect();
    projects.sort();
    projects.dedup();
    let job_kind: &'static str = if tomorrow { "tomorrow" } else { "jo" };
    let approver = job_orders::approves(app);
    // Quick-fill's zones: the map's top-level zones and, once one is chosen, its sub-zones.
    let flat = app.flat_areas();
    let zones = zones_of(&flat);
    let zone_label = m_zone().and_then(|z| zones.iter().find(|(id, ..)| *id == z)).map(|(_, l, _)| l.clone()).unwrap_or_default();
    let subs = m_zone().map(|z| sub_zones(&flat, z)).unwrap_or_default();

    // ----- Group slip
    let active = if slip().is_empty() || !groups.contains(&slip()) { groups.first().cloned().unwrap_or_default() } else { slip() };
    let encoded = |g: &str| -> (usize, usize) {
        let m: Vec<&Worker> = people.iter().filter(|w| w.project_group == g).collect();
        let done = m.iter().filter(|w| { let st = state(w); modified.read().contains(&w.id) || st.status != "Present" || (st.assigned && !st.task.is_empty()) }).count();
        (done, m.len())
    };
    let done_groups = groups.iter().filter(|g| { let (d, t) = encoded(g); t > 0 && d == t }).count();
    let slip_idx = groups.iter().position(|g| *g == active).unwrap_or(0);
    let members: Vec<Worker> = people.iter().filter(|w| w.project_group == active).cloned().collect();
    let sig_name = signatories
        .read()
        .clone()
        .unwrap_or_default()
        .iter()
        .find(|sg| sg["projectGroups"].as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(active.as_str()))))
        .map(|sg| s(sg, "name"))
        .unwrap_or_else(|| "Not assigned".into());
    let fill = {
        let members = members.clone();
        move || {
            let values = [("area", m_area()), ("project", m_project()), ("specificTask", m_task())];
            for w in &members {
                let st = state(w);
                if st.status == "Absent" {
                    continue;
                }
                let changes: Vec<(&'static str, String)> = values
                    .iter()
                    .filter(|(f, v)| !v.trim().is_empty() && (overwrite() || get(&st, f).trim().is_empty()))
                    .map(|(f, v)| (*f, v.trim().to_string()))
                    .collect();
                save_many(w.clone(), changes);
            }
        }
    };
    let next_slip = {
        let groups = groups.clone();
        move |step: i32| {
            flush();
            if groups.is_empty() {
                return;
            }
            let i = (slip_idx as i32 + step).clamp(0, groups.len() as i32 - 1) as usize;
            slip.set(groups[i].clone());
            m_zone.set(None);
            m_area.set(String::new());
            m_project.set(String::new());
            m_task.set(String::new());
        }
    };
    let mut open_print = move |g: String, by: &'static str| {
        flush();
        printing.set(Some((job_kind, g, by)));
        document::eval("setTimeout(() => document.querySelector('[data-testid=enc-print]')?.scrollIntoView({ behavior: 'smooth', block: 'start' }), 50)");
    };

    let field_input = move |w: Worker, f: &'static str, st: &EncState, list: &'static str| {
        let v = get(st, f);
        let disabled = st.status == "Absent";
        let typed = w.clone();
        rsx! {
            input { class: "field h-8 text-sm", list: "{list}", value: "{v}", disabled, "aria-label": "{f} for {w.name}", "data-testid": "enc-{f}",
                oninput: move |e: FormEvent| { drafts.write().insert((typed.id, f), (typed.clone(), e.value())); },
                onchange: move |e: FormEvent| { drafts.write().remove(&(w.id, f)); save(w.clone(), f, e.value()) },
                // ↑/↓ in a task: the previous or next person's task.
                onkeydown: move |e: KeyboardEvent| {
                    let step = match e.key() { Key::ArrowDown => 1, Key::ArrowUp => -1, _ => 0 };
                    if f == "specificTask" && step != 0 && e.modifiers().is_empty() {
                        e.prevent_default();
                        document::eval(&format!("(() => {{ const all = [...document.querySelectorAll('[data-testid=encoder] [data-testid=enc-specificTask]:not(:disabled)')]; const n = all[all.indexOf(document.activeElement) + ({step})]; if (n) {{ n.focus(); n.select(); }} }})()"));
                    }
                },
            }
        }
    };

    rsx! {
        div { class: "space-y-3", "data-testid": "encoder",
            onkeydown: {
                let mut fill = fill.clone();
                let mut next_slip = next_slip.clone();
                move |e: KeyboardEvent| {
                    let m = e.modifiers();
                    let key = e.key();
                    let letter = |c: &str| matches!(&key, Key::Character(k) if k.eq_ignore_ascii_case(c));
                    if m.alt() && letter("a") { e.prevent_default(); fill(); }
                    // Alt+← is also the browser's Back.
                    else if m.alt() && key == Key::ArrowRight { e.prevent_default(); next_slip(1); }
                    else if m.alt() && key == Key::ArrowLeft { e.prevent_default(); next_slip(-1); }
                    else if m.ctrl() && key == Key::Enter { e.prevent_default(); next_slip(1); }
                    else if m.ctrl() && m.shift() && letter("s") {
                        e.prevent_default();
                        flush();
                        app.toast(ToastTone::Success, "Changes saved", Some("Every change also saves as you leave a field.".into()));
                    }
                }
            },
            datalist { id: "enc-areas", for a in areas.iter() { option { key: "{a}", value: "{a}" } } }
            datalist { id: "enc-projects", for p in projects.iter() { option { key: "{p}", value: "{p}" } } }
            div { class: "flex flex-wrap items-center gap-2",
                div { class: "inline-flex rounded-md border border-line p-0.5 bg-surface", role: "group", "aria-label": "Encode for",
                    for (key, label, date) in days {
                        button { key: "{key}",
                            class: if day() == key { "px-3 h-9 rounded text-sm bg-accent-soft text-accent-ink" } else { "px-3 h-9 rounded text-sm text-muted hover:text-ink" },
                            "aria-pressed": day() == key, "data-testid": "encoder-{key}",
                            onclick: move |_| {
                                if day() != key {
                                    drafts.write().clear();
                                    local.write().clear();
                                    modified.write().clear();
                                    printing.set(None);
                                    day.set(key);
                                }
                            },
                            span { class: "font-semibold", "{label}" }
                            span { class: "ml-1.5", "{date}" }
                        }
                    }
                }
                if edits {
                    // Starts a job order: the slip view, cursor in the first field to fill.
                    button { class: "btn-primary h-9", "data-testid": "qa-create-jo",
                        onclick: move |_| {
                            view.set("slip");
                            document::eval("setTimeout(() => { const f = document.querySelector('[data-testid=enc-slip] select, [data-testid=enc-slip] input'); if (f) { f.focus(); f.scrollIntoView({ block: 'center' }); } }, 60)");
                        },
                        Icon { name: "plus" }
                        "Create Job Order"
                    }
                    crate::views::personnel::UpdateWorkerInfo { people: people.clone() }
                }
                span { class: "pill bg-tag-green-bg text-tag-green-text", "data-testid": "enc-updated", "Updated: {modified().len()}" }
                span { class: "flex-1" }
                select { class: "field w-auto h-9", "aria-label": "Group", "data-testid": "enc-group-filter", onchange: move |e| { group_filter.set(e.value()); page.set(0); card.set(0); },
                    option { value: "", "All groups" }
                    for g in groups.iter() { option { key: "{g}", value: "{g}", selected: group_filter() == *g, "{g}" } }
                }
                div { class: "flex rounded-lg border border-line overflow-hidden", role: "group",
                    for (v, l) in [("slip", "Group slip"), ("grid", "Grid"), ("card", "Card")] {
                        button { key: "{v}", class: if view() == v { "px-3 h-9 text-sm chip-on" } else { "px-3 h-9 text-sm hover:bg-hover" }, "aria-pressed": view() == v, "data-testid": "enc-view-{v}", onclick: move |_| view.set(v), "{l}" }
                    }
                }
            }
            match view() {
                "slip" => rsx! {
                    if groups.is_empty() {
                        div { class: "card", EmptyState { icon: "users", title: "No project groups", body: "Assign people to project groups to use the group slip encoder." } }
                    } else {
                        div { class: "grid lg:grid-cols-[16rem_1fr] gap-3",
                            aside { class: "card p-3 space-y-2", "data-testid": "enc-slip-list",
                                input { class: "field h-8", r#type: "search", placeholder: "Filter group slips…", "data-testid": "enc-slip-search", value: "{slip_q}", oninput: move |e| slip_q.set(e.value()) }
                                p { class: "text-xs text-muted", "Groups encoded: {done_groups} / {groups.len()}" }
                                div { class: "h-1.5 rounded bg-hover overflow-hidden", div { class: "h-full bg-accent", style: "width: {done_groups * 100 / groups.len().max(1)}%" } }
                                div { class: "max-h-[28rem] overflow-y-auto space-y-0.5",
                                    for g in groups.iter().filter(|g| slip_q().is_empty() || g.to_lowercase().contains(&slip_q().to_lowercase())) {
                                        {
                                            let (d, t) = encoded(g);
                                            let g2 = g.clone();
                                            rsx! {
                                                button { key: "{g}", class: if *g == active { "w-full flex justify-between gap-2 px-2 py-1.5 rounded text-sm text-left bg-accent-soft font-medium" } else { "w-full flex justify-between gap-2 px-2 py-1.5 rounded text-sm text-left hover:bg-hover" },
                                                    "data-testid": "enc-slip-item", onclick: move |_| slip.set(g2.clone()),
                                                    span { class: "truncate", "{g}" }
                                                    span { class: if d == t { "text-tag-green-text tabular" } else { "text-muted tabular" }, if d == t { "✓ " } "{d}/{t}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            section { class: "card p-4 space-y-3 min-w-0", "data-testid": "enc-slip",
                                div { class: "flex flex-wrap items-center gap-2",
                                    p { class: "font-semibold", "{active}" span { class: "text-muted font-normal", " ({members.len()} members)" } }
                                    span { class: "pill bg-tag-gray-bg text-tag-gray-text", "Signatory: {sig_name}" }
                                    span { class: "flex-1" }
                                    if !approver {
                                        span { class: "text-xs text-muted", "data-testid": "enc-needs-approval", "Printing needs an approver's OK" }
                                    }
                                    button { class: "btn-secondary h-8", "data-testid": "enc-print-this", onclick: { let a = active.clone(); move |_| open_print(a.clone(), "group") }, Icon { name: "archive" } "This group" }
                                    button { class: "btn-secondary h-8", "data-testid": "enc-print-groups", onclick: move |_| open_print(String::new(), "group"), Icon { name: "archive" } "Print group JOs" }
                                    button { class: "btn-primary h-8", "data-testid": "enc-print-signatory", onclick: move |_| open_print(String::new(), "signatory"), Icon { name: "archive" } "Print all (by signatory)" }
                                }
                                div { class: "rounded-lg bg-accent-soft/50 p-3 space-y-2",
                                    p { class: "text-sm font-medium", "Group quick-fill " span { class: "text-muted font-normal", "(choose the zone and sub-zone or type an area, then the project and task, once; adjust people below)" } }
                                    div { class: "grid gap-2 sm:grid-cols-2 xl:grid-cols-5",
                                        if !zones.is_empty() {
                                            select { class: "field h-9", "aria-label": "Zone", "data-testid": "enc-master-zone",
                                                onchange: {
                                                    let zones = zones.clone();
                                                    move |e: FormEvent| {
                                                        let z = e.value().parse::<Uuid>().ok();
                                                        m_zone.set(z);
                                                        m_area.set(z.and_then(|z| zones.iter().find(|(id, ..)| *id == z)).map(|(_, l, _)| l.clone()).unwrap_or_default());
                                                    }
                                                },
                                                option { value: "", selected: m_zone().is_none(), "Zone…" }
                                                for (id, _, name) in zones.iter() { option { key: "{id}", value: "{id}", selected: m_zone() == Some(*id), "{name}" } }
                                            }
                                            select { class: "field h-9", "aria-label": "Sub-zone", "data-testid": "enc-master-subzone", disabled: subs.is_empty(),
                                                onchange: { let whole = zone_label.clone(); move |e: FormEvent| m_area.set(if e.value().is_empty() { whole.clone() } else { e.value() }) },
                                                option { value: "", selected: m_area() == zone_label, if m_zone().is_some() { "Whole zone" } else { "Sub-zone…" } }
                                                for (full, inside) in subs.iter() { option { key: "{full}", value: "{full}", selected: m_area() == *full, "{inside}" } }
                                            }
                                        }
                                        input { class: "field h-9", list: "enc-areas", placeholder: "Common area", "aria-label": "Common area", "data-testid": "enc-master-area", value: "{m_area}", oninput: move |e| m_area.set(e.value()) }
                                        input { class: "field h-9", list: "enc-projects", placeholder: "Common project", "aria-label": "Common project", "data-testid": "enc-master-project", value: "{m_project}", oninput: move |e| m_project.set(e.value()) }
                                        input { class: "field h-9", placeholder: "Common task", "aria-label": "Common task", "data-testid": "enc-master-task", value: "{m_task}", oninput: move |e| m_task.set(e.value()) }
                                    }
                                    div { class: "flex flex-wrap items-center gap-3",
                                        button { class: "btn-primary h-9", "data-testid": "enc-fill", onclick: { let mut fill = fill.clone(); move |_| fill() }, "Fill group" kbd { class: KBD, "Alt+A" } }
                                        label { class: "flex items-center gap-1.5 text-sm", input { r#type: "checkbox", class: "w-4 h-4 accent-accent", "data-testid": "enc-overwrite", checked: overwrite(), onchange: move |e| overwrite.set(e.checked()) } "Overwrite existing" }
                                    }
                                }
                                div { class: "overflow-x-auto",
                                    table { class: "w-full text-sm",
                                        thead { tr { class: "text-left text-muted", th { class: "p-1.5", "Status" } th { class: "p-1.5", "Worker & trade" } th { class: "p-1.5", "Area" } th { class: "p-1.5", "Project" } th { class: "p-1.5", "Specific task" } th { class: "p-1.5", "✓" } } }
                                        tbody {
                                            for w in members.iter().cloned() {
                                                {
                                                    let st = state(&w);
                                                    let done = modified().contains(&w.id) || (st.assigned && !st.task.is_empty());
                                                    let tone = match st.status.as_str() { "Present" => "bg-tag-green-bg text-tag-green-text", "Absent" => "bg-tag-red-bg text-tag-red-text", _ => "bg-tag-amber-bg text-tag-amber-text" };
                                                    let cur = st.status.clone();
                                                    rsx! {
                                                        tr { key: "{w.id}", class: "border-t border-line align-top", "data-testid": "enc-slip-row",
                                                            td { class: "p-1.5",
                                                                button { class: "pill {tone} cursor-pointer", "data-testid": "enc-status", "aria-label": "Status of {w.name}: {cur} (click to change)",
                                                                    onclick: { let w = w.clone(); let cur = cur.clone(); move |_| save(w.clone(), "status", next_status(&cur).to_string()) }, "{cur}" }
                                                            }
                                                            td { class: "p-1.5",
                                                                if edits {
                                                                    button { class: "text-left hover:underline", "data-testid": "enc-worker-name", title: "Edit info",
                                                                        onclick: { let w = w.clone(); move |_| editing.set(Some(w.clone())) },
                                                                        p { class: "font-medium", "{w.name}" } p { class: "text-xs text-muted", "#{w.a_number} · {w.trade}" }
                                                                    }
                                                                    button { class: "btn-ghost h-7 px-1.5 text-xs", "data-testid": "enc-edit-info", "aria-label": "Edit info for {w.name}",
                                                                        onclick: { let w = w.clone(); move |_| editing.set(Some(w.clone())) }, Icon { name: "edit", size: 14 } "Edit info" }
                                                                } else {
                                                                    p { class: "font-medium", "{w.name}" } p { class: "text-xs text-muted", "#{w.a_number} · {w.trade}" }
                                                                }
                                                            }
                                                            td { class: "p-1.5", {field_input(w.clone(), "area", &st, "enc-areas")} }
                                                            td { class: "p-1.5", {field_input(w.clone(), "project", &st, "enc-projects")} }
                                                            td { class: "p-1.5", {field_input(w.clone(), "specificTask", &st, "")} }
                                                            td { class: "p-1.5 text-center", if done { span { class: "text-tag-green-text", "✓" } } else { span { class: "text-muted", "-" } } }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                div { class: "flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-line",
                                    button { class: "btn-secondary h-9", "data-testid": "enc-slip-prev", disabled: slip_idx == 0, onclick: { let mut n = next_slip.clone(); move |_| n(-1) },
                                        "← Previous slip" kbd { class: KBD, "Alt+←" } }
                                    span { class: "text-xs text-muted", "data-testid": "enc-slip-pos", "Slip {slip_idx + 1} of {groups.len()} · {active}" }
                                    button { class: "btn-primary h-9", "data-testid": "enc-slip-next", onclick: { let mut n = next_slip.clone(); move |_| n(1) },
                                        if slip_idx + 1 >= groups.len() { "Save & finish" } else { "Save & next slip →" }
                                        kbd { class: KBD, "Ctrl+Enter" }
                                    }
                                }
                            }
                        }
                    }
                },
                "grid" => {
                    let total_pages = filtered.len().div_ceil(PAGE).max(1);
                    let pg = page().min(total_pages - 1);
                    let mut grouped: BTreeMap<String, Vec<Worker>> = BTreeMap::new();
                    for w in filtered.iter().skip(pg * PAGE).take(PAGE) {
                        grouped.entry(if w.project_group.is_empty() { "Unassigned".into() } else { w.project_group.clone() }).or_default().push(w.clone());
                    }
                    rsx! {
                        div { class: "card overflow-x-auto", "data-testid": "enc-grid",
                            if filtered.is_empty() { p { class: "p-4 text-sm text-muted", "No workers match the current filter." } }
                            table { class: "w-full text-sm",
                                thead { tr { class: "text-left text-muted", th { class: "p-1.5", "Name" } th { class: "p-1.5", "Trade" } th { class: "p-1.5", "Area" } th { class: "p-1.5", "Project" } th { class: "p-1.5", "Task" } th { class: "p-1.5" } } }
                                for (g, list) in grouped {
                                    tbody { key: "{g}",
                                        tr { td { colspan: "6", class: "px-1.5 pt-3 pb-1 font-semibold", "{g} " span { class: "text-muted font-normal", "({list.len()})" } } }
                                        for w in list {
                                            {
                                                let st = state(&w);
                                                let badge = if modified().contains(&w.id) { "✓" } else if st.assigned && !st.area.is_empty() && !st.project.is_empty() && !st.task.is_empty() { "📋" } else { "" };
                                                rsx! {
                                                    tr { key: "{w.id}", class: if modified().contains(&w.id) { "bg-tag-green-bg/40" } else { "" }, "data-testid": "enc-grid-row",
                                                        td { class: "p-1.5 whitespace-nowrap",
                                                            if edits {
                                                                button { class: "text-left hover:underline", "data-testid": "enc-worker-name", title: "Edit info",
                                                                    onclick: { let w = w.clone(); move |_| editing.set(Some(w.clone())) }, "{w.name}" }
                                                                button { class: "btn-icon btn-ghost h-7 w-7 ml-1", "data-testid": "enc-edit-info", "aria-label": "Edit info for {w.name}", title: "Edit info",
                                                                    onclick: { let w = w.clone(); move |_| editing.set(Some(w.clone())) }, Icon { name: "edit", size: 14 } }
                                                            } else {
                                                                "{w.name}"
                                                            }
                                                        }
                                                        td { class: "p-1.5 text-muted", "{w.trade}" }
                                                        td { class: "p-1.5", {field_input(w.clone(), "area", &st, "enc-areas")} }
                                                        td { class: "p-1.5", {field_input(w.clone(), "project", &st, "enc-projects")} }
                                                        td { class: "p-1.5", {field_input(w.clone(), "specificTask", &st, "")} }
                                                        td { class: "p-1.5", "{badge}" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "flex items-center justify-center gap-3 p-3 text-sm",
                                button { class: "btn-secondary h-8", "data-testid": "enc-page-prev", disabled: pg == 0, onclick: move |_| page.set(pg.saturating_sub(1)), "← Prev" }
                                span { "Page {pg + 1} of {total_pages}" }
                                button { class: "btn-secondary h-8", "data-testid": "enc-page-next", disabled: pg + 1 >= total_pages, onclick: move |_| page.set(pg + 1), "Next →" }
                            }
                        }
                    }
                },
                _ => {
                    let total = filtered.len();
                    let i = card().min(total.saturating_sub(1));
                    match filtered.get(i).cloned() {
                        None => rsx! { div { class: "card p-4 text-sm text-muted", "No workers match the current filter." } },
                        Some(w) => {
                            let st = state(&w);
                            rsx! {
                                div { class: "card p-5 max-w-xl mx-auto space-y-4", "data-testid": "enc-card",
                                    div {
                                        p { class: "flex justify-between gap-2", strong { class: "text-lg", "{w.name}" } span { class: "text-sm text-muted", {if w.project_group.is_empty() { "Unassigned".to_string() } else { w.project_group.clone() }} } }
                                        p { class: "text-sm text-muted", {if w.trade.is_empty() { "No trade".to_string() } else { w.trade.clone() }} " · #{w.a_number}" }
                                        if edits {
                                            button { class: "btn-ghost h-8 px-2 mt-1 text-sm", "data-testid": "enc-edit-info", "aria-label": "Edit info for {w.name}",
                                                onclick: { let w = w.clone(); move |_| editing.set(Some(w.clone())) }, Icon { name: "edit", size: 14 } "Edit info" }
                                        }
                                    }
                                    if modified().contains(&w.id) { p { class: "text-sm text-tag-green-text", "✅ Saved" } } else if st.assigned { p { class: "text-sm text-muted", "📋 Already has an assignment" } }
                                    div { label { class: "label", "Area" } {field_input(w.clone(), "area", &st, "enc-areas")} }
                                    div { label { class: "label", "Project" } {field_input(w.clone(), "project", &st, "enc-projects")} }
                                    div { label { class: "label", "Task" } {field_input(w.clone(), "specificTask", &st, "")} }
                                    div { class: "flex items-center justify-between",
                                        button { class: "btn-secondary", "data-testid": "enc-card-prev", disabled: i == 0, onclick: move |_| card.set(i.saturating_sub(1)), "← Previous" }
                                        span { class: "text-sm text-muted", "{i + 1} of {total}" }
                                        button { class: "btn-primary", "data-testid": "enc-card-next", disabled: i + 1 >= total, onclick: move |_| card.set(i + 1), "Next →" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            p { class: "text-xs text-muted no-print", "data-testid": "enc-keys",
                "Alt+A fill group · Ctrl+Enter save & next slip · Alt+← / Alt+→ switch slip · ↑ / ↓ previous or next person's task · Tab next field · Ctrl+Shift+S save all. Every change also saves as you leave the field."
            }
            if let Some(w) = editing() {
                crate::views::personnel::WorkerModal { worker: Some(w), on_close: move |_| editing.set(None) }
            }
            if let Some((kind, g, by)) = printing() {
                section { class: "space-y-2 pt-4 border-t border-line", "data-testid": "enc-print",
                    div { class: "flex justify-between no-print", p { class: "font-semibold", "Job orders" } button { class: "btn-ghost h-8", onclick: move |_| printing.set(None), "Close" } }
                    PrintTab { key: "{kind}-{g}-{by}", initial: "jo", start_group: g, start_by: by,
                        date: (chrono::Local::now().date_naive() + chrono::Duration::days(if kind == "tomorrow" { 1 } else { 0 })).format("%Y-%m-%d").to_string() }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_pill_cycles_like_service5() {
        assert_eq!(next_status("Present"), "Absent");
        assert_eq!(next_status("Absent"), "Passes");
        assert_eq!(next_status("Passes"), "Present");
    }

    fn area(id: u128, parent: Option<u128>, depth: usize, name: &str, archived: bool) -> util::FlatArea {
        util::FlatArea {
            area: SpatialArea {
                id: Uuid::from_u128(id),
                base_map_id: Uuid::nil(),
                parent_id: parent.map(Uuid::from_u128),
                name: name.into(),
                zone_class: ZoneClass::Recreational,
                polygon_points: vec![],
                is_archived: archived,
            },
            status: AreaStatus::Optimal,
            status_reason: String::new(),
            executive_summary: None,
            depth,
            child_ids: vec![],
        }
    }

    #[test]
    fn quick_fill_offers_zones_then_their_live_sub_zones() {
        let flat = vec![
            area(1, None, 0, "Main", false),
            area(2, Some(1), 1, "South Wing", false),
            area(3, Some(2), 2, "Library", false),
            area(4, Some(1), 1, "Old Shed", true),
            area(5, None, 0, "Garden", false),
        ];
        let names: Vec<String> = zones_of(&flat).into_iter().map(|z| z.2).collect();
        assert_eq!(names, ["Main", "Garden"]);
        assert_eq!(
            sub_zones(&flat, Uuid::from_u128(1)),
            vec![("Main › South Wing".to_string(), "South Wing".to_string()), ("Main › South Wing › Library".to_string(), "South Wing › Library".to_string())]
        );
        assert!(sub_zones(&flat, Uuid::from_u128(5)).is_empty());
        // A map drawn as one estate outline: the zones are inside it.
        let estate = vec![area(9, None, 0, "Estate", false), area(1, Some(9), 1, "Zone 1-A", false), area(2, Some(1), 2, "H1", false)];
        assert_eq!(zones_of(&estate), vec![(Uuid::from_u128(1), "Estate › Zone 1-A".to_string(), "Zone 1-A".to_string())]);
        assert_eq!(sub_zones(&estate, Uuid::from_u128(1)), vec![("Estate › Zone 1-A › H1".to_string(), "H1".to_string())]);
    }
}

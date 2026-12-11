//! The Maintenance dashboard (its own page, below the overview): what's open in each
//! zone, what's being repaired, and today's inspection rounds, for the zones
//! this person may see. The server counts; this page arranges and colours.

use std::collections::HashSet;

use dioxus::prelude::*;
use shared::maint_alerts::{MaintBoard, ZoneHealth, ZoneLoad, REPAIR_STAGES};
use shared::maintenance::WorkStatus;
use shared::Worker;
use uuid::Uuid;

use super::{worker_name, MaintGate, ZoneFilter, EPOCH, ZONE_FILTER};
use crate::api;
use crate::components::ui::{EmptyState, Icon, Spinner};
use crate::views::workforce_ops::use_workers;
use crate::Route;

#[component]
pub fn DashboardPage() -> Element {
    rsx! { MaintGate { DashboardView {} } }
}

/// A zone with its sub-zones; `total` adds up the whole branch.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Branch {
    pub zone: ZoneLoad,
    pub total: ZoneLoad,
    /// This zone first, then every zone inside it (for the filtered lists;
    /// Work orders sends the first to the server).
    pub areas: Vec<Uuid>,
    pub children: Vec<Branch>,
}

/// The zones as a tree, worst first at every level. A zone whose parent isn't
/// listed (outside this person's reach) is a top-level row.
pub(crate) fn branches(zones: &[ZoneLoad]) -> Vec<Branch> {
    fn build(z: &ZoneLoad, zones: &[ZoneLoad], depth: usize) -> Branch {
        let mut children: Vec<Branch> = if depth > 16 { vec![] } else { zones.iter().filter(|c| c.parent_id == Some(z.area_id)).map(|c| build(c, zones, depth + 1)).collect() };
        worst_first(&mut children);
        let (mut total, mut areas) = (z.clone(), vec![z.area_id]);
        for c in &children {
            total.add(&c.total);
            areas.extend(&c.areas);
        }
        Branch { zone: z.clone(), total, areas, children }
    }
    let listed: HashSet<Uuid> = zones.iter().map(|z| z.area_id).collect();
    let mut top: Vec<Branch> = zones.iter().filter(|z| z.parent_id.is_none_or(|p| !listed.contains(&p))).map(|z| build(z, zones, 0)).collect();
    worst_first(&mut top);
    top
}

fn worst_first(v: &mut [Branch]) {
    let key = |b: &Branch| {
        let t = &b.total;
        (t.health(), t.urgent_concerns() + t.overdue + t.failed_checks(), t.open_concerns() + t.open_repairs() + t.missing)
    };
    v.sort_by(|a, b| key(b).cmp(&key(a)).then_with(|| a.zone.name.cmp(&b.zone.name)));
}

/// Dot, text and border classes (colours only through the tag tokens).
fn tone(h: ZoneHealth) -> (&'static str, &'static str, &'static str) {
    match h {
        ZoneHealth::Attention => ("bg-tag-red-text", "text-tag-red-text", "border-tag-red-text/30"),
        ZoneHealth::Pending => ("bg-tag-amber-text", "text-tag-amber-text", "border-tag-amber-text/30"),
        ZoneHealth::Clear => ("bg-tag-green-text", "text-tag-green-text", "border-tag-green-text/30"),
    }
}

const NEUTRAL: (&str, &str, &str) = ("bg-tag-blue-text", "text-ink", "border-line");

fn health_label(h: ZoneHealth) -> &'static str {
    match h {
        ZoneHealth::Attention => "Needs attention",
        ZoneHealth::Pending => "Work pending",
        ZoneHealth::Clear => "All clear",
    }
}

fn stage_label(s: WorkStatus) -> &'static str {
    match s {
        WorkStatus::AwaitingAssessment => "To assess",
        WorkStatus::AwaitingMaterials => "Needs materials",
        WorkStatus::AwaitingApproval => "Needs approval",
        WorkStatus::AwaitingContractor => "Needs contractor",
        WorkStatus::Mitigated => "Mitigated",
        WorkStatus::AwaitingVerification => "To verify",
        WorkStatus::FailedVerification => "Failed check",
        s => s.label(),
    }
}

fn count(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[component]
fn DashboardView() -> Element {
    let workers = use_workers();
    let people = workers.read().clone().unwrap_or_default();
    let expanded = use_signal(HashSet::<Uuid>::new);
    let board = use_resource(move || async move {
        let _ = EPOCH();
        api::get::<MaintBoard>("/maintenance/zones").await.map_err(|e| e.message())
    });
    let body = match &*board.read() {
        None => rsx! { Spinner {} },
        Some(Err(e)) => rsx! { EmptyState { icon: "alert", title: "Couldn't load the dashboard", body: e.clone() } },
        Some(Ok(b)) => board_view(b, expanded, &people),
    };
    rsx! {
        div { class: "space-y-4 rise-in", "data-testid": "mx-dashboard",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Dashboard" }
                p { class: "text-[15px] text-muted", "Maintenance by zone: what's open, what's being repaired, and today's rounds." }
            }
            {body}
        }
    }
}

fn board_view(b: &MaintBoard, expanded: Signal<HashSet<Uuid>>, people: &[Worker]) -> Element {
    let nav = navigator();
    let mut all = ZoneLoad::default();
    for z in &b.zones {
        all.add(z);
    }
    let tree = branches(&b.zones);
    let gaps: Vec<String> = b.zones.iter().filter(|z| z.monitor.is_none()).map(|z| z.name.clone()).collect();

    // 1. The counts.
    let concerns_tone = tone(if all.urgent_concerns() > 0 {
        ZoneHealth::Attention
    } else if all.open_concerns() > 0 {
        ZoneHealth::Pending
    } else {
        ZoneHealth::Clear
    });
    let mut kpis = vec![
        ("Open concerns", all.open_concerns(), format!("{} P1/P2", all.urgent_concerns()), concerns_tone),
        ("Being repaired", all.being_repaired(), "Assigned or in progress".to_string(), NEUTRAL),
        ("Waiting on something", all.waiting(), "Materials, approval or a contractor".to_string(), if all.waiting() > 0 { tone(ZoneHealth::Pending) } else { NEUTRAL }),
        ("Overdue", all.overdue, "Past their target date".to_string(), if all.overdue > 0 { tone(ZoneHealth::Attention) } else { NEUTRAL }),
    ];
    if let Some(n) = b.incidents_open {
        kpis.push(("Open incidents", n, "Emergency response".to_string(), if n > 0 { tone(ZoneHealth::Attention) } else { NEUTRAL }));
    }
    let kpi_grid = if kpis.len() == 5 { "grid grid-cols-2 lg:grid-cols-5 gap-3" } else { "grid grid-cols-2 lg:grid-cols-4 gap-3" };

    // 3. The repair pipeline: failed checks red, waiting amber.
    let stages: Vec<(WorkStatus, i64, &str, &str)> = REPAIR_STAGES
        .iter()
        .zip(all.repairs)
        .map(|(s, n)| {
            let (_, text, border) = if n > 0 && *s == WorkStatus::FailedVerification {
                tone(ZoneHealth::Attention)
            } else if n > 0 && s.is_waiting() {
                tone(ZoneHealth::Pending)
            } else {
                NEUTRAL
            };
            (*s, n, text, border)
        })
        .collect();

    // 4. Today's rounds.
    let rounds = [
        ("due", "Inspections due today", all.due_today.to_string(), ""),
        ("back", "Forms back today", format!("{} of {}", all.back_today, all.due_today), ""),
        ("missing", "Not back, past week", all.missing.to_string(), if all.missing > 0 { "text-tag-amber-text" } else { "" }),
        ("review", "Waiting for review", all.to_review.to_string(), ""),
    ];

    rsx! {
        div { class: "{kpi_grid}", "data-testid": "mx-kpis",
            for (label, n, sub, (dot, text, border)) in kpis {
                div { key: "{label}", class: "card px-4 py-3 {border}", "data-testid": "mx-kpi",
                    p { class: "flex items-center gap-1.5 text-xs font-medium uppercase tracking-wide {text}",
                        span { class: "w-2 h-2 rounded-full shrink-0 {dot}" }
                        "{label}"
                    }
                    p { class: "mt-1 text-3xl font-bold tabular {text}", "{n}" }
                    p { class: "text-xs text-muted", "{sub}" }
                }
            }
        }
        div { class: "grid gap-4 items-start xl:grid-cols-3",
            // 2. Each zone, worst first; sub-zones fold under their zone.
            section { class: "card p-4 space-y-2 min-w-0 xl:col-span-2", "data-testid": "mx-zones",
                div { class: "flex flex-wrap items-center gap-x-3 gap-y-1",
                    p { class: "font-semibold flex-1", "Zones" }
                    for h in [ZoneHealth::Attention, ZoneHealth::Pending, ZoneHealth::Clear] {
                        span { key: "{h:?}", class: "flex items-center gap-1 text-xs text-muted",
                            span { class: "w-2 h-2 rounded-full {tone(h).0}" }
                            "{health_label(h)}"
                        }
                    }
                }
                if tree.is_empty() {
                    EmptyState { icon: "map", title: "No zones yet", body: "Zones drawn in Map Studio appear here." }
                } else {
                    ul { class: "divide-y divide-line",
                        for br in tree {
                            {zone_row(br, expanded, people)}
                        }
                    }
                }
            }
            // 4. Today's rounds and who is covering.
            section { class: "card p-4 space-y-3 min-w-0", "data-testid": "mx-today",
                p { class: "font-semibold", "Today's rounds & coverage" }
                div { class: "grid grid-cols-2 gap-2 text-sm",
                    for (id, label, value, cls) in rounds {
                        div { key: "{id}", class: "rounded-md border border-line p-2", "data-testid": "mx-today-{id}",
                            p { class: "text-xs text-muted", "{label}" }
                            p { class: "text-lg font-semibold tabular {cls}", "{value}" }
                        }
                    }
                }
                div { class: "space-y-1.5",
                    p { class: "text-xs font-medium uppercase tracking-wide text-muted", "No monitor today" }
                    if gaps.is_empty() {
                        p { class: "text-sm text-muted", "Every zone has a monitor." }
                    } else {
                        div { class: "flex flex-wrap gap-1.5",
                            for (i, g) in gaps.iter().take(8).enumerate() {
                                span { key: "{i}", class: "pill text-xs", "data-testid": "mx-gap", "{g}" }
                            }
                            if gaps.len() > 8 {
                                span { class: "text-xs text-muted self-center", "+{gaps.len() - 8} more" }
                            }
                        }
                    }
                }
                div { class: "flex flex-wrap gap-1",
                    button { class: "btn-ghost text-sm", onclick: move |_| { nav.push(Route::MaintInspections {}); }, "Inspections" }
                    button { class: "btn-ghost text-sm", onclick: move |_| { nav.push(Route::MaintMonitors {}); }, "Monitor assignments" }
                }
            }
        }
        // 3. Where the repairs are.
        section { class: "card p-4 space-y-3", "data-testid": "mx-pipeline",
            div { class: "flex items-center gap-2",
                p { class: "font-semibold flex-1", "Repair pipeline" }
                button { class: "btn-ghost text-sm", onclick: move |_| { nav.push(Route::MaintWorkOrders {}); }, "Work orders" }
            }
            ol { class: "grid grid-cols-3 sm:grid-cols-5 lg:grid-cols-9 gap-2",
                for (s, n, text, border) in stages {
                    li { key: "{s:?}", class: "rounded-md border px-2 py-2 {border}", "data-testid": "mx-stage", "data-stage": "{s:?}",
                        p { class: "text-[11px] leading-tight text-muted", "{stage_label(s)}" }
                        p { class: "text-xl font-bold tabular {text}", "{n}" }
                    }
                }
            }
        }
    }
}

/// One zone's row: its whole branch's counts, and its sub-zones when unfolded.
fn zone_row(b: Branch, mut expanded: Signal<HashSet<Uuid>>, people: &[Worker]) -> Element {
    let nav = navigator();
    let (z, t) = (&b.zone, &b.total);
    let id = z.area_id;
    let health = t.health();
    let open = expanded.read().contains(&id);
    let (who, who_cls) = match z.monitor {
        Some(m) => (format!("Monitor: {}", worker_name(people, Some(m))), ""),
        None => ("No monitor today".to_string(), "text-tag-amber-text"),
    };
    let inspected = t.last_inspected.map(|d| format!("Inspected {}", d.format("%b %-d"))).unwrap_or_else(|| "Not inspected yet".into());
    let mut chips: Vec<(String, &'static str)> = vec![];
    if t.urgent_concerns() > 0 {
        chips.push((format!("{} P1/P2", t.urgent_concerns()), "text-tag-red-text"));
    }
    if t.open_concerns() > 0 {
        chips.push((count(t.open_concerns(), "concern", "concerns"), ""));
    }
    if t.being_repaired() > 0 {
        chips.push((format!("{} being repaired", t.being_repaired()), ""));
    }
    if t.waiting() > 0 {
        chips.push((format!("{} waiting", t.waiting()), "text-tag-amber-text"));
    }
    if t.overdue > 0 {
        chips.push((format!("{} overdue", t.overdue), "text-tag-red-text"));
    }
    if t.failed_checks() > 0 {
        chips.push((count(t.failed_checks(), "failed check", "failed checks"), "text-tag-red-text"));
    }
    if t.missing > 0 {
        chips.push((count(t.missing, "form not back", "forms not back"), "text-tag-amber-text"));
    }
    let chevron = if open { "chevron-down" } else { "chevron-right" };
    let toggle_label = format!("{} sub-zones of {}", if open { "Hide" } else { "Show" }, z.name);
    let filter = ZoneFilter { label: z.name.clone(), areas: b.areas.clone() };
    let (to_concerns, to_work) = (filter.clone(), filter);
    rsx! {
        li { key: "{id}", "data-testid": "mx-zone", "data-zone": "{z.name}", "data-health": "{health:?}",
            div { class: "flex flex-wrap items-center gap-x-3 gap-y-1.5 py-2.5",
                if b.children.is_empty() {
                    span { class: "w-7 shrink-0" }
                } else {
                    button { class: "btn-ghost btn-icon h-7 w-7 shrink-0", "data-testid": "mx-zone-toggle", "aria-expanded": open, "aria-label": "{toggle_label}", title: "{toggle_label}",
                        onclick: move |_| {
                            let mut e = expanded.write();
                            if !e.remove(&id) {
                                e.insert(id);
                            }
                        },
                        Icon { name: chevron, size: 14 }
                    }
                }
                span { class: "w-2.5 h-2.5 rounded-full shrink-0 {tone(health).0}", title: "{health_label(health)}" }
                div { class: "flex-1 min-w-[9rem]",
                    p { class: "font-medium", "{z.name}" }
                    p { class: "text-xs text-muted",
                        span { class: "{who_cls}", "{who}" }
                        " \u{b7} {inspected}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-1.5",
                    if chips.is_empty() {
                        span { class: "text-xs text-muted", "All clear" }
                    }
                    for (text, cls) in chips {
                        span { key: "{text}", class: "pill text-xs {cls}", "{text}" }
                    }
                }
                div { class: "flex gap-1",
                    if t.open_concerns() > 0 {
                        button { class: "btn-ghost text-sm", "data-testid": "mx-zone-concerns",
                            onclick: move |_| {
                                *ZONE_FILTER.write() = Some(to_concerns.clone());
                                nav.push(Route::MaintConcerns {});
                            },
                            "Concerns"
                        }
                    }
                    if t.open_repairs() > 0 {
                        button { class: "btn-ghost text-sm", "data-testid": "mx-zone-work",
                            onclick: move |_| {
                                *ZONE_FILTER.write() = Some(to_work.clone());
                                nav.push(Route::MaintWorkOrders {});
                            },
                            "Work orders"
                        }
                    }
                }
            }
            if open {
                ul { class: "ml-3 pl-3 border-l border-line divide-y divide-line",
                    for c in b.children.clone() {
                        {zone_row(c, expanded, people)}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(id: u128, parent: Option<u128>, name: &str) -> ZoneLoad {
        ZoneLoad { area_id: Uuid::from_u128(id), parent_id: parent.map(Uuid::from_u128), name: name.into(), ..Default::default() }
    }

    #[test]
    fn sub_zones_fold_into_their_zone_and_the_worst_comes_first() {
        let mut nursery = zone(2, Some(1), "Nursery");
        nursery.concerns[1] = 1; // a P2 in the sub-zone turns its zone red
        let mut pool = zone(3, None, "Pool");
        pool.concerns[3] = 2;
        let mut lobby = zone(4, None, "Lobby");
        lobby.repairs[0] = 1;
        let tree = branches(&[zone(1, None, "Garden"), nursery, pool, lobby, zone(5, None, "Atrium")]);
        let names: Vec<&str> = tree.iter().map(|b| b.zone.name.as_str()).collect();
        assert_eq!(names, ["Garden", "Pool", "Lobby", "Atrium"], "red, then amber by how much is open, then green");
        let garden = &tree[0];
        assert_eq!((garden.total.health(), garden.zone.health()), (ZoneHealth::Attention, ZoneHealth::Clear));
        assert_eq!(garden.areas, [Uuid::from_u128(1), Uuid::from_u128(2)]);
        assert_eq!(garden.children.len(), 1);
    }

    #[test]
    fn a_sub_zone_without_its_parent_in_reach_is_a_row_of_its_own() {
        let tree = branches(&[zone(2, Some(1), "Nursery")]);
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].areas, [Uuid::from_u128(2)]);
    }
}

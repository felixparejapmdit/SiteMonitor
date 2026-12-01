//! Maintenance workspace pages. Field monitors work on paper; these office
//! screens plan, issue, encode and follow up. Every list is filtered and every
//! action checked by the server; the pages only show what it returns.

use dioxus::prelude::*;
use shared::maintenance::*;
use shared::*;
use uuid::Uuid;

use crate::state::{use_app, AppState};

pub mod assets;
pub mod concerns;
pub mod forms;
pub mod incidents;
pub mod inspections;
pub mod monitors;
pub mod overview;
pub mod work;

/// Bumped by live updates (`DataScope::Maintenance`) so the pages reload.
pub static EPOCH: GlobalSignal<u32> = Signal::global(|| 0);

/// Seeing any maintenance page needs one of these.
pub const READERS: [Permission; 12] = [
    Permission::ViewMaintenance,
    Permission::AssignMonitors,
    Permission::ManageInspectionTemplates,
    Permission::IssueForms,
    Permission::EncodeInspections,
    Permission::ReviewInspections,
    Permission::ManageIssues,
    Permission::AssignWork,
    Permission::LogWork,
    Permission::VerifyWork,
    Permission::ManagePlans,
    Permission::RecordReadings,
];

pub fn can_read(app: AppState) -> bool {
    READERS.iter().any(|p| app.can(*p))
}

/// Maintenance pages live in the Maintenance workspace only.
#[component]
pub fn MaintGate(children: Element) -> Element {
    let app = use_app();
    if !app.workspaces_on() || !app.can(Permission::AccessMaintenance) {
        return rsx! { crate::components::ui::EmptyState { icon: "wrench", title: "The Maintenance workspace is off", body: "An admin can switch it on in Access \u{2192} Modules." } };
    }
    if !can_read(app) {
        return rsx! { crate::components::ui::EmptyState { icon: "shield", title: "You don't have access to maintenance records", body: "Ask the Office Admin for \u{201c}See maintenance records\u{201d}." } };
    }
    if app.current_workspace() != Some(Domain::Maintenance) {
        let mut ws = app.workspace;
        ws.set(Some(Domain::Maintenance));
    }
    rsx! { {children} }
}

/// Live zones and sub-zones, as "Zone › Sub-zone" labels in map order.
pub fn zone_choices(app: AppState) -> Vec<(Uuid, String, usize)> {
    let flat = app.flat_areas();
    flat.iter()
        .filter(|a| crate::util::path_to(&flat, a.area.id).iter().all(|p| !p.area.is_archived))
        .map(|a| (a.area.id, crate::util::area_path_label(&flat, a.area.id), a.depth))
        .collect()
}

pub fn worker_name(workers: &[Worker], id: Option<Uuid>) -> String {
    match id {
        Some(id) => workers.iter().find(|w| w.id == id).map(|w| w.name.clone()).unwrap_or_else(|| "(not in Personnel)".into()),
        None => "\u{2014}".into(),
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Shared print sheet for maintenance paper forms: A4, black and white,
/// readable when photocopied. Service 5's templates are not touched.
pub const PRINT_CSS: &str = "@page { size: A4 portrait; margin: 12mm; }
* { box-sizing: border-box; }
body { margin: 0; font: 10pt/1.35 Arial, Helvetica, sans-serif; color: #000; background: #fff; }
.page { page-break-after: always; break-after: page; }
.page:last-child { page-break-after: auto; break-after: auto; }
.head { display: flex; justify-content: space-between; align-items: flex-start; border-bottom: 2px solid #000; padding-bottom: 4px; margin-bottom: 6px; }
.head h1 { font-size: 14pt; margin: 0; }
.head .code { font-size: 9pt; }
.serial { font: bold 14pt 'Courier New', monospace; border: 2px solid #000; padding: 2px 8px; }
table { width: 100%; border-collapse: collapse; }
th, td { border: 1px solid #000; padding: 3px 4px; vertical-align: top; }
th { background: #e6e6e6; font-size: 8.5pt; text-align: left; }
.meta td { font-size: 9pt; }
.meta .k { width: 18%; background: #f2f2f2; font-weight: bold; }
.items td { height: 22px; font-size: 9pt; }
.box { text-align: center; width: 9%; font-size: 12pt; }
.note { font-size: 8.5pt; margin: 4px 0; }
.sig { margin-top: 8px; }
.sig td { height: 34px; font-size: 8.5pt; }
.foot { margin-top: 6px; font-size: 8pt; display: flex; justify-content: space-between; }";

/// One SM-F01 page per form: serial, zone, inspector and due time printed;
/// every result, time and signature is written by hand.
pub fn sm_f01_html(prints: &[FormPrint], workers: &[Worker]) -> String {
    let mut body = String::new();
    for (i, p) in prints.iter().enumerate() {
        let f = &p.form;
        let rows: String = p
            .template
            .items
            .iter()
            .enumerate()
            .map(|(n, it)| {
                format!(
                    "<tr><td>{}</td><td>{}{}</td><td class=box>\u{2610}</td><td class=box>\u{2610}</td><td class=box>\u{2610}</td><td class=box>\u{2610}</td><td></td><td></td></tr>",
                    n + 1,
                    esc(&it.label),
                    if it.technical_only { " <i>(technician only)</i>" } else { "" }
                )
            })
            .collect();
        let due = match (f.due_on, p.due_time.is_empty()) {
            (Some(d), false) => format!("{} {}", d.format("%a %b %-d, %Y"), esc(&p.due_time)),
            (Some(d), true) => d.format("%a %b %-d, %Y").to_string(),
            _ => "\u{2014}".into(),
        };
        body.push_str(&format!(
            "<div class=page>\
             <div class=head><div><div class=code>{code} \u{b7} Rev. {ver} \u{b7} SiteMonitor Maintenance</div><h1>Pang-araw-araw na Inspeksyon ng Sub-Zone <span style='font-weight:normal;font-size:10pt'>(Daily Sub-Zone Inspection)</span></h1></div><div class=serial>{serial}</div></div>\
             <table class=meta><tr><td class=k>Zone / Sub-zone</td><td>{area}</td><td class=k>Takdang oras (Due)</td><td>{due}</td></tr>\
             <tr><td class=k>Inspector (assigned)</td><td>{who}</td><td class=k>Inilabas (Issued)</td><td>{issued}</td></tr>\
             <tr><td class=k>Aktuwal na simula (Start)</td><td></td><td class=k>Aktuwal na tapos (End)</td><td></td></tr></table>\
             <p class=note><b>Markahan ang bawat item.</b> Maayos = OK \u{b7} May sira = defect (gumawa ng SM-F02) \u{b7} Hindi applicable / Hindi nasuri: isulat ang dahilan. Huwag hulaan; ang blangko ay <b>hindi</b> \u{201c}Maayos\u{201d}. Emergency: tumawag agad sa duty/security; huwag hintayin ang form.</p>\
             <table class=items><tr><th style='width:4%'>#</th><th>Item</th><th class=box>Maayos</th><th class=box>May sira</th><th class=box>Hindi applicable*</th><th class=box>Hindi nasuri*</th><th style='width:24%'>Obserbasyon \u{b7} eksaktong lugar \u{b7} asset \u{b7} *dahilan</th><th style='width:9%'>SM-F02 #</th></tr>{rows}</table>\
             <table class=sig><tr><td>Inspector: pangalan at lagda</td><td>Zone monitor review: lagda / oras</td><td>Natanggap sa office: pangalan / oras</td></tr></table>\
             <div class=foot><span>{serial} \u{b7} Huwag kopyahin; humingi ng bagong form kapag nasira.</span><span>Pahina {page} ng {pages}</span></div></div>",
            code = esc(&f.form_code),
            ver = p.template.version,
            serial = esc(&f.serial),
            area = esc(&p.area_label),
            who = esc(&worker_name(workers, f.assignee_worker_id)),
            issued = f.issued_at.with_timezone(&chrono::Local).format("%b %-d, %Y %H:%M"),
            page = i + 1,
            pages = prints.len(),
        ));
    }
    format!("<!doctype html><html><head><meta charset=utf-8><title>SM-F01</title><style>{PRINT_CSS}</style></head><body>{body}</body></html>")
}

/// Print preview: the exact sheets in a frame, printed from the frame itself.
#[component]
pub fn PrintPreview(html: String, on_close: EventHandler<()>) -> Element {
    rsx! {
        crate::components::ui::Modal { title: "Print preview", wide: true, on_close: move |_| on_close.call(()),
            div { class: "space-y-3", "data-testid": "maint-print-preview",
                iframe { id: "maint-print-frame", title: "Form preview", "data-testid": "maint-print-frame", class: "w-full rounded-md border border-line bg-white", style: "height: 70vh;", srcdoc: "{html}" }
                div { class: "flex justify-end gap-2",
                    button { class: "btn-secondary", onclick: move |_| on_close.call(()), "Close" }
                    button { class: "btn-primary", "data-testid": "maint-print-now",
                        onclick: move |_| { let _ = document::eval("document.getElementById('maint-print-frame').contentWindow.print()"); },
                        crate::components::ui::Icon { name: "check" }
                        "Print"
                    }
                }
            }
        }
    }
}

//! Settings: when the automatic jobs run, and the wording
//! of the pick lists people choose from.

use dioxus::prelude::*;
use shared::*;

use crate::api;
use crate::components::ui::{current_tab, Icon, Modal, PageTabs, Spinner, PAGE_TABS};
use crate::services::sync;
use crate::state::use_app;
use crate::Route;

/// The server's `require_package` (routes/settings.rs): settings and backups, and never a zone-limited role,
/// because packages hold the whole estate. The same rule here, so no page asks for what it would be refused.
fn package_ok(app: crate::state::AppState) -> bool {
    app.can(Permission::ManageSettings) && app.can(Permission::BackupWorkforce) && app.current_user.read().as_ref().is_some_and(|me| !me.role.zone_scoped())
}

#[component]
pub fn SettingsView() -> Element {
    let app = use_app();
    let package_ok = package_ok(app);
    let mut draft = use_signal(|| app.settings.peek().clone());
    let mut busy = use_signal(|| false);
    let mut confirm = use_signal(|| None::<Reset>);
    let saved = app.settings.read().clone();
    let d = draft();
    let dirty = d != saved;
    let tabs = crate::views::settings_tabs(app);
    let tab = current_tab("settings", &tabs);

    let save = move |_| async move {
        busy.set(true);
        match api::put::<_, EstateSettings>("/settings", &draft()).await {
            Ok(v) => {
                let mut settings = app.settings;
                settings.set(v.clone());
                draft.set(v);
                app.success("Settings saved");
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(false);
    };

    rsx! {
        div { class: "space-y-6 rise-in pb-4",
            header { class: "space-y-1",
                h1 { class: "text-2xl sm:text-3xl font-semibold tracking-tight", "Settings" }
                p { class: "text-[15px] text-muted",
                    if app.can(Permission::ManageSettings) { "When the automatic jobs run, the choices people pick from, and how Service 5 Management looks for you." } else { "How Service 5 Management looks for you." }
                }
            }
            PageTabs { page: "settings", tabs: tabs.clone() }

            if tab == "Appearance" {
                crate::views::appearance::AppearanceSettings {}
            }

            if tab == "General" {
            Section { title: "Automatic jobs", hint: "Times are in the estate's local time. Changes start from the next minute.",
                div { class: "grid sm:grid-cols-2 gap-4",
                    TimeField { id: "t-reset", label: "Crew reset", hint: "Clears yesterday's crew numbers.", value: d.roster_reset_time.clone(),
                        on_change: move |v| draft.write().roster_reset_time = v }
                    TimeField { id: "t-prompt", label: "Crew reminder", hint: "Asks the office to set today's crew.", value: d.roster_prompt_time.clone(),
                        on_change: move |v| draft.write().roster_prompt_time = v }
                    TimeField { id: "t-deadline", label: "Deadline check", hint: "Warns the team 7 days and 48 hours before a target date.", value: d.deadline_check_time.clone(),
                        on_change: move |v| draft.write().deadline_check_time = v }
                    TimeField { id: "t-digest", label: "Owner's daily summary", hint: "Sends the owner one calm round-up of the day.", value: d.digest_time.clone(),
                        on_change: move |v| draft.write().digest_time = v }
                }
            }

            }
            if tab == "Crew" {
            Section { title: "Reasons for moving workers", hint: "Offered as quick choices on the Crew page. People can still type their own.",
                div { class: "space-y-2 max-w-xl",
                    for (i, r) in d.crew_move_reasons.iter().enumerate() {
                        div { key: "{i}", class: "flex items-center gap-2",
                            input { class: "field", "data-testid": "reason-input", value: "{r}", "aria-label": "Reason {i + 1}",
                                oninput: move |e| draft.write().crew_move_reasons[i] = e.value() }
                            button { class: "btn-icon btn-ghost shrink-0", "aria-label": "Remove reason", onclick: move |_| { draft.write().crew_move_reasons.remove(i); },
                                Icon { name: "trash" }
                            }
                        }
                    }
                    button { class: "btn-secondary", "data-testid": "add-reason", disabled: d.crew_move_reasons.len() >= 12,
                        onclick: move |_| draft.write().crew_move_reasons.push(String::new()),
                        Icon { name: "plus" }
                        "Add reason"
                    }
                }
            }

            }
            if tab == "Issues" {
            Section { title: "Issue categories", hint: "Rename the categories used when reporting issues. Leave blank to keep the built-in name.",
                div { class: "divide-y divide-line border-y border-line max-w-xl",
                    for c in AlertCategory::ALL {
                        div { key: "{c:?}", class: "grid grid-cols-[minmax(8rem,12rem)_1fr] items-center gap-3 py-2",
                            span { class: "text-sm text-muted", "{c.label()}" }
                            input { class: "field", placeholder: "{c.label()}", "aria-label": "Name for {c.label()}",
                                value: "{d.category_labels.get(&c).cloned().unwrap_or_default()}",
                                oninput: move |e| { draft.write().category_labels.insert(c, e.value()); } }
                        }
                    }
                }
            }

            }
            if tab == "Schedule" {
            Section { title: "Schedule event types", hint: "Rename the event types on the schedule. Leave blank to keep the built-in name.",
                div { class: "divide-y divide-line border-y border-line max-w-xl",
                    for k in AgendaEventType::ALL {
                        div { key: "{k:?}", class: "grid grid-cols-[minmax(8rem,12rem)_1fr] items-center gap-3 py-2",
                            span { class: "text-sm text-muted", "{k.label()}" }
                            input { class: "field", placeholder: "{k.label()}", "aria-label": "Name for {k.label()}",
                                value: "{d.event_type_labels.get(&k).cloned().unwrap_or_default()}",
                                oninput: move |e| { draft.write().event_type_labels.insert(k, e.value()); } }
                        }
                    }
                }
            }

            }
            if tab == "Backup DB" {
                if package_ok {
                    Section { title: "Daily database package", hint: "A copy of the whole installation, made by itself every day.",
                        DailyPackage { on_saved: move |v: EstateSettings| {
                            let mut settings = app.settings;
                            settings.set(v.clone());
                            // A later Save on the General tab must not put the old values back.
                            let mut d = draft.write();
                            d.daily_backup = v.daily_backup;
                            d.daily_backup_time = v.daily_backup_time;
                            d.daily_backup_keep = v.daily_backup_keep;
                        } }
                    }
                    Section { title: "Back up the whole database", hint: "Estate, projects, personnel, clinic and photos as one encrypted package. Share the package and its passphrase directly with your team, never through GitHub.",
                        BackupRestore { part: "backup" }
                    }
                }
                Section { title: "Workforce backup", hint: "Personnel records only (Service 5 format), encrypted.",
                    crate::views::personnel::WorkforceData { part: "backup" }
                }
            }
            if tab == "Restore DB" {
                if package_ok {
                    Section { title: "Restore a database package", hint: "Replaces this estate, its personnel and photos with a package made on another machine. Sign-in accounts here are kept.",
                        BackupRestore { part: "restore" }
                    }
                }
                Section { title: "Import a workforce backup", hint: "Service 5 backups (any version, encrypted or not, or its service5.db) and workforce backups made here.",
                    crate::views::personnel::WorkforceData { part: "restore" }
                }
            }
            if tab == "Daily Snapshot" {
                Section { title: "Daily snapshots", hint: "The workforce is saved every night, before every import, restore, Start New Day and delete. Go back to any of them.",
                    crate::views::personnel::WorkforceData { part: "snapshots" }
                }
            }

            if tab == "Workspaces" {
                Section { title: "Workspace review", hint: "Records the rules can't place in Construction or Maintenance. Each decision is kept with its reason; schedule items and notices follow their project.",
                    crate::views::workspaces::WorkspaceReview {}
                    crate::views::workspaces::MaintenanceCategoryReview {}
                }
            }

            if tab == "Estate data" {
            Section { title: "Estate data", hint: "Try Service 5 Management with a ready-made estate, or wipe it and set up your own. People, their sign-ins and these settings are always kept.",
                div { class: "divide-y divide-line border-y border-line", "data-testid": "estate-data",
                    div { class: "flex flex-wrap items-center gap-x-6 gap-y-3 py-3",
                        div { class: "flex-1 min-w-[16rem]",
                            p { class: "text-sm font-medium", "Load sample data" }
                            p { class: "text-sm text-muted", "Replaces the estate (map, zones, projects, reports, photos, equipment, schedule), the workforce (personnel, groups, duty, overtime, visitations, clinic) and Infractions (categories, actions, cases) with matching sample data, worked by your current team. A workforce snapshot is kept first." }
                        }
                        button { class: "btn-secondary", "data-testid": "load-sample", onclick: move |_| confirm.set(Some(Reset::Sample)),
                            Icon { name: "sparkles" }
                            "Load sample data"
                        }
                    }
                    div { class: "flex flex-wrap items-center gap-x-6 gap-y-3 py-3",
                        div { class: "flex-1 min-w-[16rem]",
                            p { class: "text-sm font-medium", "Clear data" }
                            p { class: "text-sm text-muted", "Removes the whole estate (map, zones, projects, reports, photos, equipment, schedule) and the whole workforce (personnel, duty, overtime, visitations, signatories, clinic), so you can start fresh. Sign-in accounts stay." }
                        }
                        button { class: "btn-secondary text-tag-red-text", "data-testid": "clear-data", onclick: move |_| confirm.set(Some(Reset::Clear)),
                            Icon { name: "trash" }
                            "Clear data"
                        }
                    }
                }
            }
            }
            if let Some(kind) = confirm() {
                ConfirmReset { kind, on_close: move |_| confirm.set(None) }
            }

            if dirty || ["General", "Crew", "Issues", "Schedule"].contains(&tab) {
            div { class: "sticky bottom-16 md:bottom-0 z-20 -mx-4 sm:-mx-6 lg:-mx-10 px-4 sm:px-6 lg:px-10 py-3 bg-page/95 backdrop-blur border-t border-line flex items-center justify-end gap-2",
                if dirty { span { class: "text-sm text-muted mr-auto", "You have unsaved changes." } }
                button { class: "btn-ghost h-10 px-4", disabled: !dirty || busy(), onclick: move |_| draft.set(app.settings.peek().clone()), "Undo changes" }
                button { class: "btn-primary h-10 px-4", "data-testid": "save-settings", disabled: !dirty || busy(), onclick: save,
                    if busy() { Spinner {} }
                    "Save settings"
                }
            }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Reset {
    Sample,
    Clear,
}

/// Both actions replace the whole estate, so the office types a word to confirm.
#[component]
fn ConfirmReset(kind: Reset, on_close: EventHandler<()>) -> Element {
    let app = use_app();
    let nav = use_navigator();
    let mut typed = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let (title, body, word, action, path, done) = match kind {
        Reset::Sample => (
            "Load sample data?",
            "Everything in the estate (the map, zones, projects, reports, photos, equipment and schedule), the workforce (personnel, groups, duty, attendance, overtime, visitations, clinic and signatories) and Infractions (categories, action types, thresholds and cases) is replaced by matching sample data. A workforce snapshot is kept first. People, their sign-ins and settings stay.",
            "SAMPLE",
            "Replace with sample data",
            "/settings/sample-data",
            "Sample data loaded",
        ),
        Reset::Clear => (
            "Clear all data?",
            "This removes everything operational: the map picture and every zone, project, report, photo, piece of equipment and schedule entry, and the whole workforce (personnel, groups, duty, attendance, overtime, visitations, signatories, clinic records and snapshots). Sign-in accounts and settings stay.",
            "CLEAR",
            "Clear everything",
            "/settings/clear-data",
            "All data cleared",
        ),
    };
    let ready = typed().trim().eq_ignore_ascii_case(word) && !busy();
    let run = move |_| async move {
        busy.set(true);
        // The server refuses unless the body names the action ("sample-data" or "clear-data").
        let confirm = serde_json::json!(shared::api::ConfirmRequest { confirm: path.trim_start_matches("/settings/").into() });
        match api::send_raw("POST", path, Some(&confirm)).await {
            Ok(_) => {
                let mut parent = app.active_parent_area;
                parent.set(None);
                sync::load_many(app, &sync::ALL_SCOPES).await;
                app.success(done);
                on_close.call(());
                nav.push(Route::Home {});
            }
            Err(e) => {
                busy.set(false);
                app.error(e.message());
            }
        }
    };
    rsx! {
        Modal { title, on_close: move |_| if !busy() { on_close.call(()) },
            div { class: "space-y-4", "data-testid": "reset-dialog",
                p { class: "text-sm", "{body}" }
                p { class: "text-sm font-medium text-tag-red-text", "This can't be undone." }
                div {
                    label { class: "label", r#for: "reset-word", "Type {word} to confirm" }
                    input { id: "reset-word", class: "field", "data-testid": "reset-word", autocomplete: "off", spellcheck: "false", autofocus: true,
                        value: "{typed}", oninput: move |e| typed.set(e.value()) }
                }
                div { class: "modal-actions",
                    button { class: "btn-ghost", disabled: busy(), onclick: move |_| on_close.call(()), "Cancel" }
                    button { class: if kind == Reset::Clear { "btn-danger" } else { "btn-primary" }, "data-testid": "reset-confirm", disabled: !ready, onclick: run,
                        if busy() { Spinner {} }
                        "{action}"
                    }
                }
            }
        }
    }
}

#[component]
fn Section(#[props(into)] title: String, #[props(default, into)] hint: String, children: Element) -> Element {
    rsx! {
        section { class: "card p-5 space-y-3",
            div {
                h2 { class: "section-title", "{title}" }
                if !hint.is_empty() { p { class: "text-sm text-muted mt-0.5", "{hint}" } }
            }
            {children}
        }
    }
}

#[component]
fn TimeField(id: &'static str, label: &'static str, hint: &'static str, value: String, on_change: EventHandler<String>) -> Element {
    rsx! {
        div {
            label { class: "label", r#for: id, "{label}" }
            input { id, r#type: "time", class: "field", "data-testid": id, value: "{value}", oninput: move |e| on_change.call(e.value()) }
            p { class: "hint", "{hint}" }
        }
    }
}

fn when(dt: chrono::DateTime<chrono::Utc>) -> String {
    crate::util::local(dt).format("%b %-d, %-I:%M %p").to_string()
}

fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_048_576.0)
}

fn package_label(label: &str) -> &str {
    match label {
        "daily" => "Daily",
        "before-restore" => "Before a restore",
        "before-clear-data" => "Before Clear data",
        "before-sample-data" => "Before sample data",
        other => other,
    }
}

/// Why an administrator should look at the daily package, or `None` while all is well (D-104).
/// Nothing while the daily job is off, so development and test installations stay quiet.
fn backup_warning(s: &shared::api::BackupStatus, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    if !s.daily_on {
        return None;
    }
    match s.latest.iter().filter(|f| f.label == "daily").map(|f| f.taken_at).max() {
        None => return Some("No daily database package has been made yet".into()),
        Some(at) if now - at > chrono::Duration::hours(48) => {
            return Some(format!("The last daily database package is {} old", crate::util::plural((now - at).num_days() as usize, "day")));
        }
        Some(_) => {}
    }
    match (s.free_bytes, s.total_bytes) {
        (Some(free), Some(total)) if total > 0 && (free as f64 / total as f64) < 0.15 => {
            Some(format!("Only {}% of the data disk is free", (free as f64 * 100.0 / total as f64).round()))
        }
        _ => None,
    }
}

/// Slim amber line for the people who can make packages, only while the daily package is on and failing (D-104).
#[component]
pub fn BackupWarning() -> Element {
    let app = use_app();
    let status = use_resource(move || async move {
        if !package_ok(app) {
            return None;
        }
        api::get::<shared::api::BackupStatus>("/settings/backup-status").await.ok()
    });
    let Some(text) = status.read().as_ref().and_then(|s| s.as_ref()).and_then(|s| backup_warning(s, chrono::Utc::now())) else {
        return rsx! {};
    };
    rsx! {
        div { class: "bg-tag-amber-bg text-tag-amber-text border-b border-tag-amber-text/20 fade-in", "data-testid": "backup-warning",
            div { class: "w-full px-4 sm:px-6 lg:px-10 h-10 flex items-center gap-2 text-sm font-medium",
                Icon { name: "alert" }
                span { class: "flex-1", "{text}" }
                button { class: "btn h-7 bg-surface/60 hover:bg-surface text-tag-amber-text", "data-testid": "backup-warning-open",
                    onclick: move |_| {
                        PAGE_TABS.write().insert("settings", "Backup DB");
                        navigator().push(Route::Settings {});
                    },
                    "Open Settings"
                }
            }
        }
    }
}

/// The daily package: whether it runs, what it made, room left, and its controls.
#[component]
fn DailyPackage(on_saved: EventHandler<EstateSettings>) -> Element {
    let app = use_app();
    let mut tick = use_signal(|| 0u32);
    let status = use_resource(move || async move {
        tick();
        api::get::<shared::api::BackupStatus>("/settings/backup-status").await
    });
    let mut on = use_signal(|| false);
    let mut time = use_signal(String::new);
    let mut keep = use_signal(String::new);
    let mut loaded = use_signal(|| false);
    let mut busy = use_signal(|| false);
    use_effect(move || {
        if let Some(Ok(s)) = &*status.read() {
            if !*loaded.peek() {
                on.set(s.daily_on);
                time.set(s.daily_time.clone());
                keep.set(s.keep.to_string());
                loaded.set(true);
            }
        }
    });
    let save = move |_| async move {
        busy.set(true);
        match api::get::<EstateSettings>("/settings").await {
            Ok(mut s) => {
                s.daily_backup = Some(on());
                s.daily_backup_time = time();
                s.daily_backup_keep = keep().trim().parse().unwrap_or(0);
                match api::put::<_, EstateSettings>("/settings", &s).await {
                    Ok(v) => {
                        on_saved.call(v);
                        app.success("Daily package settings saved");
                    }
                    Err(e) => app.error(e.message()),
                }
            }
            Err(e) => app.error(e.message()),
        }
        tick += 1;
        busy.set(false);
    };
    let gb = |b: u64| format!("{:.0}", b as f64 / 1_073_741_824.0);
    rsx! {
        div { class: "card p-4 space-y-4 max-w-xl", "data-testid": "backup-status",
            match &*status.read() {
                None => rsx! { p { class: "text-sm text-muted", "Loading…" } },
                Some(Err(e)) => rsx! { p { class: "text-sm text-tag-red-text", "{e.message()}" } },
                Some(Ok(s)) => rsx! {
                    div { class: "flex flex-wrap items-center gap-2 text-sm",
                        span { class: "pill", "data-testid": "backup-state", if s.daily_on { "On" } else { "Off" } }
                        span { class: "text-muted", "Made at {s.daily_time}, the last {s.keep} kept." }
                    }
                    div {
                        p { class: "text-sm font-medium", "Last packages" }
                        if s.latest.is_empty() {
                            p { class: "text-sm text-muted", "None yet." }
                        }
                        ul { class: "text-sm divide-y divide-line",
                            for f in s.latest.iter() {
                                li { key: "{f.label}", class: "flex justify-between gap-3 py-1.5", "data-testid": "backup-latest",
                                    span { "{package_label(&f.label)}" }
                                    span { class: "text-muted", "{when(f.taken_at)} \u{b7} {mb(f.bytes)} MB" }
                                }
                            }
                        }
                    }
                    if let (Some(free), Some(total)) = (s.free_bytes, s.total_bytes) {
                        p { class: "text-sm", "data-testid": "backup-space", "{gb(free)} GB free of {gb(total)} GB" }
                    }
                    if s.scheduler_alive {
                        p { class: "text-sm", "data-testid": "backup-scheduler", "Scheduler: Running" }
                    } else {
                        p { class: "text-sm text-tag-red-text", "data-testid": "backup-scheduler", "Scheduler: Stopped: daily packages and other automatic jobs are not running" }
                    }
                    if let (true, Some(next)) = (s.daily_on, s.next_run) {
                        p { class: "text-sm", "data-testid": "backup-next", "Next run: {when(next)}" }
                    }
                },
            }
            div { class: "space-y-3",
                label { class: "flex items-center gap-2 text-sm",
                    input { r#type: "checkbox", class: "accent-accent", "data-testid": "backup-daily", checked: on(), onchange: move |e| on.set(e.checked()) }
                    "Make a package every day"
                }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "backup-daily-time", "Time" }
                        input { id: "backup-daily-time", r#type: "time", class: "field", "data-testid": "backup-daily-time", value: "{time}", oninput: move |e| time.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "backup-daily-keep", "Keep" }
                        input { id: "backup-daily-keep", r#type: "number", min: "1", max: "60", class: "field", "data-testid": "backup-daily-keep", value: "{keep}", oninput: move |e| keep.set(e.value()) }
                    }
                }
                button { class: "btn-primary", "data-testid": "backup-daily-save", disabled: busy() || !loaded(), onclick: save,
                    if busy() { Spinner {} }
                    "Save"
                }
            }
            p { class: "hint", "Each package is the whole installation, encrypted with this installation's personnel key. Keep a copy of the key file somewhere else (not on this machine): a package is useless without it. Copying packages off this machine (to the NAS) is set up separately." }
        }
    }
}

/// Encrypted database packages: download one, or restore one made elsewhere.
#[component]
fn BackupRestore(part: &'static str) -> Element {
    let app = use_app();
    let mut pass = use_signal(String::new);
    let mut pass2 = use_signal(String::new);
    let mut rpass = use_signal(String::new);
    let mut word = use_signal(String::new);
    let mut busy = use_signal(|| None::<&'static str>);
    let mut result = use_signal(|| None::<serde_json::Value>);
    let ok_pass = pass().chars().count() >= 8 && pass() == pass2();
    let make = move |_| async move {
        busy.set(Some("make"));
        match api::send_with("POST", "/settings/backup", &api::passphrase_header(&pass())).await {
            Ok(text) => {
                crate::views::personnel::save_file(&format!("sitemonitor-{}.smpkg", chrono::Local::now().format("%Y-%m-%d")), &text);
                app.success("Encrypted package downloaded");
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(None);
    };
    let restore = move |_| async move {
        let file = match crate::services::media_canvas::backup_file("package-file", 1024.0 * 1_048_576.0) {
            Ok(Some(f)) => f,
            Ok(None) => return app.error("Choose the package file first."),
            Err(e) => return app.error(e),
        };
        busy.set(Some("restore"));
        let mut headers = api::passphrase_header(&rpass());
        headers.push(("x-confirm", "restore".into()));
        match api::upload("/settings/restore", &file, &headers).await {
            Ok(text) => {
                result.set(serde_json::from_str(&text).ok());
                app.success("Package restored. Reloading…");
                gloo_timers::future::TimeoutFuture::new(1200).await;
                if let Some(w) = web_sys::window() {
                    let _ = w.location().reload();
                }
            }
            Err(e) => app.error(e.message()),
        }
        busy.set(None);
    };
    rsx! {
        div { class: "space-y-6", "data-testid": "backup-restore",
            if part == "backup" { div { class: "space-y-3 max-w-xl",
                p { class: "text-sm font-medium", "Make an encrypted package" }
                p { class: "text-sm text-muted", "Everything in one .smpkg file, encrypted with AES-256-GCM. Without the passphrase nobody can open it, so keep the passphrase safe and send it separately from the file." }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "pkg-pass", "Passphrase" }
                        input { id: "pkg-pass", r#type: "password", class: "field", autocomplete: "new-password", "data-testid": "pkg-pass", value: "{pass}", oninput: move |e| pass.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "pkg-pass2", "Type it again" }
                        input { id: "pkg-pass2", r#type: "password", class: "field", autocomplete: "new-password", "data-testid": "pkg-pass2", value: "{pass2}", oninput: move |e| pass2.set(e.value()) }
                    }
                }
                if !pass().is_empty() && !ok_pass {
                    p { class: "text-xs text-muted", "At least 8 characters, typed the same twice." }
                }
                button { class: "btn-primary", "data-testid": "pkg-make", disabled: !ok_pass || busy().is_some(), onclick: make,
                    if busy() == Some("make") { Spinner {} } else { Icon { name: "archive" } }
                    "Download encrypted package"
                }
            } }
            if part == "restore" { div { class: "space-y-3 max-w-xl",
                p { class: "text-sm font-medium", "Restore a package" }
                p { class: "text-sm text-muted", "Replaces this estate, its personnel and photos with the package. Sign-in accounts here are kept. A workforce snapshot is taken first." }
                input { id: "package-file", r#type: "file", class: "field py-1.5", accept: ".smpkg,.agwcz,application/json", "data-testid": "pkg-file" }
                div { class: "grid sm:grid-cols-2 gap-3",
                    div {
                        label { class: "label", r#for: "pkg-rpass", "Package passphrase" }
                        input { id: "pkg-rpass", r#type: "password", class: "field", autocomplete: "off", "data-testid": "pkg-rpass", value: "{rpass}", oninput: move |e| rpass.set(e.value()) }
                    }
                    div {
                        label { class: "label", r#for: "pkg-word", "Type RESTORE to confirm" }
                        input { id: "pkg-word", class: "field", autocomplete: "off", "data-testid": "pkg-word", value: "{word}", oninput: move |e| word.set(e.value()) }
                    }
                }
                button { class: "btn-secondary text-tag-red-text", "data-testid": "pkg-restore",
                    disabled: word().trim() != "RESTORE" || rpass().is_empty() || busy().is_some(), onclick: restore,
                    if busy() == Some("restore") { Spinner {} } else { Icon { name: "upload" } }
                    "Restore package"
                }
                if let Some(r) = result() {
                    p { class: "text-sm text-tag-green-text", "data-testid": "pkg-result-line", "Restored: {r[\"workers\"]} people, {r[\"files\"]} files. {r[\"accounts_added\"]} accounts from the package kept as history only (switched off, no sign-in)." }
                }
            } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use shared::api::{BackupFile, BackupStatus};

    fn status(on: bool, daily_age_hours: Option<i64>, free_pct: u64) -> BackupStatus {
        BackupStatus {
            daily_on: on, daily_time: "02:00".into(), keep: 7, next_run: None, scheduler_alive: true,
            free_bytes: Some(free_pct), total_bytes: Some(100),
            latest: daily_age_hours.map(|h| BackupFile { label: "daily".into(), taken_at: Utc::now() - Duration::hours(h), bytes: 1 }).into_iter().collect(),
        }
    }

    #[test]
    fn the_backup_warning_shows_only_while_the_daily_job_is_on_and_failing() {
        let now = Utc::now();
        assert_eq!(backup_warning(&status(false, None, 1), now), None, "off: nothing, whatever the disk");
        assert_eq!(backup_warning(&status(true, Some(5), 50), now), None);
        assert!(backup_warning(&status(true, None, 50), now).unwrap().contains("No daily database package"));
        assert_eq!(backup_warning(&status(true, Some(73), 50), now).unwrap(), "The last daily database package is 3 days old");
        assert_eq!(backup_warning(&status(true, Some(47), 50), now), None, "under 48 hours");
        assert_eq!(backup_warning(&status(true, Some(1), 10), now).unwrap(), "Only 10% of the data disk is free");
    }
}

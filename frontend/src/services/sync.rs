//! Data loading, offline-aware writes and the background sync loop.

use chrono::Utc;
use dioxus::prelude::*;
use futures::future::join_all;
use gloo_timers::future::TimeoutFuture;
use serde::de::DeserializeOwned;
use serde::Serialize;
use shared::ws::DataScope;

use crate::api::{self, ApiFail};
use crate::services::offline_queue::{self, OfflineMutation};
use crate::state::{AppState, ToastTone};
use crate::util;

pub const ALL_SCOPES: [DataScope; 15] = DataScope::ALL;

/// Bumped when infraction cases change; the IDM pages refetch on it. Nothing of a case is cached here.
pub static INFRACTIONS_EPOCH: GlobalSignal<u64> = Signal::global(|| 0);

/// Bumped when construction plans, teams or templates change; the progress pages refetch on it.
pub static CONSTRUCTION_EPOCH: GlobalSignal<u64> = Signal::global(|| 0);

/// What an account loads, and refreshes when it reconnects. The server refuses the rest:
/// a Maytungkulin's portal reads only its own notices, and hears Workforce only to refetch
/// itself (see `load`); staff with no workspace get neither the estate map nor the equipment.
pub fn scopes_for(user: Option<&shared::User>) -> Vec<DataScope> {
    let Some(u) = user else { return ALL_SCOPES.to_vec() };
    if u.role == shared::UserRole::Maytungkulin {
        return vec![DataScope::Notifications, DataScope::Workforce];
    }
    ALL_SCOPES.into_iter().filter(|scope| match scope {
        DataScope::Financial => u.can(shared::Permission::AccessFinancial),
        DataScope::Infractions => u.can(shared::Permission::ViewInfractions),
        DataScope::Construction => u.can(shared::Permission::ViewConstructionProgress),
        DataScope::Map | DataScope::Assets => u.sees_domain(None),
        _ => true,
    }).collect()
}

/// [`scopes_for`] the signed-in account.
pub fn my_scopes(app: AppState) -> Vec<DataScope> {
    scopes_for(app.current_user.peek().as_ref())
}

/// Fetches one slice of data into the cache. Failures keep the old data.
pub async fn load(app: AppState, scope: DataScope) {
    // Whoever asks (a live update, a page), nothing the server refuses this account is requested.
    if !my_scopes(app).contains(&scope) {
        return;
    }
    let AppState {
        mut map,
        mut work_items,
        mut assets,
        mut decisions,
        mut agenda,
        mut notifications,
        mut photo_updates,
        mut open_callouts,
        mut detail_epoch,
        ..
    } = app;
    match scope {
        DataScope::Map => {
            if let Ok(v) = api::get(&format!("/estate/map{}", app.view_query())).await {
                if map.peek().as_ref() != Some(&v) {
                    map.set(Some(v));
                    *crate::views::personnel::REFRESH.write() += 1;
                }
            }
        }
        DataScope::WorkItems => {
            if let Ok(v) = api::get(&format!("/work-items{}", app.view_query())).await {
                if work_items.peek().as_ref() != Some(&v) {
                    work_items.set(Some(v));
                }
            }
            detail_epoch += 1;
        }
        DataScope::Assets => {
            if let Ok(v) = api::get("/assets").await {
                if assets.peek().as_ref() != Some(&v) {
                    assets.set(Some(v));
                }
            }
        }
        DataScope::Decisions => {
            if let Ok(v) = api::get::<Vec<shared::DecisionAlert>>(&format!("/decisions{}", app.view_query())).await {
                if decisions.peek().as_ref() != Some(&v) {
                    if let Some(old) = decisions.peek().as_ref() {
                        tell_reporter(app, old, &v);
                    }
                    decisions.set(Some(v));
                }
            }
        }
        DataScope::Agenda => {
            if let Ok(v) = api::get(&format!("/agenda{}", app.view_query())).await {
                if agenda.peek().as_ref() != Some(&v) {
                    agenda.set(Some(v));
                }
            }
        }
        DataScope::Notifications => {
            if let Ok(v) = api::get("/notifications").await {
                if *notifications.peek() != v {
                    notifications.set(v);
                }
            }
        }
        DataScope::Photos => {
            let (updates_url, callouts_url) = (format!("/photos/updates{}", app.view_query()), format!("/callouts/open{}", app.view_query()));
            let (updates, callouts) = futures::join!(api::get(&updates_url), api::get(&callouts_url));
            if let Ok(v) = updates {
                if *photo_updates.peek() != v {
                    photo_updates.set(v);
                }
            }
            if let Ok(v) = callouts {
                if *open_callouts.peek() != v {
                    open_callouts.set(v);
                }
            }
            detail_epoch += 1;
        }
        DataScope::Financial => {
            *crate::views::financial::EPOCH.write() += 1;
        }
        DataScope::Maintenance => {
            *crate::views::maint::EPOCH.write() += 1;
        }
        DataScope::JobOrders => {
            *crate::views::job_orders::EPOCH.write() += 1;
        }
        DataScope::Infractions => {
            *INFRACTIONS_EPOCH.write() += 1;
        }
        DataScope::Construction => {
            *CONSTRUCTION_EPOCH.write() += 1;
        }
        DataScope::Workforce => {
            // The portal refetches on REFRESH; a Maytungkulin reads no workforce lists.
            *crate::views::personnel::REFRESH.write() += 1;
            if app.role() != Some(shared::UserRole::Maytungkulin) {
                *crate::views::workforce_ops::RECORDS.write() += 1;
            }
        }
        DataScope::Settings => {
            if let Ok(v) = api::get::<shared::EstateSettings>("/settings").await {
                let mut settings = app.settings;
                if *settings.peek() != v {
                    settings.set(v);
                }
            }
        }
        DataScope::Users => {
            if let Ok(v) = api::get::<Vec<shared::User>>("/users").await {
                let mut users = app.users;
                let current = app.current_user;
                // Keep the acting user's name/role in step with edits made by the office.
                let me = current.peek().as_ref().and_then(|c| v.iter().find(|u| u.id == c.id).cloned());
                if me.is_some() && *current.peek() != me {
                    crate::refresh_identity(app, me.clone().unwrap());
                }
                if *users.peek() != v {
                    users.set(v);
                }
            }
        }
    }
}

/// Refreshes the given scopes in parallel.
pub async fn load_many(app: AppState, scopes: &[DataScope]) {
    join_all(scopes.iter().map(|s| load(app, *s))).await;
}

/// Tells the person who wrote a report what the office (or the owner) did with it,
/// the moment it happens.
fn tell_reporter(app: AppState, old: &[shared::DecisionAlert], new: &[shared::DecisionAlert]) {
    use shared::DecisionStatus::*;
    let Some(me) = app.user_id() else { return };
    for d in new.iter().filter(|d| d.reported_by == Some(me)) {
        let Some(before) = old.iter().find(|o| o.id == d.id) else { continue };
        if before.status == d.status {
            continue;
        }
        let title = format!("\u{201c}{}\u{201d}", d.title);
        let note = d.office_note.clone().map(|n| format!("{title}: {n}"));
        match d.status {
            OfficeApproved => app.toast(ToastTone::Success, "The office approved your report", Some(title)),
            OfficeDeclined => app.toast(ToastTone::Warning, "The office declined your report", note.or(Some(title))),
            OnHold => app.toast(ToastTone::Info, "The office put your report on hold", Some(title)),
            NeedsDetails => app.toast(ToastTone::Warning, "The office needs more details", note.or(Some(title))),
            PublishedPendingClient => app.toast(ToastTone::Info, "Your report was sent to the owner", Some(title)),
            ApprovedOptionA | ApprovedOptionB | AcknowledgedReceipt => app.toast(ToastTone::Info, "The owner answered your report", Some(title)),
            DraftInAdminQueue => {}
        }
    }
}

/// Fire-and-forget refresh (silent, keeps showing cached data meanwhile).
pub fn reload(app: AppState, scopes: Vec<DataScope>) {
    spawn(async move { load_many(app, &scopes).await });
}

/// Result of a write that may have been queued for later.
pub enum Outcome<T> {
    Saved(T),
    /// No signal — saved on this device and will sync automatically.
    Queued,
    Failed(String),
}

/// Sends a write. Staff writes made without signal go to the IndexedDB
/// queue instead of failing.
pub async fn mutate<B: Serialize, T: DeserializeOwned>(
    app: AppState,
    label: impl Into<String>,
    method: &str,
    path: impl Into<String>,
    body: &B,
) -> Outcome<T> {
    let path = path.into();
    let label = label.into();
    let body = serde_json::to_value(body).unwrap_or(serde_json::Value::Null);
    let staff = app.is_staff();
    // The same key goes with the queued copy: if this attempt was saved but its
    // reply timed out, the replay gets that reply instead of saving again.
    let key = api::new_request_key();
    if staff && !*app.is_online.peek() {
        return queue(app, label, method, path, body, key).await;
    }
    match api::send_keyed(method, &path, Some(&body), Some(&key)).await {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(v) => Outcome::Saved(v),
            Err(_) => Outcome::Failed("Saved, but the reply was unexpected. Please refresh.".into()),
        },
        Err(ApiFail::Network) if staff => queue(app, label, method, path, body, key).await,
        Err(e) => Outcome::Failed(e.message()),
    }
}

async fn queue<T>(app: AppState, label: String, method: &str, path: String, body: serde_json::Value, idempotency_key: String) -> Outcome<T> {
    let Some(user_id) = app.user_id() else {
        return Outcome::Failed("Please choose who you are first.".into());
    };
    let m = OfflineMutation { key: 0.0, label: label.clone(), method: method.into(), path, body, user_id, idempotency_key, queued_at: Utc::now(), refused: None };
    match offline_queue::enqueue(&m).await {
        Ok(()) => {
            refresh_pending(app).await;
            app.toast(
                ToastTone::Warning,
                "Saved on this device",
                Some(format!("No signal right now. \u{201c}{label}\u{201d} will sync automatically when you're back online.")),
            );
            Outcome::Queued
        }
        Err(e) => Outcome::Failed(save_error(&e)),
    }
}

/// The words for a failed offline save. A plain-HTTP address can't encrypt the queue, so nothing is stored.
fn save_error(e: &str) -> String {
    if e == offline_queue::NO_CRYPTO {
        "Saving without signal needs the secure (https) address. Nothing was saved; try again when you have signal.".into()
    } else {
        format!("Couldn't save offline: {e}")
    }
}

/// What a replay does with the server's answer (network failures are handled apart: stop).
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The session ended: stop and let the sign-in page take over.
    Stop,
    /// No access any more: the entry goes and its contents never stay.
    Drop,
    /// Anything else: keep it, with the server's words, for the person to retry or discard.
    Keep,
}

pub fn on_refusal(status: u16) -> Refusal {
    match status {
        401 => Refusal::Stop,
        403 => Refusal::Drop,
        _ => Refusal::Keep,
    }
}

/// Splits the queue into entries still to send and entries the server refused.
pub fn split(list: &[OfflineMutation]) -> (Vec<&OfflineMutation>, Vec<&OfflineMutation>) {
    list.iter().partition(|m| m.refused.is_none())
}

/// Entries waiting to be sent (not refused).
pub fn waiting_count(app: AppState) -> usize {
    split(&app.pending_offline_mutations.read()).0.len()
}

/// The signed-in person's refused entries, oldest first.
pub fn refused_mine(app: AppState) -> Vec<OfflineMutation> {
    let me = app.user_id();
    split(&app.pending_offline_mutations.read()).1.into_iter().filter(|m| Some(m.user_id) == me).cloned().collect()
}

/// Clears the server's refusal and sends the entry again.
pub async fn retry(app: AppState, mut m: OfflineMutation) {
    m.refused = None;
    let _ = offline_queue::update(&m).await;
    refresh_pending(app).await;
    flush(app).await;
}

pub async fn discard(app: AppState, key: f64) {
    let _ = offline_queue::remove(key).await;
    refresh_pending(app).await;
}

pub async fn refresh_pending(app: AppState) {
    let mut pending = app.pending_offline_mutations;
    if let Ok(list) = offline_queue::list().await {
        if *pending.peek() != list {
            pending.set(list);
        }
    }
}

/// Replays queued writes FIFO. Returns false if the network is still down.
pub async fn flush(app: AppState) -> bool {
    let mut syncing = app.syncing;
    if *syncing.peek() {
        return true;
    }
    syncing.set(true);
    let mut delivered = 0;
    let mut network_ok = true;
    if let Ok(list) = offline_queue::list().await {
        for m in list {
            // Each person's queued work is only sent from their own session.
            if Some(m.user_id) != app.user_id() || m.refused.is_some() {
                continue;
            }
            let key = Some(m.idempotency_key.as_str()).filter(|k| !k.is_empty());
            match api::send_keyed(&m.method, &m.path, Some(&m.body), key).await {
                Ok(_) => {
                    let _ = offline_queue::remove(m.key).await;
                    delivered += 1;
                }
                Err(ApiFail::Network) => {
                    network_ok = false;
                    break;
                }
                Err(ApiFail::Server(status, msg)) => match on_refusal(status) {
                    Refusal::Stop => break,
                    Refusal::Drop => {
                        let _ = offline_queue::remove(m.key).await;
                        app.toast(ToastTone::Error, format!("\u{201c}{}\u{201d} wasn't sent: you no longer have access.", m.label), None);
                    }
                    Refusal::Keep => {
                        // If it can't be marked (an old plain entry on a plain-HTTP address can't be sealed again),
                        // drop it with the server's words rather than replay it on every pass.
                        if offline_queue::update(&OfflineMutation { refused: Some(msg.clone()), ..m.clone() }).await.is_err() {
                            let _ = offline_queue::remove(m.key).await;
                            app.toast(ToastTone::Error, format!("Couldn't sync \u{201c}{}\u{201d}", m.label), Some(msg));
                        }
                    }
                },
            }
            refresh_pending(app).await;
        }
    }
    refresh_pending(app).await;
    syncing.set(false);
    if delivered > 0 {
        app.toast(
            ToastTone::Success,
            format!("Sent {} you saved offline", util::plural(delivered, "update")),
            Some("Everything you did without signal is now with the team.".into()),
        );
        load_many(app, &my_scopes(app)).await;
    }
    network_ok
}

/// Watches connectivity and flushes the queue whenever signal returns.
pub async fn connectivity_loop(app: AppState) {
    let mut is_online = app.is_online;
    refresh_pending(app).await;
    let mut cool_down = 0u32;
    loop {
        let online = util::navigator_online();
        if online != *is_online.peek() {
            is_online.set(online);
            if online {
                app.toast(ToastTone::Success, "Back online", None);
                load_many(app, &my_scopes(app)).await;
            }
        }
        if cool_down > 0 {
            cool_down -= 1;
        } else if online && app.pending_offline_mutations.peek().iter().any(|m| m.refused.is_none()) && !flush(app).await {
            // Signal is still too weak; try again in ~10 seconds.
            cool_down = 7;
        }
        TimeoutFuture::new(1500).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::access::AccessOverrides;
    use shared::{Permission, User, UserRole};

    fn person(role: UserRole, granted: Vec<Permission>, revoked: Vec<Permission>) -> User {
        let mut u: User = serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::nil(), "name": "", "role": role, "phone": "", "username": "", "assigned_area_ids": []
        }))
        .unwrap();
        u.permissions = AccessOverrides { granted, revoked }.effective(role);
        u
    }

    fn entry(refused: Option<&str>) -> OfflineMutation {
        OfflineMutation {
            key: 0.0, label: "x".into(), method: "POST".into(), path: "/x".into(), body: serde_json::Value::Null,
            user_id: uuid::Uuid::nil(), idempotency_key: String::new(), queued_at: Utc::now(), refused: refused.map(Into::into),
        }
    }

    #[test]
    fn a_refused_replay_is_kept_unless_it_is_a_401_or_403() {
        assert_eq!(on_refusal(401), Refusal::Stop);
        assert_eq!(on_refusal(403), Refusal::Drop);
        for status in [400, 404, 409, 422, 500, 503] {
            assert_eq!(on_refusal(status), Refusal::Keep, "{status}");
        }
        let list = vec![entry(None), entry(Some("Not found")), entry(None)];
        let (waiting, refused) = split(&list);
        assert_eq!((waiting.len(), refused.len()), (2, 1));
        // Entries saved before this field existed read as waiting.
        let mut old = serde_json::to_value(entry(None)).unwrap();
        old.as_object_mut().unwrap().remove("refused");
        assert_eq!(serde_json::from_value::<OfflineMutation>(old).unwrap().refused, None);
    }

    #[test]
    fn saving_without_webcrypto_says_why() {
        assert!(save_error(offline_queue::NO_CRYPTO).starts_with("Saving without signal needs the secure (https) address. Nothing was saved"));
        assert_eq!(save_error("disk full"), "Couldn't save offline: disk full");
    }

    #[test]
    fn each_account_loads_only_what_the_server_gives_it() {
        let all: Vec<_> = ALL_SCOPES.into_iter().filter(|s| !matches!(s, DataScope::Financial | DataScope::Infractions | DataScope::Construction)).collect();
        assert_eq!(scopes_for(None), ALL_SCOPES.to_vec(), "before sign-in, start_session passes the list itself");
        for role in [UserRole::VipClient, UserRole::OfficeAdmin, UserRole::SiteMonitor] {
            assert_eq!(scopes_for(Some(&person(role, vec![], vec![]))), all, "{role:?} keeps everything");
        }
        let financial = scopes_for(Some(&person(UserRole::OfficeStaff, vec![Permission::AccessFinancial], vec![])));
        assert!(financial.contains(&DataScope::Financial));
        assert!(!financial.contains(&DataScope::Map) && !financial.contains(&DataScope::Assets));
        let bare = scopes_for(Some(&person(UserRole::OfficeStaff, vec![], vec![])));
        assert!(!bare.contains(&DataScope::Map) && !bare.contains(&DataScope::Assets), "no workspace: no map, no equipment");
        assert_eq!(bare.len(), all.len() - 2, "the rest come back empty, not refused");
        assert_eq!(scopes_for(Some(&person(UserRole::OfficeStaff, vec![Permission::AccessConstruction], vec![]))), all);
        let unplaced = person(UserRole::SiteMonitor, vec![], vec![Permission::AccessConstruction, Permission::AccessMaintenance]);
        assert_eq!(scopes_for(Some(&unplaced)), bare, "the same for any staff whose workspaces were taken away");
        assert_eq!(scopes_for(Some(&person(UserRole::Maytungkulin, vec![], vec![]))), vec![DataScope::Notifications, DataScope::Workforce]);
    }
}

//! Global application state (`AppState`), shared through Dioxus context.
//!
//! Every screen reads from these cached signals, so switching pages is
//! instant and background refreshes never flash a loading state.

use std::collections::HashMap;

use dioxus::prelude::*;
use gloo_timers::future::TimeoutFuture;
use shared::api::*;
use shared::*;
use uuid::Uuid;

use crate::services::offline_queue::OfflineMutation;
use crate::util::{self, FlatArea};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Success,
    Info,
    Warning,
    Error,
}

/// A button on a toast (Phase 16B: "Undo"). Clicking it runs `run` and dismisses the toast.
#[derive(Clone)]
pub struct ToastAction {
    pub label: String,
    pub run: std::rc::Rc<dyn Fn()>,
}

impl PartialEq for ToastAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && std::rc::Rc::ptr_eq(&self.run, &other.run)
    }
}

impl std::fmt::Debug for ToastAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ToastAction({})", self.label)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub tone: ToastTone,
    pub title: String,
    pub body: Option<String>,
    pub leaving: bool,
    pub action: Option<ToastAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapLayer {
    /// Residences, multi-purpose facilities, gardens & pool (owner default).
    FrontOfHouse,
    /// Utilities and the contractor yard.
    Infrastructure,
}

#[derive(Clone, Copy)]
pub struct AppState {
    // --- who is using the app (dev-mode role switcher)
    pub users: Signal<Vec<User>>,
    pub settings: Signal<EstateSettings>,
    pub current_user: Signal<Option<User>>,
    /// False until we know whether someone is signed in.
    pub auth_ready: Signal<bool>,
    // --- connectivity
    pub is_online: Signal<bool>,
    pub pending_offline_mutations: Signal<Vec<OfflineMutation>>,
    pub ws_connected: Signal<bool>,
    pub syncing: Signal<bool>,
    // --- notifications
    pub toasts: Signal<Vec<Toast>>,
    toast_seq: Signal<u64>,
    // --- cached data
    pub map: Signal<Option<EstateMapResponse>>,
    pub work_items: Signal<Option<Vec<WorkItem>>>,
    pub assets: Signal<Option<AssetsResponse>>,
    pub decisions: Signal<Option<Vec<DecisionAlert>>>,
    pub agenda: Signal<Option<AgendaResponse>>,
    pub notifications: Signal<Vec<Notification>>,
    pub photo_updates: Signal<Vec<PhotoUpdate>>,
    pub open_callouts: Signal<Vec<OpenCallOut>>,
    pub details: Signal<HashMap<Uuid, WorkItemDetail>>,
    /// Bumped whenever project details may be stale.
    pub detail_epoch: Signal<u64>,
    // --- shared UI state
    pub active_parent_area: Signal<Option<Uuid>>,
    pub map_layer: Signal<MapLayer>,
    pub equipment_zone: Signal<Option<Uuid>>,
    /// The workspace chosen on this device; see `current_workspace`.
    pub workspace: Signal<Option<Domain>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            users: Signal::new(Vec::new()),
            settings: Signal::new(EstateSettings::default()),
            current_user: Signal::new(None),
            auth_ready: Signal::new(false),
            is_online: Signal::new(true),
            pending_offline_mutations: Signal::new(Vec::new()),
            ws_connected: Signal::new(false),
            syncing: Signal::new(false),
            toasts: Signal::new(Vec::new()),
            toast_seq: Signal::new(0),
            map: Signal::new(None),
            work_items: Signal::new(None),
            assets: Signal::new(None),
            decisions: Signal::new(None),
            agenda: Signal::new(None),
            notifications: Signal::new(Vec::new()),
            photo_updates: Signal::new(Vec::new()),
            open_callouts: Signal::new(Vec::new()),
            details: Signal::new(HashMap::new()),
            detail_epoch: Signal::new(0),
            active_parent_area: Signal::new(None),
            map_layer: Signal::new(MapLayer::FrontOfHouse),
            equipment_zone: Signal::new(None),
            workspace: Signal::new(None),
        }
    }

    /// Workspaces are switched on (Access → Modules) and this staff member can enter at
    /// least one. The owner keeps the unfiltered Showcase, even with Financial (D-46).
    pub fn workspaces_on(&self) -> bool {
        self.settings.read().workspaces_enabled
            && !self.is_vip()
            && self.current_user.read().as_ref().is_some_and(|u| !u.workspaces().is_empty())
    }

    /// The open workspace: the one chosen here while still allowed, else the
    /// remembered or first allowed one. `None` while workspaces are off.
    pub fn current_workspace(&self) -> Option<Domain> {
        if !self.workspaces_on() {
            return None;
        }
        let user = self.current_user.read();
        let u = user.as_ref()?;
        (*self.workspace.read()).filter(|d| u.can(d.permission())).or(u.home_workspace())
    }

    /// `?domain=…` for list requests in the open workspace (empty while off).
    pub fn view_query(&self) -> String {
        self.current_workspace().map(|d| format!("?domain={}", d.as_str())).unwrap_or_default()
    }

    pub fn role(&self) -> Option<UserRole> {
        self.current_user.read().as_ref().map(|u| u.role)
    }

    pub fn is_vip(&self) -> bool {
        self.role() == Some(UserRole::VipClient)
    }

    pub fn is_staff(&self) -> bool {
        self.role().map(|r| r.is_staff()).unwrap_or(false)
    }

    pub fn is_admin(&self) -> bool {
        self.role() == Some(UserRole::OfficeAdmin)
    }

    /// See [`lacks_workspace`].
    pub fn lacks_workspace(&self) -> bool {
        self.current_user.read().as_ref().is_some_and(lacks_workspace)
    }

    /// Checks the access matrix (the server checks again on every action).
    pub fn can(&self, p: Permission) -> bool {
        self.current_user.read().as_ref().map(|u| u.can(p)).unwrap_or(false)
    }

    pub fn user_id(&self) -> Option<Uuid> {
        self.current_user.read().as_ref().map(|u| u.id)
    }

    pub fn flat_areas(&self) -> Vec<FlatArea> {
        self.map.read().as_ref().map(util::flatten).unwrap_or_default()
    }

    pub fn work_item(&self, id: Uuid) -> Option<WorkItem> {
        self.work_items.read().as_ref()?.iter().find(|w| w.id == id).cloned()
    }

    /// Mirrors the server: Site Monitors work only in their zones and the zones inside them.
    pub fn can_work_in(&self, area: Uuid) -> bool {
        let Some(me) = self.current_user.read().clone() else { return false };
        let flat = self.flat_areas();
        shared::access::works_in(&me, area, |z| flat.iter().find(|a| a.area.id == z).and_then(|a| a.area.parent_id))
    }

    pub fn user_name(&self, id: Uuid) -> String {
        self.users.read().iter().find(|u| u.id == id).map(|u| u.name.clone()).unwrap_or_else(|| "The team".into())
    }

    /// Shows a calm toast that dismisses itself.
    pub fn toast(&self, tone: ToastTone, title: impl Into<String>, body: Option<String>) {
        let duration = match tone {
            ToastTone::Error => 6500,
            ToastTone::Warning => 6000,
            _ => 4200,
        };
        self.push_toast(tone, title.into(), body, None, duration);
    }

    /// A toast with one button (Phase 16B: "Undo"), kept for `ms` milliseconds.
    pub fn toast_with_action(&self, title: impl Into<String>, label: impl Into<String>, run: impl Fn() + 'static, ms: u32) {
        let action = ToastAction { label: label.into(), run: std::rc::Rc::new(run) };
        self.push_toast(ToastTone::Info, title.into(), None, Some(action), ms);
    }

    fn push_toast(&self, tone: ToastTone, title: String, body: Option<String>, action: Option<ToastAction>, duration: u32) {
        let mut seq = self.toast_seq;
        let mut toasts = self.toasts;
        let id = *seq.peek() + 1;
        seq.set(id);
        toasts.write().push(Toast { id, tone, title, body, leaving: false, action });
        // Keep at most four on screen.
        if toasts.peek().len() > 4 {
            toasts.write().remove(0);
        }
        spawn(async move {
            TimeoutFuture::new(duration).await;
            dismiss_toast(toasts, id).await;
        });
    }

    pub fn success(&self, title: impl Into<String>) {
        self.toast(ToastTone::Success, title, None);
    }

    pub fn error(&self, message: impl Into<String>) {
        self.toast(ToastTone::Error, "That didn't work", Some(message.into()));
    }
}

/// Staff with neither the Construction nor the Maintenance workspace. The server
/// refuses them the estate map, equipment and site files, and their lists come back empty.
pub fn lacks_workspace(u: &User) -> bool {
    !u.sees_domain(None)
}

/// Animates a toast out, then removes it.
pub async fn dismiss_toast(mut toasts: Signal<Vec<Toast>>, id: u64) {
    if let Some(t) = toasts.write().iter_mut().find(|t| t.id == id) {
        t.leaving = true;
    }
    TimeoutFuture::new(220).await;
    toasts.write().retain(|t| t.id != id);
}

pub fn use_app() -> AppState {
    use_context::<AppState>()
}

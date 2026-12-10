//! Real-time WebSocket events.
//!
//! The backend routes each event by role ("VIP Attention Protection"):
//! the VIP only ever receives the few Tier-1 events that truly need them,
//! while staff receive every client action instantly.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::*;

/// Which slice of cached data changed, so clients can refresh quietly.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum DataScope {
    Map,
    WorkItems,
    Assets,
    Decisions,
    Agenda,
    Notifications,
    Photos,
    Users,
    Settings,
    /// Service 5 workforce: workers and their records.
    Workforce,
    /// Internal maintenance records. Only ever sent to staff connections.
    Maintenance,
    /// Job order print requests. Only ever sent to staff connections.
    JobOrders,
    /// Financial workspace data; only sent to accounts granted entry.
    Financial,
    /// Infraction cases (IDM); only sent to accounts that can see them, and never with content.
    Infractions,
    /// Construction progress plans, teams and audit; only sent to accounts that can see them.
    Construction,
}

impl DataScope {
    /// Every scope: what a reset, restore or reconnect refreshes.
    pub const ALL: [DataScope; 15] = {
        use DataScope::*;
        [Map, WorkItems, Assets, Decisions, Agenda, Notifications, Photos, Users, Settings, Workforce, Maintenance, JobOrders, Financial, Infractions, Construction]
    };
}

#[cfg(test)]
mod scope_tests {
    use super::DataScope;

    #[test]
    fn all_lists_every_scope() {
        // Adding a variant breaks this match: add it to ALL too.
        let index = |s: DataScope| match s {
            DataScope::Map => 0,
            DataScope::WorkItems => 1,
            DataScope::Assets => 2,
            DataScope::Decisions => 3,
            DataScope::Agenda => 4,
            DataScope::Notifications => 5,
            DataScope::Photos => 6,
            DataScope::Users => 7,
            DataScope::Settings => 8,
            DataScope::Workforce => 9,
            DataScope::Maintenance => 10,
            DataScope::JobOrders => 11,
            DataScope::Financial => 12,
            DataScope::Infractions => 13,
            DataScope::Construction => 14,
        };
        let found: Vec<usize> = DataScope::ALL.iter().map(|&s| index(s)).collect();
        assert_eq!(found, (0..DataScope::ALL.len()).collect::<Vec<_>>());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data")]
pub enum WsEvent {
    // ---------------------------------------------- Tier 1: instant to VIP
    /// An Office Admin published a decision for the client.
    DecisionPublished(DecisionAlert),
    /// An equipment breakdown caused a full work stoppage.
    EquipmentStoppage { asset: Asset, work_item_title: Option<String> },
    /// Staff resolved one of the client's photo call-outs.
    CallOutResolved(PhotoCallOut),
    /// The 5:00 PM digest.
    DailyDigest(Notification),

    // ---------------------------------------------- instant to staff
    /// The client approved an option or acknowledged an update.
    DecisionResponded(DecisionAlert),
    /// The client dropped a new pin on a photo.
    CallOutCreated { callout: PhotoCallOut, work_item_id: Uuid },
    /// The client booked a Quiet Day; these tasks need a new date.
    QuietDayActivated { occasion: EstateAgendaItem, flagged: Vec<EstateAgendaItem> },
    /// The client signed off a project.
    ProjectSignedOff(WorkItem),
    /// Deadline warnings, roster prompts and other staff notices.
    StaffNotice(Notification),

    // ---------------------------------------------- everyone, silent
    /// Data changed; refresh in the background without interrupting.
    DataChanged {
        scopes: Vec<DataScope>,
        /// The device that made the change (its `x-client-id`), so it can skip its own echo.
        #[serde(default)]
        origin: Option<String>,
    },
    /// Server greeting after a successful connection.
    Hello { role: UserRole },
}

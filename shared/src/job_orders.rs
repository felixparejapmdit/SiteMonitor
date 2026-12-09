//! Job order print requests. Someone who may print job orders but not approve
//! them asks first; a person with "Approve job orders" approves or rejects, and
//! approvers print without asking.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Exactly what the print view prints: these people (none = everyone), for
/// this date, by this scope and default signatory.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct JobOrderBatch {
    pub ids: Vec<Uuid>,
    pub date: String,
    pub mode: String,
    pub sig: String,
    /// What the job orders said when asked (see `fingerprint`): a mid-day change
    /// to anyone's task makes a new batch, which needs its own approval.
    pub fingerprint: String,
}

/// A short, stable hash of the text on the job orders (FNV-1a, 64-bit).
pub fn fingerprint<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        // The separator keeps ("ab", "c") apart from ("a", "bc").
        for b in p.as_ref().bytes().chain([0x1f]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// The fingerprint of what these people's job orders say (order doesn't matter).
pub fn workers_fingerprint<'a>(workers: impl IntoIterator<Item = &'a crate::models::Worker>) -> String {
    let mut scope: Vec<&crate::models::Worker> = workers.into_iter().collect();
    scope.sort_by_key(|w| w.id);
    fingerprint(scope.iter().flat_map(|w| {
        [w.id.to_string(), w.name.clone(), w.trade.clone(), w.project_group.clone(), w.status.label().to_string(), w.remarks.clone(), w.area.clone(), w.project.clone(), w.task.clone()]
            .into_iter()
            .chain([w.tomorrow_status.clone(), w.tomorrow_reason.clone(), w.tomorrow_area.clone(), w.tomorrow_project.clone(), w.tomorrow.clone()])
    }))
}

/// The fingerprint of a batch's people, as the print view takes it: the chosen
/// ones, or everyone not archived when none are chosen.
pub fn batch_fingerprint(workers: &[crate::models::Worker], ids: &[Uuid]) -> String {
    workers_fingerprint(workers.iter().filter(|w| if ids.is_empty() { !w.archived } else { ids.contains(&w.id) }))
}

impl JobOrderBatch {
    /// Sorted and without repeats, so the same batch always compares equal.
    pub fn normalized(mut self) -> Self {
        self.ids.sort();
        self.ids.dedup();
        self.sig = self.sig.trim().to_string();
        self
    }

    /// Why it can't be asked for, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if NaiveDate::parse_from_str(&self.date, "%Y-%m-%d").is_err() {
            return Some("Choose the date on the job orders.");
        }
        if !matches!(self.mode.as_str(), "all" | "by-project-group" | "by-signatory") {
            return Some("That print scope isn't one the print view offers.");
        }
        if self.ids.len() > 5000 || self.sig.len() > 200 || self.fingerprint.len() > 64 {
            return Some("That batch is too large.");
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum JobOrderStatus {
    Pending,
    Approved,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobOrderRequest {
    pub id: Uuid,
    pub batch: JobOrderBatch,
    pub requested_by: Uuid,
    pub requested_by_name: String,
    pub requested_at: DateTime<Utc>,
    pub status: JobOrderStatus,
    #[serde(default)]
    pub decided_by_name: Option<String>,
    #[serde(default)]
    pub decided_at: Option<DateTime<Utc>>,
}

/// What the sidebar's Job Orders button and the approvers' banner show.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct JobOrderBoard {
    /// Active people with job orders switched on (who would get one).
    pub available: i64,
    /// Approvers: every request still waiting and the last 30 days'. Anyone else: their own.
    pub requests: Vec<JobOrderRequest>,
}

impl JobOrderBoard {
    pub fn waiting(&self) -> usize {
        self.requests.iter().filter(|r| r.status == JobOrderStatus::Pending).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_batch_compares_equal_and_a_bad_one_is_refused() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let batch = |ids: Vec<Uuid>| JobOrderBatch { ids, date: "2026-12-06".into(), mode: "all".into(), sig: " Ana ".into(), fingerprint: String::new() }.normalized();
        assert_eq!(batch(vec![b, a, b]), batch(vec![a, b]));
        assert_eq!(batch(vec![]).problem(), None);
        assert!(JobOrderBatch { mode: "everything".into(), ..batch(vec![]) }.problem().is_some());
        assert!(JobOrderBatch { date: "tomorrow".into(), ..batch(vec![]) }.problem().is_some());
        assert!(JobOrderBatch { fingerprint: "x".repeat(65), ..batch(vec![]) }.problem().is_some());
    }

    #[test]
    fn a_changed_task_changes_the_fingerprint() {
        let fp = fingerprint(["Ana", "Hall", "Lay blocks"]);
        assert_eq!(fp, fingerprint(["Ana", "Hall", "Lay blocks"]));
        assert_eq!(fp.len(), 16);
        assert_ne!(fp, fingerprint(["Ana", "Hall", "Paint gate"]));
        assert_ne!(fingerprint(["ab", "c"]), fingerprint(["a", "bc"]));
    }

    #[test]
    fn a_batch_covers_its_chosen_people_or_everyone_still_working() {
        let blank = serde_json::json!({ "id": Uuid::nil(), "a_number": "", "name": "", "phone": "", "trade": "", "department": "", "area": "", "project_group": "",
                                        "group_role": "", "status": "Present", "archived": false, "updated_at": "2026-12-06T00:00:00Z" });
        let worker = |n: u128, task: &str, archived: bool| crate::models::Worker {
            id: Uuid::from_u128(n),
            name: format!("Worker {n}"),
            task: task.into(),
            archived,
            ..serde_json::from_value(blank.clone()).unwrap()
        };
        let (a, b, gone) = (worker(1, "Lay blocks", false), worker(2, "Paint gate", false), worker(3, "", true));
        let all = [a.clone(), b.clone(), gone.clone()];
        // Nobody chosen: everyone not archived, in any order.
        assert_eq!(batch_fingerprint(&all, &[]), workers_fingerprint([&a, &b]));
        assert_eq!(batch_fingerprint(&[b.clone(), gone.clone(), a.clone()], &[]), batch_fingerprint(&all, &[]));
        // Chosen people count even when archived; the others don't.
        assert_eq!(batch_fingerprint(&all, &[gone.id, a.id]), workers_fingerprint([&a, &gone]));
        let moved = crate::models::Worker { task: "Sweep".into(), ..b.clone() };
        assert_eq!(batch_fingerprint(&[a.clone(), moved.clone()], &[a.id]), batch_fingerprint(&all, &[a.id]));
        assert_ne!(batch_fingerprint(&[a.clone(), moved], &[]), batch_fingerprint(&all, &[]));
        // A fixed value, so other copies of the hash (the e2e tests' one) can be checked against it.
        assert_eq!(fingerprint(["Ana", "Hall", "Lay blocks"]), "26a5199e537dcb93");
    }
}

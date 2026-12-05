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
}

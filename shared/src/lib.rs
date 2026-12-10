//! `shared` — the single source of truth for SiteMonitor's domain.
//!
//! Compiled both natively (Axum backend) and to `wasm32-unknown-unknown`
//! (Dioxus frontend). Keep this crate free of platform-specific dependencies.

pub mod access;
pub mod api;
pub mod construction;
pub mod csv;
pub mod financial;
pub mod financial_ledger;
pub mod financial_search;
pub mod geometry;
pub mod incidents;
pub mod infractions;
pub mod job_orders;
pub mod labels;
pub mod maint_alerts;
pub mod maintenance;
pub mod materials;
pub mod models;
pub mod money;
pub mod portal;
pub mod residential;
pub mod residential_assets;
pub mod residential_work;
pub mod schedule;
pub mod ws;

pub use access::{AccessOverrides, Permission};
pub use labels::Tone;
pub use models::*;

//! Goblins owns orchestration; Herdr owns persistent terminal sessions.

pub mod agents;
pub mod away;
mod ceo_playbook;
pub mod ceo_wake;
pub mod child_process;
pub mod classification;
pub mod controller;
pub mod decision_model;
pub mod delivery_policy;
pub mod environment;
pub mod gates;
pub mod harness;
pub mod herdr;
pub mod integrations;
pub mod mcp;
pub mod mobile;
pub mod orchestration;
pub mod overlap;
pub mod playbooks;
pub mod portfolio;
pub mod portfolio_queue;
pub mod projects;
pub mod questions;
mod redis_cache;
pub mod repository_index;
pub mod resources;
pub mod rules;
pub mod scheduled_asks;
pub mod secrets;
pub mod semantic_index;
pub mod session;
pub mod shows;
pub mod speech;
pub mod state;
pub mod task_checks;
mod task_messages;
pub mod tasks;
pub mod terminal;
pub mod v1_import;
pub mod workflow;
pub mod workspace;

pub mod bridge;
pub mod checking;
pub mod context;

pub mod worker_ledger;

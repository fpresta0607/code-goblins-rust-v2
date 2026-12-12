//! Goblins owns orchestration; Herdr owns persistent terminal sessions.

pub mod agents;
pub mod archive;
pub mod attachments;
pub mod auto_update;
pub mod away;
pub mod backup;
pub mod browser;
mod ceo_playbook;
pub mod ceo_wake;
pub mod child_process;
pub mod classification;
pub mod controller;
pub mod decided_by;
pub mod decision_model;
pub mod delivery_policy;
pub mod engine_stop;
pub mod environment;
pub mod gates;
pub mod github_reads;
pub mod harness;
pub mod herdr;
pub mod housekeeping;
pub mod integrations;
pub mod mcp;
pub mod mobile;
pub mod orchestration;
pub mod overlap;
pub mod owner_cards;
pub mod phone;
pub mod phone_devices;
pub mod pictures;
pub mod playbooks;
pub mod portfolio;
pub mod portfolio_queue;
pub mod project_folders;
pub mod projects;
mod public_network;
pub mod questions;
mod redis_cache;
pub mod repository_index;
pub mod resources;
pub mod retention;
pub mod rules;
pub mod secrets;
pub mod semantic_index;
pub mod session;
pub mod shows;
pub mod site_tabs;
pub mod sites;
pub mod speech;
pub mod state;
pub mod storage;
pub mod task_checks;
mod task_messages;
pub mod tasks;
pub mod terminal;
pub mod ui_state;
pub mod uninstall;
pub mod updates;
pub mod v1_import;
pub mod workflow;
pub mod workspace;

pub mod bridge;
pub mod checking;
pub mod computer;
pub mod context;
pub mod driving;
pub mod qualification_picture;
pub mod screen_connector;
pub mod screens;

pub mod worker_ledger;

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

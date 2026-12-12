mod connector_oauth;
pub mod control;

pub mod api;
pub mod application;
pub mod away_api;
pub mod browser_api;
pub mod cards_api;
pub mod decision_api;
pub mod engine_api;
pub mod engine_challenge;
pub mod engine_stop_api;
pub mod environment_api;
mod folders_api;
pub mod frame_socket;
pub mod git_api;
pub mod screens_api;
pub mod sites_api;
pub mod storage_api;
pub mod storage_backup;
pub mod updates_api;
pub mod usage_api;

pub mod acp_registry;
pub mod setup;
mod setup_parts;
pub mod update_preference_api;

pub mod mobile;
pub mod phone;
pub mod phone_api;
mod phone_limit;
pub mod phone_listener;
mod phone_server;
pub mod phone_sessions;
pub mod worker;

pub mod acp_qualification;

mod agui;

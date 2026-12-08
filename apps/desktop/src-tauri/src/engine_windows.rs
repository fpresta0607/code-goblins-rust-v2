//! Windows: the engine is a Linux program and runs inside WSL2.
use crate::connection;
use std::path::PathBuf;
use tauri::Url;

pub struct Engine;

impl Engine {
    pub fn locate(_resources: PathBuf) -> connection::Result<Self> {
        Ok(Self)
    }

    pub fn start_or_connect(&self, _start: bool) -> connection::Result<Url> {
        Err("this build cannot reach an engine inside WSL2 yet".into())
    }
}

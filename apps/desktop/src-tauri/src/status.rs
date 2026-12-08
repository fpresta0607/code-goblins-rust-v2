//! What the shell tells the owner while it brings the engine up. The wording
//! shown in the window lives in the packaged offline page, one block per
//! anchor; the line and reason here go to the window title.

/// One plain line of progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub anchor: &'static str,
    pub line: &'static str,
}

impl Step {
    pub const FINDING: Self = Self {
        anchor: "step-engine",
        line: "Looking for a running engine",
    };
    pub const STARTING: Self = Self {
        anchor: "step-start",
        line: "Starting the engine",
    };
    pub const WAITING: Self = Self {
        anchor: "step-wait",
        line: "Waiting for the engine to answer",
    };
}

/// Why the engine is not available. The offline page states the reason and
/// the one action to take under the same anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub anchor: &'static str,
    pub reason: String,
}

impl Problem {
    pub fn new(anchor: &'static str, reason: impl Into<String>) -> Self {
        Self {
            anchor,
            reason: reason.into(),
        }
    }

    pub fn engine_files_missing() -> Self {
        Self::new(
            "engine-files-missing",
            "This installation has no engine files",
        )
    }

    /// A record that cannot be verified is never authority to start a second engine.
    pub fn engine_unverified() -> Self {
        Self::new(
            "engine-unverified",
            "An engine record exists that could not be verified",
        )
    }

    pub fn engine_exited() -> Self {
        Self::new("engine-exited", "The engine stopped while it was starting")
    }

    /// The engine may still come up, so nothing is stopped or started again.
    pub fn start_unconfirmed() -> Self {
        Self::new("start-unconfirmed", "The engine did not answer in time")
    }
}

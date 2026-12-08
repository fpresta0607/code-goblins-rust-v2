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

    pub fn start_failed() -> Self {
        Self::new("start-failed", "The engine could not be started")
    }

    pub fn engine_exited() -> Self {
        Self::new("engine-exited", "The engine stopped while it was starting")
    }

    /// The engine may still come up, so nothing is stopped or started again.
    pub fn start_unconfirmed() -> Self {
        Self::new("start-unconfirmed", "The engine did not answer in time")
    }
}

/// The packaged page must hold a block for every anchor the shell can show,
/// or the owner would be left looking at the opening line.
#[cfg(test)]
pub mod page {
    use super::{Problem, Step};

    const PAGE: &str = include_str!("../../offline/index.html");

    pub fn assert_shows_step(step: Step) {
        let block = format!("id=\"{}\">{}</p>", step.anchor, step.line);
        assert!(PAGE.contains(&block), "offline page lacks {block}");
    }

    pub fn assert_shows_problem(problem: &Problem) {
        let block = format!(
            "<section class=\"state problem\" id=\"{}\">",
            problem.anchor
        );
        assert!(PAGE.contains(&block), "offline page lacks {block}");
    }

    #[test]
    fn the_page_has_a_block_for_every_shared_step_and_problem() {
        for step in [Step::FINDING, Step::STARTING, Step::WAITING] {
            assert_shows_step(step);
        }
        for problem in [
            Problem::engine_files_missing(),
            Problem::engine_unverified(),
            Problem::start_failed(),
            Problem::engine_exited(),
            Problem::start_unconfirmed(),
        ] {
            assert_shows_problem(&problem);
        }
    }

    #[test]
    fn the_page_shows_one_block_at_a_time_and_stays_free_of_script() {
        assert!(!PAGE.contains("<script"));
        assert_eq!(PAGE.matches("class=\"default\"").count(), 1);
        let last_block = PAGE.rfind("class=\"state").expect("state blocks");
        assert!(PAGE.find("class=\"default\"").expect("default line") > last_block);
    }
}

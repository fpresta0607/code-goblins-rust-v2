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

    pub fn launch_refused() -> Self {
        Self::new(
            "launch-refused",
            "The engine did not give this window a launch code",
        )
    }
}

/// The packaged page must hold a block for every anchor the shell can show,
/// or the owner would be left looking at the opening line.
#[cfg(test)]
pub mod page {
    use super::{Problem, Step};

    pub const SHELL: &str = include_str!("../../offline/index.html");
    pub const WINDOWS: &str = include_str!("../../offline/windows.html");

    pub fn assert_shows_step(page: &str, step: Step) {
        let block = format!("id=\"{}\">{}</p>", step.anchor, step.line);
        assert!(page.contains(&block), "offline page lacks {block}");
    }

    fn block<'a>(page: &'a str, anchor: &str) -> &'a str {
        let start = ["problem", "wait"]
            .iter()
            .find_map(|kind| {
                page.find(&format!("<section class=\"state {kind}\" id=\"{anchor}\">"))
            })
            .unwrap_or_else(|| panic!("offline page lacks a block for {anchor}"));
        let length = page[start..]
            .find("</section>")
            .unwrap_or_else(|| panic!("the block for {anchor} is not closed"));
        &page[start..start + length]
    }

    pub fn assert_offers_the_owner_a_way_on(page: &str, problem: &Problem) {
        let block = block(page, problem.anchor);
        assert!(block.contains("<h3>"), "{} has no heading", problem.anchor);
        assert!(
            block.contains("class=\"action\"") || block.contains("<p>"),
            "{} names nothing the owner can do",
            problem.anchor
        );
    }

    pub fn assert_has_press(page: &str, problem: &Problem) {
        assert!(
            block(page, problem.anchor).contains("<a class=\"action\" href=\"retry\">"),
            "{} offers no press",
            problem.anchor
        );
    }

    #[test]
    fn both_pages_have_a_block_for_every_shared_step_and_problem() {
        for page in [SHELL, WINDOWS] {
            for step in [Step::FINDING, Step::STARTING, Step::WAITING] {
                assert_shows_step(page, step);
            }
            for problem in [
                Problem::engine_files_missing(),
                Problem::engine_unverified(),
                Problem::start_failed(),
                Problem::engine_exited(),
                Problem::start_unconfirmed(),
                Problem::launch_refused(),
            ] {
                assert_offers_the_owner_a_way_on(page, &problem);
            }
        }
    }

    #[test]
    fn both_pages_show_one_block_at_a_time_and_stay_free_of_script() {
        for page in [SHELL, WINDOWS] {
            assert!(!page.contains("<script"));
            assert_eq!(page.matches("class=\"default\"").count(), 1);
            let last_block = page.rfind("class=\"state").expect("state blocks");
            assert!(page.find("class=\"default\"").expect("default line") > last_block);
        }
    }

    #[test]
    fn the_windows_page_lists_six_groups_under_a_meter_of_six_blocks() {
        let meter = WINDOWS
            .split("<div class=\"meter\" aria-hidden=\"true\">")
            .nth(1)
            .and_then(|rest| rest.split("</div>").next())
            .expect("meter");
        assert_eq!(meter.matches("<i></i>").count(), 6);
        assert_eq!(WINDOWS.matches("<li>").count(), 6);
    }
}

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

    pub fn engine_stopped() -> Self {
        Self::new("engine-stopped", "The engine is stopped")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub turns: u64,
    pub queued_messages: u64,
    pub active_jobs: u64,
    pub queued_jobs: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    Stopped,
    NotRunning,
    Busy(Work),
    Unconfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    NotRunning,
    Running(Work),
    Unconfirmed,
}

#[cfg(any(unix, test))]
pub const ENGINE_BUSY_EXIT: i32 = 75;

fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl Work {
    #[cfg(any(unix, test))]
    pub fn from_json(answer: &serde_json::Value) -> Option<Self> {
        Some(Self {
            turns: answer.get("turns")?.as_u64()?,
            queued_messages: answer.get("queued_messages")?.as_u64()?,
            active_jobs: answer.get("active_jobs")?.as_u64()?,
            queued_jobs: answer.get("queued_jobs")?.as_u64()?,
        })
    }

    pub fn is_idle(self) -> bool {
        self.turns == 0
            && self.queued_messages == 0
            && self.active_jobs == 0
            && self.queued_jobs == 0
    }

    pub fn summary(self) -> String {
        format!(
            "{}, {} waiting, {} running and {} queued",
            counted(self.turns, "turn", "turns"),
            counted(self.queued_messages, "message", "messages"),
            counted(self.active_jobs, "job", "jobs"),
            self.queued_jobs
        )
    }
}

impl Checked {
    #[cfg(any(unix, test))]
    pub fn from_command(code: Option<i32>, stdout: &[u8]) -> Self {
        match code {
            Some(0) => serde_json::from_slice::<serde_json::Value>(stdout)
                .ok()
                .and_then(|answer| Work::from_json(&answer))
                .map_or(Self::Unconfirmed, Self::Running),
            _ => Self::Unconfirmed,
        }
    }
}

impl Quiet {
    #[cfg(any(unix, test))]
    pub fn from_command(code: Option<i32>, stdout: &[u8]) -> Self {
        match code {
            Some(0) => Self::Stopped,
            Some(ENGINE_BUSY_EXIT) => serde_json::from_slice::<serde_json::Value>(stdout)
                .ok()
                .and_then(|answer| Work::from_json(&answer))
                .map_or(Self::Unconfirmed, Self::Busy),
            _ => Self::Unconfirmed,
        }
    }

    pub fn refusal(self, action: &str) -> String {
        match self {
            Self::Busy(work) => {
                format!("{action}: the engine keeps running for {}", work.summary())
            }
            Self::Unconfirmed => format!(
                "{action}: the engine did not confirm it stopped. Wait for work to finish, stop the previous engine and try again."
            ),
            Self::Stopped | Self::NotRunning => action.to_string(),
        }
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
    fn a_stopped_engine_is_shown_with_one_press_to_start_it() {
        for page in [SHELL, WINDOWS] {
            assert_has_press(page, &Problem::engine_stopped());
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

#[cfg(test)]
mod tests {
    use super::{Checked, ENGINE_BUSY_EXIT, Quiet, Work};

    const WORK: Work = Work {
        turns: 1,
        queued_messages: 2,
        active_jobs: 3,
        queued_jobs: 0,
    };
    const COUNTS: &[u8] =
        br#"{"turns":1,"queued_messages":2,"active_jobs":3,"queued_jobs":0,"waiting_for":[]}"#;

    #[test]
    fn the_stop_command_is_read_from_its_exit_code_and_counts() {
        let cases: [(Option<i32>, &[u8], Quiet); 6] = [
            (Some(0), b"{\"stopped\":true}", Quiet::Stopped),
            (Some(ENGINE_BUSY_EXIT), COUNTS, Quiet::Busy(WORK)),
            (Some(ENGINE_BUSY_EXIT), b"not json", Quiet::Unconfirmed),
            (Some(ENGINE_BUSY_EXIT), b"{\"turns\":1}", Quiet::Unconfirmed),
            (Some(1), b"", Quiet::Unconfirmed),
            (None, b"", Quiet::Unconfirmed),
        ];

        for (code, stdout, expected) in cases {
            assert_eq!(Quiet::from_command(code, stdout), expected, "{code:?}");
        }
    }

    #[test]
    fn the_work_command_is_read_from_its_exit_code_and_counts() {
        let cases: [(Option<i32>, &[u8], Checked); 4] = [
            (Some(0), COUNTS, Checked::Running(WORK)),
            (Some(0), b"{\"turns\":1}", Checked::Unconfirmed),
            (Some(1), COUNTS, Checked::Unconfirmed),
            (None, b"", Checked::Unconfirmed),
        ];

        for (code, stdout, expected) in cases {
            assert_eq!(Checked::from_command(code, stdout), expected, "{code:?}");
        }
        assert!(!WORK.is_idle());
        assert!(
            Work {
                turns: 0,
                queued_messages: 0,
                active_jobs: 0,
                queued_jobs: 0
            }
            .is_idle()
        );
    }

    #[test]
    fn a_refusal_names_what_keeps_the_engine_running() {
        let busy = Quiet::Busy(Work {
            turns: 1,
            queued_messages: 1,
            active_jobs: 0,
            queued_jobs: 3,
        });

        assert_eq!(
            busy.refusal("Not stopped"),
            "Not stopped: the engine keeps running for 1 turn, 1 message waiting, 0 jobs running and 3 queued"
        );
        assert_eq!(
            Quiet::Unconfirmed.refusal("Not restarted"),
            "Not restarted: the engine did not confirm it stopped. Wait for work to finish, stop the previous engine and try again."
        );
    }
}

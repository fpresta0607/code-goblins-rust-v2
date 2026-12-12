use crate::{Update, Version};
use serde::Serialize;

pub const PATH: &str = "/v2/updates/app/report";
pub const MAX_REASON_BYTES: usize = 1024;
const NO_REASON: &str = "no reason was recorded";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Switched,
    Returned,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub version: Version,
    pub previous_version: Version,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn one_line(reason: &str) -> String {
    let mut line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        line = NO_REASON.to_string();
    }
    if line.len() > MAX_REASON_BYTES {
        let mut end = MAX_REASON_BYTES;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        line.truncate(end);
    }
    line
}

impl Report {
    pub fn of(update: &Update, shell: &Version) -> Option<Self> {
        let (upgrade, outcome, reason) = match update {
            Update::Switched { upgrade } if upgrade.to() == shell => {
                (upgrade, Outcome::Switched, None)
            }
            Update::Returned { upgrade, reason }
                if upgrade.to() == shell || upgrade.from() == shell =>
            {
                (upgrade, Outcome::Returned, Some(one_line(reason)))
            }
            Update::RolledBack { upgrade, reason }
                if upgrade.to() == shell || upgrade.from() == shell =>
            {
                (upgrade, Outcome::Refused, Some(one_line(reason)))
            }
            _ => return None,
        };
        Some(Self {
            version: upgrade.to().clone(),
            previous_version: upgrade.from().clone(),
            outcome,
            reason,
        })
    }

    pub fn body(&self) -> String {
        serde_json::json!(self).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Preparing, Upgrade};
    use serde_json::{Value, json};

    fn version(text: &str) -> Version {
        Version::try_from(text.to_string()).expect("a release version")
    }

    fn upgrade() -> Upgrade {
        Upgrade::new(version("2.0.0"), version("2.1.0")).unwrap()
    }

    fn sent(update: &Update, shell: &str) -> Option<Value> {
        Report::of(update, &version(shell))
            .map(|report| serde_json::from_str(&report.body()).unwrap())
    }

    #[test]
    fn a_switch_is_reported_by_the_new_shell_with_both_versions_and_no_reason() {
        let switched = Update::Switched { upgrade: upgrade() };

        assert_eq!(
            sent(&switched, "2.1.0"),
            Some(json!({"version": "2.1.0", "previous_version": "2.0.0", "outcome": "switched"}))
        );
        assert_eq!(sent(&switched, "2.0.0"), None);
    }

    #[test]
    fn a_return_and_a_refusal_carry_their_reason_on_one_bounded_line() {
        let returned = Update::Returned {
            upgrade: upgrade(),
            reason: "the new engine did not start:\n  it exited".into(),
        };
        let refused = Update::RolledBack {
            upgrade: upgrade(),
            reason: "\u{e9}".repeat(MAX_REASON_BYTES),
        };

        let returned = sent(&returned, "2.1.0").unwrap();
        let refused = sent(&refused, "2.0.0").unwrap();

        assert_eq!(returned["outcome"], "returned");
        assert_eq!(
            returned["reason"],
            "the new engine did not start: it exited"
        );
        assert_eq!(refused["outcome"], "refused");
        assert_eq!(refused["previous_version"], "2.0.0");
        let reason = refused["reason"].as_str().unwrap();
        assert!(reason.len() <= MAX_REASON_BYTES && reason.starts_with('\u{e9}'));
    }

    #[test]
    fn a_blank_reason_is_said_as_none_recorded() {
        let refused = Update::RolledBack {
            upgrade: upgrade(),
            reason: " \n ".into(),
        };

        assert_eq!(sent(&refused, "2.1.0").unwrap()["reason"], NO_REASON);
    }

    #[test]
    fn an_update_under_way_or_about_another_shell_reports_nothing() {
        let quiet = [
            Update::Idle {
                running: version("2.1.0"),
            },
            Update::Pending {
                upgrade: upgrade(),
                preparing: Preparing::Download,
            },
            Update::WaitingForQuiet { upgrade: upgrade() },
            Update::Switching { upgrade: upgrade() },
        ];
        for update in quiet {
            assert_eq!(sent(&update, "2.1.0"), None, "{update:?}");
        }
        let returned = Update::Returned {
            upgrade: upgrade(),
            reason: "the new engine did not start".into(),
        };
        let refused = Update::RolledBack {
            upgrade: upgrade(),
            reason: "the package's signature was refused".into(),
        };

        assert_eq!(sent(&returned, "2.0.0"), sent(&returned, "2.1.0"));
        assert_eq!(sent(&returned, "2.2.0"), None);
        assert_eq!(sent(&refused, "2.2.0"), None);
    }
}

use crate::projects::validate_id;
use serde::{Deserialize, Serialize};

pub const MAX_REASON_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentChoice {
    Join,
    Queue,
    New,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub choice: AssignmentChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<String>,
    pub reason: String,
}

pub fn is_plain_reason(reason: &str) -> bool {
    !reason.trim().is_empty()
        && reason.len() <= MAX_REASON_BYTES
        && !reason.chars().any(char::is_control)
}

pub fn validate_assignment(
    assignment: &Assignment,
    follows: Option<&str>,
) -> Result<(), &'static str> {
    if !is_plain_reason(&assignment.reason) {
        return Err("an assignment's reason is one line of 1 to 512 bytes");
    }
    if assignment
        .behind
        .as_deref()
        .is_some_and(|behind| validate_id(behind).is_err())
    {
        return Err("an assignment names the quest it is behind by its task ID");
    }
    match (assignment.choice, assignment.behind.as_deref(), follows) {
        (AssignmentChoice::Join, Some(behind), Some(follows)) if behind == follows => Ok(()),
        (AssignmentChoice::Join, _, _) => Err(
            "join adds the work to the session that holds a quest: set follows to that quest and behind to the same ID",
        ),
        (AssignmentChoice::Queue, Some(_), None) => Ok(()),
        (AssignmentChoice::Queue, _, _) => {
            Err("queue names the quest it waits behind in behind and has no follows")
        }
        (AssignmentChoice::New, None, None) => Ok(()),
        (AssignmentChoice::New, _, _) => {
            Err("new starts a session of its own and names no quest in behind or follows")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_accepts_exactly_its_own_shape() {
        let reasons = [
            ("Both change the sign-in form.".to_owned(), true),
            (String::new(), false),
            ("   ".to_owned(), false),
            ("line\nbreak".to_owned(), false),
            ("x".repeat(MAX_REASON_BYTES), true),
            ("x".repeat(MAX_REASON_BYTES + 1), false),
        ];
        let quests = [None, Some("quest-a"), Some("quest-b"), Some("not an id")];
        for choice in [
            AssignmentChoice::Join,
            AssignmentChoice::Queue,
            AssignmentChoice::New,
        ] {
            for (reason, is_reason_plain) in &reasons {
                for behind in quests {
                    for follows in [None, Some("quest-a")] {
                        let assignment = Assignment {
                            choice,
                            behind: behind.map(str::to_owned),
                            reason: reason.clone(),
                        };
                        let is_shape_right = match choice {
                            AssignmentChoice::Join => {
                                follows.is_some() && behind == follows
                            }
                            AssignmentChoice::Queue => {
                                follows.is_none() && behind.is_some_and(|id| id != "not an id")
                            }
                            AssignmentChoice::New => follows.is_none() && behind.is_none(),
                        };

                        let valid = validate_assignment(&assignment, follows).is_ok();

                        assert_eq!(
                            valid,
                            *is_reason_plain && is_shape_right,
                            "{assignment:?} follows {follows:?}"
                        );
                    }
                }
            }
        }
    }
}

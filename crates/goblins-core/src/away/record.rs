use super::AwayError;
use crate::projects::validate_id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_QUESTION_BYTES: usize = 2000;
pub const MAX_EVIDENCE_BYTES: usize = 4000;
pub const MAX_OPTION_BYTES: usize = 500;
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 8;
pub const MAX_REQUEST_ID_BYTES: usize = 96;
pub const PROPOSAL_OPTIONS: [&str; 2] = ["approve", "decline"];
pub const MAX_RECORDS_PER_STRETCH: usize = 500;
const MAX_GOBLIN_CHOICES: usize = 12;
const MAX_GOBLIN_CHOICE_BYTES: usize = 1024;
const MAX_FREE_ANSWER_BYTES: usize = 8192;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Subject {
    #[default]
    Choice,
    RemoveNote {
        project_id: String,
        note_id: String,
        sha256: String,
    },
    GoblinQuestion {
        project_id: String,
        question_id: String,
    },
    Proposal {
        proposal_id: String,
    },
    Landing {
        task_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnersReason {
    Credentials,
    SignIn,
    SpendRefused,
    UpdatingGoblins,
    ToolRefused,
    DeletesDataWithoutVerifiedBackup,
}

impl OwnersReason {
    pub fn plain(self) -> &'static str {
        match self {
            OwnersReason::Credentials => "it needs credentials only you can give",
            OwnersReason::SignIn => "it needs your own sign-in",
            OwnersReason::SpendRefused => "your account refused the spend",
            OwnersReason::UpdatingGoblins => "updating Goblins is yours alone",
            OwnersReason::ToolRefused => "a tool refused the step",
            OwnersReason::DeletesDataWithoutVerifiedBackup => {
                "it deletes data and Goblins has no backup of that data it has verified can be restored"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    pub decided: String,
    pub evidence: String,
    pub deletes_data: bool,
    #[serde(default)]
    pub subject: Subject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoldRequest {
    pub id: String,
    pub what: String,
    pub why: OwnersReason,
    pub evidence: String,
    pub options: Vec<String>,
    pub recommended: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerCard {
    pub project_id: String,
    pub question_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum Record {
    Decided {
        question: String,
        options: Vec<String>,
        decided: String,
        evidence: String,
        subject: Subject,
        task_id: Option<String>,
    },
    LeftForOwner {
        what: String,
        why: OwnersReason,
        evidence: String,
        options: Vec<String>,
        recommended: String,
        subject: Subject,
        card: Option<OwnerCard>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredRecord {
    pub seq: i64,
    pub stretch_id: String,
    pub request_id: String,
    pub recorded_at_ms: i64,
    pub record: Record,
}

fn invalid(message: &str) -> AwayError {
    AwayError::Invalid(message.into())
}

fn bounded(text: &str, limit: usize, what: &str) -> Result<(), AwayError> {
    if text.trim().is_empty() || text.len() > limit || text.contains('\0') {
        return Err(AwayError::Invalid(format!(
            "{what} is 1 to {limit} bytes of text"
        )));
    }
    Ok(())
}

pub(super) fn request_id(id: &str) -> Result<(), AwayError> {
    if id.len() > MAX_REQUEST_ID_BYTES || validate_id(id).is_err() {
        return Err(invalid(
            "an Away record's id is 1 to 96 letters, numbers, dots, underscores or hyphens",
        ));
    }
    Ok(())
}

fn choices(options: &[String], chosen: &str, what: &str) -> Result<(), AwayError> {
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&options.len()) {
        return Err(AwayError::Invalid(format!(
            "{what} weighs {MIN_OPTIONS} to {MAX_OPTIONS} options"
        )));
    }
    for option in options {
        bounded(option, MAX_OPTION_BYTES, "each option")?;
    }
    if options.iter().collect::<BTreeSet<_>>().len() != options.len() {
        return Err(invalid("the options are distinct"));
    }
    if !options.iter().any(|option| option == chosen) {
        return Err(AwayError::Invalid(format!(
            "{what} names one of its options exactly"
        )));
    }
    Ok(())
}

impl DecisionRequest {
    pub(super) fn validate(&self) -> Result<(), AwayError> {
        request_id(&self.id)?;
        bounded(&self.question, MAX_QUESTION_BYTES, "the question")?;
        bounded(&self.evidence, MAX_EVIDENCE_BYTES, "the evidence")?;
        match self.subject {
            Subject::RemoveNote {
                ref project_id,
                ref note_id,
                ref sha256,
            } => {
                if !self.deletes_data
                    || self.decided != "remove"
                    || self
                        .options
                        .iter()
                        .map(String::as_str)
                        .ne(["remove", "keep"])
                    || crate::projects::validate_id(project_id).is_err()
                    || crate::projects::validate_id(note_id).is_err()
                    || sha256.len() != 64
                    || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err(invalid(
                        "removing a note requires its project, ID, current digest, remove or keep options and a deletion decision",
                    ));
                }
            }
            Subject::GoblinQuestion { .. } => self.validate_goblin_answer()?,
            Subject::Choice | Subject::Proposal { .. } | Subject::Landing { .. } => {
                choices(&self.options, &self.decided, "a decision")?
            }
        }
        if matches!(self.subject, Subject::Proposal { .. })
            && self.options.iter().map(String::as_str).ne(PROPOSAL_OPTIONS)
        {
            return Err(invalid(
                "a decision on a proposal weighs exactly the options approve and decline",
            ));
        }
        Ok(())
    }

    fn validate_goblin_answer(&self) -> Result<(), AwayError> {
        if self.options.len() > MAX_GOBLIN_CHOICES {
            return Err(invalid(
                "a goblin's question has at most 12 choices, and a decision on it weighs exactly those",
            ));
        }
        for option in &self.options {
            bounded(option, MAX_GOBLIN_CHOICE_BYTES, "each choice")?;
        }
        if self.options.is_empty() {
            return bounded(&self.decided, MAX_FREE_ANSWER_BYTES, "a free answer");
        }
        if !self.options.contains(&self.decided) {
            return Err(invalid("a decision names one of its options exactly"));
        }
        Ok(())
    }

    pub(super) fn left_for_owner(&self, card: OwnerCard) -> Record {
        Record::LeftForOwner {
            what: self.question.clone(),
            why: OwnersReason::DeletesDataWithoutVerifiedBackup,
            evidence: self.evidence.clone(),
            options: self.options.clone(),
            recommended: self.decided.clone(),
            subject: self.subject.clone(),
            card: matches!(self.subject, Subject::Choice | Subject::RemoveNote { .. })
                .then_some(card),
        }
    }

    pub(super) fn decided(&self, task_id: Option<String>) -> Record {
        Record::Decided {
            question: self.question.clone(),
            options: self.options.clone(),
            decided: self.decided.clone(),
            evidence: self.evidence.clone(),
            subject: self.subject.clone(),
            task_id,
        }
    }
}

impl HoldRequest {
    pub(super) fn validate(&self) -> Result<(), AwayError> {
        request_id(&self.id)?;
        bounded(&self.what, MAX_QUESTION_BYTES, "what stays the owner's")?;
        bounded(&self.evidence, MAX_EVIDENCE_BYTES, "the evidence")?;
        choices(
            &self.options,
            &self.recommended,
            "a step left for the owner",
        )
    }

    pub(super) fn record(&self, card: OwnerCard) -> Record {
        Record::LeftForOwner {
            what: self.what.clone(),
            why: self.why,
            evidence: self.evidence.clone(),
            options: self.options.clone(),
            recommended: self.recommended.clone(),
            subject: Subject::Choice,
            card: Some(card),
        }
    }
}

impl Record {
    pub fn is_for_goblins(&self) -> bool {
        matches!(
            self,
            Record::Decided {
                subject: Subject::GoblinQuestion { .. },
                ..
            }
        )
    }
}

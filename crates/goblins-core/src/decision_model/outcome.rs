use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Answered,
    Abstained,
    Failed,
    Uncertain,
    NotAsked,
}

impl Outcome {
    pub const ALL: [Self; 5] = [
        Self::Answered,
        Self::Abstained,
        Self::Failed,
        Self::Uncertain,
        Self::NotAsked,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Abstained => "abstained",
            Self::Failed => "failed",
            Self::Uncertain => "uncertain",
            Self::NotAsked => "not_asked",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|outcome| outcome.name() == name)
    }

    pub fn is_asked(self) -> bool {
        self != Self::NotAsked
    }
}

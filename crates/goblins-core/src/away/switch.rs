use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_OWNER_WORDS_CHARS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case", deny_unknown_fields)]
pub enum Switcher {
    OwnerApi,
    CeoAtOwnersMessage {
        chat_id: String,
        turn_id: String,
        owner_words: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stretch {
    pub id: String,
    pub since_ms: i64,
    pub turned_on_by: Switcher,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ending {
    pub ended_at_ms: i64,
    pub turned_off_by: Switcher,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Switch {
    Off,
    On { stretch: Stretch },
    TurningOff { stretch: Stretch, ending: Ending },
    Unreadable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    TurnOn(Switcher),
    TurnOff(Switcher),
    SaveReport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    pub now_ms: i64,
    pub new_stretch_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transition {
    Unchanged,
    TurnOn { stretch: Stretch },
    BeginTurningOff { stretch: Stretch, ending: Ending },
    SaveReportThenWriteOff { stretch: Stretch, ending: Ending },
    ResetToOff { ending: Ending, unreadable: String },
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    #[error(
        "Away is the owner's switch: he turns it on or off through his own app or terminal, and the assigned CEO only at a message he sent it asking for that"
    )]
    NotTheOwnersSwitch,
    #[error(
        "the CEO switches Away only by quoting, in 1 to {MAX_OWNER_WORDS_CHARS} characters, a message the owner sent it asking for that"
    )]
    MissingOwnerWords,
    #[error(
        "the quoted words are not the whole of a message the owner sent in the CEO conversation since Away was last switched, or that message already switched it once"
    )]
    OwnerWordsNotFound,
    #[error(
        "Away's switch cannot be read ({reason}); nothing is decided or landed until the owner resets it by turning Away off through his own app or terminal"
    )]
    Unreadable { reason: String },
    #[error(
        "Away is turning off and its return report is being saved; try again once it reads off"
    )]
    TurningOff,
    #[error("Away is not on, so nothing is decided in the owner's place; ask the owner")]
    NotAway,
    #[error("only a stretch of Away that is turning off saves a return report")]
    NothingToReport,
    #[error(
        "{step} is the owner's alone, and while Away is on or its switch cannot be read Goblins does not do it; the owner turns Away off first"
    )]
    OwnersStep { step: String },
}

pub fn owner_words(text: &str) -> Result<String, Refusal> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() || words.chars().count() > MAX_OWNER_WORDS_CHARS {
        return Err(Refusal::MissingOwnerWords);
    }
    Ok(words)
}

pub fn transition(switch: &Switch, event: Event, moment: Moment) -> Result<Transition, Refusal> {
    match event {
        Event::TurnOn(by) => match switch {
            Switch::Off => Ok(Transition::TurnOn {
                stretch: Stretch {
                    id: moment.new_stretch_id,
                    since_ms: moment.now_ms,
                    turned_on_by: by,
                },
            }),
            Switch::On { .. } => Ok(Transition::Unchanged),
            Switch::TurningOff { .. } => Err(Refusal::TurningOff),
            Switch::Unreadable { reason } => Err(Refusal::Unreadable {
                reason: reason.clone(),
            }),
        },
        Event::TurnOff(by) => {
            let ending = Ending {
                ended_at_ms: moment.now_ms,
                turned_off_by: by,
            };
            match switch {
                Switch::Off | Switch::TurningOff { .. } => Ok(Transition::Unchanged),
                Switch::On { stretch } => Ok(Transition::BeginTurningOff {
                    stretch: stretch.clone(),
                    ending,
                }),
                Switch::Unreadable { reason } if ending.turned_off_by == Switcher::OwnerApi => {
                    Ok(Transition::ResetToOff {
                        ending,
                        unreadable: reason.clone(),
                    })
                }
                Switch::Unreadable { reason } => Err(Refusal::Unreadable {
                    reason: reason.clone(),
                }),
            }
        }
        Event::SaveReport => match switch {
            Switch::TurningOff { stretch, ending } => Ok(Transition::SaveReportThenWriteOff {
                stretch: stretch.clone(),
                ending: ending.clone(),
            }),
            Switch::Unreadable { reason } => Err(Refusal::Unreadable {
                reason: reason.clone(),
            }),
            Switch::Off | Switch::On { .. } => Err(Refusal::NothingToReport),
        },
    }
}

pub fn recovery(switch: &Switch) -> Option<Event> {
    matches!(switch, Switch::TurningOff { .. }).then_some(Event::SaveReport)
}

fn is_consistent_switcher(switcher: &Switcher) -> bool {
    match switcher {
        Switcher::OwnerApi => true,
        Switcher::CeoAtOwnersMessage {
            chat_id,
            turn_id,
            owner_words: words,
        } => {
            !chat_id.is_empty()
                && !turn_id.is_empty()
                && owner_words(words).as_deref() == Ok(words.as_str())
        }
    }
}

fn is_consistent_stretch(stretch: &Stretch) -> bool {
    !stretch.id.trim().is_empty() && is_consistent_switcher(&stretch.turned_on_by)
}

impl Switch {
    pub fn decode(stored: &str) -> Switch {
        let decoded = serde_json::from_str::<serde_json::Value>(stored).and_then(|value| {
            serde_json::from_value::<Switch>(value.clone()).map(|switch| (value, switch))
        });
        match decoded {
            Ok((_, Switch::Unreadable { reason })) => Switch::Unreadable { reason },
            Ok((value, switch))
                if switch.is_consistent()
                    && serde_json::to_value(&switch).is_ok_and(|encoded| encoded == value) =>
            {
                switch
            }
            Ok(_) => Switch::Unreadable {
                reason:
                    "its stored record contradicts itself or holds fields this build does not know"
                        .into(),
            },
            Err(error) => Switch::Unreadable {
                reason: format!("its stored record is not a known switch state: {error}"),
            },
        }
    }

    pub fn encode(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    fn is_consistent(&self) -> bool {
        match self {
            Switch::Off | Switch::Unreadable { .. } => true,
            Switch::On { stretch } => is_consistent_stretch(stretch),
            Switch::TurningOff { stretch, ending } => {
                is_consistent_stretch(stretch)
                    && is_consistent_switcher(&ending.turned_off_by)
                    && ending.ended_at_ms >= stretch.since_ms
            }
        }
    }

    pub fn away_stretch(&self) -> Option<&Stretch> {
        match self {
            Switch::On { stretch } => Some(stretch),
            _ => None,
        }
    }

    pub fn is_silencing_the_owner(&self) -> bool {
        matches!(self, Switch::On { .. } | Switch::Unreadable { .. })
    }

    pub fn ceo_may_decide(&self) -> Result<&Stretch, Refusal> {
        match self {
            Switch::On { stretch } => Ok(stretch),
            Switch::Unreadable { reason } => Err(Refusal::Unreadable {
                reason: reason.clone(),
            }),
            Switch::Off | Switch::TurningOff { .. } => Err(Refusal::NotAway),
        }
    }

    pub fn require_readable(&self) -> Result<(), Refusal> {
        match self {
            Switch::Unreadable { reason } => Err(Refusal::Unreadable {
                reason: reason.clone(),
            }),
            _ => Ok(()),
        }
    }

    pub fn owners_step(&self, step: &str) -> Result<(), Refusal> {
        if self.is_silencing_the_owner() {
            return Err(Refusal::OwnersStep { step: step.into() });
        }
        Ok(())
    }
}

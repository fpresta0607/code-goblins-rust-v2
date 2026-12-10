use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    Answered,
    BelowFloor,
    Off,
    NotGranted,
    NoKey,
    OverCap,
    Timeout,
    Unreachable,
    KeyRejected,
    NoCredit,
    RateLimited,
    HttpError,
    InvalidReply,
    TooLong,
    PreviousCallUncertain,
    AskHeldSecret,
    AskEmptyOrLong,
    AddressChanged,
    OverCeiling,
    SettingsChanged,
}

impl ReasonCode {
    pub const ALL: [Self; 20] = [
        Self::Answered,
        Self::BelowFloor,
        Self::Off,
        Self::NotGranted,
        Self::NoKey,
        Self::OverCap,
        Self::Timeout,
        Self::Unreachable,
        Self::KeyRejected,
        Self::NoCredit,
        Self::RateLimited,
        Self::HttpError,
        Self::InvalidReply,
        Self::TooLong,
        Self::PreviousCallUncertain,
        Self::AskHeldSecret,
        Self::AskEmptyOrLong,
        Self::AddressChanged,
        Self::OverCeiling,
        Self::SettingsChanged,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::BelowFloor => "below_floor",
            Self::Off => "off",
            Self::NotGranted => "not_granted",
            Self::NoKey => "no_key",
            Self::OverCap => "over_cap",
            Self::Timeout => "timeout",
            Self::Unreachable => "unreachable",
            Self::KeyRejected => "key_rejected",
            Self::NoCredit => "no_credit",
            Self::RateLimited => "rate_limited",
            Self::HttpError => "http_error",
            Self::InvalidReply => "invalid_reply",
            Self::TooLong => "too_long",
            Self::PreviousCallUncertain => "previous_call_uncertain",
            Self::AskHeldSecret => "ask_held_secret",
            Self::AskEmptyOrLong => "ask_empty_or_long",
            Self::AddressChanged => "address_changed",
            Self::OverCeiling => "over_ceiling",
            Self::SettingsChanged => "settings_changed",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.name() == name)
    }
}

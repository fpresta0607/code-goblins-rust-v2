//! An agent's request for input while it signs in, as ACP's elicitation
//! defines it: one field the owner fills, or an address the owner opens. What
//! the owner types goes back on that agent's own connection and nowhere else:
//! it is held in memory only, and scrubbed from whatever the agent says after.

use super::{failure::plain, sign_in::https_link};
use crate::{
    secrets::{Scrubber, SecretValue},
    shows::visible,
};
use agent_client_protocol::{
    Error,
    v1::schema::{
        CreateElicitationRequest, ElicitationAcceptAction, ElicitationAction,
        ElicitationContentValue, ElicitationMode, ElicitationPropertySchema,
    },
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::oneshot;
use uuid::Uuid;

/// The most requests one sign-in may have waiting for the owner.
const MAX_WAITING: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElicitationAsk {
    Field { label: String },
    Address { url: String, host: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct ElicitationCard {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub account: String,
    /// The agent's own words.
    pub message: String,
    pub ask: ElicitationAsk,
    pub created_at_ms: i64,
}

pub enum ElicitationAnswer {
    Accept(Option<SecretValue>),
    Decline,
    Cancel,
}

struct Waiting {
    card: ElicitationCard,
    answer: oneshot::Sender<ElicitationAnswer>,
}

#[derive(Default)]
pub(super) struct Elicitations(Mutex<BTreeMap<String, Waiting>>);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Elicitations {
    pub(super) fn cards(&self) -> Vec<ElicitationCard> {
        locked(&self.0)
            .values()
            .map(|waiting| waiting.card.clone())
            .collect()
    }

    /// Hands the owner's answer to the agent that asked. False when no request
    /// of that id waits or the answer does not fit what it asked for.
    pub(super) fn answer(&self, id: &str, answer: ElicitationAnswer) -> bool {
        let mut waiting = locked(&self.0);
        let fits = waiting.get(id).is_some_and(|waiting| match &answer {
            ElicitationAnswer::Accept(value) => {
                value.is_some() == matches!(waiting.card.ask, ElicitationAsk::Field { .. })
            }
            ElicitationAnswer::Decline | ElicitationAnswer::Cancel => true,
        });
        fits && waiting
            .remove(id)
            .is_some_and(|waiting| waiting.answer.send(answer).is_ok())
    }
}

/// One sign-in's way to the owner. Its requests leave the list with it.
pub(super) struct Asking {
    elicitations: Arc<Elicitations>,
    agent_id: String,
    agent_name: String,
    account: String,
    asked: Mutex<Vec<String>>,
    typed: Mutex<Vec<SecretValue>>,
}

fn refused(reason: &str) -> Error {
    Error::invalid_params().data(reason)
}

fn words(text: &str) -> String {
    plain(&visible(text))
}

/// What the request asks for, with the name the answer goes under.
fn wanted(mode: ElicitationMode) -> Result<(ElicitationAsk, Option<String>), Error> {
    match mode {
        ElicitationMode::Form(form) => {
            let mut properties = form.requested_schema.properties.into_iter();
            let (Some((name, ElicitationPropertySchema::String(field))), None) =
                (properties.next(), properties.next())
            else {
                return Err(refused("only a form with one text field is taken"));
            };
            if field.enum_values.is_some() || field.one_of.is_some() {
                return Err(refused("only a form with one text field is taken"));
            }
            let label = field
                .title
                .as_deref()
                .map(words)
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| words(&name));
            Ok((ElicitationAsk::Field { label }, Some(name)))
        }
        ElicitationMode::Url(address) => {
            let url = https_link(&address.url)
                .ok_or_else(|| refused("only an https address to a public host is opened"))?;
            let host = url::Url::parse(&url)
                .ok()
                .and_then(|parsed| parsed.host_str().map(str::to_owned))
                .ok_or_else(|| refused("the address names no host"))?;
            Ok((ElicitationAsk::Address { url, host }, None))
        }
        _ => Err(refused("only a form or an address is taken")),
    }
}

impl Asking {
    pub(super) fn new(
        elicitations: Arc<Elicitations>,
        agent_id: &str,
        agent_name: &str,
        account: &str,
    ) -> Arc<Self> {
        Arc::new(Self {
            elicitations,
            agent_id: agent_id.into(),
            agent_name: agent_name.into(),
            account: account.into(),
            asked: Mutex::default(),
            typed: Mutex::default(),
        })
    }

    /// Waits for the owner, and answers as the protocol defines.
    pub(super) async fn ask(
        &self,
        request: CreateElicitationRequest,
    ) -> Result<ElicitationAction, Error> {
        let (ask, field) = wanted(request.mode)?;
        let id = format!("ask-{}", Uuid::new_v4().simple());
        let (answer, answered) = oneshot::channel();
        {
            let mut asked = locked(&self.asked);
            let mut waiting = locked(&self.elicitations.0);
            if asked.iter().filter(|id| waiting.contains_key(*id)).count() >= MAX_WAITING {
                return Err(refused("too many requests already wait for the owner"));
            }
            asked.push(id.clone());
            let card = ElicitationCard {
                id: id.clone(),
                agent_id: self.agent_id.clone(),
                agent_name: self.agent_name.clone(),
                account: self.account.clone(),
                message: words(&request.message),
                ask,
                created_at_ms: crate::state::now_ms(),
            };
            waiting.insert(id, Waiting { card, answer });
        }
        Ok(match answered.await {
            Ok(ElicitationAnswer::Accept(value)) => {
                let content = field.zip(value).map(|(name, value)| {
                    let typed = ElicitationContentValue::String(value.as_child_value().to_owned());
                    locked(&self.typed).push(value);
                    BTreeMap::from([(name, typed)])
                });
                ElicitationAction::Accept(ElicitationAcceptAction::new().content(content))
            }
            Ok(ElicitationAnswer::Decline) => ElicitationAction::Decline,
            Ok(ElicitationAnswer::Cancel) | Err(_) => ElicitationAction::Cancel,
        })
    }

    pub(super) fn scrubber(&self) -> Scrubber {
        Scrubber::new(locked(&self.typed).iter())
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut waiting = locked(&self.elicitations.0);
        for id in locked(&self.asked).iter() {
            waiting.remove(id);
        }
    }
}

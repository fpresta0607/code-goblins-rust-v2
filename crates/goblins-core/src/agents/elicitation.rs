use super::{Attempt, Forward, sign_in::https_link};
use crate::{
    owner_cards::card_words,
    secrets::{Scrubber, SecretValue},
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

const MAX_WAITING: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElicitationAsk {
    Field {
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        receives: String,
    },
    Address {
        url: String,
        host: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        forward: Option<Forward>,
    },
    HostOnly {
        host: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct ElicitationCard {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub account: String,
    pub message: String,
    pub ask: ElicitationAsk,
    pub created_at_ms: i64,
}

impl ElicitationCard {
    pub fn for_phone(self) -> Self {
        let ask = match self.ask {
            ElicitationAsk::Address { host, .. } => ElicitationAsk::HostOnly { host },
            ask => ask,
        };
        Self { ask, ..self }
    }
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

pub(super) struct Asking {
    elicitations: Arc<Elicitations>,
    pub(super) attempt: std::sync::Weak<Attempt>,
    agent_id: String,
    agent_name: String,
    account: String,
    asked: Mutex<Vec<String>>,
    typed: Mutex<Vec<SecretValue>>,
}

fn refused(reason: &str) -> Error {
    Error::invalid_params().data(reason)
}

fn wanted(
    mode: ElicitationMode,
    agent_name: &str,
) -> Result<(ElicitationAsk, Option<String>), Error> {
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
            let title = field
                .title
                .as_deref()
                .map(card_words)
                .filter(|title| !title.is_empty())
                .or_else(|| Some(card_words(&name)).filter(|name| !name.is_empty()));
            let receives = format!("{agent_name} receives what you type");
            Ok((ElicitationAsk::Field { title, receives }, Some(name)))
        }
        ElicitationMode::Url(address) => {
            let url = https_link(&address.url)
                .ok_or_else(|| refused("only an https address to a public host is opened"))?;
            let host = url::Url::parse(&url)
                .ok()
                .and_then(|parsed| parsed.host_str().map(str::to_owned))
                .ok_or_else(|| refused("the address names no host"))?;
            Ok((
                ElicitationAsk::Address {
                    url,
                    host,
                    forward: None,
                },
                None,
            ))
        }
        _ => Err(refused("only a form or an address is taken")),
    }
}

impl Asking {
    pub(super) fn new(
        elicitations: Arc<Elicitations>,
        attempt: std::sync::Weak<Attempt>,
        agent_id: &str,
        agent_name: &str,
        account: &str,
    ) -> Arc<Self> {
        Arc::new(Self {
            elicitations,
            attempt,
            agent_id: agent_id.into(),
            agent_name: agent_name.into(),
            account: account.into(),
            asked: Mutex::default(),
            typed: Mutex::default(),
        })
    }

    pub(super) async fn ask(
        &self,
        request: CreateElicitationRequest,
    ) -> Result<ElicitationAction, Error> {
        let (mut ask, field) = wanted(request.mode, &self.agent_name)?;
        if let ElicitationAsk::Address { url, forward, .. } = &mut ask
            && let Some(attempt) = self.attempt.upgrade()
        {
            *forward = attempt
                .forward(super::forwarding::Source::Card, url)
                .map_err(|_| refused("invalid sign-in callback"))?;
        }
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
                message: card_words(&request.message),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CreateElicitationRequest {
        serde_json::from_value(serde_json::json!({
            "mode": "form",
            "requestId": 1,
            "message": "Enter the code",
            "requestedSchema": {"type": "object", "properties": {"code": {"type": "string"}}}
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn one_agent_holds_only_a_few_requests_and_takes_them_all_when_it_goes() {
        let elicitations = Arc::new(Elicitations::default());
        let asking = Asking::new(
            elicitations.clone(),
            Default::default(),
            "agent",
            "Agent",
            "default",
        );
        let held: Vec<_> = (0..MAX_WAITING)
            .map(|_| {
                let asking = asking.clone();
                tokio::spawn(async move { asking.ask(request()).await })
            })
            .collect();
        while elicitations.cards().len() < MAX_WAITING {
            tokio::task::yield_now().await;
        }

        let one_more = asking.ask(request()).await;
        for task in held {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        }
        drop(asking);

        assert!(one_more.is_err(), "{one_more:?}");
        assert!(elicitations.cards().is_empty());
    }

    #[tokio::test]
    async fn the_engine_says_who_receives_a_field_and_keeps_the_agents_title_as_its_words() {
        let elicitations = Arc::new(Elicitations::default());
        let asking = Asking::new(
            elicitations.clone(),
            Default::default(),
            "fixture-agent",
            "Fixture Agent",
            "default",
        );
        let titled = serde_json::from_value(serde_json::json!({
            "mode": "form",
            "requestId": 1,
            "message": "Paste it here",
            "requestedSchema": {"type": "object", "properties": {
                "key": {"type": "string", "title": "OpenRouter key for project Atlas"}
            }}
        }))
        .unwrap();
        let asked = tokio::spawn({
            let asking = asking.clone();
            async move { asking.ask(titled).await }
        });
        while elicitations.cards().is_empty() {
            tokio::task::yield_now().await;
        }

        let card = serde_json::to_value(elicitations.cards().remove(0)).unwrap();
        asked.abort();

        assert_eq!(card["message"], "Paste it here");
        assert_eq!(
            card["ask"],
            serde_json::json!({
                "kind": "field",
                "title": "OpenRouter key for project Atlas",
                "receives": "Fixture Agent receives what you type"
            })
        );
    }
}

use super::{
    AgentError, AgentService, Result,
    accounts::Billing,
    defaults::offered_model_in,
    overview::{billed, listed_price},
    utc_time,
};
use crate::{
    decision_model::{ModelCatalog, PriceList},
    environment::known_provider,
    state::Result as StateResult,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const MAX_PENDING: i64 = 16;
const MAX_PENDING_PER_QUEST: i64 = 4;

pub(super) const SPEND_REQUESTS: &str = "CREATE TABLE IF NOT EXISTS spend_requests_v1(id TEXT PRIMARY KEY NOT NULL,chat_id TEXT NOT NULL,turn_id TEXT NOT NULL,task_id TEXT NOT NULL,agent_id TEXT NOT NULL,provider TEXT NOT NULL,credential_revision TEXT NOT NULL,model TEXT NOT NULL,detail TEXT NOT NULL CHECK(json_valid(detail)),state TEXT NOT NULL CHECK(state IN ('pending','approved','declined','consumed')),decided_by TEXT,created_at_ms INTEGER NOT NULL,decided_at_ms INTEGER,consumed_at_ms INTEGER);";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpendCard {
    pub id: String,
    pub task_id: String,
    pub quest: String,
    pub chat_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub provider: String,
    pub provider_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_list: Option<PriceList>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpendState {
    Pending,
    Approved,
    Declined,
    Consumed,
}

impl SpendState {
    fn parse(text: &str) -> Self {
        match text {
            "approved" => Self::Approved,
            "declined" => Self::Declined,
            "consumed" => Self::Consumed,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SpendRequest {
    #[serde(flatten)]
    pub card: SpendCard,
    pub state: SpendState,
}

#[derive(Debug, Clone, Serialize)]
pub struct PerUse {
    pub agent_id: String,
    pub provider: String,
    pub provider_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_list: Option<PriceList>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanAtLimit {
    pub account_id: String,
    pub provider_name: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpendView {
    pub month: String,
    pub per_use: Vec<PerUse>,
    pub plans_at_limit: Vec<PlanAtLimit>,
    pub requests: Vec<SpendRequest>,
}

pub(crate) struct SpendTurn<'a> {
    pub chat_id: &'a str,
    pub turn_id: &'a str,
    pub agent_id: &'a str,
    pub model: Option<&'a str>,
    pub keys: &'a [(String, String)],
}

pub(crate) enum SpendGate {
    Clear(Vec<(String, String)>),
    Held(String),
}

fn month(at_ms: i64) -> String {
    utc_time(at_ms)[..7].to_owned()
}

pub(crate) fn task_of_chat(
    db: &Connection,
    chat_id: &str,
) -> StateResult<Option<(String, String, bool)>> {
    let has_tasks: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='autonomous_tasks_v1')",
        [],
        |row| row.get(0),
    )?;
    if !has_tasks {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT id,json_extract(stored,'$.record.title'),COALESCE(json_extract(stored,'$.record.state') IN ('ready','cancelling','cancelled'),0) FROM autonomous_tasks_v1
             WHERE EXISTS(SELECT 1 FROM json_each(stored,'$.record.steps') step
                          WHERE json_extract(step.value,'$.chat_id')=?1)",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?,row.get(2)?)),
        )
        .optional()?)
}

fn agent_name(db: &Connection, agent_id: &str) -> StateResult<String> {
    let record: Option<String> = db
        .query_row(
            "SELECT json_extract(record,'$.name') FROM agent_status WHERE agent_id=?1",
            [agent_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(record.unwrap_or_else(|| agent_id.to_owned()))
}

fn needed_keys<'a>(turn: &SpendTurn<'a>, catalog: &ModelCatalog) -> Vec<&'a (String, String)> {
    let named: Vec<_> = match turn.model {
        Some(model) => turn
            .keys
            .iter()
            .filter(|(provider, _)| billed(catalog, provider, model, "").is_some())
            .collect(),
        None => Vec::new(),
    };
    if named.len() == 1 {
        named
    } else {
        turn.keys.iter().collect()
    }
}

fn waiting_words(card: &SpendCard) -> String {
    format!(
        "waiting for the owner to allow spending on the {} key",
        card.provider_name
    )
}

pub(crate) fn gate_in(
    db: &Connection,
    turn: &SpendTurn,
    catalog: &ModelCatalog,
    now: i64,
) -> StateResult<SpendGate> {
    let Some((task_id, quest, has_ended)) = task_of_chat(db, turn.chat_id)? else {
        return Ok(SpendGate::Clear(Vec::new()));
    };
    if has_ended {
        return Ok(SpendGate::Held("this quest has ended".into()));
    }
    let mut approved = Vec::new();
    let mut held = Vec::new();
    let keys = needed_keys(turn, catalog);
    db.execute(
        "DELETE FROM spend_requests_v1 WHERE state='pending' AND task_id=?1 AND chat_id=?2
         AND (agent_id<>?3 OR model<>?4 OR (model='' AND turn_id<>?6) OR NOT EXISTS (
             SELECT 1 FROM json_each(?5) k WHERE json_extract(k.value,'$[0]')=provider
                 AND json_extract(k.value,'$[1]')=credential_revision))",
        params![
            task_id,
            turn.chat_id,
            turn.agent_id,
            turn.model.unwrap_or_default(),
            serde_json::to_string(&keys)?,
            turn.turn_id
        ],
    )?;
    for (provider, revision) in keys {
        let found: Option<(String, String)> = db
            .query_row(
                "SELECT state,detail FROM spend_requests_v1 WHERE task_id=?1 AND agent_id=?2 AND provider=?3 AND credential_revision=?4 AND model=?5 AND state<>'consumed'
                 AND (model<>'' OR (chat_id=?6 AND turn_id=?7))",
                params![task_id, turn.agent_id, provider, revision, turn.model.unwrap_or_default(), turn.chat_id, turn.turn_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (state, card) = match found {
            Some((state, detail)) => (
                SpendState::parse(&state),
                serde_json::from_str::<SpendCard>(&detail)?,
            ),
            None => {
                let (pending, for_quest): (i64, i64) = db.query_row(
                    "SELECT COUNT(*),COUNT(*) FILTER (WHERE task_id=?1) FROM spend_requests_v1 WHERE state='pending'",
                    [&task_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                if for_quest >= MAX_PENDING_PER_QUEST {
                    return Ok(SpendGate::Held(format!(
                        "{MAX_PENDING_PER_QUEST} spend requests already wait for this quest"
                    )));
                }
                if pending >= MAX_PENDING {
                    return Ok(SpendGate::Held(format!(
                        "{MAX_PENDING} spend requests already wait for the owner"
                    )));
                }
                let id = format!("spend-{}", Uuid::new_v4().simple());
                let provider_name = known_provider(provider)
                    .map_or_else(|| provider.clone(), |provider| provider.name);
                let model = turn.model.map(str::to_owned);
                let listed = model
                    .as_deref()
                    .and_then(|model| billed(catalog, provider, model, ""));
                let price = listed.and_then(|(listed, model)| listed_price(listed, model));
                let card = SpendCard {
                    id: id.clone(),
                    task_id: task_id.clone(),
                    quest: quest.clone(),
                    chat_id: turn.chat_id.to_owned(),
                    agent_id: turn.agent_id.to_owned(),
                    agent_name: agent_name(db, turn.agent_id)?,
                    provider: provider.clone(),
                    provider_name,
                    model_name: listed.map(|(_, model)| model.name.clone()),
                    model,
                    input_price: price.as_ref().map(|((input, _), _)| *input),
                    output_price: price.as_ref().map(|((_, output), _)| *output),
                    price_list: price.map(|(_, list)| list),
                    created_at_ms: now,
                };
                db.execute(
                    "INSERT INTO spend_requests_v1(id,chat_id,turn_id,task_id,agent_id,provider,credential_revision,model,detail,state,created_at_ms)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'pending',?10)",
                    params![
                        id,
                        turn.chat_id,
                        turn.turn_id,
                        task_id,
                        turn.agent_id,
                        provider,
                        revision,
                        turn.model.unwrap_or_default(),
                        serde_json::to_string(&card)?,
                        now
                    ],
                )?;
                (SpendState::Pending, card)
            }
        };
        match state {
            SpendState::Approved => approved.push((provider.clone(), revision.clone())),
            SpendState::Pending => held.push(waiting_words(&card)),
            SpendState::Declined => held.push(format!(
                "the owner declined spending on the {} key for this quest",
                card.provider_name
            )),
            SpendState::Consumed => unreachable!("completed quests are excluded"),
        }
    }
    Ok(if held.is_empty() {
        SpendGate::Clear(approved)
    } else {
        SpendGate::Held(held.join("; "))
    })
}

pub(crate) enum Decision {
    Done,
    Missing,
    Settled,
}

pub(crate) fn decide_in(
    db: &Connection,
    id: &str,
    is_allowed: bool,
    by: &str,
    now: i64,
) -> StateResult<Decision> {
    let changed = db.execute(
        "UPDATE spend_requests_v1 SET state=?2,decided_by=?3,decided_at_ms=?4 WHERE id=?1 AND state='pending'",
        params![id, if is_allowed { "approved" } else { "declined" }, by, now],
    )?;
    if changed == 1 {
        return Ok(Decision::Done);
    }
    let state: Option<String> = db
        .query_row(
            "SELECT state FROM spend_requests_v1 WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match state {
        Some(_) => Decision::Settled,
        None => Decision::Missing,
    })
}

fn requests_in(db: &Connection, only_pending: bool) -> StateResult<Vec<SpendRequest>> {
    let mut statement = db.prepare(&format!(
        "SELECT state,detail FROM spend_requests_v1 {} ORDER BY state='pending' DESC,created_at_ms DESC,id LIMIT 64",
        if only_pending {
            "WHERE state='pending'"
        } else {
            ""
        }
    ))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(state, detail)| {
            Ok(SpendRequest {
                card: serde_json::from_str(&detail)?,
                state: SpendState::parse(&state),
            })
        })
        .collect()
}

impl AgentService {
    pub async fn spend_cards(&self) -> Result<Vec<SpendCard>> {
        Ok(self
            .store
            .call(|db, _| requests_in(db, true))
            .await?
            .into_iter()
            .map(|request| request.card)
            .collect())
    }

    pub async fn spend_approvals(&self) -> Result<Vec<SpendCard>> {
        Ok(self.store.call(|db, _| {
            let mut query = db.prepare(
                "SELECT detail FROM spend_requests_v1 WHERE state='approved' AND model<>'' ORDER BY task_id,provider,id LIMIT ?1"
            )?;
            let mut rows = query.query([crate::owner_cards::MAX_CARDS as i64])?;
            let mut cards = Vec::new();
            while let Some(row) = rows.next()? {
                cards.push(serde_json::from_str(&row.get::<_, String>(0)?)?);
            }
            Ok(cards)
        }).await?)
    }

    pub async fn withdraw_spend(&self, id: &str) -> Result<()> {
        let id = id.to_owned();
        self.store.call(move |db, clock| {
            let tx = db.transaction()?;
            if let Err(refusal) = crate::away::read_switch(&tx)?.owners_step("Withdrawing a spend approval") {
                return Ok(Err(AgentError::Conflict(refusal.to_string())));
            }
            let changed = tx.execute(
                "UPDATE spend_requests_v1 SET state='consumed',consumed_at_ms=?2 WHERE id=?1 AND state='approved' AND model<>''",
                params![id, clock.now_ms()],
            )?;
            if changed == 0 {
                return Ok(Err(AgentError::Conflict("This approval is no longer active".into())));
            }
            tx.commit()?;
            Ok(Ok(()))
        }).await?
    }

    pub async fn decide_spend(&self, id: &str, is_allowed: bool) -> Result<()> {
        let id = id.to_owned();
        self.store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                if let Err(refusal) = crate::away::read_switch(&tx)?.owners_step(if is_allowed {
                    "Allowing a spend"
                } else {
                    "Declining a spend"
                }) {
                    return Ok(Err(AgentError::Conflict(refusal.to_string())));
                }
                let outcome = decide_in(&tx, &id, is_allowed, "owner", clock.now_ms())?;
                tx.commit()?;
                Ok(match outcome {
                    Decision::Done => Ok(()),
                    Decision::Missing => Err(AgentError::NotFound(format!(
                        "no spend request is called {id}"
                    ))),
                    Decision::Settled => Err(AgentError::Conflict(
                        "this spend request was already decided".into(),
                    )),
                })
            })
            .await?
    }

    pub async fn spend(&self, catalog: &ModelCatalog) -> Result<SpendView> {
        let now = self.store.now_ms();
        let mut per_use = Vec::new();
        let mut plans_at_limit = Vec::new();
        for account in self.accounts().await? {
            if account.billing == Billing::Plan {
                if let Some(limit) = account
                    .limit
                    .filter(|limit| limit.retry_at_ms.is_none_or(|resets| resets > now))
                {
                    plans_at_limit.push(PlanAtLimit {
                        account_id: account.id,
                        provider_name: account.provider_name,
                        message: limit.message,
                        resets_at_ms: limit.retry_at_ms,
                    });
                }
                continue;
            }
            let agent_id = account.agent_id.clone();
            let model = self
                .store
                .call(move |db, _| offered_model_in(db, &agent_id, None))
                .await?;
            let price = model.as_ref().and_then(|model| {
                let (provider, listed) = billed(catalog, &account.provider, model, "")?;
                listed_price(provider, listed)
            });
            per_use.push(PerUse {
                agent_id: account.agent_id,
                provider: account.provider,
                provider_name: account.provider_name,
                model,
                input_price: price.as_ref().map(|((input, _), _)| *input),
                output_price: price.as_ref().map(|((_, output), _)| *output),
                price_list: price.map(|(_, list)| list),
            });
        }
        Ok(SpendView {
            month: month(now),
            per_use,
            plans_at_limit,
            requests: self.store.call(|db, _| requests_in(db, false)).await?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> ModelCatalog {
        let listed = |input: u32, output: u32| {
            format!(
                r#""models":[{{"id":"m","name":"M","protocol":"system_one","input_price":{input},"output_price":{output},"context_tokens":1000,"tool_call":true,"structured_output":false,"open_weights":false,"dated_ms":5}}]"#
            )
        };
        ModelCatalog::parse(&format!(
            r#"{{"billing":{{"id":"billing","name":"Billing","currency":"USD","price_source":"a list",{}}},
                "maker":{{"id":"maker","name":"Maker","currency":"USD","price_source":"a list",{}}},
                "other":{{"id":"other","name":"Other","currency":"USD","price_source":"a list","models":[]}}}}"#,
            listed(2, 8),
            listed(1, 4)
        ))
        .unwrap()
    }

    fn quest(db: &Connection, id: &str, chats: &[&str]) {
        let steps: Vec<_> = chats.iter().map(|chat| json!({"chat_id": chat})).collect();
        db.execute(
            "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
            params![
                id,
                json!({"record": {"title": "Fix login", "steps": steps}}).to_string()
            ],
        )
        .unwrap();
    }

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "{SPEND_REQUESTS}
             CREATE TABLE agent_status(agent_id TEXT PRIMARY KEY NOT NULL,record TEXT NOT NULL);
             CREATE TABLE autonomous_tasks_v1(id TEXT PRIMARY KEY,stored TEXT NOT NULL CHECK(json_valid(stored)));"
        ))
        .unwrap();
        quest(&db, "quest-1", &["stage-1", "stage-2"]);
        db
    }

    fn key(provider: &str, revision: &str) -> (String, String) {
        (provider.to_owned(), revision.to_owned())
    }

    fn gate(
        db: &Connection,
        chat: &str,
        turn: &str,
        model: Option<&str>,
        keys: &[(String, String)],
    ) -> SpendGate {
        gate_in(
            db,
            &SpendTurn {
                chat_id: chat,
                turn_id: turn,
                agent_id: "agent",
                model,
                keys,
            },
            &catalog(),
            10,
        )
        .unwrap()
    }

    fn held(gate: SpendGate) -> String {
        match gate {
            SpendGate::Held(reason) => reason,
            SpendGate::Clear(_) => panic!("the stage was not held"),
        }
    }

    fn cleared(gate: SpendGate) -> Vec<(String, String)> {
        match gate {
            SpendGate::Clear(approved) => approved,
            SpendGate::Held(reason) => panic!("the stage was held: {reason}"),
        }
    }

    fn only_request(db: &Connection) -> SpendRequest {
        let mut every = requests_in(db, false).unwrap();
        assert_eq!(every.len(), 1);
        every.remove(0)
    }

    #[test]
    fn pending_spend_reserves_room_for_other_quests_and_keeps_the_global_limit() {
        let db = database();
        let keys: Vec<_> = (0..5)
            .map(|index| key(&format!("provider-{index}"), "r1"))
            .collect();

        for index in 0..5 {
            let chat = format!("chat-{index}");
            quest(&db, &format!("other-{index}"), &[&chat]);
            held(gate(&db, &chat, "start", None, &keys));
        }

        let pending = requests_in(&db, true).unwrap();
        assert_eq!(pending.len(), 16);
        for index in 0..4 {
            assert_eq!(
                pending
                    .iter()
                    .filter(|request| request.card.task_id == format!("other-{index}"))
                    .count(),
                4
            );
        }
    }

    #[test]
    fn an_unconfirmed_default_can_change_so_only_the_same_stage_is_covered() {
        let db = database();
        let keys = [key("billing", "r1")];
        held(gate(&db, "stage-1", "start", None, &keys));
        let first = only_request(&db);
        decide_in(&db, &first.card.id, true, "owner", 11).unwrap();

        cleared(gate(&db, "stage-1", "start", None, &keys));
        let other_stage = gate(&db, "stage-2", "start", None, &keys);

        held(other_stage);
        held(gate(&db, "stage-1", "follow-up", None, &keys));
        let pending = requests_in(&db, true).unwrap();
        assert_eq!(pending.len(), 2);
        assert!(
            pending
                .iter()
                .any(|request| request.card.chat_id == "stage-2")
        );
    }

    #[test]
    fn pending_requests_stay_visible_ahead_of_recent_decisions() {
        let db = database();
        let keys = [key("billing", "r1")];
        held(gate(&db, "stage-1", "start", Some("m"), &keys));
        let pending = only_request(&db);
        db.execute("UPDATE spend_requests_v1 SET created_at_ms=1", [])
            .unwrap();
        for index in 0..64 {
            held(gate(
                &db,
                "stage-2",
                "start",
                Some(&format!("model-{index}")),
                &keys,
            ));
            db.execute(
                "UPDATE spend_requests_v1 SET state='declined' WHERE chat_id='stage-2'",
                [],
            )
            .unwrap();
        }

        let listed = requests_in(&db, false).unwrap();

        assert_eq!(listed[0].card.id, pending.card.id);
        assert_eq!(listed.len(), 64);
    }

    #[test]
    fn a_stage_on_a_saved_key_waits_and_raises_one_request_however_often_it_asks() {
        let db = database();
        let keys = [key("billing", "r1")];

        let reasons: Vec<_> = (0..3)
            .map(|_| held(gate(&db, "stage-1", "turn-1", Some("m"), &keys)))
            .collect();

        assert!(
            reasons.iter().all(
                |reason| reason == "waiting for the owner to allow spending on the billing key"
            )
        );
        let request = only_request(&db);
        assert_eq!(request.state, SpendState::Pending);
        assert_eq!(request.card.quest, "Fix login");
        assert_eq!(request.card.task_id, "quest-1");
        assert_eq!(request.card.chat_id, "stage-1");
        assert_eq!(request.card.provider, "billing");
        assert_eq!(request.card.model.as_deref(), Some("m"));
    }

    #[test]
    fn the_request_prices_the_model_at_the_billing_providers_rate_and_never_the_makers() {
        let db = database();
        let keys = [key("billing", "r1")];

        held(gate(&db, "stage-1", "turn-1", Some("m"), &keys));
        held(gate(&db, "stage-2", "turn-1", Some("maker/m"), &keys));

        let mut every = requests_in(&db, false).unwrap();
        every.sort_by_key(|request| request.card.model.clone());
        let [billed, makers] = &every[..] else {
            panic!("{every:?}");
        };
        assert_eq!(
            (billed.card.input_price, billed.card.output_price),
            (Some(2.0), Some(8.0))
        );
        assert_eq!(
            billed
                .card
                .price_list
                .as_ref()
                .map(|list| list.source.as_str()),
            Some("a list")
        );
        assert_eq!(
            (
                makers.card.input_price,
                makers.card.output_price,
                &makers.card.price_list
            ),
            (None, None, &None),
            "a model the billing provider does not list has no price, not its maker's"
        );
    }

    #[test]
    fn approval_follows_the_quest_across_chats_and_turns_but_not_keys_models_or_quests() {
        let db = database();
        quest(&db, "quest-2", &["next"]);
        let keys = [key("billing", "r1")];
        held(gate(&db, "stage-1", "turn-1", Some("m"), &keys));
        let id = only_request(&db).card.id;
        decide_in(&db, &id, true, "owner", 11).unwrap();

        let stage = gate(&db, "stage-2", "turn-2", Some("m"), &keys);
        let changed = gate(&db, "stage-2", "turn-2", Some("m"), &[key("billing", "r2")]);
        let model = gate(&db, "stage-2", "turn-2", None, &keys);
        let other = gate(&db, "next", "turn-1", Some("m"), &keys);

        assert_eq!(cleared(stage), keys);
        held(changed);
        held(model);
        held(other);
        assert_eq!(requests_in(&db, true).unwrap().len(), 2);
    }

    #[test]
    fn a_declined_request_keeps_its_stage_held_and_a_decision_is_made_once() {
        let db = database();
        let keys = [key("billing", "r1")];
        held(gate(&db, "stage-1", "turn-1", Some("m"), &keys));
        let id = only_request(&db).card.id;

        let first = decide_in(&db, &id, false, "owner", 11).unwrap();
        let second = decide_in(&db, &id, true, "owner", 12).unwrap();
        let missing = decide_in(&db, "spend-nothing", true, "owner", 12).unwrap();
        let reason = held(gate(&db, "stage-1", "turn-1", Some("m"), &keys));

        assert!(matches!(first, Decision::Done));
        assert!(matches!(second, Decision::Settled));
        assert!(matches!(missing, Decision::Missing));
        assert_eq!(
            reason,
            "the owner declined spending on the billing key for this quest"
        );
        assert_eq!(only_request(&db).state, SpendState::Declined);
    }

    #[test]
    fn with_several_keys_the_request_names_the_one_that_lists_the_model_or_every_one() {
        let db = database();
        let both = [key("billing", "r1"), key("other", "r2")];
        let neither = [key("other", "r2"), key("elsewhere", "r3")];

        held(gate(&db, "stage-1", "turn-1", Some("m"), &both));
        held(gate(&db, "stage-2", "turn-1", Some("m"), &neither));

        let mut providers: Vec<_> = requests_in(&db, false)
            .unwrap()
            .into_iter()
            .map(|request| (request.card.chat_id, request.card.provider))
            .collect();
        providers.sort();
        assert_eq!(
            providers,
            [
                ("stage-1".to_owned(), "billing".to_owned()),
                ("stage-2".to_owned(), "elsewhere".to_owned()),
                ("stage-2".to_owned(), "other".to_owned()),
            ]
        );
    }

    #[test]
    fn a_chat_that_is_no_stage_of_a_quest_or_runs_on_no_key_is_never_held() {
        let db = database();

        let no_quest = gate(
            &db,
            "owner-chat",
            "turn-1",
            Some("m"),
            &[key("billing", "r1")],
        );
        let no_key = gate(&db, "stage-1", "turn-1", Some("m"), &[]);

        assert!(cleared(no_quest).is_empty());
        assert!(cleared(no_key).is_empty());
        assert!(requests_in(&db, false).unwrap().is_empty());
    }
}

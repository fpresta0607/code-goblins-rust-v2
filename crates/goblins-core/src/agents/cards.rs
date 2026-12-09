use super::{
    AgentService, AgentState, Result,
    failure::plain,
    life::{CandidateStage, awaits_sign_in},
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

pub const ACCOUNT: &str = "default";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SignInCause {
    NotSignedIn,
    Expired,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SignInCard {
    pub id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub account: String,
    pub cause: SignInCause,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub created_at_ms: i64,
}

fn cleaned(text: &str) -> Option<String> {
    let line = plain(&crate::shows::visible(text));
    (!line.is_empty()).then_some(line)
}

impl AgentService {
    pub async fn sign_in_cards(&self) -> Result<Vec<SignInCard>> {
        let mut cards = Vec::new();
        for status in self.statuses().await? {
            let waiting_update = awaits_sign_in(&status).map(str::to_owned);
            if status.state != AgentState::NeedsSignIn && waiting_update.is_none() {
                continue;
            }
            let reason = match (&status.state, &status.candidate) {
                (AgentState::NeedsSignIn, _) => status.reason.as_ref(),
                (
                    _,
                    Some(super::Candidate {
                        stage: CandidateStage::WaitingForSignIn { reason },
                        ..
                    }),
                ) => Some(reason),
                _ => None,
            };
            let agent_id = status.id.clone();
            let (was_ready, since): (bool, Option<i64>) = self
                .store
                .call(move |db, _| {
                    Ok(db
                        .query_row(
                            "WITH ready AS (SELECT MAX(seq) AS seq FROM agent_events
                                            WHERE agent_id=?1 AND kind='agent.state'
                                              AND json_extract(data,'$.state')='ready')
                             SELECT (SELECT seq FROM ready) IS NOT NULL,
                                    (SELECT MIN(created_at_ms) FROM agent_events
                                     WHERE agent_id=?1 AND kind='agent.state'
                                       AND seq>COALESCE((SELECT seq FROM ready),0))",
                            params![agent_id],
                            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<i64>>(1)?)),
                        )
                        .optional()?
                        .unwrap_or((false, None)))
                })
                .await?;
            let cause = if status.state == AgentState::NeedsSignIn && was_ready {
                SignInCause::Expired
            } else {
                SignInCause::NotSignedIn
            };
            let named = &status.id;
            cards.push(SignInCard {
                id: format!("sign-in-{named}-{ACCOUNT}"),
                agent_id: status.id.clone(),
                agent_name: status.name.clone(),
                account: ACCOUNT.into(),
                cause,
                version: waiting_update.or(status.version.clone()),
                reason: reason.and_then(|reason| cleaned(&reason.message)),
                session_id: status
                    .sign_in
                    .as_ref()
                    .map(|login| login.session_id.clone()),
                created_at_ms: since.unwrap_or(status.updated_at_ms),
            });
        }
        Ok(cards)
    }
}

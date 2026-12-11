use super::{ChatService, HarnessError, Result};
use crate::{
    agents::{SpendGate, SpendTurn, gate_in, offered_model_in},
    decision_model::ModelCatalog,
    environment::Delivery,
};
use std::{collections::BTreeSet, path::Path};

impl ChatService {
    fn agent_of(&self, executable: &Path) -> Option<String> {
        let agents = self.sessions.state_dir.join("agents").canonicalize().ok()?;
        executable
            .strip_prefix(&agents)
            .ok()?
            .components()
            .next()?
            .as_os_str()
            .to_str()
            .map(str::to_owned)
    }

    pub(super) async fn spend_gate(
        &self,
        chat_id: &str,
        turn_id: &str,
        executable: &Path,
        model: Option<&str>,
        delivered: &Delivery,
    ) -> Result<Vec<String>> {
        let providers: BTreeSet<&str> = delivered
            .secrets
            .values()
            .filter_map(|address| address.attributes().get("provider").map(String::as_str))
            .collect();
        let (Some(agent_id), Some(environment)) = (
            self.agent_of(executable).filter(|_| !providers.is_empty()),
            self.environment.get(),
        ) else {
            return Ok(Vec::new());
        };
        let mut keys = Vec::new();
        for provider in providers {
            let revision = environment
                .key(provider)
                .await?
                .updated_at_ms
                .map_or_else(|| "unversioned".to_owned(), |at| at.to_string());
            keys.push((provider.to_owned(), revision));
        }
        let (chat_id, turn_id, model) = (
            chat_id.to_owned(),
            turn_id.to_owned(),
            model.map(str::to_owned),
        );
        let gate = self
            .store
            .call(move |db, clock| {
                let model = offered_model_in(db, &agent_id, model)?;
                let tx = db.transaction()?;
                let gate = gate_in(
                    &tx,
                    &SpendTurn {
                        chat_id: &chat_id,
                        turn_id: &turn_id,
                        agent_id: &agent_id,
                        model: model.as_deref(),
                        keys: &keys,
                    },
                    ModelCatalog::embedded(),
                    clock.now_ms(),
                )?;
                tx.commit()?;
                Ok(gate)
            })
            .await?;
        match gate {
            SpendGate::Clear(approved) => Ok(approved),
            SpendGate::Held(reason) => Err(HarnessError::AccountsHeld(reason)),
        }
    }
}

use super::{
    AgentError, AgentService, FIRST_ACCOUNT, InstallRecord, InstallState, Result, accounts,
    install, life, program_versions::ProgramSpec, safe_id, safe_version,
};
use crate::{
    decision_model::{CatalogProvider, Ceiling, ModelCatalog, read_ceiling},
    harness::{
        self, AgentRun, ToolMounts,
        qualification::{self, Candidate, QualificationBinding, QualificationReceipt, Source},
    },
    secrets::SecretAddress,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QualificationRequest {
    pub operation_id: String,
    pub version: String,
    pub account_id: String,
    pub allow_provider_call: bool,
}

fn program_path(
    record: &InstallRecord,
    spec: Option<&ProgramSpec>,
    tools: &ToolMounts,
) -> Result<PathBuf> {
    let missing = || AgentError::Conflict("the program for this adapter is unavailable".into());
    let program = match spec {
        Some(ProgramSpec::Bundled { program, .. }) => record
            .directory
            .join(install::inside(program).ok_or_else(missing)?),
        Some(ProgramSpec::Package { package, .. }) => {
            record.directory.join("node_modules").join(package)
        }
        Some(ProgramSpec::Owner { program, .. }) => {
            let path = std::env::var_os("PATH").unwrap_or_default();
            tools
                .bins
                .iter()
                .cloned()
                .chain(std::env::split_paths(&path))
                .filter(|directory| {
                    directory.starts_with("/usr")
                        || directory.starts_with("/bin")
                        || tools.folders.iter().any(|root| directory.starts_with(root))
                })
                .map(|directory| directory.join(program))
                .find(|path| path.is_file())
                .ok_or_else(missing)?
        }
        _ => record.program.clone().ok_or_else(missing)?,
    };
    let program = program.canonicalize().map_err(|_| missing())?;
    if !matches!(spec, Some(ProgramSpec::Owner { .. })) && !program.starts_with(&record.directory) {
        return Err(missing());
    }
    Ok(program)
}

fn cheapest_tool_model(
    provider: Option<&CatalogProvider>,
    offered: Option<&super::ConfigOption>,
    ceiling: Option<&Ceiling>,
) -> Result<String> {
    offered
        .into_iter()
        .flat_map(|option| &option.choices)
        .filter_map(|choice| {
            let provider = provider?;
            let model = provider.model(&choice.value)?;
            let (input, output) = model.prices()?;
            (model.tool_call && !model.is_over(ceiling, provider.currency.as_deref()))
                .then_some((input + output, &choice.value))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id.clone())
        .ok_or_else(|| {
            AgentError::Conflict(
                "no offered tool model has a known price within the owner's ceiling".into(),
            )
        })
}

impl AgentService {
    async fn qualification_candidate(
        &self,
        id: &str,
        request: &QualificationRequest,
    ) -> Result<(Candidate, QualificationBinding)> {
        self.sandboxed()?;
        let status = self.status(id).await?;
        if status.version.as_deref() != Some(&request.version)
            && life::candidate_version(&status) != Some(&request.version)
        {
            return Err(AgentError::Conflict(
                "this version is not the active or pending candidate".into(),
            ));
        }
        let record = self
            .install_record(id, &request.version)
            .await?
            .filter(|record| record.state == InstallState::Installed)
            .ok_or_else(|| AgentError::Conflict("install this candidate first".into()))?;
        let account = &request.account_id;
        if !self.account(id, account).await?.is_available() {
            return Err(AgentError::Conflict(
                "sign in to an available account before qualification".into(),
            ));
        }
        let tools = self.chats.tool_mounts().await?;
        let program = program_path(&record, self.programs.get(id), &tools)?;
        let controller = self.chats.wrapper_program().to_owned();
        let directory = record.directory.clone();
        let shutdown = self.store.drain_expired.clone();
        let binary = controller.clone();
        let (adapter_sha256, program_sha256, build_sha256) =
            tokio::task::spawn_blocking(move || {
                let adapter = install::tree_digest(&directory, &shutdown)?;
                let program = if program.is_dir() {
                    install::tree_digest(&program, &shutdown)?
                } else {
                    qualification::file_digest(&program)?
                };
                Ok::<_, AgentError>((adapter, program, qualification::file_digest(&binary)?))
            })
            .await
            .map_err(|_| AgentError::Failed("candidate verification interrupted".into()))??;
        if record.digest.as_ref() != Some(&adapter_sha256) {
            return Err(AgentError::Conflict(
                "installed files changed; install the agent again".into(),
            ));
        }
        let delivery = self
            .environment
            .login_delivery(id, account == FIRST_ACCOUNT)
            .await?;
        let mut billed = None;
        for provider in self.environment.providers() {
            for name in &provider.variables {
                if !delivery.plain.contains_key(name)
                    && !delivery.secrets.contains_key(name)
                    && !record.environment.contains_key(name)
                {
                    continue;
                }
                if account != FIRST_ACCOUNT
                    || delivery.secrets.get(name) != Some(&SecretAddress::provider(&provider.id))
                    || billed.is_some_and(|other| other != provider.id.as_str())
                {
                    return Err(AgentError::Conflict(
                        "qualification needs one unambiguous billing provider".into(),
                    ));
                }
                billed = Some(provider.id.as_str());
            }
        }
        let (machine, ceiling) = self
            .store
            .call(|db, _| {
                let machine: Vec<u8> =
                    db.query_row("SELECT id FROM qualification_machine_v1", [], |row| {
                        row.get(0)
                    })?;
                Ok((machine, read_ceiling(db)?))
            })
            .await?;
        let model = if let Some(provider) = billed {
            let listed = ModelCatalog::embedded().provider(provider);
            let offered = record
                .report
                .as_ref()
                .and_then(|report| report.config_options.as_ref())
                .and_then(|options| {
                    options
                        .iter()
                        .find(|option| option.category == "model" && !option.truncated)
                });
            Some(cheapest_tool_model(listed, offered, ceiling.as_ref())?)
        } else {
            None
        };
        let environment = delivery.resolve().await?;
        let launch = self.chats.sandbox().agent_launch(
            &self.directory,
            &controller,
            &tools,
            AgentRun {
                is_terminal: false,
                agent: id,
                account,
                version: &record.directory,
                program: record
                    .program
                    .as_deref()
                    .ok_or_else(|| AgentError::Conflict("missing adapter executable".into()))?,
                arguments: &record.arguments,
                environment: &record.environment,
            },
        )?;
        let binding = QualificationBinding {
            machine_id: Some(
                Uuid::from_slice(&machine)
                    .map_err(|_| AgentError::Failed("invalid installation identity".into()))?,
            ),
            build_sha256,
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            registry_id: id.to_owned(),
            adapter_version: record.version,
            adapter_sha256,
            program_sha256,
            launch_sha256: harness::digest(&(&launch, &model, &delivery.plain, &delivery.secrets))?,
            account_alias: account.clone(),
            sdk_version: qualification::SDK.into(),
            scenario: qualification::SCENARIO.into(),
        };
        Ok((
            Candidate {
                launch,
                controller,
                environment,
                model,
                home: Some(harness::agent_home(&self.directory, id, account)),
            },
            binding,
        ))
    }

    pub async fn qualify(
        &self,
        id: &str,
        request: QualificationRequest,
    ) -> Result<QualificationReceipt> {
        safe_id(id)?;
        safe_version(&request.version)?;
        accounts::account_name(&request.account_id)?;
        if !request.allow_provider_call {
            return Err(AgentError::Invalid(
                "qualification needs explicit provider consent".into(),
            ));
        }
        let _guard = self.mutations.lock().await;
        let operation = &request.operation_id;
        let asked = serde_json::to_value(&request)?;
        let prior = self
            .recorded(operation, id, "qualify", &asked)
            .await?
            .transpose()?;
        let (candidate, binding) = self.qualification_candidate(id, &request).await?;
        if let Some(report) = prior {
            let receipt: QualificationReceipt = serde_json::from_value(report)?;
            if receipt.source != Source::Installed || receipt.binding != binding {
                return Err(AgentError::Conflict(
                    "the installed qualification binding changed".into(),
                ));
            }
            return Ok(receipt);
        }
        self.begin(operation, id, "qualify", &asked).await?;
        let result = qualification::run(
            candidate,
            Source::Installed,
            Uuid::new_v4(),
            binding.clone(),
            Duration::from_secs(120),
        )
        .await;
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(_) => {
                let error =
                    AgentError::Failed("qualification could not complete in its sandbox".into());
                self.finish(operation, Err(&error)).await?;
                return Err(error);
            }
        };
        let (_, current) = self.qualification_candidate(id, &request).await?;
        if current != binding {
            return Err(AgentError::Conflict(
                "the candidate changed during qualification".into(),
            ));
        }
        let operation = operation.clone();
        let report = serde_json::to_string(&receipt)?;
        let run = receipt.run_id.to_string();
        self.store.call(move|db,clock|{
            let tx=db.transaction()?;
            tx.execute("INSERT INTO agent_qualifications_v1(run_id,operation_id,agent_id,account_id,receipt) VALUES(?1,?2,?3,?4,?5)",
                params![run,operation,binding.registry_id,binding.account_alias,report])?;
            tx.execute("UPDATE agent_operations SET state='succeeded',outcome=?1,updated_at_ms=?2 WHERE operation_id=?3 AND state='running'",
                params![report,clock.now_ms(),operation])?;
            tx.commit()?;
            Ok(())
        }).await?;
        receipt.export(&self.sessions.state_dir)?;
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{ConfigChoice, ConfigOption};

    #[test]
    fn per_use_qualification_needs_an_offered_priced_tool_model_under_the_ceiling() {
        let catalog=ModelCatalog::parse(r#"{"p":{"id":"p","name":"P","env":["P_API_KEY"],"api":"https://p.test/v1","currency":"USD","models":[
                {"id":"cheap","name":"A","protocol":"chat_schema","input_price":0.1,"output_price":0.3,"tool_call":true,"structured_output":true,"open_weights":true,"dated_ms":1},
                {"id":"dear","name":"B","protocol":"chat_schema","input_price":1.0,"output_price":4.0,"tool_call":true,"structured_output":true,"open_weights":true,"dated_ms":1},
                {"id":"no-tools","name":"C","protocol":"chat_schema","input_price":0.01,"output_price":0.02,"tool_call":false,"structured_output":true,"open_weights":false,"dated_ms":1}
            ]}}"#).unwrap();
        let provider = catalog.provider("p");
        let options = ConfigOption {
            category: "model".into(),
            selected: "dear".into(),
            selected_name: "B".into(),
            choices: ["no-tools", "dear", "cheap"]
                .into_iter()
                .map(|id| ConfigChoice {
                    value: id.into(),
                    name: id.into(),
                })
                .collect(),
            truncated: false,
        };
        assert_eq!(
            cheapest_tool_model(provider, Some(&options), None).unwrap(),
            "cheap"
        );
        assert!(cheapest_tool_model(provider, None, None).is_err());
        assert!(
            cheapest_tool_model(
                provider,
                Some(&options),
                Some(&Ceiling {
                    currency: "USD".into(),
                    per_million: 0.2
                })
            )
            .is_err()
        );
    }
}

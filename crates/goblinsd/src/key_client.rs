use crate::{connection, request_to, safe_id};
use anyhow::{Context, Result, anyhow, bail};
use axum::body::Bytes;
use clap::Subcommand;
use goblins_core::secrets::read_from_terminal;
use goblinsd::environment_api::SIGNS_IN;
use reqwest::{Method, header::CONTENT_TYPE};
use serde_json::Value;
use std::{io::IsTerminal, os::fd::AsFd, path::Path, time::Duration};

const NOT_A_TERMINAL: &str = "goblinsd key save reads a key only as you type it at a terminal; run it in a terminal, not from a pipe or a file";
const NOT_RUNNING: &str = "Goblins is not running; start it, then run this again";
const SAVING: Duration = Duration::from_secs(15 * 60);

#[derive(Subcommand)]
pub enum KeyCommand {
    #[command(
        about = "Save a provider key typed at a hidden prompt; it signs in every installed agent that reads it"
    )]
    Save { provider: String },
}

async fn answer(
    state: &Path,
    method: Method,
    path: &str,
    body: Option<Bytes>,
    refused_as: &str,
) -> Result<Value> {
    let info = connection(state).map_err(|_| anyhow!(NOT_RUNNING))?;
    let mut request = request_to(&info, method, path, SAVING)?;
    if let Some(body) = body {
        request = request.header(CONTENT_TYPE, "application/json").body(body);
    }
    let response = request.send().await.map_err(|error| {
        if error.is_connect() {
            anyhow!(NOT_RUNNING)
        } else {
            anyhow!("Goblins did not answer: {error}")
        }
    })?;
    let status = response.status();
    let value: Value = response
        .json()
        .await
        .map_err(|error| anyhow!("Goblins answered with something that is not JSON: {error}"))?;
    if !status.is_success() {
        let refusal = value["error"]
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        bail!("{refused_as}: {refusal}");
    }
    Ok(value)
}

fn saved_line(key: &Value) -> Result<String> {
    let name = key["provider_name"]
        .as_str()
        .context("Goblins saved the key but did not name its provider")?;
    let agents: Vec<&str> = key["used_for"]
        .as_array()
        .context("Goblins saved the key but did not say what it is used for")?
        .iter()
        .filter_map(|used_for| used_for.as_str()?.strip_prefix(SIGNS_IN))
        .collect();
    Ok(match agents.as_slice() {
        [] => format!("Saved the {name} key; it signs in no agent yet."),
        [agent] => format!("Saved the {name} key; it signs in {agent}."),
        [agents @ .., last] => format!(
            "Saved the {name} key; it signs in {} and {last}.",
            agents.join(", ")
        ),
    })
}

pub async fn key(state: &Path, command: KeyCommand) -> Result<()> {
    let KeyCommand::Save { provider } = command;
    let terminal = std::io::stdin();
    if !terminal.is_terminal() {
        bail!(NOT_A_TERMINAL);
    }
    let path = format!("/v2/keys/{}", safe_id(&provider)?);
    let listed = answer(
        state,
        Method::GET,
        "/v2/keys",
        None,
        "Goblins could not list provider keys",
    )
    .await?;
    if let Some(notice) = listed["notice"].as_str() {
        eprintln!("{notice}");
    }
    let name = listed["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["provider"] == provider.as_str())
        .and_then(|row| row["provider_name"].as_str())
        .unwrap_or(provider.as_str());
    let secret = read_from_terminal(
        terminal.as_fd(),
        &format!("{name} key (typing is hidden): "),
        &mut std::io::stderr(),
    )
    .map_err(|error| anyhow!("The key was not saved: {error}"))?;
    let body = secret
        .json_object("secret")
        .map_err(|error| anyhow!("The key was not saved: {error}"))?;
    drop(secret);
    let saved = answer(
        state,
        Method::POST,
        &path,
        Some(Bytes::from_owner(body)),
        "The key was not saved",
    )
    .await?;
    println!("{}", saved_line(&saved["key"])?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_saved_line_names_every_agent_the_key_signs_in_and_nothing_of_the_key() {
        for (used_for, line) in [
            (
                json!(["sets OPENROUTER_API_KEY"]),
                "Saved the OpenRouter key; it signs in no agent yet.",
            ),
            (
                json!(["sets OPENROUTER_API_KEY", "signs in Pi"]),
                "Saved the OpenRouter key; it signs in Pi.",
            ),
            (
                json!([
                    "sets OPENROUTER_API_KEY",
                    "signs in Pi",
                    "signs in OpenCode"
                ]),
                "Saved the OpenRouter key; it signs in Pi and OpenCode.",
            ),
            (
                json!(["sets X", "signs in A", "signs in B", "signs in C"]),
                "Saved the OpenRouter key; it signs in A, B and C.",
            ),
        ] {
            let key = json!({"provider_name": "OpenRouter", "used_for": used_for});

            assert_eq!(saved_line(&key).unwrap(), line);
        }
        assert!(saved_line(&json!({})).is_err());
    }
}

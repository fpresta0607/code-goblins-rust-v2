use crate::{ProvenEngine, connection_record, safe_id};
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
const DIRECTION_CONTROLS: [char; 12] = [
    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

#[derive(Subcommand)]
pub enum KeyCommand {
    #[command(
        about = "Save a provider key typed at a hidden prompt; it signs in every installed agent that reads it"
    )]
    Save { provider: String },
}

fn printable(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() && !DIRECTION_CONTROLS.contains(character))
        .collect()
}

fn refusal(answer: &Value) -> String {
    printable(
        &answer["error"]
            .as_str()
            .map_or_else(|| answer.to_string(), str::to_owned),
    )
}

fn notice(listed: &Value) -> Option<String> {
    listed["notice"].as_str().map(printable)
}

fn prompt(listed: &Value, provider: &str) -> String {
    let name = listed["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["provider"] == provider)
        .and_then(|row| row["provider_name"].as_str())
        .unwrap_or(provider);
    format!("{} key (typing is hidden): ", printable(name))
}

async fn answer(
    state: &Path,
    method: Method,
    path: &str,
    body: Option<Bytes>,
    refused_as: &str,
) -> Result<Value> {
    let info = connection_record(state)
        .map_err(|error| {
            anyhow!(
                "Goblins's connection record was refused, so nothing was sent: {}",
                printable(&format!("{error:#}"))
            )
        })?
        .ok_or_else(|| anyhow!(NOT_RUNNING))?;
    let engine = ProvenEngine::prove(info)
        .await
        .map_err(|error| {
            anyhow!(
                "The program at Goblins's recorded address did not prove it is Goblins, so nothing was sent to it: {}",
                printable(&format!("{error:#}"))
            )
        })?
        .ok_or_else(|| anyhow!(NOT_RUNNING))?;
    let mut request = engine.request(method, path, SAVING)?;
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
        bail!("{refused_as}: {}", refusal(&value));
    }
    Ok(value)
}

fn saved_line(key: &Value) -> Result<String> {
    let name = printable(
        key["provider_name"]
            .as_str()
            .context("Goblins saved the key but did not name its provider")?,
    );
    let agents: Vec<String> = key["used_for"]
        .as_array()
        .context("Goblins saved the key but did not say what it is used for")?
        .iter()
        .filter_map(|used_for| used_for.as_str()?.strip_prefix(SIGNS_IN))
        .map(printable)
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
    if let Some(notice) = notice(&listed) {
        eprintln!("{notice}");
    }
    let secret = read_from_terminal(
        terminal.as_fd(),
        &prompt(&listed, &provider),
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

    const ESCAPES: &str = "\u{1b}]0;owned\u{7}\u{1b}[2J\u{9b}31m\r\u{202e}";

    fn is_printable(text: &str) -> bool {
        !text
            .chars()
            .any(|character| character.is_control() || DIRECTION_CONTROLS.contains(&character))
    }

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

    #[test]
    fn no_escape_sequence_the_engine_sends_reaches_the_terminal() {
        let named = format!("Open{ESCAPES}Router");
        let listed = json!({
            "notice": format!("Keys{ESCAPES} were left behind"),
            "keys": [{"provider": "openrouter", "provider_name": named}]
        });
        let saved = json!({
            "provider_name": named,
            "used_for": [format!("signs in Pi{ESCAPES}")]
        });

        let printed = [
            notice(&listed).unwrap(),
            prompt(&listed, "openrouter"),
            prompt(&json!({}), &format!("open{ESCAPES}router")),
            refusal(&json!({"error": format!("not found:{ESCAPES} provider")})),
            refusal(&json!({"detail": ESCAPES})),
            saved_line(&saved).unwrap(),
        ];

        for line in &printed {
            assert!(is_printable(line), "{line:?}");
        }
        assert_eq!(
            printed[1],
            "Open]0;owned[2J31mRouter key (typing is hidden): "
        );
    }
}

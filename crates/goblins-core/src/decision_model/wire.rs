use super::{catalog::Protocol, reason::ReasonCode};
use crate::secrets::SecretValue;
use serde_json::{Map, Value, json};
use std::time::Duration;

pub const MAX_REPLY_BYTES: usize = 64 * 1024;
pub const MAX_OUTPUT_TOKENS: u64 = 1000;
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Question {
    pub use_name: &'static str,
    pub instructions: &'static str,
    pub options: Vec<(&'static str, &'static str)>,
}

impl Question {
    fn criteria(&self) -> Value {
        self.options
            .iter()
            .map(|(value, meaning)| ((*value).to_owned(), json!(meaning)))
            .collect::<Map<_, _>>()
            .into()
    }

    fn system_message(&self) -> String {
        let mut system = format!("{}\n\nAnswer with exactly one value:\n", self.instructions);
        for (value, meaning) in &self.options {
            system.push_str(&format!("- {value}: {meaning}\n"));
        }
        system.push_str("\ncertainty is your probability from 0 to 1 that your value is right.");
        system
    }
}

pub fn request(
    protocol: Protocol,
    model: &str,
    question: &Question,
    state: &str,
) -> (&'static str, Value) {
    match protocol {
        Protocol::SystemOne => (
            "systemone",
            json!({
                "model": model,
                "state": state,
                "questions": {question.use_name: {"type": "choice", "instructions": question.instructions, "criteria": question.criteria()}},
            }),
        ),
        Protocol::ChatSchema => (
            "chat/completions",
            json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": question.system_message()},
                    {"role": "user", "content": state},
                ],
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "decision",
                        "strict": true,
                        "schema": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["value", "certainty"],
                            "properties": {
                                "value": {"type": "string", "enum": question.options.iter().map(|(value, _)| *value).collect::<Vec<_>>()},
                                "certainty": {"type": "number"},
                            },
                        },
                    },
                },
                "max_tokens": MAX_OUTPUT_TOKENS,
            }),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub choice: Result<(&'static str, f64), ReasonCode>,
    pub usage: Option<Usage>,
}

fn usage_of(value: &Value) -> Option<Usage> {
    let usage = &value["usage"];
    let count = |names: [&str; 2]| names.iter().find_map(|name| usage[*name].as_u64());
    Some(Usage {
        input_tokens: count(["prompt_tokens", "input_tokens"])?,
        output_tokens: count(["completion_tokens", "output_tokens"])?,
    })
}

pub fn read_reply(protocol: Protocol, question: &Question, bytes: &[u8]) -> Reply {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Reply {
            choice: Err(ReasonCode::InvalidReply),
            usage: None,
        };
    };
    let usage = usage_of(&value);
    let raw = match protocol {
        Protocol::SystemOne => {
            let answer = &value["answers"][question.use_name];
            (answer["type"].as_str() == Some("choice"))
                .then(|| (answer["choice"].clone(), answer["confidence"].as_f64()))
        }
        Protocol::ChatSchema => value["choices"][0]["message"]["content"]
            .as_str()
            .and_then(|content| serde_json::from_str::<Value>(content).ok())
            .map(|content| (content["value"].clone(), content["certainty"].as_f64())),
    };
    let choice = match raw {
        Some((Value::String(proposed), Some(confidence))) if (0.0..=1.0).contains(&confidence) => {
            question
                .options
                .iter()
                .find(|(option, _)| *option == proposed)
                .map(|(option, _)| (*option, confidence))
                .ok_or(ReasonCode::InvalidReply)
        }
        _ => Err(ReasonCode::InvalidReply),
    };
    Reply { choice, usage }
}

pub fn client() -> reqwest_mcp::Result<reqwest_mcp::Client> {
    reqwest_mcp::Client::builder()
        .no_proxy()
        .redirect(reqwest_mcp::redirect::Policy::none())
        .timeout(CALL_TIMEOUT)
        .build()
}

pub async fn post(
    client: &reqwest_mcp::Client,
    url: &str,
    key: &SecretValue,
    body: &Value,
) -> Result<Vec<u8>, ReasonCode> {
    let sent = client
        .post(url)
        .bearer_auth(key.as_child_value())
        .json(body)
        .send()
        .await;
    let mut response = match sent {
        Ok(response) => response,
        Err(error) if error.is_timeout() => return Err(ReasonCode::Timeout),
        Err(_) => return Err(ReasonCode::Unreachable),
    };
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(ReasonCode::KeyRejected),
        402 => return Err(ReasonCode::NoCredit),
        429 => return Err(ReasonCode::RateLimited),
        _ => return Err(ReasonCode::HttpError),
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_REPLY_BYTES as u64)
    {
        return Err(ReasonCode::TooLong);
    }
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if chunk.len() <= MAX_REPLY_BYTES - bytes.len() => {
                bytes.extend_from_slice(&chunk)
            }
            Ok(Some(_)) => return Err(ReasonCode::TooLong),
            Ok(None) => return Ok(bytes),
            Err(error) if error.is_timeout() => return Err(ReasonCode::Timeout),
            Err(_) => return Err(ReasonCode::Unreachable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> Question {
        Question {
            use_name: "kind",
            instructions: "Classify the task.",
            options: vec![("build", "Ordinary work."), ("debug", "Fix a defect.")],
        }
    }

    #[test]
    fn the_request_has_only_chat_completions_fields() {
        let (path, body) = request(Protocol::ChatSchema, "m", &question(), "the ask");

        let mut fields: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        fields.sort_unstable();

        assert_eq!(path, "chat/completions");
        assert_eq!(
            fields,
            ["max_tokens", "messages", "model", "response_format"]
        );
        assert_eq!(
            body["response_format"]["json_schema"]["schema"]["properties"]["value"]["enum"],
            json!(["build", "debug"])
        );
        assert_eq!(
            body["messages"][1],
            json!({"role": "user", "content": "the ask"})
        );
    }

    #[test]
    fn the_system_one_request_names_the_question_and_its_criteria() {
        let (path, body) = request(Protocol::SystemOne, "m", &question(), "the ask");

        assert_eq!(path, "systemone");
        assert_eq!(
            body,
            json!({"model": "m", "state": "the ask", "questions": {"kind": {"type": "choice", "instructions": "Classify the task.", "criteria": {"build": "Ordinary work.", "debug": "Fix a defect."}}}})
        );
    }

    #[test]
    fn an_answer_outside_the_closed_set_fails() {
        let chat = |content: &str| {
            serde_json::to_vec(&json!({"choices": [{"message": {"content": content}}], "usage": {"prompt_tokens": 9, "completion_tokens": 2}})).unwrap()
        };
        let cases = [
            (
                Protocol::ChatSchema,
                chat(r#"{"value":"debug","certainty":0.9}"#),
                Ok(("debug", 0.9)),
            ),
            (
                Protocol::ChatSchema,
                chat(r#"{"value":"delete everything","certainty":0.99}"#),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::ChatSchema,
                chat(r#"{"value":"Debug","certainty":0.9}"#),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::ChatSchema,
                chat(r#"{"value":"debug","certainty":1.5}"#),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::ChatSchema,
                chat(r#"{"value":["debug"],"certainty":0.9}"#),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::ChatSchema,
                chat("not json"),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::SystemOne,
                br#"{"answers":{"kind":{"type":"choice","choice":"build","confidence":0.7}}}"#
                    .to_vec(),
                Ok(("build", 0.7)),
            ),
            (
                Protocol::SystemOne,
                br#"{"answers":{"kind":{"type":"text","choice":"build","confidence":0.7}}}"#
                    .to_vec(),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::SystemOne,
                br#"{"answers":{"other":{"type":"choice","choice":"build","confidence":0.7}}}"#
                    .to_vec(),
                Err(ReasonCode::InvalidReply),
            ),
            (
                Protocol::SystemOne,
                b"[]".to_vec(),
                Err(ReasonCode::InvalidReply),
            ),
        ];
        for (protocol, bytes, expected) in cases {
            assert_eq!(
                read_reply(protocol, &question(), &bytes).choice,
                expected,
                "{}",
                String::from_utf8_lossy(&bytes)
            );
        }
    }

    #[test]
    fn usage_is_read_in_either_protocols_names() {
        let chat = br#"{"usage":{"prompt_tokens":12,"completion_tokens":3}}"#;
        let one = br#"{"usage":{"input_tokens":5,"output_tokens":1}}"#;
        let none = br#"{"usage":{}}"#;

        assert_eq!(
            read_reply(Protocol::ChatSchema, &question(), chat).usage,
            Some(Usage {
                input_tokens: 12,
                output_tokens: 3
            })
        );
        assert_eq!(
            read_reply(Protocol::SystemOne, &question(), one).usage,
            Some(Usage {
                input_tokens: 5,
                output_tokens: 1
            })
        );
        assert_eq!(
            read_reply(Protocol::SystemOne, &question(), none).usage,
            None
        );
    }
}

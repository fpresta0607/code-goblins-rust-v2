use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt};

type Fields<'a> = BTreeMap<String, &'a RawValue>;

struct Object<'a> {
    fields: Fields<'a>,
    has_duplicates: bool,
}

impl<'de> Deserialize<'de> for Object<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReadObject;

        impl<'de> Visitor<'de> for ReadObject {
            type Value = Object<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object with unique keys")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = BTreeMap::new();
                let mut has_duplicates = false;
                while let Some((key, value)) = map.next_entry()? {
                    if fields.insert(key, value).is_some() {
                        has_duplicates = true;
                    }
                }
                Ok(Object {
                    fields,
                    has_duplicates,
                })
            }
        }
        deserializer.deserialize_map(ReadObject)
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Input<'a> {
    Object(BTreeMap<String, Input<'a>>),
    Array(Vec<Input<'a>>),
    Text(String),
    Literal(&'a RawValue),
}

const MAX_RAW_INPUT: usize = 64 * 1024;

struct Parser<'a>(&'a str);

impl<'a> Parser<'a> {
    fn consume(&mut self, token: char) -> bool {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn scalar<T: Deserialize<'a>>(&mut self) -> Option<T> {
        let mut stream = serde_json::Deserializer::from_str(self.0).into_iter::<T>();
        let value = stream.next()?.ok()?;
        self.0 = &self.0[stream.byte_offset()..];
        Some(value)
    }

    fn value(&mut self, depth: usize) -> Option<Input<'a>> {
        let next = depth.checked_sub(1)?;
        if self.consume('{') {
            let mut fields = BTreeMap::new();
            if !self.consume('}') {
                loop {
                    let key = self.scalar::<String>()?;
                    if !self.consume(':') || fields.contains_key(&key) {
                        return None;
                    }
                    fields.insert(key, self.value(next)?);
                    if self.consume('}') {
                        break;
                    }
                    if !self.consume(',') {
                        return None;
                    }
                }
            }
            Some(Input::Object(fields))
        } else if self.consume('[') {
            let mut items = Vec::new();
            if !self.consume(']') {
                loop {
                    items.push(self.value(next)?);
                    if self.consume(']') {
                        break;
                    }
                    if !self.consume(',') {
                        return None;
                    }
                }
            }
            Some(Input::Array(items))
        } else if self.0.starts_with('"') {
            self.scalar().map(Input::Text)
        } else {
            self.scalar().map(Input::Literal)
        }
    }
}

pub(super) fn object(text: &str) -> Option<BTreeMap<String, Input<'_>>> {
    if text.len() > MAX_RAW_INPUT {
        return None;
    }
    let mut parser = Parser(text);
    let Input::Object(fields) = parser.value(120)? else {
        return None;
    };
    parser
        .0
        .trim_matches([' ', '\t', '\r', '\n'])
        .is_empty()
        .then_some(fields)
}

impl Input<'_> {
    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

pub(in crate::harness) fn preserve_raw_input(line: &mut String) {
    let Ok(message) = serde_json::from_str::<Object>(line) else {
        return;
    };
    let Some(method) = message
        .fields
        .get("method")
        .and_then(|value| serde_json::from_str::<String>(value.get()).ok())
    else {
        return;
    };
    if method != "session/request_permission" {
        return;
    }
    let Some(params) = message
        .fields
        .get("params")
        .and_then(|value| serde_json::from_str::<Object>(value.get()).ok())
    else {
        return;
    };
    let Some(tool) = params
        .fields
        .get("toolCall")
        .and_then(|value| serde_json::from_str::<Object>(value.get()).ok())
    else {
        return;
    };
    let Some(input) = tool.fields.get("rawInput") else {
        return;
    };
    let start = input.get().as_ptr().addr() - line.as_ptr().addr();
    let end = start + input.get().len();
    let serialized = if input.get().len() > MAX_RAW_INPUT
        || message.has_duplicates
        || params.has_duplicates
        || tool.has_duplicates
    {
        "false".into()
    } else {
        serde_json::Value::String(input.get().to_owned()).to_string()
    };
    line.replace_range(start..end, &serialized);
}

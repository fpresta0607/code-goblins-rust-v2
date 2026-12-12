use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeSeed, IgnoredAny, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Default)]
struct Wire<'a> {
    is_permission: bool,
    input: Option<&'a RawValue>,
    has_duplicates: bool,
}

enum Layer {
    Message,
    Params,
    Tool,
}

impl<'de> DeserializeSeed<'de> for Layer {
    type Value = Wire<'de>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Layer {
    type Value = Wire<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("an ACP object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut seen = BTreeSet::new();
        let mut wire = Wire::default();
        while let Some(key) = map.next_key::<String>()? {
            match (&self, key.as_str()) {
                (Self::Message, "method") => {
                    wire.is_permission =
                        map.next_value::<String>()? == "session/request_permission";
                }
                (Self::Message, "params") | (Self::Params, "toolCall") => {
                    let layer = match self {
                        Self::Message => Self::Params,
                        _ => Self::Tool,
                    };
                    let child = map.next_value_seed(layer)?;
                    wire.input = child.input;
                    wire.has_duplicates |= child.has_duplicates;
                }
                (Self::Tool, "rawInput") => wire.input = Some(map.next_value()?),
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            wire.has_duplicates |= !seen.insert(key);
        }
        Ok(wire)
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
    let mut parser = serde_json::Deserializer::from_str(line);
    let Ok(wire) = Layer::Message.deserialize(&mut parser) else {
        return;
    };
    if !wire.is_permission || parser.end().is_err() {
        return;
    }
    let Some(input) = wire.input else {
        return;
    };
    let start = input.get().as_ptr().addr() - line.as_ptr().addr();
    let end = start + input.get().len();
    let serialized = if input.get().len() > MAX_RAW_INPUT || wire.has_duplicates {
        "false".into()
    } else {
        serde_json::Value::String(input.get().to_owned()).to_string()
    };
    line.replace_range(start..end, &serialized);
}

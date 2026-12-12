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

fn parse(raw: &RawValue, depth: usize) -> Option<Input<'_>> {
    let next = depth.checked_sub(1)?;
    let text = raw.get();
    Some(match text.as_bytes()[0] {
        b'{' => {
            let Object {
                fields,
                has_duplicates,
            } = serde_json::from_str(text).ok()?;
            if has_duplicates {
                return None;
            }
            Input::Object(
                fields
                    .into_iter()
                    .map(|(key, value)| Some((key, parse(value, next)?)))
                    .collect::<Option<_>>()?,
            )
        }
        b'[' => {
            let items: Vec<&RawValue> = serde_json::from_str(text).ok()?;
            Input::Array(
                items
                    .into_iter()
                    .map(|value| parse(value, next))
                    .collect::<Option<_>>()?,
            )
        }
        b'"' => Input::Text(serde_json::from_str(text).ok()?),
        _ => Input::Literal(raw),
    })
}

pub(super) fn object(text: &str) -> Option<BTreeMap<String, Input<'_>>> {
    match parse(serde_json::from_str(text).ok()?, 120)? {
        Input::Object(fields) => Some(fields),
        _ => None,
    }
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
    let serialized = if message.has_duplicates || params.has_duplicates || tool.has_duplicates {
        "false".into()
    } else {
        serde_json::Value::String(input.get().to_owned()).to_string()
    };
    line.replace_range(start..end, &serialized);
}

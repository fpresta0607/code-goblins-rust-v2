use serde_json::Value;

const NULLABLE: [&str; 3] = ["provider", "model", "ceiling"];
const OPTIONAL: [&str; 21] = [
    "price_list",
    "spent",
    "worst_case_per_call",
    "worst_case_per_day",
    "frees_at_ms",
    "granted_by",
    "granted_at_ms",
    "last_failure",
    "agreement",
    "input_price",
    "output_price",
    "task_id",
    "proposed",
    "confidence",
    "rules_class",
    "class",
    "effect",
    "cost",
    "cost_source",
    "decision",
    "effort",
];

pub fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/web/src/gallery")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn fits(reply: &Value, fixture: &Value, path: &str, key: &str, problems: &mut Vec<String>) {
    match (reply, fixture) {
        (Value::Null, Value::Null) => {}
        (Value::Null, _) if NULLABLE.contains(&key) => {}
        (Value::Object(reply), Value::Object(fixture)) => {
            for (name, value) in reply {
                match fixture.get(name) {
                    Some(expected) => {
                        fits(value, expected, &format!("{path}.{name}"), name, problems)
                    }
                    None => problems.push(format!("{path}.{name} is not in the fixture")),
                }
            }
            for name in fixture.keys() {
                if !reply.contains_key(name) && !OPTIONAL.contains(&name.as_str()) {
                    problems.push(format!("{path}.{name} is missing from the reply"));
                }
            }
        }
        (Value::Array(reply), Value::Array(fixture)) => {
            for (index, element) in reply.iter().enumerate() {
                let is_fitting = fixture.iter().any(|example| {
                    let mut found = Vec::new();
                    fits(element, example, path, key, &mut found);
                    found.is_empty()
                });
                if !is_fitting {
                    let mut first = Vec::new();
                    if let Some(example) = fixture.first() {
                        fits(
                            element,
                            example,
                            &format!("{path}[{index}]"),
                            key,
                            &mut first,
                        );
                    }
                    problems.push(format!(
                        "{path}[{index}] fits no fixture example: {first:?}"
                    ));
                }
            }
        }
        _ if kind(reply) == kind(fixture) => {}
        _ => problems.push(format!(
            "{path} is {} where the fixture has {}",
            kind(reply),
            kind(fixture)
        )),
    }
}

pub fn assert_fits(reply: &Value, fixture: &Value) {
    let mut problems = Vec::new();
    fits(reply, fixture, "$", "", &mut problems);
    assert!(problems.is_empty(), "{problems:#?}\n{reply:#}");
}

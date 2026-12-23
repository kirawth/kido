//! Looking into a result: how a value is shown and what is inside it.

use kido::model::component::SelectOption;
use serde_json::Value;

use crate::text::{counted, truncate};

pub(crate) const DEEPEST: u8 = 6;
/// Most entries that can be opened from the menu.
const ENTRIES: usize = 1000;
/// Most entries and characters shown of one list or text.
const SHOWN: usize = 100;
const TEXT: usize = 10_000;
/// Longest list or object on one line.
const LINE: usize = 90;

/// A way into a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Key(String),
    Index(usize),
}

impl Step {
    pub fn label(&self) -> String {
        match self {
            Self::Key(key) if key.trim().is_empty() => "(empty)".to_owned(),
            Self::Key(key) => key.clone(),
            Self::Index(index) => index.to_string(),
        }
    }
}

/// The value at a path. `None` if it is no longer there.
pub(crate) fn follow<'a>(value: &'a Value, path: &[Step]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, step| match step {
        Step::Key(key) => value.get(key),
        Step::Index(index) => value.get(index),
    })
}

/// What is inside a value.
pub(crate) fn entries(value: &Value) -> Vec<(Step, &Value)> {
    match value {
        Value::Array(items) => {
            items.iter().take(ENTRIES).enumerate().map(|(index, item)| (Step::Index(index), item)).collect()
        }
        Value::Object(fields) => {
            fields.iter().take(ENTRIES).map(|(key, value)| (Step::Key(key.clone()), value)).collect()
        }
        _ => Vec::new(),
    }
}

/// An entry in the menu.
pub(crate) fn option(index: usize, step: &Step, value: &Value, hide: impl Fn(&str) -> String) -> SelectOption {
    let kind = match value {
        Value::Null => "null".to_owned(),
        Value::Bool(value) => format!("bool · {value}"),
        Value::Number(value) => format!("number · {value}"),
        Value::String(value) => format!("text · {value:?}"),
        Value::Array(items) => format!("list · {}", counted(items.len(), "item")),
        Value::Object(fields) => format!("object · {}", counted(fields.len(), "key")),
    };
    // Hidden before it is cut, because half a secret is not recognized.
    let short = |text: &str| truncate(&hide(text), 100);
    SelectOption::new(short(&step.label()), format!("k{index}")).description(short(&kind))
}

/// The path as text, such as `result › users › 0`, with its end if it is too long.
pub(crate) fn breadcrumb(path: &[Step], limit: usize, hide: impl Fn(&str) -> String) -> String {
    let steps: Vec<_> = path.iter().map(|step| truncate(&hide(&step.label()), 40)).collect();
    let text = format!("result › {}", steps.join(" › "));
    let count = text.chars().count();
    if count <= limit { text } else { ["…".to_owned(), text.chars().skip(count + 1 - limit).collect()].concat() }
}

/// A value as text. What is nested deeper than `depth` is only counted. A text is shown as it is. Only
/// what is cut goes through `hide`, because half a secret is not recognized later.
pub(crate) fn show(value: &Value, depth: u8, hide: impl Fn(&str) -> String) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => nested(value, depth + 1, 0, &hide),
    }
}

fn nested(value: &Value, depth: u8, indent: usize, hide: &impl Fn(&str) -> String) -> String {
    let (open, close, count, parts): (_, _, _, Vec<_>) = match value {
        Value::String(text) if text.chars().nth(TEXT).is_some() => {
            return Value::from(truncate(&hide(text), TEXT)).to_string();
        }
        Value::Array(items) if depth == 0 && !items.is_empty() => {
            return format!("[… {}]", counted(items.len(), "item"));
        }
        Value::Object(fields) if depth == 0 && !fields.is_empty() => {
            return format!("{{… {}}}", counted(fields.len(), "key"));
        }
        Value::Array(items) => {
            let parts = items.iter().take(SHOWN).map(|item| nested(item, depth - 1, indent + 2, hide));
            ("[", "]", items.len(), parts.collect())
        }
        Value::Object(fields) => {
            let field = |(key, value): (&String, &Value)| {
                let simple = !key.is_empty() && key.chars().all(|char| char.is_ascii_alphanumeric() || char == '_');
                let key = if simple { key.clone() } else { Value::from(key.as_str()).to_string() };
                format!("{key}: {}", nested(value, depth - 1, indent + 2, hide))
            };
            ("{", "}", fields.len(), fields.iter().take(SHOWN).map(field).collect())
        }
        plain => return plain.to_string(),
    };
    if count == 0 {
        return format!("{open}{close}");
    }
    let more = if count > SHOWN { format!("… {} more", count - SHOWN) } else { String::new() };
    let length: usize = parts.iter().map(|part| part.len() + 2).sum();
    if length + indent <= LINE && more.is_empty() && !parts.iter().any(|part| part.contains('\n')) {
        let space = if open == "{" { " " } else { "" };
        return format!("{open}{space}{}{space}{close}", parts.join(", "));
    }
    let line = |part: &String| format!("{:width$}{part}", "", width = indent + 2);
    let mut lines: Vec<_> = parts.iter().map(|part| line(part) + ",").collect();
    if !more.is_empty() {
        lines.push(line(&more));
    }
    format!("{open}\n{}\n{:indent$}{close}", lines.join("\n"), "")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn shows_values_as_deep_as_asked() {
        let value = json!({ "a": { "b": { "c": [1, 2] } }, "d-e": "x\"y", "f": [], "g": null });
        assert_eq!(show(&value, 0, str::to_owned), r#"{ a: {… 1 key}, "d-e": "x\"y", f: [], g: null }"#);
        assert_eq!(show(&value, 1, str::to_owned), r#"{ a: { b: {… 1 key} }, "d-e": "x\"y", f: [], g: null }"#);
        assert_eq!(show(&value["a"], DEEPEST, str::to_owned), "{ b: { c: [1, 2] } }");
        assert_eq!(show(&json!("two\nlines"), 1, str::to_owned), "two\nlines");
        assert_eq!(show(&json!(4.5), 0, str::to_owned), "4.5");
    }

    #[test]
    fn long_values_get_a_line_per_entry() {
        let value = json!({ "names": ["a".repeat(50), "b".repeat(50)] });
        let expected = format!("{{\n  names: [\n    \"{}\",\n    \"{}\",\n  ],\n}}", "a".repeat(50), "b".repeat(50));
        assert_eq!(show(&value, 1, str::to_owned), expected);
        assert!(show(&json!(vec![0; 105]), 1, str::to_owned).ends_with("  … 5 more\n]"));
    }

    #[test]
    fn paths_lead_into_values() {
        let value = json!({ "users": [{ "": 1 }] });
        let path = [Step::Key("users".into()), Step::Index(0), Step::Key(String::new())];
        assert_eq!(follow(&value, &path), Some(&json!(1)));
        assert_eq!(follow(&value, &[Step::Index(0)]), None);
        assert_eq!(entries(&value)[0].0, path[0]);
        assert!(entries(&json!("text")).is_empty());
        let plain = |text: &str| text.to_owned();
        assert_eq!(breadcrumb(&path, 70, plain), "result › users › 0 › (empty)");
        assert_eq!(breadcrumb(&path, 10, plain), "… (empty)".replace("… ", "…› "));
    }

    #[test]
    fn entries_are_hidden_before_they_are_cut() {
        let secret = "supersecretvalue";
        let hide = |text: &str| text.replace(secret, "[redacted]");
        let long = "x".repeat(95) + secret;
        let option = option(3, &Step::Key(long.clone()), &json!(long), hide);
        assert_eq!(option.value, "k3");
        assert!(!option.label.contains("super") && !option.description.unwrap().contains("super"));
        let text = "x".repeat(TEXT - 5) + secret;
        assert!(!show(&json!([text]), 1, hide).contains("super"));
    }
}

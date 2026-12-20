//! Reads Discord's documented examples and writes them again.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure here is a failed test")]

use std::collections::BTreeMap;

use kido_core::model::component::AnyComponent;
use kido_core::model::presence::Activity;
use kido_core::model::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Every value in `expected` that is missing or different in `actual`.
fn lost(path: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => {
            for (key, value) in expected {
                let path = format!("{path}.{key}");
                match actual.get(key) {
                    Some(actual) => lost(&path, value, actual, out),
                    // Absent, null and empty mean the same in what Discord sends.
                    None if value.is_null() || *value == Value::Array(vec![]) => {}
                    None => out.push(format!("{path} is missing")),
                }
            }
        }
        (Value::Array(expected), Value::Array(actual)) if expected.len() == actual.len() => {
            for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
                lost(&format!("{path}[{index}]"), expected, actual, out);
            }
        }
        (Value::Null, actual) if *actual == Value::Array(vec![]) => {}
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => {}
        _ if expected == actual || same_text(expected, actual) => {}
        _ => out.push(format!("{path} was {expected}, now {actual}")),
    }
}

/// IDs may be sent as numbers, and one point in time can be written in several ways.
fn same_text(expected: &Value, actual: &Value) -> bool {
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let (expected, actual) = (text(expected), text(actual));
    let time = |text: &str| text.parse::<Timestamp>().ok();
    expected == actual || (time(&expected).is_some() && time(&expected) == time(&actual))
}

fn check<T: Serialize + DeserializeOwned>(name: &str, examples: &[Value], problems: &mut Vec<String>) {
    for (index, example) in examples.iter().enumerate() {
        let path = format!("{name}[{index}]");
        match serde_json::from_value::<T>(example.clone()) {
            Ok(parsed) => {
                let written = serde_json::to_value(&parsed).unwrap();
                lost(&path, example, &written, problems);
                let again: T = serde_json::from_value(written.clone()).unwrap();
                assert_eq!(serde_json::to_value(again).unwrap(), written, "{path} changes when read twice");
            }
            Err(error) => problems.push(format!("{path}: {error}")),
        }
    }
}

/// Only checks that the examples can be read, for types that bots never send.
fn read<T: DeserializeOwned + std::fmt::Debug>(name: &str, examples: &[Value], problems: &mut Vec<String>) {
    for (index, example) in examples.iter().enumerate() {
        if let Err(error) = serde_json::from_value::<T>(example.clone()) {
            problems.push(format!("{name}[{index}]: {error}"));
        }
    }
}

#[test]
fn documented_examples_survive_reading_and_writing() {
    let fixtures: BTreeMap<String, Vec<Value>> =
        serde_json::from_str(include_str!("fixtures/documented.json")).unwrap();
    let mut problems = Vec::new();
    macro_rules! check {
        ($($how:ident: $($ty:ident)*;)*) => {
            for (name, examples) in &fixtures {
                match name.as_str() {
                    $($(stringify!($ty) => $how::<$ty>(name, examples, &mut problems),)*)*
                    _ => panic!("no type for {name}"),
                }
            }
        };
    }
    check! {
        check: Activity ActivityInstance AnyComponent Application ApplicationCommand AutoModerationRule Ban Channel Emoji
            Entitlement Guild GuildPreview Template GuildIncidents Invite Member Message Onboarding Role Sku
            SoundboardSound StageInstance Sticker StickerPack Subscription User UserGuild VoiceState Webhook WelcomeScreen
            Widget WidgetSettings;
        read: ComponentData Interaction ModalData;
    }
    // Not part of the documented structures, or a value that is the default.
    let expected = ["required", "gift_code_flags", "subscription_id", "access_type", "premium", "show_age_gate"];
    problems.retain(|problem| !expected.iter().any(|field| problem.ends_with(&format!(".{field} is missing"))));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

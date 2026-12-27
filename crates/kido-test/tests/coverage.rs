//! Compares the code with Discord's API spec and `api-coverage.toml`.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a failure here is a failed test")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kido_core::command::OptionValue;
use kido_core::model::component::AnyComponent;
use kido_core::model::event::EventKind;
use kido_core::model::*;
use serde_json::{Value, json};
use toml::Table;

type Set = BTreeSet<String>;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap()
}

fn spec() -> Value {
    serde_json::from_str(&read("spec/openapi.json")).unwrap()
}

fn coverage() -> Table {
    read("api-coverage.toml").parse().unwrap()
}

/// A list from every planned version together.
fn planned(name: &str) -> Set {
    let coverage = coverage();
    let versions = coverage.get("planned").and_then(toml::Value::as_table);
    versions.into_iter().flat_map(Table::values).filter_map(|version| version.get(name)).flat_map(strings).collect()
}

fn documented(name: &str) -> Set {
    strings(&coverage()["documented"][name]).into_iter().collect()
}

fn strings(list: &toml::Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|text| text.as_str().unwrap().to_owned()).collect()
}

/// `GET /channels/{id}` without the name of the parameter.
fn plain(method: &str, path: &str) -> String {
    let parts = path.split('/').map(|part| if part.starts_with('{') { "{}" } else { part });
    format!("{method} {}", parts.collect::<Vec<_>>().join("/"))
}

fn plain_lines(lines: Set) -> Set {
    lines.iter().map(|line| line.split_once(' ').unwrap()).map(|(method, path)| plain(method, path)).collect()
}

/// Requests in the source of the REST client, from `Method::GET, "/path"`.
fn implemented_operations() -> Set {
    let mut found = Set::new();
    for file in std::fs::read_dir(root().join("crates/kido-core/src/http/api")).unwrap() {
        let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
        for call in source.split("Method::").skip(1) {
            let (method, rest) = call.split_once(',').unwrap_or_default();
            if let Some((path, _)) = rest.trim_start().strip_prefix('"').and_then(|rest| rest.split_once('"')) {
                found.insert(plain(method, path));
            }
        }
    }
    found
}

#[test]
fn every_operation_is_there_or_planned() {
    let mut known = plain_lines(documented("operations"));
    for (path, methods) in spec()["paths"].as_object().unwrap() {
        for method in ["get", "post", "put", "patch", "delete"] {
            if methods.get(method).is_some() {
                known.insert(plain(&method.to_uppercase(), path));
            }
        }
    }
    let planned = plain_lines(planned("operations"));
    let implemented = implemented_operations();
    let covered: Set = &implemented | &planned;
    assert_eq!(&implemented & &planned, Set::new(), "implemented, but still listed as planned");
    assert_eq!(&known - &covered, Set::new(), "neither implemented nor planned");
    assert_eq!(&covered - &known, Set::new(), "unknown to Discord");
}

/// Checks that each value of an enum in the spec is either supported or planned.
fn check(schema: &str, planned: &Set, supported: impl Fn(u32) -> bool) {
    let entries = spec()["components"]["schemas"][schema]["oneOf"].as_array().unwrap().clone();
    assert!(!entries.is_empty(), "{schema}");
    for entry in entries {
        let (name, value) = (entry["title"].as_str().unwrap(), entry["const"].as_u64().unwrap());
        assert_ne!(
            supported(value as u32),
            planned.contains(name),
            "{schema}: {name} is not either supported or planned"
        );
    }
}

#[test]
fn every_component_channel_and_option_type_is_there() {
    let none = Set::new();
    check("MessageComponentTypes", &none, |kind| {
        let component: AnyComponent = serde_json::from_value(json!({ "type": kind })).unwrap();
        !matches!(component, AnyComponent::Unknown(_))
    });
    check("ChannelTypes", &none, |kind| !matches!(ChannelType::from(kind), ChannelType::Unknown(_)));

    fn kind<T: OptionValue>() -> u32 {
        T::KIND.into()
    }
    let mut options = vec![kind::<String>(), kind::<i64>(), kind::<bool>(), kind::<User>(), kind::<Channel>()];
    options.extend([kind::<Role>(), kind::<kido_core::command::Mentionable>(), kind::<f64>(), kind::<Attachment>()]);
    options.extend([CommandOptionType::SubCommand, CommandOptionType::SubCommandGroup].map(u32::from));
    check("ApplicationCommandOptionType", &none, |kind| options.contains(&kind));
}

#[test]
fn every_interaction_and_response_type_is_there_or_planned() {
    check("InteractionTypes", &planned("interaction_types"), |kind| {
        let data =
            json!({ "id": "1", "name": "a", "type": 1, "custom_id": "a", "component_type": 2, "components": [] });
        let interaction = json!({ "id": "1", "application_id": "1", "type": kind, "token": "a", "data": data });
        let interaction: Interaction = serde_json::from_value(interaction).unwrap();
        !matches!(interaction.data, InteractionData::Unknown(_))
    });

    let responses = [
        InteractionResponse::Message(Box::default()),
        InteractionResponse::DeferMessage { ephemeral: false },
        InteractionResponse::DeferUpdate,
        InteractionResponse::Update(Box::default()),
        InteractionResponse::Autocomplete(Vec::new()),
        InteractionResponse::Modal(ModalForm::default()),
        InteractionResponse::LaunchActivity,
        InteractionResponse::PurchaseEligibility(PurchaseEligibility::allow()),
    ];
    // The endpoint answers pings on its own.
    const PONG: u32 = 1;
    let responses = responses.map(|response| serde_json::to_value(response).unwrap()["type"].as_u64().unwrap() as u32);
    check("InteractionCallbackTypes", &planned("interaction_responses"), |kind| {
        kind == PONG || responses.contains(&kind)
    });
}

#[test]
fn every_event_has_a_type() {
    let names = |kinds: &[EventKind]| kinds.iter().map(|kind| kind.name().to_owned()).collect::<Set>();
    // These three are opcodes of their own and handled inside the gateway.
    let opcodes = Set::from(["HELLO", "RECONNECT", "INVALID_SESSION"].map(str::to_owned));
    let unavailable: Set = strings(&coverage()["unavailable"]["webhook_events"]).into_iter().collect();
    assert_eq!(&names(EventKind::WEBHOOK) | &unavailable, documented("webhook_events"));
    let events = &names(EventKind::ALL) | &opcodes;
    assert_eq!(&events | &unavailable, &documented("gateway_events") | &documented("webhook_events"));
}

//! Turns what a user types into what Discord sends.

use serde_json::{Map, Value, json};

use super::state::{State, number};

/// What the user typed, as the data of an interaction. Panics where Discord would not let them send it.
pub(super) fn slash(state: &mut State, line: &str, complete: bool) -> Value {
    let typed = line.strip_prefix('/').unwrap_or_else(|| panic!("a command starts with `/`: {line}"));
    let (name, mut rest) = first_word(typed);
    let command = find(state, name, 1).unwrap_or_else(|| {
        let known: Vec<_> =
            state.commands.iter().map(|command| format!("/{}", command["name"].as_str().unwrap_or("?"))).collect();
        panic!("the bot has no command /{name}, only {}", known.join(", "))
    });
    let mut options = list(&command["options"]);
    let mut path = Vec::new();
    while options.iter().any(|option| matches!(option["type"].as_u64(), Some(1 | 2))) {
        let (word, after) = first_word(rest);
        let chosen = options.iter().find(|option| option["name"] == word).cloned();
        let names: Vec<_> = options.iter().filter_map(|option| option["name"].as_str()).collect();
        let chosen = chosen.unwrap_or_else(|| panic!("`{line}` needs a subcommand: {}", names.join(", ")));
        options = list(&chosen["options"]);
        path.push(json!({ "name": chosen["name"], "type": chosen["type"] }));
        rest = after;
    }
    let mut resolved = Map::new();
    let mut filled = fill(state, line, &options, rest, complete, &mut resolved);
    while let Some(mut part) = path.pop() {
        part["options"] = filled.into();
        filled = vec![part];
    }
    json!({ "id": command["id"], "name": name, "type": 1, "options": filled, "resolved": resolved, "guild_id": command["guild_id"] })
}

pub(super) fn find(state: &State, name: &str, kind: u64) -> Option<Value> {
    let fits = |command: &&Value| command["name"] == name && command["type"].as_u64().unwrap_or(1) == kind;
    state.commands.iter().find(fits).cloned()
}

fn list(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_once(' ').unwrap_or((text, ""))
}

/// Reads `name:value` pairs. A value goes on until the next option.
fn fill(
    state: &mut State,
    line: &str,
    options: &[Value],
    text: &str,
    complete: bool,
    resolved: &mut Map<String, Value>,
) -> Vec<Value> {
    let name_of = |option: &Value| option["name"].as_str().unwrap_or_default().to_owned();
    let mut starts: Vec<(usize, usize, &Value)> = Vec::new();
    for option in options {
        let key = format!("{}:", name_of(option));
        let at = text.match_indices(&key).map(|(at, _)| at).find(|at| *at == 0 || text[..*at].ends_with(' '));
        if let Some(at) = at {
            starts.push((at, at + key.len(), option));
        }
    }
    starts.sort_by_key(|(at, ..)| *at);
    let before = starts.first().map_or(text, |(at, ..)| &text[..*at]);
    let names: Vec<_> = options.iter().map(name_of).collect();
    assert!(
        before.trim().is_empty(),
        "`{line}`: `{}` is not an option. Options are {names:?}, written as `name:value`",
        before.trim()
    );

    let mut filled = Vec::new();
    for (index, (_, from, option)) in starts.iter().enumerate() {
        let to = starts.get(index + 1).map_or(text.len(), |(at, ..)| *at);
        let typed = text[*from..to].trim();
        let focused = complete && index + 1 == starts.len();
        let value = if focused { typed.into() } else { value(state, option, typed, resolved) };
        let mut entry = json!({ "name": option["name"], "type": option["type"], "value": value });
        if focused {
            entry["focused"] = true.into();
        }
        filled.push(entry);
    }
    if !complete {
        for option in options.iter().filter(|option| option["required"] == true) {
            assert!(
                filled.iter().any(|entry| entry["name"] == option["name"]),
                "`{line}` needs the option `{}`",
                name_of(option)
            );
        }
    }
    filled
}

fn value(state: &mut State, option: &Value, typed: &str, resolved: &mut Map<String, Value>) -> Value {
    let name = option["name"].as_str().unwrap_or_default();
    let choices = list(&option["choices"]);
    if !choices.is_empty() {
        let value_fits =
            |value: &Value| value == typed || value.as_f64().is_some_and(|value| typed.parse() == Ok(value));
        let chosen = choices.iter().find(|choice| choice["name"] == typed || value_fits(&choice["value"]));
        let names: Vec<_> = choices.iter().filter_map(|choice| choice["name"].as_str()).collect();
        return chosen.unwrap_or_else(|| panic!("`{name}` is one of {names:?}, not `{typed}`"))["value"].clone();
    }
    let in_range = |size: f64, min: &str, max: &str| {
        let fits =
            option[min].as_f64().is_none_or(|min| size >= min) && option[max].as_f64().is_none_or(|max| size <= max);
        assert!(
            fits,
            "Discord does not accept `{typed}` for `{name}`, which goes from {} to {}",
            option[min], option[max]
        );
    };
    match option["type"].as_u64() {
        Some(3) => {
            in_range(typed.chars().count() as f64, "min_length", "max_length");
            typed.into()
        }
        Some(4) => {
            let value: i64 = typed.parse().unwrap_or_else(|_| panic!("`{name}` is a whole number, not `{typed}`"));
            in_range(value as f64, "min_value", "max_value");
            value.into()
        }
        Some(5) => typed.parse::<bool>().unwrap_or_else(|_| panic!("`{name}` is true or false, not `{typed}`")).into(),
        Some(10) => {
            let value: f64 = typed.parse().unwrap_or_else(|_| panic!("`{name}` is a number, not `{typed}`"));
            in_range(value, "min_value", "max_value");
            value.into()
        }
        Some(kind @ (6..=9 | 11)) => pick(state, kind, name, typed, resolved).into(),
        _ => panic!("`{name}` has the unknown type {}", option["type"]),
    }
}

/// Looks somebody or something up by its name, and adds what Discord sends along.
pub(super) fn pick(
    state: &mut State,
    kind: u64,
    option: &str,
    typed: &str,
    resolved: &mut Map<String, Value>,
) -> String {
    let mut add = |place: &str, id: &str, value: Value| {
        resolved.entry(place).or_insert_with(|| json!({}))[id] = value;
    };
    let user = if matches!(kind, 6 | 9) { state.find_user(typed) } else { None };
    if let Some(id) = user {
        add("users", &id, state.users[&id].clone());
        if let Some(mut member) = state.members.get(&id).cloned() {
            let channel = state.find_channel("general").unwrap_or_default();
            member["permissions"] = state.permissions(&id, &channel).to_string().into();
            member.as_object_mut().unwrap().remove("user");
            add("members", &id, member);
        }
        return id;
    }
    let role = if matches!(kind, 8 | 9) { state.find_role(typed) } else { None };
    if let Some(id) = role {
        add("roles", &id, state.roles[&id].clone());
        return id;
    }
    if kind == 7
        && let Some(id) = state.find_channel(typed)
    {
        let mut channel = state.channels[&id].clone();
        channel["permissions"] = u64::MAX.to_string().into();
        add("channels", &id, channel);
        return id;
    }
    if kind == 11 {
        let id = state.next_id();
        let url = format!("https://cdn.test/{typed}");
        add("attachments", &id, json!({ "id": id, "filename": typed, "size": 1, "url": url, "proxy_url": url }));
        return id;
    }
    let what = match kind {
        6 => "user",
        7 => "channel",
        8 => "role",
        _ => "user or role",
    };
    panic!(
        "there is no {what} `{typed}` for `{option}`. Make one first, such as with `discord.{}(\"{typed}\")`",
        if kind == 6 { "user" } else { what }
    )
}

/// Whether Discord shows a command to somebody with these permissions.
pub(super) fn is_shown(command: &Value, permissions: u64, in_guild: bool) -> bool {
    let contexts = command["contexts"].as_array();
    let here = contexts
        .is_none_or(|contexts| contexts.iter().any(|context| context.as_u64() == Some(if in_guild { 0 } else { 1 })));
    let needed = &command["default_member_permissions"];
    here && (!in_guild || needed.is_null() || number(needed) & !permissions == 0)
}

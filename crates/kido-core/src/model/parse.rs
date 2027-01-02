use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Error, Value};

/// Reads JSON from Discord.
///
/// Now and then Discord sends `null` where its docs promise a value. Then the field gets its default
/// instead of the whole object being lost.
///
/// Everything goes through `from_str`, because each other way to read JSON would compile the code of all
/// models once more.
pub(crate) fn parse<T: DeserializeOwned>(json: &str) -> Result<T, Error> {
    serde_json::from_str(json).or_else(|error| {
        // The first error says more, because it has the position.
        without_nulls(json).and_then(|json| serde_json::from_str(&json)).map_err(|_| error)
    })
}

/// What something looks like in JSON.
///
/// Written as text first, because `serde_json::to_value` would compile the code of all models once more.
pub(crate) fn to_value(object: &(impl Serialize + ?Sized)) -> Result<Value, Error> {
    serde_json::from_str(&serde_json::to_string(object)?)
}

fn without_nulls(json: &str) -> Result<String, Error> {
    let mut value: Value = serde_json::from_str(json)?;
    drop_nulls(&mut value);
    serde_json::to_string(&value)
}

fn drop_nulls(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, value| !value.is_null());
            fields.values_mut().for_each(drop_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_nulls),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::*;
    use super::*;

    #[test]
    fn unexpected_nulls_become_defaults() {
        let guild: Guild = parse(r#"{ "id": "1", "name": null, "roles": [{ "id": "2", "name": null }] }"#).unwrap();
        assert_eq!((guild.id.get(), guild.name.as_str(), guild.roles.len()), (1, "", 1));
        let error = parse::<Message>(r#"{ "id": "1", "content": 5 }"#).unwrap_err();
        assert!(error.to_string().contains("invalid type: integer `5`"), "{error}");
    }

    /// Changes a random place in a JSON value the way Discord might.
    fn disturb(value: &mut Value, random: &mut fastrand::Rng) {
        match value {
            Value::Object(fields) if !fields.is_empty() => {
                let key = fields.keys().nth(random.usize(..fields.len())).unwrap().clone();
                // Without these two, nobody can tell what a component or interaction is.
                if key == "type" || key == "data" {
                    return;
                }
                // Some objects are maps with IDs as keys.
                let choices = if key.parse::<u64>().is_ok() { 2..5 } else { 0..5 };
                match random.u8(choices) {
                    0 => drop(fields.remove(&key)),
                    1 => drop(fields.insert(key, Value::Null)),
                    2 if key.parse::<u64>().is_err() => {
                        drop(fields.insert("brand_new".into(), serde_json::json!({ "a": [1, null] })))
                    }
                    _ => disturb(&mut fields[&key], random),
                }
            }
            Value::Array(items) if !items.is_empty() => {
                let index = random.usize(..items.len());
                disturb(&mut items[index], random);
            }
            _ => {}
        }
    }

    #[test]
    fn new_missing_and_null_fields_are_no_error() {
        let fixtures: BTreeMap<String, Vec<Value>> =
            serde_json::from_str(include_str!("../../tests/fixtures/documented.json")).unwrap();
        let mut random = fastrand::Rng::with_seed(11);
        for _ in 0..500 {
            for (name, examples) in &fixtures {
                let mut example = examples[random.usize(..examples.len())].clone();
                for _ in 0..3 {
                    disturb(&mut example, &mut random);
                }
                macro_rules! parse {
                    ($($ty:ident)*) => {
                        match name.as_str() {
                            $(stringify!($ty) => parse::<$ty>(&example.to_string()).map(drop),)*
                            _ => Ok(()),
                        }
                    };
                }
                let result = parse!(Channel Message Guild Member User Role Interaction ApplicationCommand AnyComponent Invite
                    Webhook Entitlement AutoModerationRule Application);
                assert!(result.is_ok(), "{name}: {} in {example}", result.unwrap_err());
            }
        }
    }
}

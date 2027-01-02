use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{ChannelType, CommandOptionType, Locale};

object! {
    /// An option of a command, or a subcommand.
    pub struct CommandOption {
        #[serde(rename = "type")]
        pub kind: CommandOptionType,
        pub name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name_localizations: Option<HashMap<Locale, String>>,
        pub description: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub description_localizations: Option<HashMap<Locale, String>>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub required: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub choices: Vec<CommandChoice>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub options: Vec<CommandOption>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub channel_types: Vec<ChannelType>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub min_value: Option<Number>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub max_value: Option<Number>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub min_length: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub max_length: Option<u32>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pub autocomplete: bool,
        /// What a list holds. Discord knows no lists, so for it, this is a text.
        #[serde(skip)]
        pub item: Option<Box<CommandOption>>,
    }
}

/// A limit of an integer or number option.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    /// Limit of an integer option.
    Integer(i64),
    /// Limit of a number option.
    Float(f64),
}

impl std::fmt::Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Integer(number) => number.fmt(f),
            Self::Float(number) => number.fmt(f),
        }
    }
}

impl From<i64> for Number {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<f64> for Number {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

/// Value of a choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChoiceValue {
    /// For integer options.
    Integer(i64),
    /// For number options.
    Float(f64),
    /// For string options.
    String(String),
}

impl Default for ChoiceValue {
    fn default() -> Self {
        Self::Integer(0)
    }
}

impl From<&str> for ChoiceValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for ChoiceValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<i64> for ChoiceValue {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<f64> for ChoiceValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

object! {
    /// A value offered for an option.
    pub struct CommandChoice {
        pub name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name_localizations: Option<HashMap<Locale, String>>,
        pub value: ChoiceValue,
    }
}

impl CommandChoice {
    /// A choice with a visible name and the value the bot receives.
    pub fn new(name: impl Into<String>, value: impl Into<ChoiceValue>) -> Self {
        Self { name: name.into(), name_localizations: None, value: value.into() }
    }
}

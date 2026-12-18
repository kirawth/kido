/// A Discord object. Missing fields take their default, unknown fields are ignored.
macro_rules! object {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(default)]
        #[non_exhaustive]
        #[allow(missing_docs, reason = "fields have the names and meaning Discord documents")]
        pub struct $name { $($body)* }
    };
}

/// An integer enum that keeps values it does not know.
macro_rules! int_enum {
    ($(#[$meta:meta])* pub enum $name:ident { $first:ident = $first_value:literal, $($variant:ident = $value:literal,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        #[allow(missing_docs, reason = "variants have the names Discord documents")]
        pub enum $name {
            #[default]
            $first,
            $($variant,)*
            /// A value added by Discord after this version of Kido.
            Unknown(u32),
        }

        impl From<u32> for $name {
            fn from(value: u32) -> Self {
                match value {
                    $first_value => Self::$first,
                    $($value => Self::$variant,)*
                    other => Self::Unknown(other),
                }
            }
        }

        impl From<$name> for u32 {
            fn from(value: $name) -> u32 {
                match value {
                    $name::$first => $first_value,
                    $($name::$variant => $value,)*
                    $name::Unknown(other) => other,
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_u32((*self).into())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $crate::model::int::deserialize(deserializer).map(|value: u32| value.into())
            }
        }
    };
}

/// A string enum that keeps values it does not know.
macro_rules! string_enum {
    ($(#[$meta:meta])* pub enum $name:ident { $first:ident = $first_value:literal, $($variant:ident = $value:literal,)* }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        #[allow(missing_docs, reason = "variants have the names Discord documents")]
        pub enum $name {
            #[default]
            $first,
            $($variant,)*
            /// A value added by Discord after this version of Kido.
            Unknown(Box<str>),
        }

        impl $name {
            /// The value as Discord writes it.
            pub fn as_str(&self) -> &str {
                match self {
                    Self::$first => $first_value,
                    $(Self::$variant => $value,)*
                    Self::Unknown(other) => other,
                }
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                match value {
                    $first_value => Self::$first,
                    $($value => Self::$variant,)*
                    other => Self::Unknown(other.into()),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                <std::borrow::Cow<'de, str>>::deserialize(deserializer).map(|value| value.as_ref().into())
            }
        }
    };
}

/// Bit flags that keep bits they do not know. `as string` flags travel as decimal strings.
macro_rules! flags {
    (@serialize string, $value:expr, $serializer:expr) => { $serializer.collect_str(&$value) };
    (@serialize number, $value:expr, $serializer:expr) => { $serializer.serialize_u64($value) };
    ($(#[$meta:meta])* pub struct $name:ident as $format:ident { $($(#[$($doc:tt)*])* $flag:ident = $bit:expr;)* }) => {
        bitflags::bitflags! {
            $(#[$meta])*
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
            pub struct $name: u64 {
                $(#[doc = concat!("`", stringify!($flag), "`")] $(#[$($doc)*])* const $flag = 1 << $bit;)*
                const _ = !0;
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                flags!(@serialize $format, self.bits(), serializer)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $crate::model::int::deserialize(deserializer).map(Self::from_bits_retain)
            }
        }
    };
}

/// A request body or query with a builder.
///
/// Optional fields are left out when unset. Nullable fields can also be cleared.
macro_rules! body {
    (@name $field:ident) => { stringify!($field) };
    ($(#[$meta:meta])* pub struct $name:ident {
        required { $($req:ident $(= $req_name:literal)?: $req_ty:ty,)* }
        optional { $($opt:ident $(= $opt_name:literal)?: $opt_ty:ty,)* }
        nullable { $($null:ident $(= $null_name:literal)?: $null_ty:ty,)* }
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
        #[non_exhaustive]
        #[allow(missing_docs, reason = "fields have the names and meaning Discord documents")]
        pub struct $name {
            $($(#[serde(rename = $req_name)])? pub $req: $req_ty,)*
            $(#[serde($(rename = $opt_name,)? skip_serializing_if = "Option::is_none")] pub $opt: Option<$opt_ty>,)*
            $(#[serde($(rename = $null_name,)? skip_serializing_if = "Patch::is_keep")] pub $null: Patch<$null_ty>,)*
        }

        #[allow(clippy::too_many_arguments, reason = "one argument per field Discord requires")]
        #[allow(clippy::new_without_default, reason = "Default is derived")]
        impl $name {
            #[doc = concat!("A `", stringify!($name), "` with the required fields set.")]
            pub fn new($($req: impl Param<$req_ty>),*) -> Self {
                Self { $($req: $req.param(),)* ..Self::default() }
            }

            $(
                #[doc = concat!("Sets `", stringify!($opt), "`.")]
                #[must_use]
                pub fn $opt(mut self, value: impl Param<$opt_ty>) -> Self {
                    self.$opt = Some(value.param());
                    self
                }
            )*

            $(
                #[doc = concat!("Sets `", stringify!($null), "`. Assign [`Patch::Null`] to the field to clear it.")]
                #[must_use]
                pub fn $null(mut self, value: impl Param<Patch<$null_ty>>) -> Self {
                    self.$null = value.param();
                    self
                }
            )*
        }
    };
}

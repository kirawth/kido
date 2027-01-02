//! Entries as bytes: what JSON can say, in a third to half of the space.
//!
//! An entry starts with the version. Entries in JSON, from before, start with something else and can still be
//! read. Every value starts with a byte that says what it is, and what Discord writes as text but is not text, such
//! as IDs and times, is a number here. It comes out as the same text.
//!
//! The keys of objects are numbers from [`NAMES`], or 1 and the name if it is not there.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

use kido_core::model::Timestamp;
use serde::de::value::BorrowedStrDeserializer;
use serde::de::{self, DeserializeOwned, DeserializeSeed, IntoDeserializer, Visitor};
use serde::ser::{self, Serialize};

use crate::names::NAMES;

/// Not the start of any JSON.
const VERSION: u8 = 1;

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const NUMBER: u8 = 3;
/// A number below zero, as -1 minus it.
const NEGATIVE: u8 = 4;
const FLOAT: u8 = 5;
const TEXT: u8 = 6;
/// A text that is a whole number, such as an ID.
const DIGITS: u8 = 7;
/// The hash of an image, and one of an animated image.
const HASH: u8 = 8;
const ANIMATED: u8 = 9;
/// A text that is a time, as milliseconds.
const TIME: u8 = 10;
const LIST: u8 = 11;
const OBJECT: u8 = 12;
const END: u8 = 13;
/// Numbers and the lengths of texts up to 63 fit in the first byte.
const SMALL_NUMBER: u8 = 0x40;
const SHORT_TEXT: u8 = 0x80;
const SMALL: u64 = 0x40;

/// Where the next key should be.
const NO_MORE: u64 = 0;
const SPELLED: u64 = 1;
const FIRST_NAME: u64 = 2;

pub(crate) fn write<T: Serialize>(value: &T) -> Result<Vec<u8>, Error> {
    let mut writer = Writer(vec![VERSION]);
    value.serialize(&mut writer)?;
    Ok(writer.0)
}

/// Reads an entry, or one in JSON.
pub(crate) fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    match bytes.split_first() {
        Some((&VERSION, rest)) => T::deserialize(&mut Reader(rest)),
        _ => serde_json::from_slice(bytes).map_err(|error| Error(error.to_string())),
    }
}

#[derive(Debug)]
pub(crate) struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(text: T) -> Self {
        Self(text.to_string())
    }
}

impl de::Error for Error {
    fn custom<T: fmt::Display>(text: T) -> Self {
        Self(text.to_string())
    }
}

fn broken() -> Error {
    Error("the entry is cut off or broken".to_owned())
}

/// The time if it is written the way it comes out again.
fn time(text: &str) -> Option<Timestamp> {
    // Nearly every text is ruled out by this.
    if text.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    text.parse().ok().filter(|time: &Timestamp| time.to_string() == text)
}

/// 32 digits as they are in a hash, all small.
fn hash(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || text.bytes().any(|digit| !matches!(digit, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    Some(u128::from_str_radix(text, 16).ok()?.to_be_bytes())
}

/// An ID. Zeros at the front would be lost.
fn digits(text: &str) -> Option<u64> {
    let plain = text.len() <= 20 && text.bytes().all(|digit| digit.is_ascii_digit());
    text.parse().ok().filter(|_| plain && (text == "0" || !text.starts_with('0')))
}

/// Much faster than the default for short names, and nobody can choose those to make it slow.
#[derive(Default)]
struct NameHasher(u64);

impl Hasher for NameHasher {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }

    fn write(&mut self, name: &[u8]) {
        for part in name.chunks(8) {
            let part = part.iter().fold(0, |part, &byte| part << 8 | u64::from(byte));
            self.0 = (self.0.rotate_left(5) ^ part).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
}

fn number_of(name: &str) -> Option<u64> {
    static NUMBERS: OnceLock<HashMap<&str, u64, BuildHasherDefault<NameHasher>>> = OnceLock::new();
    NUMBERS.get_or_init(|| NAMES.iter().copied().zip(FIRST_NAME..).collect()).get(name).copied()
}

struct Writer(Vec<u8>);

impl Writer {
    /// Seven bits per byte, the lowest first.
    fn varint(&mut self, mut number: u64) {
        while number >= 0x80 {
            self.0.push(number as u8 | 0x80);
            number >>= 7;
        }
        self.0.push(number as u8);
    }

    fn tagged(&mut self, tag: u8, number: u64) {
        self.0.push(tag);
        self.varint(number);
    }

    fn key(&mut self, name: &str) {
        match number_of(name) {
            Some(number) => self.varint(number),
            None => {
                self.varint(SPELLED);
                self.varint(name.len() as u64);
                self.0.extend_from_slice(name.as_bytes());
            }
        }
    }
}

macro_rules! write_numbers {
    ($($method:ident: $type:ty),*) => {$(
        fn $method(self, value: $type) -> Result<(), Error> {
            self.serialize_i64(value.into())
        }
    )*};
}

impl<'w> ser::Serializer for &'w mut Writer {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Parts<'w>;
    type SerializeTuple = Parts<'w>;
    type SerializeTupleStruct = Parts<'w>;
    type SerializeTupleVariant = Parts<'w>;
    type SerializeMap = Parts<'w>;
    type SerializeStruct = Parts<'w>;
    type SerializeStructVariant = Parts<'w>;

    fn is_human_readable(&self) -> bool {
        false
    }

    write_numbers!(serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_u8: u8, serialize_u16: u16, serialize_u32: u32);

    fn serialize_bool(self, value: bool) -> Result<(), Error> {
        self.0.push(if value { TRUE } else { FALSE });
        Ok(())
    }

    fn serialize_i64(self, value: i64) -> Result<(), Error> {
        match u64::try_from(value) {
            Ok(value) => return self.serialize_u64(value),
            Err(_) => self.tagged(NEGATIVE, !value as u64),
        }
        Ok(())
    }

    fn serialize_u64(self, value: u64) -> Result<(), Error> {
        if value < SMALL {
            self.0.push(SMALL_NUMBER | value as u8)
        } else {
            self.tagged(NUMBER, value)
        }
        Ok(())
    }

    fn serialize_f32(self, value: f32) -> Result<(), Error> {
        self.serialize_f64(value.into())
    }

    fn serialize_f64(self, value: f64) -> Result<(), Error> {
        self.0.push(FLOAT);
        self.0.extend_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn serialize_char(self, value: char) -> Result<(), Error> {
        self.serialize_str(value.encode_utf8(&mut [0; 4]))
    }

    fn serialize_str(self, text: &str) -> Result<(), Error> {
        if let Some(id) = digits(text) {
            self.tagged(DIGITS, id);
        } else if let Some(time) = time(text).and_then(|time| u64::try_from(time.as_millis()).ok()) {
            self.tagged(TIME, time);
        } else if let Some(digits) = hash(text) {
            self.0.push(HASH);
            self.0.extend_from_slice(&digits);
        } else if let Some(digits) = text.strip_prefix("a_").and_then(hash) {
            self.0.push(ANIMATED);
            self.0.extend_from_slice(&digits);
        } else {
            let length = text.len() as u64;
            if length < SMALL {
                self.0.push(SHORT_TEXT | length as u8)
            } else {
                self.tagged(TEXT, length)
            }
            self.0.extend_from_slice(text.as_bytes());
        }
        Ok(())
    }

    fn serialize_bytes(self, bytes: &[u8]) -> Result<(), Error> {
        self.collect_seq(bytes)
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.0.push(NULL);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        self.serialize_none()
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        self.serialize_none()
    }

    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> Result<(), Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.0.push(OBJECT);
        self.key(variant);
        value.serialize(&mut *self)?;
        self.varint(NO_MORE);
        Ok(())
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Parts<'w>, Error> {
        self.0.push(LIST);
        Ok(Parts { writer: self, end: &[END] })
    }

    fn serialize_tuple(self, _: usize) -> Result<Parts<'w>, Error> {
        self.serialize_seq(None)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Parts<'w>, Error> {
        self.serialize_seq(None)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Parts<'w>, Error> {
        self.0.push(OBJECT);
        self.key(variant);
        self.0.push(LIST);
        Ok(Parts { writer: self, end: &[END, NO_MORE as u8] })
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Parts<'w>, Error> {
        self.0.push(OBJECT);
        Ok(Parts { writer: self, end: &[NO_MORE as u8] })
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Parts<'w>, Error> {
        self.serialize_map(None)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Parts<'w>, Error> {
        self.0.push(OBJECT);
        self.key(variant);
        self.0.push(OBJECT);
        Ok(Parts { writer: self, end: &[NO_MORE as u8, NO_MORE as u8] })
    }
}

/// A list or an object while it is written.
struct Parts<'w> {
    writer: &'w mut Writer,
    end: &'static [u8],
}

impl Parts<'_> {
    fn finish(self) -> Result<(), Error> {
        self.writer.0.extend_from_slice(self.end);
        Ok(())
    }
}

macro_rules! write_items {
    ($($trait:ident::$method:ident),*) => {$(
        impl ser::$trait for Parts<'_> {
            type Ok = ();
            type Error = Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
                value.serialize(&mut *self.writer)
            }

            fn end(self) -> Result<(), Error> {
                self.finish()
            }
        }
    )*};
}

write_items!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field
);

macro_rules! write_fields {
    ($($trait:ident),*) => {$(
        impl ser::$trait for Parts<'_> {
            type Ok = ();
            type Error = Error;

            fn serialize_field<T: Serialize + ?Sized>(&mut self, name: &'static str, value: &T) -> Result<(), Error> {
                self.writer.key(name);
                value.serialize(&mut *self.writer)
            }

            fn end(self) -> Result<(), Error> {
                self.finish()
            }
        }
    )*};
}

write_fields!(SerializeStruct, SerializeStructVariant);

impl ser::SerializeMap for Parts<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        // Keys are always text, as in JSON.
        match serde_json::to_value(key).map_err(ser::Error::custom)? {
            serde_json::Value::String(key) => self.writer.key(&key),
            key @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_)) => self.writer.key(&key.to_string()),
            _ => return Err(ser::Error::custom("the key of a map has to be text or a number")),
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut *self.writer)
    }

    fn end(self) -> Result<(), Error> {
        self.finish()
    }
}

/// What is left to read.
struct Reader<'de>(&'de [u8]);

impl<'de> Reader<'de> {
    fn byte(&mut self) -> Result<u8, Error> {
        let (&first, rest) = self.0.split_first().ok_or_else(broken)?;
        self.0 = rest;
        Ok(first)
    }

    fn bytes(&mut self, length: u64) -> Result<&'de [u8], Error> {
        let length = usize::try_from(length).map_err(|_| broken())?;
        let (bytes, rest) = self.0.split_at_checked(length).ok_or_else(broken)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.bytes(N as u64)?.try_into().map_err(|_| broken())
    }

    fn varint(&mut self) -> Result<u64, Error> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Ok(number);
            }
        }
        Err(broken())
    }

    fn text(&mut self, length: u64) -> Result<&'de str, Error> {
        std::str::from_utf8(self.bytes(length)?).map_err(|_| broken())
    }

    /// The name of the next entry of an object, or `None` at its end.
    fn key(&mut self) -> Result<Option<&'de str>, Error> {
        match self.varint()? {
            NO_MORE => Ok(None),
            SPELLED => {
                let length = self.varint()?;
                self.text(length).map(Some)
            }
            number => {
                let index = usize::try_from(number - FIRST_NAME).map_err(|_| broken())?;
                NAMES.get(index).copied().map(Some).ok_or_else(broken)
            }
        }
    }
}

impl<'de> de::Deserializer<'de> for &mut Reader<'de> {
    type Error = Error;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.byte()? {
            NULL => visitor.visit_unit(),
            FALSE => visitor.visit_bool(false),
            TRUE => visitor.visit_bool(true),
            NUMBER => visitor.visit_u64(self.varint()?),
            NEGATIVE => visitor.visit_i64(!(self.varint()? as i64)),
            FLOAT => visitor.visit_f64(f64::from_le_bytes(self.array()?)),
            TEXT => {
                let length = self.varint()?;
                visitor.visit_borrowed_str(self.text(length)?)
            }
            DIGITS => visitor.visit_string(self.varint()?.to_string()),
            HASH => visitor.visit_string(format!("{:032x}", u128::from_be_bytes(self.array()?))),
            ANIMATED => visitor.visit_string(format!("a_{:032x}", u128::from_be_bytes(self.array()?))),
            TIME => {
                let time = i64::try_from(self.varint()?).map_err(|_| broken())?;
                visitor.visit_string(Timestamp::from_millis(time).to_string())
            }
            LIST => {
                let mut items = Items { reader: self, over: false };
                let list = visitor.visit_seq(&mut items)?;
                // A pair does not look for a third one.
                if items.over || items.reader.byte()? == END { Ok(list) } else { Err(broken()) }
            }
            OBJECT => {
                let mut items = Items { reader: self, over: false };
                let object = visitor.visit_map(&mut items)?;
                if items.over || items.reader.key()?.is_none() { Ok(object) } else { Err(broken()) }
            }
            small if small & 0xC0 == SMALL_NUMBER => visitor.visit_u64(u64::from(small & 0x3F)),
            short if short & 0xC0 == SHORT_TEXT => visitor.visit_borrowed_str(self.text(u64::from(short & 0x3F))?),
            _ => Err(broken()),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.0.first() == Some(&NULL) {
            self.byte()?;
            return visitor.visit_none();
        }
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        if self.0.first() != Some(&OBJECT) {
            let variant = <String as serde::Deserialize>::deserialize(self)?;
            return visitor.visit_enum(variant.into_deserializer());
        }
        self.byte()?;
        let value = visitor.visit_enum(Variant(self))?;
        if self.varint()? == NO_MORE { Ok(value) } else { Err(broken()) }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

/// The rest of a list or an object.
struct Items<'r, 'de> {
    reader: &'r mut Reader<'de>,
    over: bool,
}

impl<'de> de::SeqAccess<'de> for &mut Items<'_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        if !self.over && self.reader.0.first() == Some(&END) {
            self.reader.byte()?;
            self.over = true;
        }
        if self.over { Ok(None) } else { seed.deserialize(&mut *self.reader).map(Some) }
    }
}

impl<'de> de::MapAccess<'de> for &mut Items<'_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        let key = if self.over { None } else { self.reader.key()? };
        self.over = key.is_none();
        key.map(|key| seed.deserialize(Key(key))).transpose()
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(&mut *self.reader)
    }
}

/// The key of a map, which may be a number for who reads it.
struct Key<'de>(&'de str);

macro_rules! read_numbers {
    ($($method:ident: $visit:ident),*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(self.0.parse().map_err(|_| broken())?)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Key<'de> {
    type Error = Error;

    read_numbers!(
        deserialize_bool: visit_bool, deserialize_i8: visit_i8, deserialize_i16: visit_i16, deserialize_i32: visit_i32,
        deserialize_i64: visit_i64, deserialize_u8: visit_u8, deserialize_u16: visit_u16, deserialize_u32: visit_u32,
        deserialize_u64: visit_u64
    );

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_borrowed_str(self.0)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        BorrowedStrDeserializer::new(self.0).deserialize_enum(name, variants, visitor)
    }

    serde::forward_to_deserialize_any! {
        i128 u128 f32 f64 char str string bytes byte_buf option unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

/// An object whose only key is the name of the variant.
struct Variant<'r, 'de>(&'r mut Reader<'de>);

impl<'de> de::EnumAccess<'de> for Variant<'_, 'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let name = self.0.key()?.ok_or_else(broken)?;
        Ok((seed.deserialize(Key(name))?, self))
    }
}

impl<'de> de::VariantAccess<'de> for Variant<'_, 'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        serde::Deserialize::deserialize(self.0)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.0)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_any(self.0, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(self, _: &'static [&'static str], visitor: V) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_any(self.0, visitor)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use kido_core::model::{Channel, Guild, Member, Message, UserId};
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Shape {
        Point,
        Circle(f64),
        Line(i64, i64),
        Box { width: u64, height: Option<u64> },
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Own {
        shapes: Vec<Shape>,
        numbers: BTreeMap<u32, (char, f32)>,
        users: BTreeMap<UserId, ()>,
        texts: Vec<String>,
        extremes: [i128; 0],
        low: i64,
        high: u64,
        rest: Value,
    }

    fn own() -> Own {
        let hash = "0123456789abcdef0123456789abcdef";
        let texts = ["", "0", "007", "18446744073709551615", "18446744073709551616", "+5", "2026-12-27T10:00:00+00:00"];
        let texts = texts.map(str::to_owned).into_iter().chain([
            hash.to_owned(),
            format!("a_{hash}"),
            hash.to_uppercase(),
            "2026-12-27T1".into(),
            "é\0\"".repeat(40),
        ]);
        Own {
            shapes: vec![Shape::Point, Shape::Circle(0.1), Shape::Line(-1, 64), Shape::Box { width: 63, height: None }],
            numbers: [(5, ('ß', 1.5)), (6, ('a', -0.25))].into(),
            users: [(UserId::new(7), ())].into(),
            texts: texts.collect(),
            extremes: [],
            low: i64::MIN,
            high: u64::MAX,
            rest: json!({ "name": [null, true, { "no name of Discord": -64 }], "x": {}, "y": [], "z": 1e300 }),
        }
    }

    #[test]
    fn everything_comes_out_as_it_went_in() {
        let own = own();
        let bytes = write(&own).unwrap();
        assert_eq!(read::<Own>(&bytes).unwrap(), own);
        assert_eq!(read::<Own>(&serde_json::to_vec(&own).unwrap()).unwrap(), own, "entries from before are JSON");
        let value = serde_json::to_value(&own).unwrap();
        let bytes = write(&value).unwrap();
        assert_eq!(read::<Value>(&bytes).unwrap(), value, "it can be read without knowing the type");
    }

    #[test]
    fn broken_entries_are_errors() {
        let bytes = write(&own()).unwrap();
        for end in 0..bytes.len() {
            assert!(read::<Own>(&bytes[..end]).is_err(), "{end}");
        }
        for at in 1..bytes.len() {
            for byte in [0, 1, 13, 0x7F, 0xFF] {
                let mut bytes = bytes.clone();
                bytes[at] = byte;
                // It may still make sense, but must not panic.
                let _ = read::<Own>(&bytes);
            }
        }
    }

    #[test]
    fn no_name_is_there_twice() {
        let mut names = NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), NAMES.len());
        // Entries that are in Redis have these numbers.
        assert_eq!((number_of("avatar"), number_of("avatar_url")), (Some(2), Some(1 + NAMES.len() as u64)));
    }

    fn examples() -> (Member, Guild, Channel, Message) {
        let user = json!({
            "id": "386812375021977603", "username": "mia.w", "global_name": "Mia", "discriminator": "0",
            "avatar": "0123456789abcdef0123456789abcdef", "public_flags": 64,
        });
        let member = json!({
            "user": user, "nick": "Mia", "roles": ["386812375021977604", "386812375021977605", "386812375021977606"],
            "joined_at": "2021-03-04T05:06:07.089000+00:00", "flags": 2, "guild_id": "386812375021977000",
        });
        let guild = json!({
            "id": "386812375021977000", "name": "Seireitei", "icon": "a_0123456789abcdef0123456789abcdef",
            "owner_id": "386812375021977603", "features": ["COMMUNITY", "NEWS"], "preferred_locale": "en-US",
        });
        let allow = json!({ "id": "386812375021977604", "type": 0, "allow": "1024", "deny": "2048" });
        let channel = json!({
            "id": "386812375021977001", "type": 0, "name": "general", "guild_id": "386812375021977000", "position": 3,
            "parent_id": "386812375021977002", "permission_overwrites": [allow, allow, allow], "topic": "Talk about anything",
        });
        let message = json!({
            "id": "386812375021977009", "channel_id": "386812375021977001", "author": user, "content": "Hello everyone!",
            "timestamp": "2026-12-27T10:00:00.123000+00:00", "components": [{ "type": 10, "content": "Hi" }, { "type": 999 }],
            "mentions": [{ "id": "5", "username": "tom", "member": { "nick": "Tom", "roles": [] } }], "nonce": 5,
        });
        let read = |value: &Value| value.to_string();
        (
            serde_json::from_str(&read(&member)).unwrap(),
            serde_json::from_str(&read(&guild)).unwrap(),
            serde_json::from_str(&read(&channel)).unwrap(),
            serde_json::from_str(&read(&message)).unwrap(),
        )
    }

    #[test]
    fn discords_types_survive() {
        fn check<T: Serialize + DeserializeOwned + PartialEq + fmt::Debug>(name: &str, value: &T) {
            let (bytes, json) = (write(value).unwrap(), serde_json::to_vec(value).unwrap());
            assert_eq!(&read::<T>(&bytes).unwrap(), value);
            println!("{name}: {} bytes, {} as JSON", bytes.len(), json.len());
            assert!(bytes.len() * 2 < json.len());
        }
        let (member, guild, channel, message) = examples();
        check("member", &member);
        check("guild", &guild);
        check("channel", &channel);
        check("message", &message);
    }

    /// `cargo test --release -p kido-redis --lib numbers -- --ignored --nocapture`
    #[test]
    #[ignore = "it only prints how long things take"]
    fn numbers() {
        fn each(what: &str, mut work: impl FnMut()) {
            let start = Instant::now();
            (0..100_000).for_each(|_| work());
            println!("{what}: {} ns", start.elapsed().as_nanos() / 100_000);
        }
        let (member, ..) = examples();
        let (bytes, json) = (write(&member).unwrap(), serde_json::to_vec(&member).unwrap());
        each("write", || drop(std::hint::black_box(write(&member))));
        each("write JSON", || drop(std::hint::black_box(serde_json::to_vec(&member))));
        each("read", || drop(std::hint::black_box(read::<Member>(&bytes))));
        each("read JSON", || drop(std::hint::black_box(serde_json::from_slice::<Member>(&json))));
    }
}

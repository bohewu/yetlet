//! Bound every container, including unrecognized additions, while parsing.
//! A plain Value deserializer would overwrite repeated keys before validation.

use super::{BODY_LIMIT, DecodeError::Invalid, Result};
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

pub(in super::super) fn parse(body: &[u8]) -> Result<Value> {
    if body.len() > BODY_LIMIT {
        return Err(Invalid);
    }
    let mut parser = serde_json::Deserializer::from_slice(body);
    let value = Bounded(16).deserialize(&mut parser).map_err(|_| Invalid)?;
    parser.end().map_err(|_| Invalid)?;
    Ok(value)
}

#[derive(Clone, Copy)]
struct Bounded(u8);

impl<'de> DeserializeSeed<'de> for Bounded {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, de: D) -> std::result::Result<Value, D::Error> {
        de.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Bounded {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded management JSON")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut input: M) -> std::result::Result<Value, M::Error> {
        let child = Bounded(
            self.0
                .checked_sub(1)
                .ok_or_else(|| M::Error::custom("depth"))?,
        );
        let mut fields = Map::new();
        while let Some(key) = input.next_key::<String>()? {
            if fields.contains_key(&key) {
                return Err(M::Error::custom("duplicate key"));
            }
            fields.insert(key, input.next_value_seed(child)?);
        }
        Ok(Value::Object(fields))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut input: S) -> std::result::Result<Value, S::Error> {
        let child = Bounded(
            self.0
                .checked_sub(1)
                .ok_or_else(|| S::Error::custom("depth"))?,
        );
        let mut values = Vec::new();
        while let Some(value) = input.next_element_seed(child)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, value: bool) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_str<E>(self, value: &str) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_u64<E>(self, value: u64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_i64<E>(self, value: i64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
    fn visit_f64<E>(self, value: f64) -> std::result::Result<Value, E> {
        Ok(value.into())
    }
}

// Known fields cannot move between envelopes, routes or tagged variants.
// Unknown fields are additive on successes only.
pub(in super::super) const KNOWN: &[&str] = &[
    "identity",
    "application_id",
    "group_id",
    "instance_id",
    "run_id",
    "supported_versions",
    "version",
    "served_at",
    "capabilities",
    "id",
    "versions",
    "scope",
    "mode",
    "resource_ids",
    "coverage",
    "reason",
    "observation",
    "items",
    "resource_id",
    "kind",
    "label",
    "health",
    "metric",
    "value",
    "window_ms",
    "status",
    "source",
    "sampled_at",
    "age_ms",
    "ttl_ms",
    "error",
    "code",
    "request_id",
    "retryable",
];

pub(super) struct Object<'a>(&'a Map<String, Value>);

impl<'a> Object<'a> {
    pub(super) fn read(value: &'a Value, allowed: &[&str]) -> Result<Self> {
        let fields = value.as_object().ok_or(Invalid)?;
        for (key, value) in fields {
            if KNOWN.contains(&key.as_str())
                && (!allowed.contains(&key.as_str()) || value.is_null())
            {
                return Err(Invalid);
            }
        }
        Ok(Self(fields))
    }

    pub(super) fn get(&self, key: &str) -> Result<&'a Value> {
        self.0.get(key).ok_or(Invalid)
    }

    pub(super) fn text(&self, key: &str) -> Result<&'a str> {
        self.get(key)?.as_str().ok_or(Invalid)
    }

    pub(super) fn optional_text(&self, key: &str) -> Result<Option<&'a str>> {
        self.0
            .get(key)
            .map(|v| v.as_str().ok_or(Invalid))
            .transpose()
    }

    pub(super) fn number(&self, key: &str) -> Result<u64> {
        self.get(key)?.as_u64().ok_or(Invalid)
    }

    pub(super) fn optional_number(&self, key: &str) -> Result<Option<u64>> {
        self.0
            .get(key)
            .map(|v| v.as_u64().ok_or(Invalid))
            .transpose()
    }

    pub(super) fn array(&self, key: &str, max: usize) -> Result<&'a [Value]> {
        let values = self.get(key)?.as_array().ok_or(Invalid)?;
        if values.len() > max {
            return Err(Invalid);
        }
        Ok(values)
    }
}

//! Native observations from a verified provider response, separate from local policy.
use super::oauth_client::{ClientError, MAX_RESPONSE};
use serde::{
    Deserialize,
    de::{DeserializeOwned, Error, MapAccess, Visitor},
};
use serde_json::{Map, Value};
use std::{fmt, sync::Arc};

/// The verification boundary that established the snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimSource {
    OidcIdToken,
    OidcUserInfo,
    OAuth2Jwt,
    OAuth2Introspection,
}

/// Immutable provider attributes. Select values explicitly and apply local
/// authorization and disclosure policy before using them.
#[derive(Clone)]
pub struct VerifiedClaims {
    source: ClaimSource,
    object: Arc<Map<String, Value>>,
}

/// A present attribute could not be decoded into the requested type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClaimValueError;
impl fmt::Display for ClaimValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("incompatible claim value")
    }
}
impl std::error::Error for ClaimValueError {}

impl VerifiedClaims {
    pub fn source(&self) -> ClaimSource {
        self.source
    }
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.object.get(name)
    }
    /// Missing attributes return None. JSON null is decoded as a present value.
    pub fn get_as<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, ClaimValueError> {
        self.get(name)
            .map(|v| T::deserialize(v).map_err(|_| ClaimValueError))
            .transpose()
    }

    pub(crate) fn from_verified_object(
        source: ClaimSource,
        mut object: Map<String, Value>,
    ) -> Result<Self, ClientError> {
        if serde_json::to_vec(&object)
            .map_err(|_| ClientError::InvalidResponse)?
            .len()
            > MAX_RESPONSE
        {
            return Err(ClientError::InvalidResponse);
        }
        for key in [
            "nonce",
            "access_token",
            "refresh_token",
            "id_token",
            "client_secret",
            "code",
            "code_verifier",
            "state",
            "token",
            "client_assertion",
            "device_code",
            "user_code",
        ] {
            object.remove(key);
        }
        Ok(Self {
            source,
            object: Arc::new(object),
        })
    }
}

// Parsing alone never establishes provenance.
pub(crate) struct ClaimObject(pub(crate) Map<String, Value>);
impl<'de> Deserialize<'de> for ClaimObject {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = ClaimObject;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON claims object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ClaimObject, A::Error> {
                let mut object = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if object.contains_key(&key) {
                        return Err(A::Error::custom("duplicate claim"));
                    }
                    object.insert(key, map.next_value()?);
                }
                Ok(ClaimObject(object))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

pub(crate) fn parse_claim_object(bytes: &[u8]) -> Result<Map<String, Value>, ClientError> {
    if bytes.len() > MAX_RESPONSE {
        return Err(ClientError::InvalidResponse);
    }
    serde_json::from_slice::<ClaimObject>(bytes)
        .map(|claims| claims.0)
        .map_err(|_| ClientError::InvalidResponse)
}

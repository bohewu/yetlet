//! Native observations from a verified provider response, separate from local policy.
use super::{
    InvalidAuthenticationInput, MAX_ATTRIBUTE_BYTES, Principal,
    oauth_client::{ClientError, MAX_RESPONSE},
    valid,
};
use serde::{
    Deserialize,
    de::{DeserializeOwned, Error, MapAccess, Visitor},
};
use serde_json::{Map, Value};
use std::{fmt, sync::Arc};

/// Exact top-level selectors from a single verified provider snapshot.
/// Names, usernames and roles must be nonblank and control-free, up to 255 UTF-8
/// bytes each. Mapping failures reject authentication. Applications decide access.
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaimMapping {
    /// Defaults to `sub`, the verified subject. Custom claims require a string.
    pub username_claim: String,
    /// Disabled by default. A missing claim yields no roles. A present claim must
    /// be one string or an array of strings. See [`Principal::with_attributes`]
    /// for limits. Delimited strings remain a single role.
    pub roles_claim: Option<String>,
}

impl Default for ClaimMapping {
    fn default() -> Self {
        Self {
            username_claim: "sub".into(),
            roles_claim: None,
        }
    }
}

impl ClaimMapping {
    pub(crate) fn validate(&self) -> Result<(), InvalidAuthenticationInput> {
        if !valid(&self.username_claim, MAX_ATTRIBUTE_BYTES)
            || self
                .roles_claim
                .as_deref()
                .is_some_and(|name| !valid(name, MAX_ATTRIBUTE_BYTES))
        {
            return Err(InvalidAuthenticationInput);
        }
        Ok(())
    }

    // The verifier supplies one snapshot bound to this principal.
    pub(crate) fn apply(
        &self,
        principal: Principal,
        claims: &VerifiedClaims,
    ) -> Result<Principal, InvalidAuthenticationInput> {
        let username = match self.username_claim.as_str() {
            "sub" => None,
            name => Some(
                claims
                    .get(name)
                    .and_then(Value::as_str)
                    .ok_or(InvalidAuthenticationInput)?,
            ),
        };
        let roles: &[Value] = match self
            .roles_claim
            .as_deref()
            .and_then(|name| claims.get(name))
        {
            None => &[],
            Some(Value::Array(values)) => values,
            Some(value @ Value::String(_)) => std::slice::from_ref(value),
            Some(_) => return Err(InvalidAuthenticationInput),
        };
        principal.with_attribute_values(username, roles.iter().map(Value::as_str))
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mapped(
        mapping: &ClaimMapping,
        value: Value,
    ) -> Result<Principal, InvalidAuthenticationInput> {
        let principal = Principal::from_verified("issuer", "subject", "provider", None)?;
        let claims = VerifiedClaims::from_verified_object(
            ClaimSource::OAuth2Jwt,
            value.as_object().unwrap().clone(),
        )
        .unwrap();
        mapping.apply(principal, &claims)
    }

    #[test]
    fn mapping_uses_exact_selectors_and_preserves_the_verified_subject() {
        let defaults: ClaimMapping = serde_json::from_value(json!({})).unwrap();
        defaults.validate().unwrap();
        let principal = mapped(&defaults, json!({"roles": "reader"})).unwrap();
        assert_eq!(principal.username(), "subject");
        assert!(principal.roles().is_empty());
        let mapping: ClaimMapping = serde_json::from_value(json!({
            "username_claim": "app.name", "roles_claim": "groups"
        }))
        .unwrap();
        mapping.validate().unwrap();
        for (roles, expected) in [
            (json!("A,B C"), vec!["A,B C"]),
            (json!(["A", "B", "A", "a"]), vec!["A", "B", "a"]),
            (json!([]), vec![]),
        ] {
            let custom = mapped(&mapping, json!({"app.name": "alias", "groups": roles})).unwrap();
            assert!(principal.same_identity(&custom));
            assert_eq!(custom.username(), "alias");
            assert_eq!(custom.roles(), expected);
        }
        assert!(
            mapped(&mapping, json!({"app.name": "alias"}))
                .unwrap()
                .roles()
                .is_empty()
        );
        assert!(mapped(&mapping, json!({"app": {"name": "nested"}})).is_err());
    }

    #[test]
    fn invalid_selectors_and_malformed_values_fail_closed() {
        assert!(serde_json::from_value::<ClaimMapping>(json!({"role_claim": "typo"})).is_err());
        for invalid in [" ".into(), "a\n".into(), "é".repeat(128)] {
            assert!(
                ClaimMapping {
                    username_claim: invalid.clone(),
                    roles_claim: None
                }
                .validate()
                .is_err()
            );
            assert!(
                ClaimMapping {
                    roles_claim: Some(invalid),
                    ..ClaimMapping::default()
                }
                .validate()
                .is_err()
            );
        }
        let mapping = ClaimMapping {
            username_claim: "name".into(),
            roles_claim: Some("groups".into()),
        };
        for bad in [
            json!(null),
            json!(true),
            json!(42),
            json!({}),
            json!(" "),
            json!("x\n"),
            json!(["A", 2]),
            json!(["A", " "]),
            json!(["A", null]),
        ] {
            assert_eq!(
                mapped(&mapping, json!({"name": bad})).unwrap_err(),
                InvalidAuthenticationInput
            );
            assert_eq!(
                mapped(&mapping, json!({"name": "alias", "groups": bad})).unwrap_err(),
                InvalidAuthenticationInput
            );
        }
        assert!(mapped(&mapping, json!({"name": ["alias"]})).is_err());
    }
}

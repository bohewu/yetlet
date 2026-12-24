//! Native observations from a verified provider response, separate from local policy.
use super::{
    InvalidAuthenticationInput, MAX_ATTRIBUTE_BYTES, Principal,
    oauth_client::{ClientError, MAX_RESPONSE},
    valid,
};
use serde::{
    Deserialize,
    de::{DeserializeOwned, Error, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use std::{fmt, sync::Arc, time::SystemTime};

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

/// Select username and roles from one verified snapshot. Each attribute accepts
/// either a literal top-level name or a [JSON Pointer](VerifiedClaims::get_pointer).
/// The string and role limits of [`Principal::with_attributes`] apply.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaimMappingConfig {
    /// Defaults to the verified subject. Custom claims require a string.
    pub username_claim: Option<String>,
    /// Disabled by default. A missing claim gives no roles. A present claim
    /// must be one string or an array of strings.
    pub roles_claim: Option<String>,
    /// Select a required username string by pointer.
    pub username_claim_pointer: Option<String>,
    /// Select optional roles by pointer, with the same rules as a literal name.
    pub roles_claim_pointer: Option<String>,
}

impl From<ClaimMapping> for ClaimMappingConfig {
    fn from(mapping: ClaimMapping) -> Self {
        Self {
            username_claim: Some(mapping.username_claim),
            roles_claim: mapping.roles_claim,
            ..Self::default()
        }
    }
}

impl ClaimMappingConfig {
    pub(crate) fn validate(&self) -> Result<(), InvalidAuthenticationInput> {
        for (name, pointer) in [
            (&self.username_claim, &self.username_claim_pointer),
            (&self.roles_claim, &self.roles_claim_pointer),
        ] {
            if (name.is_some() && pointer.is_some())
                || name
                    .as_ref()
                    .is_some_and(|s| !valid(s, MAX_ATTRIBUTE_BYTES))
                || pointer.as_ref().is_some_and(|p| !valid_pointer(p))
            {
                return Err(InvalidAuthenticationInput);
            }
        }
        Ok(())
    }

    // The verifier supplies one snapshot bound to this principal.
    pub(crate) fn apply(
        &self,
        principal: Principal,
        claims: &VerifiedClaims,
    ) -> Result<Principal, InvalidAuthenticationInput> {
        let select = |name: Option<&str>, pointer: Option<&str>| match (name, pointer) {
            (None, Some(path)) => claims
                .get_pointer(path)
                .map_err(|_| InvalidAuthenticationInput),
            (Some(_), Some(_)) => Err(InvalidAuthenticationInput),
            (_, None) => Ok(name.and_then(|key| claims.get(key))),
        };
        let username = match (
            self.username_claim.as_deref(),
            self.username_claim_pointer.as_deref(),
        ) {
            (None | Some("sub"), None) => None,
            (name, pointer) => Some(
                select(name, pointer)?
                    .and_then(Value::as_str)
                    .ok_or(InvalidAuthenticationInput)?,
            ),
        };
        let roles: &[Value] = match select(
            self.roles_claim.as_deref(),
            self.roles_claim_pointer.as_deref(),
        )? {
            None => &[],
            Some(Value::Array(values)) => values,
            Some(value @ Value::String(_)) => std::slice::from_ref(value),
            Some(_) => return Err(InvalidAuthenticationInput),
        };
        let mut principal =
            principal.with_attribute_values(username, roles.iter().map(Value::as_str))?;
        principal.claims_updated_at = Some(claims.observed_at());
        Ok(principal)
    }
}

fn valid_pointer(pointer: &str) -> bool {
    pointer.starts_with('/')
        && valid(pointer, MAX_ATTRIBUTE_BYTES)
        && pointer
            .split('~')
            .skip(1)
            .all(|tail| tail.starts_with(['0', '1']))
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
    observed_at: SystemTime,
    object: Arc<Map<String, Value>>,
}

/// Invalid pointer, incompatible traversal or unexpected claim type.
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
    /// When the verifier recorded this snapshot on the local clock. This is
    /// independent of provider issuance times and does not guarantee freshness.
    pub fn observed_at(&self) -> SystemTime {
        self.observed_at
    }
    /// Look up a literal top-level key, including any dots or slashes.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.object.get(name)
    }
    /// Missing attributes return None. JSON null is decoded as a present value.
    pub fn get_as<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, ClaimValueError> {
        self.get(name)
            .map(|v| T::deserialize(v).map_err(|_| ClaimValueError))
            .transpose()
    }

    /// Read a selected value by RFC 6901 JSON Pointer. Use a leading slash,
    /// `~0` for tilde and `~1` for slash. The pointer must be control-free and
    /// at most 255 UTF-8 bytes. The empty whole-document pointer is unsupported.
    /// Missing keys and out-of-range indices yield `None`. Malformed pointers,
    /// noncanonical array indices and traversal through scalars are errors.
    pub fn get_pointer(&self, pointer: &str) -> Result<Option<&Value>, ClaimValueError> {
        if !valid_pointer(pointer) {
            return Err(ClaimValueError);
        }
        let mut tokens = pointer[1..]
            .split('/')
            .map(|s| s.replace("~1", "/").replace("~0", "~"));
        let mut value = self.get(&tokens.next().ok_or(ClaimValueError)?);
        for key in tokens {
            value = match value {
                None => return Ok(None),
                Some(Value::Object(object)) => object.get(&key),
                Some(Value::Array(array)) => {
                    if key.is_empty()
                        || (key.len() > 1 && key.starts_with('0'))
                        || !key.bytes().all(|b| b.is_ascii_digit())
                    {
                        return Err(ClaimValueError);
                    }
                    key.parse::<usize>().ok().and_then(|index| array.get(index))
                }
                Some(_) => return Err(ClaimValueError),
            };
        }
        Ok(value)
    }

    /// Decode a [selected value](Self::get_pointer). Like [`Self::get_as`],
    /// this distinguishes missing values from a present JSON null.
    pub fn get_as_pointer<T: DeserializeOwned>(
        &self,
        pointer: &str,
    ) -> Result<Option<T>, ClaimValueError> {
        self.get_pointer(pointer)?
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
            observed_at: SystemTime::now(),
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
                    object.insert(key, map.next_value::<ClaimValue>()?.0);
                }
                Ok(ClaimObject(object))
            }
        }
        deserializer.deserialize_map(Object)
    }
}

// Reuse the strict object visitor for every nested map. Deserializing a
// serde_json::Value directly would overwrite repeated keys before selection.
struct ClaimValue(Value);

impl<'de> Deserialize<'de> for ClaimValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Json;
        impl<'de> Visitor<'de> for Json {
            type Value = ClaimValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON claim value")
            }
            fn visit_unit<E>(self) -> Result<ClaimValue, E> {
                Ok(ClaimValue(Value::Null))
            }
            fn visit_bool<E>(self, value: bool) -> Result<ClaimValue, E> {
                Ok(ClaimValue(value.into()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<ClaimValue, E> {
                Ok(ClaimValue(value.into()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<ClaimValue, E> {
                Ok(ClaimValue(value.into()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<ClaimValue, E> {
                Ok(ClaimValue(value.into()))
            }
            fn visit_str<E>(self, value: &str) -> Result<ClaimValue, E> {
                Ok(ClaimValue(value.into()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ClaimValue, A::Error> {
                let mut array = Vec::new();
                while let Some(value) = seq.next_element::<ClaimValue>()? {
                    array.push(value.0);
                }
                Ok(ClaimValue(Value::Array(array)))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ClaimValue, A::Error> {
                let object =
                    ClaimObject::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(ClaimValue(Value::Object(object.0)))
            }
        }
        deserializer.deserialize_any(Json)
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
        ClaimMappingConfig::from(mapping.clone()).apply(principal, &claims)
    }

    #[test]
    fn mapping_uses_exact_selectors_and_preserves_the_verified_subject() {
        let defaults: ClaimMapping = serde_json::from_value(json!({})).unwrap();
        ClaimMappingConfig::from(defaults.clone())
            .validate()
            .unwrap();
        let principal = mapped(&defaults, json!({"roles": "reader"})).unwrap();
        assert_eq!(principal.username(), "subject");
        assert!(principal.roles().is_empty());
        let mapping: ClaimMapping = serde_json::from_value(json!({
            "username_claim": "app.name", "roles_claim": "groups"
        }))
        .unwrap();
        ClaimMappingConfig::from(mapping.clone())
            .validate()
            .unwrap();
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
                ClaimMappingConfig::from(ClaimMapping {
                    username_claim: invalid.clone(),
                    roles_claim: None
                })
                .validate()
                .is_err()
            );
            assert!(
                ClaimMappingConfig::from(ClaimMapping {
                    roles_claim: Some(invalid),
                    ..ClaimMapping::default()
                })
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

    fn snapshot(raw: &str) -> VerifiedClaims {
        VerifiedClaims::from_verified_object(
            ClaimSource::OidcIdToken,
            parse_claim_object(raw.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn pointer_reads_keep_types_and_do_not_reinterpret_literal_names() {
        let claims = snapshot(
            r#"{
            "": "empty", "app.name":"dotted", "/app/name":"slash",
            "app":{"name":"nested","a/b":[{"~1":null,"~":[true,-2,1.25,18446744073709551615]}]},
            "access_token":{"child":"filtered"}
        }"#,
        );
        assert_eq!(
            claims.get_as::<String>("app.name").unwrap().unwrap(),
            "dotted"
        );
        assert_eq!(claims.get("/app/name"), Some(&json!("slash")));
        assert_eq!(claims.get_pointer("/app/name"), Ok(Some(&json!("nested"))));
        assert_eq!(claims.get_pointer("/"), Ok(Some(&json!("empty"))));
        assert_eq!(claims.get_pointer("/app.name"), Ok(claims.get("app.name")));
        assert_eq!(
            claims.get_pointer("/~1app~1name"),
            Ok(claims.get("/app/name"))
        );
        assert_eq!(
            claims.get_pointer("/app/a~1b/0/~01"),
            Ok(Some(&Value::Null))
        );
        assert_eq!(
            claims.get_as_pointer::<Option<bool>>("/app/a~1b/0/~01"),
            Ok(Some(None))
        );
        assert_eq!(
            claims.get_as_pointer::<bool>("/app/a~1b/0/~01"),
            Err(ClaimValueError)
        );
        assert_eq!(
            claims.get_as_pointer::<(bool, i64, f64, u64)>("/app/a~1b/0/~0"),
            Ok(Some((true, -2, 1.25, u64::MAX)))
        );
        for absent in [
            "/access_token/child",
            "/app/missing",
            "/app/a~1b/1",
            "/app/a~1b/999999999999999999999999999",
        ] {
            assert_eq!(claims.get_pointer(absent), Ok(None));
        }
        for invalid in [
            "",
            "app.name",
            "#/app",
            "/missing/~",
            "/missing/~2",
            "/app/name/x",
            "/app/a~1b/0/~01/x",
            "/app/a~1b/00",
            "/app/a~1b/+0",
            "/app/a~1b/-",
            "/app/a~1b/",
        ] {
            assert_eq!(claims.get_pointer(invalid), Err(ClaimValueError));
        }
    }

    #[test]
    fn duplicate_members_at_any_depth_are_rejected() {
        for raw in [
            r#"{"app":{"roles":[],"ro\u006ces":"other"}}"#,
            r#"{"app":[[{"name":"a","name":"b"}]]}"#,
        ] {
            assert!(parse_claim_object(raw.as_bytes()).is_err());
        }
    }

    #[test]
    fn selectors_require_valid_exclusive_names_or_pointers() {
        assert!(
            serde_json::from_str::<ClaimMappingConfig>(r#"{"role_claim_pointer":"/roles"}"#)
                .is_err()
        );
        for invalid in [
            json!({"username_claim":"sub","username_claim_pointer":"/name"}),
            json!({"roles_claim":"r","roles_claim_pointer":"/roles"}),
            json!({"username_claim_pointer":""}),
            json!({"username_claim_pointer":"/bad~2"}),
            json!({"roles_claim_pointer":"app.roles"}),
            json!({"roles_claim_pointer":"/a\n"}),
            json!({"roles_claim_pointer":format!("/{}", "a".repeat(255))}),
        ] {
            let config: ClaimMappingConfig = serde_json::from_value(invalid).unwrap();
            assert_eq!(config.validate(), Err(InvalidAuthenticationInput));
        }
        let valid: ClaimMappingConfig =
            serde_json::from_value(json!({"roles_claim_pointer":format!("/{}", "a".repeat(254))}))
                .unwrap();
        valid.validate().unwrap();
    }

    #[test]
    fn nested_mapping_preserves_identity_bounds_and_selected_observation() {
        let config: ClaimMappingConfig = serde_json::from_str(
            r#"{
            "username_claim_pointer":"/profiles/0/name",
            "roles_claim_pointer":"/resources/a~1b/roles"
        }"#,
        )
        .unwrap();
        config.validate().unwrap();
        let principal =
            Principal::from_verified("issuer", "subject", "scheme", Some("tenant")).unwrap();
        assert_eq!(principal.claims_updated_at(), None);
        let claims = snapshot(
            r#"{
            "iat":0, "profiles":[{"name":"display"}], "/profiles/0/name":"literal",
            "resources":{"a/b":{"roles":["A","B","A"]}}, "/resources/a~1b/roles":"literal"
        }"#,
        );
        let mapped = config.apply(principal.clone(), &claims.clone()).unwrap();
        assert!(mapped.same_identity(&principal));
        assert_eq!(mapped.tenant(), Some("tenant"));
        assert_eq!(mapped.username(), "display");
        assert_eq!(mapped.roles(), ["A", "B"]);
        assert_ne!(claims.observed_at(), SystemTime::UNIX_EPOCH);
        assert_eq!(mapped.claims_updated_at(), Some(claims.observed_at()));
        assert_eq!(
            mapped
                .with_attributes("local", &[])
                .unwrap()
                .claims_updated_at(),
            None
        );
        let missing =
            snapshot(r#"{"profiles":[{"name":"display"}],"/resources/a~1b/roles":"literal"}"#);
        assert!(
            config
                .apply(principal.clone(), &missing)
                .unwrap()
                .roles()
                .is_empty()
        );
        for raw in [
            r#"{"profiles":[]}"#,
            r#"{"profiles":[{"name":null}]}"#,
            r#"{"profiles":[{"name":42}]}"#,
            r#"{"profiles":[{"name":"display"}],"resources":null}"#,
        ] {
            assert!(config.apply(principal.clone(), &snapshot(raw)).is_err());
        }
        for roles in [
            json!(null),
            json!({}),
            json!(["A", 1]),
            json!(vec!["A"; 129]),
            json!(vec!["A".repeat(255); 65]),
        ] {
            let raw = json!({"profiles":[{"name":"display"}],"resources":{"a/b":{"roles":roles}}});
            assert!(
                config
                    .apply(principal.clone(), &snapshot(&raw.to_string()))
                    .is_err()
            );
        }
    }

    #[cfg(feature = "auth-oidc")]
    #[test]
    fn mapped_attribute_replacement_requires_a_matching_verified_binding() {
        let claims = snapshot(r#"{"name":"new","roles":"only"}"#);
        let config = ClaimMappingConfig::from(ClaimMapping {
            username_claim: "name".into(),
            roles_claim: Some("roles".into()),
        });
        let user = Principal::from_verified("issuer", "subject", "scheme", None).unwrap();
        let observed = config.apply(user.clone(), &claims).unwrap();
        let base = Principal::from_verified("issuer", "subject", "scheme", Some("tenant"))
            .unwrap()
            .with_attributes("old", &["retired".into()])
            .unwrap();
        assert!(base.clone().with_mapped_attributes(&user).is_err());
        let updated = base.with_mapped_attributes(&observed).unwrap();
        assert_eq!(updated.tenant(), Some("tenant"));
        assert_eq!(updated.username(), "new");
        assert_eq!(updated.roles(), ["only"]);
        assert_eq!(updated.claims_updated_at(), Some(claims.observed_at()));
        for (issuer, subject, scheme) in [
            ("Issuer", "subject", "scheme"),
            ("issuer", "Subject", "scheme"),
            ("issuer", "subject", "Scheme"),
        ] {
            let other = Principal::from_verified(issuer, subject, scheme, None).unwrap();
            assert!(other.with_mapped_attributes(&observed).is_err());
        }
    }
}

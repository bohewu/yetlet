//! RFC 9068 RS256 profile. Keys come only from the configured HTTPS endpoint.
use super::{
    ClaimObject, Claims, InvalidConfiguration, InvalidToken, MAX_ID, OAuth2Error, Server,
    Unavailable, present, valid,
};
use ::oauth2::{
    http::{Request, StatusCode, header},
    url::Url,
};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation,
    crypto::{CryptoProvider, aws_lc},
    decode, decode_header,
    jwk::{AlgorithmParameters, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse},
};
use serde::Deserialize;

pub(super) fn require_provider() -> Result<(), OAuth2Error> {
    if CryptoProvider::try_get_default().is_some_and(|p| std::ptr::eq(p, &aws_lc::DEFAULT_PROVIDER))
    {
        Ok(())
    } else {
        Err(InvalidConfiguration)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct JwtClaims {
    iss: String,
    sub: String,
    aud: Audience,
    client_id: String,
    jti: String,
    iat: u64,
    exp: u64,
    #[serde(default, deserialize_with = "present")]
    nbf: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    scope: Option<String>,
    #[serde(default, deserialize_with = "present")]
    cnf: Option<serde_json::Value>,
}

fn select_key(keys: &JwkSet, kid: Option<&str>) -> Result<DecodingKey, OAuth2Error> {
    let mut eligible = keys.keys.iter().filter(|jwk| {
        let key = &jwk.common;
        matches!(&jwk.algorithm, AlgorithmParameters::RSA(_))
            && kid.is_none_or(|id| key.key_id.as_deref() == Some(id))
            && key.key_id.as_ref().is_none_or(|id| valid(id, MAX_ID))
            && matches!(key.key_algorithm, None | Some(KeyAlgorithm::RS256))
            && matches!(key.public_key_use, None | Some(PublicKeyUse::Signature))
            && matches!(
                key.key_operations.as_deref(),
                None | Some([KeyOperations::Verify])
            )
    });
    let key = eligible.next().ok_or(InvalidToken)?;
    if eligible.next().is_some() {
        return Err(InvalidToken);
    }
    DecodingKey::from_jwk(key).map_err(|_| InvalidToken)
}

pub(super) async fn validate(
    server: &Server,
    uri: &Url,
    token: &str,
) -> Result<Claims, OAuth2Error> {
    let header = decode_header(token).map_err(|_| InvalidToken)?;
    if header.alg != Algorithm::RS256
        || !header.typ.as_deref().is_some_and(|typ| {
            typ.eq_ignore_ascii_case("at+jwt") || typ.eq_ignore_ascii_case("application/at+jwt")
        })
        || header.kid.as_ref().is_some_and(|id| !valid(id, MAX_ID))
        || header.crit.is_some()
        || header.jku.is_some()
        || header.jwk.is_some()
        || header.x5u.is_some()
        || header.x5c.is_some()
        || header.extras.inner().contains_key("b64")
    {
        return Err(InvalidToken);
    }

    let request = Request::get(uri.as_str())
        .header(header::ACCEPT, "application/jwk-set+json, application/json")
        .body(Vec::new())
        .map_err(|_| InvalidConfiguration)?;
    let response = server.http.send(request).await.map_err(|_| Unavailable)?;
    if response.status() != StatusCode::OK {
        return Err(Unavailable);
    }
    let keys: JwkSet = serde_json::from_slice(response.body()).map_err(|_| Unavailable)?;
    let key = select_key(&keys, header.kid.as_deref())?;

    let mut policy = Validation::new(Algorithm::RS256);
    policy.set_required_spec_claims(&["iss", "sub", "aud", "exp"]);
    policy.set_issuer(&[&server.issuer]);
    policy.set_audience(&[&server.audience]);
    policy.leeway = 0;
    policy.validate_nbf = true;
    let object = decode::<ClaimObject>(token, &key, &policy)
        .map_err(|_| InvalidToken)?
        .claims;
    let claims = JwtClaims::deserialize(&object.0).map_err(|_| InvalidToken)?;
    if !valid(&claims.jti, MAX_ID) || claims.cnf.is_some() {
        return Err(InvalidToken);
    }
    Ok(Claims {
        object,
        issuer: claims.iss,
        subject: claims.sub,
        audiences: match claims.aud {
            Audience::One(value) => vec![value],
            Audience::Many(values) => values,
        },
        client_id: claims.client_id,
        exp: claims.exp,
        iat: Some(claims.iat),
        nbf: claims.nbf,
        scopes: claims
            .scope
            .map_or_else(Vec::new, |s| s.split(' ').map(str::to_owned).collect()),
    })
}

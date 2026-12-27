//! Checked Management v1 reads from an HTTP status and decoded response bytes.
//!
//! The application owns transport, request limits, authentication, authorization,
//! scheduling and cache policy. Verify the origin and local grants on every read.
//! Invalidate prior samples on a run change and discard mixed-run polls.
//! The public results are owned snapshots. The checks apply at decode time only.

use super::{
    Coverage, ErrorCode, Health, Identity, Item, Metric, Scope, Status, UnavailableReason,
    UnsupportedReason,
};
use json::Object;
use serde_json::Value;
use std::time::Duration;

pub(super) mod json;

/// Maximum response bytes after decompression, including whitespace.
pub const BODY_LIMIT: usize = 262_144;

/// Application enrollment, independent of a particular execution.
#[derive(Debug, Clone)]
pub struct StableTuple {
    application: String,
    group: String,
    instance: String,
}

impl StableTuple {
    pub fn new(application: &str, group: &str, instance: &str) -> Result<Self, super::Invalid> {
        Ok(Self {
            application: super::id(application)?,
            group: super::id(group)?,
            instance: super::id(instance)?,
        })
    }
}

/// Only a validated remote error carries a provider-supplied request ID.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum DecodeError {
    Invalid,
    IdentityMismatch,
    RunChanged,
    Incompatible,
    OutOfScope,
    Remote { code: ErrorCode, request_id: String },
}

use DecodeError::Invalid;
type Result<T, E = DecodeError> = std::result::Result<T, E>;

impl From<super::Invalid> for DecodeError {
    fn from(_: super::Invalid) -> Self {
        Invalid
    }
}

#[derive(Debug, Clone)]
pub struct Negotiated {
    pub identity: Identity,
    pub supported_versions: Vec<u16>,
    pub major: u16,
}

#[derive(Debug, Clone)]
pub struct Discovery {
    pub identity: Identity,
    pub served_at: String,
    pub capabilities: Vec<Capability>,
}

impl Discovery {
    /// The provider's advertised grant. Recheck local authority before use.
    pub fn capability(&self, id: &str) -> Option<&Capability> {
        self.capabilities.iter().find(|cap| cap.id == id)
    }
}

#[derive(Debug, Clone)]
pub struct Capability {
    pub id: String,
    pub versions: Vec<u16>,
    pub scope: Scope,
}

#[derive(Debug, Clone)]
pub struct Collection<T> {
    pub identity: Identity,
    pub served_at: String,
    /// Current grant for this read, superseding the discovery grant.
    pub scope: Scope,
    pub coverage: Coverage,
    /// Membership observation, independent of each item's observation.
    pub observation: Observation,
    pub items: Vec<T>,
}

#[derive(Debug, Clone)]
pub struct InventoryItem {
    pub resource_id: String,
    pub observation: Observation,
    pub kind: Option<String>,
    pub label: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HealthItem {
    pub resource_id: String,
    pub observation: Observation,
    pub health: Option<Health>,
}

#[derive(Debug, Clone)]
pub struct ResourceItem {
    pub resource_id: String,
    pub observation: Observation,
    pub metric: Metric,
    pub value: Option<u64>,
    pub window_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum Observation {
    Observed {
        source: String,
        sampled_at: String,
        age_ms: u64,
        ttl_ms: u64,
    },
    Unavailable {
        source: String,
        reason: UnavailableReason,
    },
    Unsupported {
        source: String,
        reason: UnsupportedReason,
    },
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Freshness {
    Fresh,
    Stale,
    Unavailable,
}

impl Observation {
    /// Supply the entire monotonic interval since request start, including cache
    /// residence, or None if the interval is unknown. Round up to milliseconds.
    pub fn effective_age_ms(&self, elapsed: Option<Duration>) -> Option<u64> {
        let Self::Observed { age_ms, .. } = self else {
            return None;
        };
        let millis = elapsed?.as_nanos().div_ceil(1_000_000);
        Some(age_ms.saturating_add(u64::try_from(millis).unwrap_or(u64::MAX)))
    }

    /// Equality with either TTL is stale. This says nothing about coverage.
    pub fn freshness(&self, elapsed: Option<Duration>, client_ttl_ms: u64) -> Freshness {
        match (self, self.effective_age_ms(elapsed)) {
            (Self::Observed { ttl_ms, .. }, Some(age)) if age < client_ttl_ms.min(*ttl_ms) => {
                Freshness::Fresh
            }
            (_, Some(_)) => Freshness::Stale,
            (_, None) => Freshness::Unavailable,
        }
    }

    pub(super) fn checked(sample: super::Observation) -> Self {
        let source = sample.source;
        match sample.status {
            Status::Observed {
                sampled_at,
                age_ms,
                ttl_ms,
            } => Self::Observed {
                source,
                sampled_at,
                age_ms,
                ttl_ms,
            },
            Status::Unavailable { reason } => Self::Unavailable { source, reason },
            Status::Unsupported { reason } => Self::Unsupported { source, reason },
        }
    }
}

pub(super) fn body(status: u16, bytes: &[u8]) -> Result<Value> {
    let value = json::parse(bytes)?;
    if status == 200 {
        return Ok(value);
    }
    let outer = value.as_object().ok_or(Invalid)?;
    let error = outer.get("error").ok_or(Invalid)?;
    if outer.len() != 1 || error.as_object().ok_or(Invalid)?.len() != 3 {
        return Err(Invalid);
    }
    let fields = Object::read(error, &["code", "request_id", "retryable"])?;
    let code = match fields.text("code")? {
        "invalid_request" => ErrorCode::InvalidRequest,
        "unauthenticated" => ErrorCode::Unauthenticated,
        "forbidden" => ErrorCode::Forbidden,
        "route_not_found" => ErrorCode::RouteNotFound,
        "unsupported_capability" => ErrorCode::UnsupportedCapability,
        "method_not_allowed" => ErrorCode::MethodNotAllowed,
        "unsupported_version" => ErrorCode::UnsupportedVersion,
        "rate_limited" => ErrorCode::RateLimited,
        "internal_error" => ErrorCode::InternalError,
        "unavailable" => ErrorCode::Unavailable,
        _ => return Err(Invalid),
    };
    if code.status() != status || fields.get("retryable")?.as_bool() != Some(code.retryable()) {
        return Err(Invalid);
    }
    Err(DecodeError::Remote {
        code,
        request_id: super::id(fields.text("request_id")?)?,
    })
}

fn identity(value: &Value, application: &str, group: &str, instance: &str) -> Result<Identity> {
    let obj = Object::read(
        value,
        &["application_id", "group_id", "instance_id", "run_id"],
    )?;
    let actual = Identity::new(
        obj.text("application_id")?,
        obj.text("group_id")?,
        obj.text("instance_id")?,
        obj.text("run_id")?,
    )?;
    if actual.application_id() != application
        || actual.group_id() != group
        || actual.instance_id() != instance
    {
        return Err(DecodeError::IdentityMismatch);
    }
    Ok(actual)
}

fn versioned(obj: &Object<'_>, expected: &Identity) -> Result<Identity> {
    if obj.number("version")? != 1 {
        return Err(Invalid);
    }
    let actual = identity(
        obj.get("identity")?,
        expected.application_id(),
        expected.group_id(),
        expected.instance_id(),
    )?;
    if actual.run_id() != expected.run_id() {
        return Err(DecodeError::RunChanged);
    }
    Ok(actual)
}

fn majors(obj: &Object<'_>, key: &str) -> Result<Vec<u16>> {
    obj.array(key, 8)?
        .iter()
        .map(|v| u16::try_from(v.as_u64().ok_or(Invalid)?).map_err(|_| Invalid))
        .collect()
}

/// Establish the run for one poll and select the highest mutually supported major.
pub fn versions(status: u16, bytes: &[u8], expected: &StableTuple) -> Result<Negotiated> {
    let value = body(status, bytes)?;
    let obj = Object::read(&value, &["identity", "supported_versions"])?;
    let identity = identity(
        obj.get("identity")?,
        &expected.application,
        &expected.group,
        &expected.instance,
    )?;
    let supported_versions = super::majors(majors(&obj, "supported_versions")?)?;
    if !supported_versions.contains(&1) {
        return Err(DecodeError::Incompatible);
    }
    Ok(Negotiated {
        identity,
        supported_versions,
        major: 1,
    })
}

pub(super) fn scope(value: &Value) -> Result<Scope> {
    match value.get("mode").and_then(Value::as_str) {
        Some("all") => {
            Object::read(value, &["mode"])?;
            Ok(Scope::all())
        }
        Some("assigned") => {
            let obj = Object::read(value, &["mode", "resource_ids"])?;
            let ids = obj
                .array("resource_ids", 128)?
                .iter()
                .map(|v| v.as_str().ok_or(Invalid))
                .collect::<Result<Vec<_>>>()?;
            Ok(Scope::assigned(ids)?)
        }
        _ => Err(Invalid),
    }
}

/// Validate the identity response, including independent extension version lists.
pub fn discovery(status: u16, bytes: &[u8], expected: &Identity) -> Result<Discovery> {
    discovery_value(&body(status, bytes)?, expected)
}

pub(super) fn discovery_value(value: &Value, expected: &Identity) -> Result<Discovery> {
    let obj = Object::read(value, &["identity", "version", "served_at", "capabilities"])?;
    let identity = versioned(&obj, expected)?;
    let mut grants = Vec::new();
    for cap in obj.array("capabilities", 16)? {
        let entry = Object::read(cap, &["id", "versions", "scope"])?;
        grants.push(super::Capability::new(
            entry.text("id")?,
            majors(&entry, "versions")?,
            scope(entry.get("scope")?)?,
        )?);
    }
    let checked = super::Discovery::new(identity, obj.text("served_at")?, grants)?;
    Ok(Discovery {
        identity: checked.identity,
        served_at: checked.served_at,
        capabilities: checked
            .capabilities
            .into_iter()
            .map(|cap| Capability {
                id: cap.id,
                versions: cap.versions,
                scope: cap.scope,
            })
            .collect(),
    })
}

pub(super) fn observation(value: &Value) -> Result<super::Observation> {
    let status = value.get("status").and_then(Value::as_str).ok_or(Invalid)?;
    if status == "observed" {
        let obj = Object::read(
            value,
            &["status", "source", "sampled_at", "age_ms", "ttl_ms"],
        )?;
        return Ok(super::Observation::observed(
            obj.text("source")?,
            obj.text("sampled_at")?,
            obj.number("age_ms")?,
            obj.number("ttl_ms")?,
        )?);
    }
    let obj = Object::read(value, &["status", "source", "reason"])?;
    let source = obj.text("source")?;
    let reason = obj.text("reason")?;
    Ok(match status {
        "unavailable" => super::Observation::unavailable(
            source,
            match reason {
                "source_unavailable" => UnavailableReason::SourceUnavailable,
                "sample_missing" => UnavailableReason::SampleMissing,
                "clock_unknown" => UnavailableReason::ClockUnknown,
                _ => return Err(Invalid),
            },
        )?,
        "unsupported" => super::Observation::unsupported(
            source,
            match reason {
                "not_applicable" => UnsupportedReason::NotApplicable,
                "not_instrumented" => UnsupportedReason::NotInstrumented,
                _ => return Err(Invalid),
            },
        )?,
        _ => return Err(Invalid),
    })
}

pub(super) struct CollectionHeader<'a> {
    pub identity: Identity,
    pub scope: Scope,
    pub coverage: Coverage,
    pub membership: super::Observation,
    pub items: &'a [Value],
}

pub(super) fn collection_header<'a>(
    value: &'a Value,
    expected: &Identity,
) -> Result<CollectionHeader<'a>> {
    let obj = Object::read(
        value,
        &[
            "identity",
            "version",
            "served_at",
            "scope",
            "coverage",
            "reason",
            "observation",
            "items",
        ],
    )?;
    let identity = versioned(&obj, expected)?;
    let scope = scope(obj.get("scope")?)?;
    let coverage = match (obj.text("coverage")?, obj.optional_text("reason")?) {
        ("complete", None) => Coverage::Complete,
        ("partial", Some("source_partial")) => Coverage::SourcePartial,
        ("partial", Some("limit_reached")) => Coverage::LimitReached,
        ("unavailable", Some("source_unavailable")) => Coverage::Unavailable,
        _ => return Err(Invalid),
    };
    let membership = observation(obj.get("observation")?)?;
    // Enforce the wire count before provider validation, which otherwise
    // truncates. Keep the client's typed rows in response order.
    Ok(CollectionHeader {
        identity,
        scope,
        coverage,
        membership,
        items: obj.array("items", 256)?,
    })
}

fn collection<T>(
    status: u16,
    bytes: &[u8],
    expected: &Identity,
    row_fields: &[&str],
    row: impl Fn(&str, super::Observation, &Object<'_>) -> Result<(Item, T)>,
) -> Result<Collection<T>> {
    let value = body(status, bytes)?;
    let CollectionHeader {
        identity,
        scope,
        coverage,
        membership,
        items: rows,
    } = collection_header(&value, expected)?;
    let mut records = Vec::new();
    let mut items = Vec::new();
    for item in rows {
        let fields = Object::read(item, row_fields)?;
        let id = fields.text("resource_id")?;
        let (record, typed) = row(id, observation(fields.get("observation")?)?, &fields)?;
        if !scope.allows(id) {
            return Err(DecodeError::OutOfScope);
        }
        records.push(record);
        items.push(typed);
    }
    let checked = super::Collection::new(
        identity,
        value["served_at"].as_str().ok_or(Invalid)?,
        scope,
        coverage,
        membership,
        records,
    )?;
    Ok(Collection {
        identity: checked.identity,
        served_at: checked.served_at,
        scope: checked.scope,
        coverage,
        observation: Observation::checked(checked.observation),
        items,
    })
}

/// Read the inventory route. Escape display labels for the destination UI.
pub fn inventory(
    status: u16,
    bytes: &[u8],
    expected: &Identity,
) -> Result<Collection<InventoryItem>> {
    collection(
        status,
        bytes,
        expected,
        &["resource_id", "observation", "kind", "label"],
        |id, sample, fields| {
            let kind = fields.optional_text("kind")?;
            let label = fields.optional_text("label")?;
            let record = Item::inventory(id, sample.clone(), kind, label)?;
            Ok((
                record,
                InventoryItem {
                    resource_id: id.to_owned(),
                    observation: Observation::checked(sample),
                    kind: kind.map(str::to_owned),
                    label: label.map(str::to_owned),
                },
            ))
        },
    )
}

/// Read reported health. An observed unknown verdict is distinct from no sample.
pub fn health(status: u16, bytes: &[u8], expected: &Identity) -> Result<Collection<HealthItem>> {
    collection(
        status,
        bytes,
        expected,
        &["resource_id", "observation", "health"],
        |id, sample, fields| {
            let health = match fields.optional_text("health")? {
                Some("healthy") => Some(Health::Healthy),
                Some("degraded") => Some(Health::Degraded),
                Some("unhealthy") => Some(Health::Unhealthy),
                Some("unknown") => Some(Health::Unknown),
                None => None,
                _ => return Err(Invalid),
            };
            let record = Item::health(id, sample.clone(), health)?;
            Ok((
                record,
                HealthItem {
                    resource_id: id.to_owned(),
                    observation: Observation::checked(sample),
                    health,
                },
            ))
        },
    )
}

/// Read resource metrics, including the sampling window for observed CPU usage.
pub fn resources(
    status: u16,
    bytes: &[u8],
    expected: &Identity,
) -> Result<Collection<ResourceItem>> {
    collection(
        status,
        bytes,
        expected,
        &["resource_id", "observation", "metric", "value", "window_ms"],
        |id, sample, fields| {
            let metric = match fields.text("metric")? {
                "cpu_limit_millicores" => Metric::CpuLimitMillicores,
                "cpu_usage_millicores" => Metric::CpuUsageMillicores,
                "memory_limit_bytes" => Metric::MemoryLimitBytes,
                "memory_used_bytes" => Metric::MemoryUsedBytes,
                _ => return Err(Invalid),
            };
            let value = fields.optional_number("value")?;
            let window_ms = fields.optional_number("window_ms")?;
            let record = Item::resource(id, metric, sample.clone(), value, window_ms)?;
            Ok((
                record,
                ResourceItem {
                    resource_id: id.to_owned(),
                    observation: Observation::checked(sample),
                    metric,
                    value,
                    window_ms,
                },
            ))
        },
    )
}

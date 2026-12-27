//! Checked provider output for the v1 read profile.
//!
//! Authenticate and authorize before enumerating resources, computing aggregates
//! or building replies. Include only current grants and already recorded samples
//! for this run. The provider owns clocks, conservative age through serialization,
//! deadlines, bounded JSON encoding (256 KiB, nesting depth 16) and transport.
//! These values neither confer authority nor assess freshness.
//!
//! IDs are 1–64 ASCII bytes, starting with an alphanumeric and continuing with
//! alphanumerics, dots, underscores or hyphens. UTC timestamps use exactly
//! `YYYY-MM-DDTHH:MM:SS.sssZ`. All measurements and durations are nonnegative
//! integers bounded by 2⁵³ − 1.

use serde::Serialize;
use std::fmt;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(feature = "management-client")]
pub mod client;

#[cfg(feature = "management-node")]
pub mod managed_node;

#[cfg(feature = "management-operations")]
pub mod operations;

/// A local construction failure. Diagnostics exclude caller-provided data.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Invalid(&'static str);

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Invalid {}

fn id(input: impl AsRef<str>) -> Result<String, Invalid> {
    let s = input.as_ref();
    if s.len() <= 64
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        Ok(s.to_owned())
    } else {
        Err(Invalid("invalid management ID"))
    }
}

fn utc(input: impl AsRef<str>) -> Result<String, Invalid> {
    let s = input.as_ref();
    let pattern = b"0000-00-00T00:00:00.000Z";
    if s.len() != pattern.len()
        || !s.bytes().zip(pattern).all(|(byte, &expected)| {
            if expected == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == expected
            }
        })
    {
        return Err(Invalid("invalid UTC timestamp format"));
    }
    // The fixed ASCII format above guarantees valid slice boundaries and digits.
    let number = |range: std::ops::Range<usize>| s[range].parse::<u16>().unwrap();
    let year = number(0..4);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match number(5..7) {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    if !(1..=days).contains(&number(8..10))
        || number(11..13) > 23
        || number(14..16) > 59
        || number(17..19) > 59
    {
        return Err(Invalid("invalid UTC date or time"));
    }
    Ok(s.to_owned())
}

fn majors(input: impl Into<Vec<u16>>) -> Result<Vec<u16>, Invalid> {
    let values = input.into();
    if !(1..=8).contains(&values.len()) || values[0] == 0 || !values.is_sorted_by(|a, b| a < b) {
        return Err(Invalid(
            "expected one to eight increasing positive major versions",
        ));
    }
    Ok(values)
}

/// Stable enrolled application, group and instance IDs plus the current run ID.
#[derive(Debug, Clone, Serialize)]
pub struct Identity {
    application_id: String,
    group_id: String,
    instance_id: String,
    run_id: String,
}

impl Identity {
    /// The provider supplies a new run ID on every start.
    pub fn new(
        application_id: impl AsRef<str>,
        group_id: impl AsRef<str>,
        instance_id: impl AsRef<str>,
        run_id: impl AsRef<str>,
    ) -> Result<Self, Invalid> {
        Ok(Self {
            application_id: id(application_id)?,
            group_id: id(group_id)?,
            instance_id: id(instance_id)?,
            run_id: id(run_id)?,
        })
    }

    pub fn application_id(&self) -> &str {
        &self.application_id
    }
    pub fn group_id(&self) -> &str {
        &self.group_id
    }
    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
}

/// Unversioned discovery reply for a provider supporting v1.
#[derive(Debug, Clone, Serialize)]
pub struct Versions {
    identity: Identity,
    supported_versions: Vec<u16>,
}

impl Versions {
    /// Supply up to eight distinct increasing major versions including 1.
    pub fn new(identity: Identity, versions: impl Into<Vec<u16>>) -> Result<Self, Invalid> {
        let supported_versions = majors(versions)?;
        if supported_versions[0] != 1 {
            return Err(Invalid("missing core version 1"));
        }
        Ok(Self {
            identity,
            supported_versions,
        })
    }
}

/// Authorized resources for one capability, including expected but absent IDs.
#[derive(Debug, Clone, Serialize)]
pub struct Scope {
    mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    resource_ids: Option<Vec<String>>,
}

impl Scope {
    /// Use only for a grant covering every resource, including aggregates.
    pub fn all() -> Self {
        Self {
            mode: "all",
            resource_ids: None,
        }
    }

    /// Up to 128 distinct IDs. An empty assignment allows no resources.
    pub fn assigned(ids: impl IntoIterator<Item = impl AsRef<str>>) -> Result<Self, Invalid> {
        let mut resource_ids = Vec::new();
        for input in ids {
            let value = id(input)?;
            if resource_ids.len() == 128 || resource_ids.contains(&value) {
                return Err(Invalid("excess or duplicate assigned resource ID"));
            }
            resource_ids.push(value);
        }
        Ok(Self {
            mode: "assigned",
            resource_ids: Some(resource_ids),
        })
    }

    /// Returns `None` for an all-resources grant.
    pub fn resource_ids(&self) -> Option<&[String]> {
        self.resource_ids.as_deref()
    }

    /// Check membership in the supplied scope, without consulting local policy.
    pub fn allows(&self, resource_id: &str) -> bool {
        self.resource_ids()
            .is_none_or(|ids| ids.iter().any(|s| s == resource_id))
    }
}

/// One currently implemented and authorized capability.
#[derive(Debug, Clone, Serialize)]
pub struct Capability {
    id: String,
    versions: Vec<u16>,
    scope: Scope,
}

impl Capability {
    /// Baseline capabilities require `[1]`. Extensions require a dot in their
    /// ID and have independent lists of one to eight increasing positive majors.
    pub fn new(
        name: impl AsRef<str>,
        versions: impl Into<Vec<u16>>,
        scope: Scope,
    ) -> Result<Self, Invalid> {
        let id = id(name)?;
        let versions = majors(versions)?;
        if matches!(id.as_str(), "inventory" | "health" | "resources") {
            if versions != [1] {
                return Err(Invalid("invalid baseline capability versions"));
            }
        } else if !id.contains('.') {
            return Err(Invalid("extension capability ID must contain a dot"));
        }
        Ok(Self {
            id,
            versions,
            scope,
        })
    }
}

/// V1 identity and capabilities reply.
#[derive(Debug, Clone, Serialize)]
pub struct Discovery {
    version: u16,
    identity: Identity,
    served_at: String,
    capabilities: Vec<Capability>,
}

impl Discovery {
    /// Supply the UTC serialization time and up to 16 distinct capabilities.
    pub fn new(
        identity: Identity,
        served_at: impl AsRef<str>,
        capabilities: Vec<Capability>,
    ) -> Result<Self, Invalid> {
        if capabilities.len() > 16
            || capabilities
                .iter()
                .enumerate()
                .any(|(i, cap)| capabilities[..i].iter().any(|earlier| earlier.id == cap.id))
        {
            return Err(Invalid("excess or duplicate capability"));
        }
        Ok(Self {
            version: 1,
            identity,
            served_at: utc(served_at)?,
            capabilities,
        })
    }
}

const MAX_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    SourceUnavailable,
    SampleMissing,
    ClockUnknown,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedReason {
    NotApplicable,
    NotInstrumented,
}

/// Membership or row sample metadata. Only observed samples carry timing.
#[derive(Debug, Clone, Serialize)]
pub struct Observation {
    source: String,
    #[serde(flatten)]
    status: Status,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Status {
    Observed {
        sampled_at: String,
        age_ms: u64,
        ttl_ms: u64,
    },
    Unavailable {
        reason: UnavailableReason,
    },
    Unsupported {
        reason: UnsupportedReason,
    },
}

impl Observation {
    /// Preserve the actual sample time, age bound and source TTL (1–86,400,000 ms).
    /// Age can meet or exceed the TTL.
    pub fn observed(
        source: impl AsRef<str>,
        sampled_at: impl AsRef<str>,
        age_ms: u64,
        ttl_ms: u64,
    ) -> Result<Self, Invalid> {
        if age_ms > MAX_INTEGER || !(1..=86_400_000).contains(&ttl_ms) {
            return Err(Invalid("invalid age or TTL"));
        }
        Ok(Self {
            source: id(source)?,
            status: Status::Observed {
                sampled_at: utc(sampled_at)?,
                age_ms,
                ttl_ms,
            },
        })
    }

    pub fn unavailable(
        source: impl AsRef<str>,
        reason: UnavailableReason,
    ) -> Result<Self, Invalid> {
        Ok(Self {
            source: id(source)?,
            status: Status::Unavailable { reason },
        })
    }

    pub fn unsupported(
        source: impl AsRef<str>,
        reason: UnsupportedReason,
    ) -> Result<Self, Invalid> {
        Ok(Self {
            source: id(source)?,
            status: Status::Unsupported { reason },
        })
    }

    pub fn is_observed(&self) -> bool {
        matches!(self.status, Status::Observed { .. })
    }
}

/// An observed verdict. Unknown means the sample was inconclusive.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    Healthy,
    Degraded,
    Unhealthy,
    Unknown,
}

/// Declaration order matches lexicographic order of the protocol keys.
#[derive(Debug, Clone, Copy, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    CpuLimitMillicores,
    CpuUsageMillicores,
    MemoryLimitBytes,
    MemoryUsedBytes,
}

/// The required keys for every resource in a complete resources reply.
pub const METRICS: [Metric; 4] = [
    Metric::CpuLimitMillicores,
    Metric::CpuUsageMillicores,
    Metric::MemoryLimitBytes,
    Metric::MemoryUsedBytes,
];

/// One checked record. Supply values exactly when its observation is observed.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    resource_id: String,
    observation: Observation,
    #[serde(flatten)]
    fields: Fields,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
enum Fields {
    Inventory {
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Health {
        #[serde(skip_serializing_if = "Option::is_none")]
        health: Option<Health>,
    },
    Resource {
        metric: Metric,
        #[serde(skip_serializing_if = "Option::is_none")]
        value: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        window_ms: Option<u64>,
    },
}

impl Item {
    /// Observed inventory requires a kind ID and permits a display label of
    /// at most 128 UTF-8 bytes without control characters.
    pub fn inventory(
        resource_id: impl AsRef<str>,
        observation: Observation,
        kind: Option<&str>,
        label: Option<&str>,
    ) -> Result<Self, Invalid> {
        if observation.is_observed() != kind.is_some()
            || label
                .is_some_and(|l| kind.is_none() || l.len() > 128 || l.chars().any(char::is_control))
        {
            return Err(Invalid("invalid inventory kind or label"));
        }
        Ok(Self {
            resource_id: id(resource_id)?,
            observation,
            fields: Fields::Inventory {
                kind: kind.map(id).transpose()?,
                label: label.map(str::to_owned),
            },
        })
    }

    pub fn health(
        resource_id: impl AsRef<str>,
        observation: Observation,
        health: Option<Health>,
    ) -> Result<Self, Invalid> {
        if observation.is_observed() != health.is_some() {
            return Err(Invalid("health does not match observation"));
        }
        Ok(Self {
            resource_id: id(resource_id)?,
            observation,
            fields: Fields::Health { health },
        })
    }

    /// Use the metric's unit. Only observed CPU usage requires a positive
    /// trailing sampling window ending at the sample time.
    pub fn resource(
        resource_id: impl AsRef<str>,
        metric: Metric,
        observation: Observation,
        value: Option<u64>,
        window_ms: Option<u64>,
    ) -> Result<Self, Invalid> {
        if observation.is_observed() != value.is_some()
            || value.is_some_and(|v| v > MAX_INTEGER)
            || window_ms.is_some() != (metric == Metric::CpuUsageMillicores && value.is_some())
            || window_ms.is_some_and(|w| !(1..=MAX_INTEGER).contains(&w))
        {
            return Err(Invalid("invalid metric value or window"));
        }
        Ok(Self {
            resource_id: id(resource_id)?,
            observation,
            fields: Fields::Resource {
                metric,
                value,
                window_ms,
            },
        })
    }

    fn key(&self) -> (&str, Option<Metric>) {
        let metric = match self.fields {
            Fields::Resource { metric, .. } => Some(metric),
            _ => None,
        };
        (&self.resource_id, metric)
    }
}

/// Collection coverage and its corresponding reason, independent of freshness.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(into = "CoverageFields")]
pub enum Coverage {
    Complete,
    /// Partial because some membership or applicable keys could not be established.
    SourcePartial,
    /// Partial because a provider limit was reached.
    LimitReached,
    /// Enumeration failed. Requires unavailable membership and no items.
    Unavailable,
}

impl Coverage {
    fn check_membership(self, observation: &Observation, has_items: bool) -> Result<(), Invalid> {
        if matches!(observation.status, Status::Unsupported { .. })
            || (self == Coverage::Complete && !observation.is_observed())
            || (self == Coverage::Unavailable && (observation.is_observed() || has_items))
        {
            return Err(Invalid("inconsistent membership or coverage"));
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct CoverageFields {
    coverage: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

impl From<Coverage> for CoverageFields {
    fn from(value: Coverage) -> Self {
        let (coverage, reason) = match value {
            Coverage::Complete => ("complete", None),
            Coverage::SourcePartial => ("partial", Some("source_partial")),
            Coverage::LimitReached => ("partial", Some("limit_reached")),
            Coverage::Unavailable => ("unavailable", Some("source_unavailable")),
        };
        Self { coverage, reason }
    }
}

/// A single inventory, health or resources reply.
#[derive(Debug, Clone, Serialize)]
pub struct Collection {
    version: u16,
    identity: Identity,
    served_at: String,
    scope: Scope,
    #[serde(flatten)]
    coverage: Coverage,
    observation: Observation,
    items: Vec<Item>,
}

impl Collection {
    /// Supply only authorized records for one route. Membership may be observed
    /// or unavailable. Complete coverage requires observed membership and all
    /// four metric keys per enumerated resource on the resources route.
    ///
    /// Checks every record for route consistency, scope and unique keys before
    /// retaining the first 256 in lexicographic key order. Truncation sets
    /// partial coverage with reason `limit_reached`.
    pub fn new(
        identity: Identity,
        served_at: impl AsRef<str>,
        scope: Scope,
        coverage: Coverage,
        observation: Observation,
        mut items: Vec<Item>,
    ) -> Result<Self, Invalid> {
        let served_at = utc(served_at)?;
        coverage.check_membership(&observation, !items.is_empty())?;
        if let Some(first) = items.first() {
            let route = std::mem::discriminant(&first.fields);
            if items.iter().any(|item| {
                std::mem::discriminant(&item.fields) != route || !scope.allows(&item.resource_id)
            }) {
                return Err(Invalid("mixed routes or out-of-scope record"));
            }
        }
        items.sort_unstable_by(|a, b| a.key().cmp(&b.key()));
        if items.windows(2).any(|pair| pair[0].key() == pair[1].key()) {
            return Err(Invalid("duplicate record key"));
        }
        // Within a resource, distinct metric keys exhaust the closed set at four.
        if coverage == Coverage::Complete
            && items
                .first()
                .is_some_and(|i| matches!(i.fields, Fields::Resource { .. }))
            && items
                .chunk_by(|a, b| a.resource_id == b.resource_id)
                .any(|group| group.len() != METRICS.len())
        {
            return Err(Invalid("incomplete resource metric set"));
        }
        Ok(Self {
            version: 1,
            identity,
            served_at,
            scope,
            coverage,
            observation,
            items,
        }
        .with_limit(256))
    }

    /// Apply a stricter record budget. Only actual truncation changes coverage.
    #[must_use]
    pub fn with_limit(mut self, limit: usize) -> Self {
        if self.items.len() > limit {
            self.items.truncate(limit);
            self.coverage = Coverage::LimitReached;
        }
        self
    }
}

/// Read-profile failures. The provider remains responsible for HTTP headers.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    Unauthenticated,
    Forbidden,
    RouteNotFound,
    UnsupportedCapability,
    MethodNotAllowed,
    UnsupportedVersion,
    RateLimited,
    InternalError,
    Unavailable,
}

impl ErrorCode {
    pub fn status(self) -> u16 {
        match self {
            Self::InvalidRequest => 400,
            Self::Unauthenticated => 401,
            Self::Forbidden => 403,
            Self::RouteNotFound | Self::UnsupportedCapability => 404,
            Self::MethodNotAllowed => 405,
            Self::UnsupportedVersion => 406,
            Self::RateLimited => 429,
            Self::InternalError => 500,
            Self::Unavailable => 503,
        }
    }

    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::InternalError | Self::Unavailable
        )
    }
}

/// A complete error envelope carrying only the code, opaque ID and retry flag.
#[derive(Debug, Clone, Serialize)]
pub struct ReadError {
    error: ErrorBody,
}

#[derive(Debug, Clone, Serialize)]
struct ErrorBody {
    code: ErrorCode,
    request_id: String,
    retryable: bool,
}

impl ReadError {
    /// Supply an opaque provider-generated request ID for correlation.
    pub fn new(code: ErrorCode, request_id: impl AsRef<str>) -> Result<Self, Invalid> {
        Ok(Self {
            error: ErrorBody {
                code,
                request_id: id(request_id)?,
                retryable: code.retryable(),
            },
        })
    }
}

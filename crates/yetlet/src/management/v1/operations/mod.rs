//! Checked operation envelopes for Management v1. No transport or automatic replay.
//!
//! The caller pins the approved origin and principal, verifies local authorization,
//! checks action payloads against its schema and records approval and initiation
//! evidence before submit. Discover the current run before recovering status.
//! A receipt never substitutes for independent observation of application.

use super::{Identity, Scope, client, id};
use Error::Invalid;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wire::{fields, millis, text};

mod receipt;
mod wire;
pub use receipt::{Admission, Effect, Receipt, State};

/// Operation failures are separate from read-profile errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Mismatch,
    RunChanged,
    OutOfScope,
    Stale,
    Remote {
        code: ErrorCode,
        request_id: String,
        retryable: bool,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "invalid operation envelope",
            Self::Mismatch => "operation binding mismatch",
            Self::RunChanged => "provider run changed",
            Self::OutOfScope => "operation outside advertised scope",
            Self::Stale => "invalid operation freshness",
            Self::Remote { .. } => "remote operation error",
        })
    }
}
impl std::error::Error for Error {}

impl From<super::Invalid> for Error {
    fn from(_: super::Invalid) -> Self {
        Invalid
    }
}

impl From<client::DecodeError> for Error {
    fn from(_: client::DecodeError) -> Self {
        Invalid
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    Unauthenticated,
    Forbidden,
    RouteNotFound,
    UnsupportedCapability,
    OperationNotFound,
    MethodNotAllowed,
    UnsupportedVersion,
    OperationConflict,
    PreviewExpired,
    PreconditionFailed,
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
            Self::RouteNotFound | Self::UnsupportedCapability | Self::OperationNotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::UnsupportedVersion => 406,
            Self::OperationConflict | Self::PreviewExpired | Self::PreconditionFailed => 409,
            Self::RateLimited => 429,
            Self::InternalError => 500,
            Self::Unavailable => 503,
        }
    }

    /// Retryability applies to bounded reads only.
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::InternalError | Self::Unavailable
        )
    }
}

/// Explicit UTC time and local freshness bound. No system clock is consulted.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    now: u64,
    max_age_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Action {
    extension_id: String,
    action_id: String,
    action_version: u16,
}

impl Action {
    fn new(extension: &str, action: &str, version: u16) -> Result<Self, Error> {
        if version == 0 || !extension.contains('.') {
            return Err(Invalid);
        }
        Ok(Self {
            extension_id: id(extension)?,
            action_id: id(action)?,
            action_version: version,
        })
    }

    fn read(v: &Value) -> Result<Self, Error> {
        let version =
            u16::try_from(v["action_version"].as_u64().ok_or(Invalid)?).map_err(|_| Invalid)?;
        Self::new(text(v, "extension_id")?, text(v, "action_id")?, version)
    }
}

/// The exact extension, action, independent action major and resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    #[serde(flatten)]
    action: Action,
    resource_id: String,
}

impl Target {
    pub fn new(extension: &str, action: &str, version: u16, resource: &str) -> Result<Self, Error> {
        Ok(Self {
            action: Action::new(extension, action, version)?,
            resource_id: id(resource)?,
        })
    }
    pub fn extension_id(&self) -> &str {
        &self.action.extension_id
    }
    pub fn action_id(&self) -> &str {
        &self.action.action_id
    }
    pub fn action_version(&self) -> u16 {
        self.action.action_version
    }
    pub fn resource_id(&self) -> &str {
        &self.resource_id
    }
}

#[derive(Debug, Clone)]
pub struct Grant {
    action: Action,
    submit: Option<Scope>,
    status: Scope,
}

impl Grant {
    pub fn extension_id(&self) -> &str {
        &self.action.extension_id
    }
    pub fn action_id(&self) -> &str {
        &self.action.action_id
    }
    pub fn action_version(&self) -> u16 {
        self.action.action_version
    }
    pub fn status_scope(&self) -> &Scope {
        &self.status
    }
    pub fn submit_scope(&self) -> Option<&Scope> {
        self.submit.as_ref()
    }
}

/// Validated provider advertisement. No local authority is implied.
#[derive(Debug, Clone)]
pub struct Discovery {
    identity: Identity,
    served: u64,
    grants: Vec<Grant>,
}

fn scope(v: &Value) -> Result<Scope, Error> {
    fields(v, &["mode", "resource_ids"])?;
    Ok(client::scope(v)?)
}

/// Decode the identity reply against the negotiated execution. A read-only
/// provider without operation declarations grants no actions.
pub fn discovery(
    status: u16,
    bytes: &[u8],
    expected: &Identity,
    timing: Timing,
) -> Result<Discovery, Error> {
    let v = wire::body(status, bytes, &[200])?;
    fields(
        &v,
        &[
            "version",
            "identity",
            "served_at",
            "capabilities",
            "operations",
        ],
    )?;
    wire::identity(&v["identity"], expected)?;
    let read = client::discovery_value(&v, expected)?;
    for cap in v["capabilities"].as_array().ok_or(Invalid)? {
        fields(cap, &["id", "versions", "scope"])?;
        fields(&cap["scope"], &["mode", "resource_ids"])?;
    }
    let served = millis(&read.served_at)?;
    timing.check(served)?;
    let mut grants: Vec<Grant> = Vec::new();
    if let Some(ops) = v.get("operations") {
        let entries = ops.as_array().ok_or(Invalid)?;
        if entries.len() > 16 {
            return Err(Invalid);
        }
        for g in entries {
            fields(
                g,
                &[
                    "extension_id",
                    "action_id",
                    "action_version",
                    "submit_scope",
                    "status_scope",
                ],
            )?;
            let action = Action::read(g)?;
            let status = scope(&g["status_scope"])?;
            let submit = g.get("submit_scope").map(scope).transpose()?;
            if grants.iter().any(|other| other.action == action)
                || submit.as_ref().is_some_and(|s| match s.resource_ids() {
                    None => status.resource_ids().is_some(),
                    Some(ids) => ids.iter().any(|r| !status.allows(r)),
                })
            {
                return Err(Invalid);
            }
            grants.push(Grant {
                action,
                submit,
                status,
            });
        }
    }
    Ok(Discovery {
        identity: read.identity,
        served,
        grants,
    })
}

impl Discovery {
    /// Provider offers only. Select an exact major supported by your adapter.
    pub fn operations(&self) -> &[Grant] {
        &self.grants
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn allows_submit(&self, target: &Target) -> bool {
        self.grants.iter().any(|g| {
            g.action == target.action
                && g.submit
                    .as_ref()
                    .is_some_and(|s| s.allows(&target.resource_id))
        })
    }

    pub fn allows_status(&self, target: &Target) -> bool {
        self.grants
            .iter()
            .any(|g| g.action == target.action && g.status.allows(&target.resource_id))
    }

    fn check(&self, op: &Operation, timing: Timing, submit: bool) -> Result<(), Error> {
        timing.check(self.served)?;
        if !op.same_provider(&self.identity) {
            return Err(Error::Mismatch);
        }
        if submit && op.initiator.run_id() != self.identity.run_id() {
            return Err(Error::RunChanged);
        }
        if !self.allows_status(&op.target) || submit && !self.allows_submit(&op.target) {
            return Err(Error::OutOfScope);
        }
        Ok(())
    }

    fn envelope(&self, v: &Value, target: &Target, timing: Timing) -> Result<u64, Error> {
        wire::identity(&v["identity"], &self.identity)?;
        if v["version"].as_u64() != Some(1)
            || Action::read(v)? != target.action
            || text(v, "resource_id")? != target.resource_id
        {
            return Err(Error::Mismatch);
        }
        let served = millis(text(v, "served_at")?)?;
        timing.check(served)?;
        Ok(served)
    }

    /// Bind the provider's response to the original preview request. The
    /// application checks the preview contents and any action-specific echoes.
    pub fn preview(
        &self,
        status: u16,
        bytes: &[u8],
        target: &Target,
        request: &Request,
        timing: Timing,
    ) -> Result<Preview, Error> {
        let v = wire::body(status, bytes, &[200])?;
        fields(
            &v,
            &[
                "version",
                "identity",
                "served_at",
                "extension_id",
                "action_id",
                "action_version",
                "resource_id",
                "operation_id",
                "preview",
                "expires_at",
            ],
        )?;
        let served = self.envelope(&v, target, timing)?;
        let operation = Operation::new(&self.identity, target, text(&v, "operation_id")?)?;
        self.check(&operation, timing, true)?;
        let expires = millis(text(&v, "expires_at")?)?;
        if expires <= served || expires - served > 300_000 {
            return Err(Invalid);
        }
        if timing.now >= expires {
            return Err(Error::Stale);
        }
        Ok(Preview {
            operation,
            request: request.clone(),
            fields: v["preview"].as_object().ok_or(Invalid)?.clone(),
            served,
            expires,
        })
    }
}

/// Correlation evidence. Keep the trusted origin and principal alongside it.
#[derive(Debug, Clone, Serialize)]
pub struct Operation {
    initiator: Identity,
    target: Target,
    operation_id: String,
}

impl Operation {
    /// Reconstruct only from a trusted record of the original preview.
    pub fn new(initiator: &Identity, target: &Target, operation_id: &str) -> Result<Self, Error> {
        Ok(Self {
            initiator: initiator.clone(),
            target: target.clone(),
            operation_id: id(operation_id)?,
        })
    }
    pub fn initiator(&self) -> &Identity {
        &self.initiator
    }
    pub fn target(&self) -> &Target {
        &self.target
    }
    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }

    fn same_provider(&self, other: &Identity) -> bool {
        self.initiator.application_id() == other.application_id()
            && self.initiator.group_id() == other.group_id()
            && self.initiator.instance_id() == other.instance_id()
    }
}

/// A preview POST body. Action adapters own the two objects' schemas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    parameters: Map<String, Value>,
    preconditions: Map<String, Value>,
}

impl Request {
    /// Request numbers must be exact integers between −(2⁵³ − 1) and 2⁵³ − 1.
    /// Decimal points, exponents and negative zero are rejected before decoding.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        wire::request_numbers(bytes)?;
        let v = client::json::parse(bytes)?;
        if v.as_object().ok_or(Invalid)?.len() != 2 {
            return Err(Invalid);
        }
        let request = Self {
            parameters: v["parameters"].as_object().ok_or(Invalid)?.clone(),
            preconditions: v["preconditions"].as_object().ok_or(Invalid)?.clone(),
        };
        if serde_json::to_vec(&request).map_err(|_| Invalid)?.len() > client::BODY_LIMIT {
            return Err(Invalid);
        }
        Ok(request)
    }

    pub fn parameters(&self) -> &Map<String, Value> {
        &self.parameters
    }
    pub fn preconditions(&self) -> &Map<String, Value> {
        &self.preconditions
    }
}

#[derive(Debug, Clone)]
pub struct Preview {
    operation: Operation,
    request: Request,
    fields: Map<String, Value>,
    served: u64,
    expires: u64,
}

impl Preview {
    pub fn operation(&self) -> &Operation {
        &self.operation
    }
    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }

    /// Call only after explicit approval of this exact preview and inputs.
    /// Use the returned operation for routing and serialize the body immediately.
    pub fn confirm(
        &self,
        current: &Discovery,
        reviewed: &Request,
        operation_id: &str,
        timing: Timing,
    ) -> Result<Confirmation, Error> {
        current.check(&self.operation, timing, true)?;
        timing.check(self.served)?;
        if timing.now >= self.expires {
            return Err(Error::Stale);
        }
        if operation_id != self.operation.operation_id || reviewed != &self.request {
            return Err(Error::Mismatch);
        }
        let confirmation = Confirmation {
            operation: self.operation.clone(),
            request: self.request.clone(),
            confirm: true,
            served: self.served,
            expires: self.expires,
        };
        if serde_json::to_vec(&confirmation)
            .map_err(|_| Invalid)?
            .len()
            > client::BODY_LIMIT
        {
            return Err(Invalid);
        }
        Ok(confirmation)
    }
}

/// Approved submit body. Journal the operation separately before sending.
#[derive(Debug, Serialize)]
pub struct Confirmation {
    #[serde(skip)]
    operation: Operation,
    #[serde(flatten)]
    request: Request,
    confirm: bool,
    #[serde(skip)]
    served: u64,
    #[serde(skip)]
    expires: u64,
}

impl Confirmation {
    pub fn operation(&self) -> &Operation {
        &self.operation
    }
}

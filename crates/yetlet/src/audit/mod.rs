//! Structured audit event values for application-owned history on native and Wasm targets.
//!
//! The application selects trusted, non-secret metadata, typed payloads and
//! recording time, and owns authorization, persistence, transaction boundaries
//! and commit confirmation. A constructed event is a caller declaration,
//! without an implicit write or acknowledgment. Validate the privacy of each
//! selected field before construction and each explicit readback projection.
//! Treat client-supplied events as untrusted input at the receiving application's
//! authority boundary; structural validity does not establish provenance.
//!
//! ```
//! use yetlet::audit::{AuditEvent, AuditFields, AuditOutcome};
//!
//! let event = AuditEvent::new(AuditFields {
//!     actor: "local_operator",
//!     action: "change_limit",
//!     target: "intake_policy",
//!     outcome: AuditOutcome::Committed,
//!     correlation: Some("policy:2"),
//!     recorded_at_unix_seconds: 1_700_000_000,
//! }, (3_u32, 8_u32)).unwrap();
//! assert_eq!(event.fields().outcome.as_str(), "committed");
//! assert_eq!(*event.payload(), (3, 8));
//! // The application writes the selected fields and payload within its own
//! // transaction; the event itself does not establish a successful commit.
//! ```

use std::fmt;

const MAX_CODE_BYTES: usize = 64;
const MAX_CORRELATION_BYTES: usize = 128;

/// A caller-declared operation disposition, with exact stable text codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditOutcome {
    /// Confirmed application effect (meaningful for a candidate record after
    /// its application-owned transaction commits).
    Committed,
    /// Definitive refusal without the selected effect.
    Rejected,
    /// Definite failed outcome at the application-selected boundary.
    Failed,
    /// The application cannot establish the outcome; reconciliation is needed.
    Unknown,
}

impl AuditOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }

    /// Decode an exact stored disposition code. Unknown input is a validation
    /// error; only the explicit `unknown` code denotes uncertainty.
    pub fn parse(value: &str) -> Result<Self, AuditError> {
        match value {
            "committed" => Ok(Self::Committed),
            "rejected" => Ok(Self::Rejected),
            "failed" => Ok(Self::Failed),
            "unknown" => Ok(Self::Unknown),
            _ => Err(AuditError::InvalidOutcome),
        }
    }
}

/// Finite, input-free structural validation errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditError {
    InvalidActor,
    InvalidAction,
    InvalidTarget,
    InvalidCorrelation,
    InvalidOutcome,
}

impl fmt::Display for AuditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidActor => "invalid audit actor code",
            Self::InvalidAction => "invalid audit action code",
            Self::InvalidTarget => "invalid audit target code",
            Self::InvalidCorrelation => "invalid audit correlation",
            Self::InvalidOutcome => "invalid audit outcome code",
        })
    }
}

impl std::error::Error for AuditError {}

/// Borrowed metadata for construction or exact comparison. Constructing this
/// view itself performs no validation; use [`AuditEvent::new`] for bounded,
/// owned metadata. The application controls the meaning/trust of the codes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AuditFields<'a> {
    pub actor: &'a str,
    pub action: &'a str,
    pub target: &'a str,
    pub outcome: AuditOutcome,
    pub correlation: Option<&'a str>,
    /// Caller-selected recording time in signed Unix seconds.
    pub recorded_at_unix_seconds: i64,
}

impl fmt::Debug for AuditFields<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuditFields { .. }")
    }
}

fn code_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

fn valid_code(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_CODE_BYTES && value.bytes().all(code_byte)
}

fn valid_correlation(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_CORRELATION_BYTES
        && value
            .bytes()
            .all(|byte| code_byte(byte) || matches!(byte, b':' | b'/'))
}

/// A bounded, owned structured event and its application-selected payload.
/// Metadata validation checks shape only, not identity, privacy, authority,
/// recording time accuracy, transaction success or payload contents. Explicit
/// application projections and persistence policies determine disclosure
/// and delivery. No serialization of the fields or payload is automatic.
pub struct AuditEvent<P> {
    actor: String,
    action: String,
    target: String,
    outcome: AuditOutcome,
    correlation: Option<String>,
    recorded_at_unix_seconds: i64,
    payload: P,
}

impl<P> fmt::Debug for AuditEvent<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuditEvent { .. }")
    }
}

impl<P> AuditEvent<P> {
    /// Validate all metadata before copying the fields. Codes accept 1–64
    /// ASCII alphanumerics, underscores, hyphens and periods. Optional
    /// correlation accepts 1–128 such bytes, also allowing colon and slash.
    /// Neither construction nor the declared outcome performs a commit.
    pub fn new(fields: AuditFields<'_>, payload: P) -> Result<Self, AuditError> {
        if !valid_code(fields.actor) {
            return Err(AuditError::InvalidActor);
        }
        if !valid_code(fields.action) {
            return Err(AuditError::InvalidAction);
        }
        if !valid_code(fields.target) {
            return Err(AuditError::InvalidTarget);
        }
        if fields
            .correlation
            .is_some_and(|value| !valid_correlation(value))
        {
            return Err(AuditError::InvalidCorrelation);
        }
        Ok(Self {
            actor: fields.actor.to_owned(),
            action: fields.action.to_owned(),
            target: fields.target.to_owned(),
            outcome: fields.outcome,
            correlation: fields.correlation.map(str::to_owned),
            recorded_at_unix_seconds: fields.recorded_at_unix_seconds,
            payload,
        })
    }

    /// Borrow the validated metadata for explicit application use. Exact
    /// equality on the view supports app-selected readback expectations.
    pub fn fields(&self) -> AuditFields<'_> {
        AuditFields {
            actor: &self.actor,
            action: &self.action,
            target: &self.target,
            outcome: self.outcome,
            correlation: self.correlation.as_deref(),
            recorded_at_unix_seconds: self.recorded_at_unix_seconds,
        }
    }

    pub fn payload(&self) -> &P {
        &self.payload
    }
}

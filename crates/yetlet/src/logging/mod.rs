//! Experimental, opt-in native structured logging.
//!
//! Applications own the tracing subscriber, filters and choice of safe fields.
//! This layer does not install a subscriber or change other layers' filters.
mod capture;
mod delivery;
mod record;

pub use capture::{CaptureSnapshot, CaptureStatus, LoggingLayer};
pub use delivery::{
    LogSink, Logging, LoggingError, LoggingOwner, LoggingStatus, SinkError, SinkFailure,
    SinkLimits, SinkSnapshot, SinkSpec, WriteOutcome,
};
pub use record::{CaptureError, FieldPolicy, LogIdentity, RecordLimits};

#[cfg(test)]
mod tests;

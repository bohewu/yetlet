//! Read-only snapshots for the independent `management.managed-node` v1 extension.
//!
//! Check local access and current discovery before displaying a returned row.
//! These observations do not grant authority or establish application. A verifier
//! can lag the runtime. Correlate the **entire** observed publication key for
//! applied and verified stages on the same node and run. Require fresh samples
//! for membership, row and both stages using [Observation::freshness], and
//! independently verify live behavior. Missing keys never establish a match.

use super::{
    MAX_INTEGER, Status,
    client::{self, Collection, DecodeError, Discovery, Observation},
    id, utc,
};
use DecodeError::Invalid;
use serde_json::Value;
use std::collections::BTreeSet;

/// Capability ID used to select the independently versioned read route.
pub const ID: &str = "management.managed-node";

/// A scoped resource. Only an observed row has state.
#[derive(Debug, Clone)]
pub struct Node {
    pub resource_id: String,
    pub observation: Observation,
    pub state: Option<NodeState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standalone,
    Managed,
}

/// Current ownership and independently sampled stages, which may disagree.
#[derive(Debug, Clone)]
pub struct NodeState {
    pub mode: Mode,
    pub owner_id: String,
    pub ownership_epoch: u64,
    pub desired: Stage,
    pub committed: Stage,
    pub applied: Stage,
    pub verified: Stage,
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub observation: Observation,
    /// Absent for both unavailable and unsupported observations.
    pub publication: Option<Publication>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    pub revision: u64,
    pub content_identity: String,
    /// Wire `ownership_epoch` at publication, possibly before a handoff.
    pub publication_epoch: u64,
    /// Absent only on the revision-zero baseline.
    pub operation_id: Option<String>,
}

// The baseline reader keeps treating extension fields as additive. On this
// route, reject misplaced state even inside an identity, scope or observation.
const STATE: &[&str] = &[
    "owner_id",
    "ownership_epoch",
    "desired",
    "committed",
    "applied",
    "verified",
    "revision",
    "content_identity",
    "operation_id",
];

fn no_state(value: &Value) -> Result<(), DecodeError> {
    if STATE.iter().any(|name| value.get(*name).is_some()) {
        return Err(Invalid);
    }
    Ok(())
}

fn fields(value: &Value, allowed: &[&str]) -> Result<(), DecodeError> {
    for (name, field) in value.as_object().ok_or(Invalid)? {
        let key = name.as_str();
        if (STATE.contains(&key) || client::json::KNOWN.contains(&key))
            && (field.is_null() || !allowed.contains(&key))
        {
            return Err(Invalid);
        }
    }
    Ok(())
}

fn checked_sample(
    value: &Value,
    sample: super::Observation,
    served: &str,
) -> Result<Observation, DecodeError> {
    no_state(value)?;
    if let Status::Observed { sampled_at, .. } = &sample.status
        && sampled_at.as_str() > served
    {
        return Err(Invalid);
    }
    Ok(Observation::checked(sample))
}

fn epoch(v: &Value, limit: u64) -> Result<u64, DecodeError> {
    v["ownership_epoch"]
        .as_u64()
        .filter(|n| (1..=limit).contains(n))
        .ok_or(Invalid)
}

fn stage(v: &Value, current_epoch: u64, served: &str) -> Result<Stage, DecodeError> {
    let sample = client::observation(&v["observation"])?;
    let publication = if sample.is_observed() {
        fields(
            v,
            &[
                "observation",
                "revision",
                "content_identity",
                "ownership_epoch",
                "operation_id",
            ],
        )?;
        let revision = v["revision"]
            .as_u64()
            .filter(|n| *n <= MAX_INTEGER)
            .ok_or(Invalid)?;
        let operation_id = v
            .get("operation_id")
            .map(|value| id(value.as_str().ok_or(Invalid)?).map_err(DecodeError::from))
            .transpose()?;
        if (revision == 0) != operation_id.is_none() {
            return Err(Invalid);
        }
        Some(Publication {
            revision,
            content_identity: id(v["content_identity"].as_str().ok_or(Invalid)?)?,
            publication_epoch: epoch(v, current_epoch)?,
            operation_id,
        })
    } else {
        fields(v, &["observation"])?;
        None
    };
    Ok(Stage {
        observation: checked_sample(&v["observation"], sample, served)?,
        publication,
    })
}

fn node(v: &Value, served: &str) -> Result<Node, DecodeError> {
    let sample = client::observation(&v["observation"])?;
    let state = if sample.is_observed() {
        fields(
            v,
            &[
                "resource_id",
                "observation",
                "mode",
                "owner_id",
                "ownership_epoch",
                "desired",
                "committed",
                "applied",
                "verified",
            ],
        )?;
        let ownership_epoch = epoch(v, MAX_INTEGER)?;
        Some(NodeState {
            mode: match v["mode"].as_str() {
                Some("standalone") => Mode::Standalone,
                Some("managed") => Mode::Managed,
                _ => return Err(Invalid),
            },
            owner_id: id(v["owner_id"].as_str().ok_or(Invalid)?)?,
            ownership_epoch,
            desired: stage(&v["desired"], ownership_epoch, served)?,
            committed: stage(&v["committed"], ownership_epoch, served)?,
            applied: stage(&v["applied"], ownership_epoch, served)?,
            verified: stage(&v["verified"], ownership_epoch, served)?,
        })
    } else {
        fields(v, &["resource_id", "observation"])?;
        None
    };
    Ok(Node {
        resource_id: id(v["resource_id"].as_str().ok_or(Invalid)?)?,
        observation: checked_sample(&v["observation"], sample, served)?,
        state,
    })
}

/// Decode the v1 extension route against discovery from this poll. The response
/// scope supersedes the advertised scope for wire validation. The caller still
/// restricts visibility to the approved principal, discovery and local grants.
pub fn decode(
    status: u16,
    bytes: &[u8],
    discovery: &Discovery,
) -> Result<Collection<Node>, DecodeError> {
    if !discovery
        .capability(ID)
        .is_some_and(|cap| cap.versions.contains(&1))
    {
        return Err(DecodeError::Incompatible);
    }
    let value = client::body(status, bytes)?;
    let header = client::collection_header(&value, &discovery.identity)?;
    no_state(&value)?;
    no_state(&value["identity"])?;
    no_state(&value["scope"])?;
    let served_at = utc(value["served_at"].as_str().ok_or(Invalid)?)?;
    header
        .coverage
        .check_membership(&header.membership, !header.items.is_empty())?;
    let observation = checked_sample(&value["observation"], header.membership, &served_at)?;
    let mut seen = BTreeSet::new();
    let mut items = Vec::with_capacity(header.items.len());
    for item in header.items {
        let row = node(item, &served_at)?;
        if !header.scope.allows(&row.resource_id) {
            return Err(DecodeError::OutOfScope);
        }
        if !seen.insert(row.resource_id.clone()) {
            return Err(Invalid);
        }
        items.push(row);
    }
    Ok(Collection {
        identity: header.identity,
        served_at,
        scope: header.scope,
        coverage: header.coverage,
        observation,
        items,
    })
}

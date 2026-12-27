use super::{
    Confirmation, Discovery, Error, Identity, Operation, Timing, fields, millis, text, wire,
};
use Error::Invalid;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// HTTP disposition, independent of whether the action already finished.
#[derive(Debug)]
pub enum Admission {
    New(Receipt),
    Duplicate(Receipt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Accepted,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Indeterminate,
}

impl State {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

/// Optional shared result vocabulary. Only apply it to actions declaring it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    None,
    Partial,
    Committed,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Receipt {
    operation: Operation,
    serving: Identity,
    state: State,
    submitted_at: String,
    updated_at: String,
    receipt_expires_at: Option<String>,
    result: Option<Map<String, Value>>,
}

impl Receipt {
    pub fn operation(&self) -> &Operation {
        &self.operation
    }
    pub fn serving(&self) -> &Identity {
        &self.serving
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn submitted_at(&self) -> &str {
        &self.submitted_at
    }
    pub fn updated_at(&self) -> &str {
        &self.updated_at
    }
    pub fn receipt_expires_at(&self) -> Option<&str> {
        self.receipt_expires_at.as_deref()
    }
    pub fn result(&self) -> Option<&Map<String, Value>> {
        self.result.as_ref()
    }

    /// Opt in to checking the effect profile. Active states have no result.
    /// Success in this profile establishes commitment only.
    pub fn effect(&self) -> Result<Option<Effect>, Error> {
        let Some(result) = &self.result else {
            return Ok(None);
        };
        let effect = match result.get("effect").and_then(Value::as_str) {
            Some("none") => Effect::None,
            Some("partial") => Effect::Partial,
            Some("committed") => Effect::Committed,
            Some("unknown") if self.state == State::Indeterminate => Effect::Unknown,
            _ => return Err(Invalid),
        };
        if self.state == State::Succeeded && effect != Effect::Committed {
            return Err(Invalid);
        }
        Ok(Some(effect))
    }

    fn follows(&self, old: &Self) -> bool {
        let op = &self.operation;
        let previous = &old.operation;
        op.same_provider(&previous.initiator)
            && op.initiator.run_id() == previous.initiator.run_id()
            && op.target == previous.target
            && op.operation_id == previous.operation_id
            && self.submitted_at == old.submitted_at
            && self.updated_at >= old.updated_at
            && match old.state {
                State::Accepted => true,
                State::Running => self.state != State::Accepted,
                State::Indeterminate => self.state == State::Indeterminate || self.state.terminal(),
                _ => {
                    self.state == old.state
                        && self.updated_at == old.updated_at
                        && self.receipt_expires_at == old.receipt_expires_at
                        && old.result.iter().flatten().all(|(key, value)| {
                            self.result.as_ref().and_then(|r| r.get(key)) == Some(value)
                        })
                }
            }
    }
}

impl Discovery {
    /// Check a submit response against the confirmed binding. The provider
    /// owns idempotency. An uncertain submit must be reconciled by status.
    pub fn submit(
        &self,
        status: u16,
        bytes: &[u8],
        confirmation: &Confirmation,
        timing: Timing,
    ) -> Result<Admission, Error> {
        let v = wire::body(status, bytes, &[200, 202])?;
        self.check(&confirmation.operation, timing, true)?;
        let receipt = self.receipt(v, &confirmation.operation, timing)?;
        if !(confirmation.served..confirmation.expires).contains(&millis(receipt.submitted_at())?) {
            return Err(Invalid);
        }
        Ok(if status == 202 {
            Admission::New(receipt)
        } else {
            Admission::Duplicate(receipt)
        })
    }

    /// Use current discovery with the original operation, even across restarts.
    /// Supply the last checked receipt when available to enforce continuity.
    pub fn status(
        &self,
        status: u16,
        bytes: &[u8],
        operation: &Operation,
        previous: Option<&Receipt>,
        timing: Timing,
    ) -> Result<Receipt, Error> {
        let v = wire::body(status, bytes, &[200])?;
        self.check(operation, timing, false)?;
        let receipt = self.receipt(v, operation, timing)?;
        if previous.is_some_and(|old| !receipt.follows(old)) {
            return Err(Error::Mismatch);
        }
        Ok(receipt)
    }

    fn receipt(&self, v: Value, operation: &Operation, timing: Timing) -> Result<Receipt, Error> {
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
                "status",
                "submitted_at",
                "updated_at",
                "receipt_expires_at",
                "result",
            ],
        )?;
        let served = self.envelope(&v, &operation.target, timing)?;
        if text(&v, "operation_id")? != operation.operation_id {
            return Err(Error::Mismatch);
        }
        let state: State = serde_json::from_value(Value::String(text(&v, "status")?.into()))
            .map_err(|_| Invalid)?;
        let submitted = text(&v, "submitted_at")?;
        let updated = text(&v, "updated_at")?;
        let update = millis(updated)?;
        if millis(submitted)? > update
            || update > served
            || state.terminal() != v.get("receipt_expires_at").is_some()
            || (state.terminal() || state == State::Indeterminate) != v.get("result").is_some()
        {
            return Err(Invalid);
        }
        let expires = if state.terminal() {
            let expiry = text(&v, "receipt_expires_at")?;
            if millis(expiry)? <= timing.now {
                return Err(Error::Stale);
            }
            Some(expiry.to_owned())
        } else {
            None
        };
        let result = v
            .get("result")
            .map(|r| r.as_object().cloned().ok_or(Invalid))
            .transpose()?;
        Ok(Receipt {
            operation: operation.clone(),
            serving: self.identity.clone(),
            state,
            submitted_at: submitted.into(),
            updated_at: updated.into(),
            receipt_expires_at: expires,
            result,
        })
    }
}

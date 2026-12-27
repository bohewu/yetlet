//! The existing parser enforces size, depth and unique keys throughout the tree.
use super::{Error, ErrorCode, Identity, Timing, client};
use Error::Invalid;
use serde_json::Value;

// Preserve exact input equality before serde_json can round a numeric token.
// Leave JSON syntax, duplicate keys and depth to the shared parser.
pub(super) fn request_numbers(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > client::BODY_LIMIT {
        return Err(Invalid);
    }
    let mut input = bytes.iter().copied().peekable();
    let mut quoted = false;
    while let Some(byte) = input.next() {
        match byte {
            b'"' => quoted = !quoted,
            b'\\' if quoted => {
                input.next();
            }
            b'-' if !quoted && input.peek() == Some(&b'0') => return Err(Invalid),
            b'0'..=b'9' if !quoted => {
                let mut magnitude = u64::from(byte - b'0');
                while let Some(digit) = input.next_if(u8::is_ascii_digit) {
                    magnitude = magnitude * 10 + u64::from(digit - b'0');
                    if magnitude > super::super::MAX_INTEGER {
                        return Err(Invalid);
                    }
                }
                if matches!(input.peek(), Some(b'.' | b'e' | b'E')) {
                    return Err(Invalid);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

impl Timing {
    /// Use the current UTC instant and an exclusive local age limit at each check.
    pub fn new(now: &str, max_age_ms: u64) -> Result<Self, Error> {
        if !(1..=super::super::MAX_INTEGER).contains(&max_age_ms) {
            return Err(Invalid);
        }
        Ok(Self {
            now: millis(now)?,
            max_age_ms,
        })
    }

    pub(super) fn check(self, served: u64) -> Result<(), Error> {
        match self.now.checked_sub(served) {
            Some(age) if age < self.max_age_ms => Ok(()),
            _ => Err(Error::Stale),
        }
    }
}

// Milliseconds from the start of year zero. Only differences are used.
pub(super) fn millis(s: &str) -> Result<u64, Error> {
    super::super::utc(s)?;
    let number = |range: std::ops::Range<usize>| s[range].parse::<u64>().unwrap();
    let year = number(0..4);
    let month = number(5..7);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = year * 365 + year.div_ceil(4) - year.div_ceil(100)
        + year.div_ceil(400)
        + [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month as usize - 1]
        + u64::from(leap && month > 2)
        + number(8..10)
        - 1;
    Ok(
        (((days * 24 + number(11..13)) * 60 + number(14..16)) * 60 + number(17..19)) * 1000
            + number(20..23),
    )
}

pub(super) fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, Error> {
    v[key].as_str().ok_or(Invalid)
}

pub(super) fn body(status: u16, bytes: &[u8], success: &[u16]) -> Result<Value, Error> {
    let v = client::json::parse(bytes)?;
    if success.contains(&status) {
        return Ok(v);
    }
    let e = &v["error"];
    if v.as_object().ok_or(Invalid)?.len() != 1 || e.as_object().ok_or(Invalid)?.len() != 3 {
        return Err(Invalid);
    }
    let code: ErrorCode =
        serde_json::from_value(Value::String(text(e, "code")?.into())).map_err(|_| Invalid)?;
    if code.status() != status || e["retryable"].as_bool() != Some(code.retryable()) {
        return Err(Invalid);
    }
    Err(Error::Remote {
        code,
        request_id: super::super::id(text(e, "request_id")?)?,
        retryable: code.retryable(),
    })
}

// Do not change the read profile's known-field set when both features are on.
const OPERATION_FIELDS: &[&str] = &[
    "operations",
    "extension_id",
    "action_id",
    "action_version",
    "submit_scope",
    "status_scope",
    "operation_id",
    "preview",
    "expires_at",
    "parameters",
    "preconditions",
    "confirm",
    "submitted_at",
    "updated_at",
    "receipt_expires_at",
    "result",
    "effect",
];

pub(super) fn fields(v: &Value, allowed: &[&str]) -> Result<(), Error> {
    for (k, field) in v.as_object().ok_or(Invalid)? {
        let key = k.as_str();
        if (client::json::KNOWN.contains(&key) || OPERATION_FIELDS.contains(&key))
            && (!allowed.contains(&key) || field.is_null())
        {
            return Err(Invalid);
        }
    }
    Ok(())
}

pub(super) fn identity(v: &Value, expected: &Identity) -> Result<(), Error> {
    fields(v, &["application_id", "group_id", "instance_id", "run_id"])?;
    if text(v, "application_id")? != expected.application_id()
        || text(v, "group_id")? != expected.group_id()
        || text(v, "instance_id")? != expected.instance_id()
    {
        return Err(Error::Mismatch);
    }
    if text(v, "run_id")? != expected.run_id() {
        return Err(Error::RunChanged);
    }
    Ok(())
}

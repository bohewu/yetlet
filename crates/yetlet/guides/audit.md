# Structured audit events (checkout-only)

The matching source checkout provides `yetlet::audit` on native and Wasm
targets behind the default-off `audit` feature. This additive API is outside
the published rc.9 contract. It has no additional dependencies. It composes
independently with native Config and diagnostic Logging, and with explicitly
selected Browser capabilities.

An application selects trusted, non-secret actor, action and target codes,
a disposition, optional correlation and a recording timestamp in signed
Unix seconds. `AuditEvent<P>` owns bounded metadata and the application's
typed payload; use `()` for a payload-free event.

```rust
use yetlet::audit::{AuditEvent, AuditFields, AuditOutcome};

let event = AuditEvent::new(
    AuditFields {
        actor: "local_operator",
        action: "change_limit",
        target: "intake_policy",
        outcome: AuditOutcome::Committed,
        correlation: Some("policy:2"),
        recorded_at_unix_seconds: 1_700_000_000,
    },
    (3_u32, 8_u32),
).unwrap();
assert_eq!(event.fields().outcome.as_str(), "committed");
assert_eq!(*event.payload(), (3, 8));
```

The codes accept 1–64 ASCII alphanumerics, underscores, hyphens and periods.
An optional correlation accepts 1–128 such bytes plus colon and slash.
Validation errors and wrapper Debug output omit the original field values
and payload. The constraints do not establish identity, authorization or
privacy; producers must select safe codes and explicit payloads. Applications
own storage, disclosure, retention and their own transaction policies.
An event's declared disposition describes the application's selected
outcome. A candidate committed-effect event has that meaning only after
the application confirms its transaction. There is no automatic write,
serialization, clock or delivery. Wasm applications can construct and compare
the same values locally. A receiving application must establish the provenance
and authority of client-supplied event facts before treating them as trusted
history.

Issue Tracker intake configuration and Modular Shop checkout configuration
both bind the event's fields and typed transition to their existing history
insert within the business transaction. Each reconstructs its expected
event from application-owned data and compares the stored metadata before
projecting its existing JSON history. See the
[structured event design](../../../docs/YT-317-STRUCTURED-AUDIT-EVENT-API-DESIGN.md)
for the complete contract and adoption. Use matching-checkout rustdoc for
API signatures. The [Wasm preferences sample](../../../examples/configuration-audit-wasm/README.md)
combines Audit with the portable revision feature and records local committed
effects in its in-memory store. A replaceable delivery sink remains deferred.

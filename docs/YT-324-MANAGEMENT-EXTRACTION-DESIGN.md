# YT-324 — Management v1 operation extraction assessment

The published read baseline is Yetlet `1.0.0-rc.10`. Management v1 is a
language-neutral protocol. The SDK's `management` provides portable read
values, and `management-client` adds checked read decoding. The [native
HTTPS reader](YT-321-HTTPS-ADAPTER-DESIGN.md) is a separate transport.
The shared read baseline covers version negotiation, identity, capability
discovery, inventory, health, resources and observation freshness.
The local `config-revision` feature provides application-owned typed intents
and previews. Wire authority and receipt recovery are outside its contract.
This assessment changes no published API, wire version, feature or dependency.

## Proven common behavior

| Capability | Isolated interoperability evidence | Extraction decision |
| --- | --- | --- |
| Read discovery and scope | The same reader handled scoped observations from a Rust provider and an independent Python standard-library provider. The Python provider's initial HTTP 200 resources payload was rejected as incomplete. A disposable variant used four explicit unsupported metrics and restored reachable results, without measured values. | Preserve the existing read wire and decoders. |
| Operation scope | Wrong-target and observer attempts were denied. Submit and status have separate grants, including authorized recovery status. | Share checked discovery and scope values. |
| Preview and confirmation | Both providers exercised reviewed enrollment/withdrawal v1 and publication/rollback v2. A prior-run enrollment approval was refused in a worker exercise. | Share envelope and binding checks. Leave typed payloads with action adapters. |
| Durable receipts | Both providers recorded single effects and recovered original IDs after an uncertain result and restart. A separate relay deliberately lost a response after observing upstream commitment. | Share response shapes, phases and correlation. |
| Application and return | The controlled workflows distinguished commit from applied state and independent behavior, restored old contents as a new revision, and returned local authority on current state. Python-only variants further exercised stalled application, simulated receipt expiry and post-admission revocation. | Consider typed managed-node observations after the common envelope. Keep lifecycle and reconciliation with providers. |

This evidence covers bounded, synthetic workflows. Production availability,
deployed migration and broader domain compatibility remain open.

## First extraction slice

Add a separate opt-in, transport-free Management v1 feature, tentatively
`management-operations`. Provide portable values and checked JSON using
the existing serialization stack. Reuse internal v1 identity, scope, size
and timestamp checks where suitable. Preserve the published read API and
feature graphs.

- **Discovery.** Check extension ID, action ID, action major and separate
  submit and status scopes. Submit scope must be contained in status scope.
  Status-only access is valid. An absent or incompatible declaration leaves
  the action unavailable. Read grants confer no operation grants.
- **Preview and confirmation.** Check application, group, instance, resource,
  extension, action, action major and provider-issued opaque operation ID.
  A preview identifies the initiating run, reviewed inputs and preconditions.
  Require explicit confirmation of that binding on the same current run and
  before expiry. Validate `served_at`, bounded preview lifetime and freshness.
  Separate preview, confirmation, submit acknowledgement and status shapes.
  Check required fields and reject phase-inappropriate fields.
- **Receipts.** Check submission and update times, stage-specific expiry and
  result requirements. Keep accepted, running, succeeded, failed, cancelled
  and indeterminate distinct. Preserve none, partial, committed and unknown
  effects. Constrain `submitted_at`, `updated_at` and present retention expiry
  to the applicable phase and ordering. An established success means a
  durable effect, such as commitment of a configuration revision. Applied
  state is separate.
  Preserve original submission time and terminal phase across later reads.
- **Errors.** Use new action-specific checked errors outside existing read
  enums, preserving exhaustive matching. Carry code, request ID and
  retryability. Distinguish denied, missing, conflict, preview expiry and
  precondition failure. An unfamiliar error never authorizes an operation.

Give the checks explicit time and freshness inputs. Tolerate unknown
additive response fields within existing payload bounds. Keep incompatible
majors unavailable without enabling writes, and preserve baseline reads.
Preserve the existing HTTPS outcomes. Preview returns 200, new admission
returns 202, an exact admitted duplicate returns 200, and retained status
returns 200. Callers pair the status code with phase-specific decoded payload
checks. The shared types do not perform HTTP I/O.
Transport, request routing, credentials, retry policy, approval UI and
storage stay application-owned. Provider-specific payload validation stays
with typed action adapters. The SDK does not supply a generic schema engine.

## Follow-on managed-node observations

After generic envelope qualification, evaluate typed
`management.managed-node` v1 readback. Correlate each stage to current
target and original operation identity. Keep current ownership epoch
separate from the publication epoch. Decode desired, committed, applied and
verified stages separately. Allow explicitly unsupported verification and
use an independent live probe for effect evidence. Providers retain
authorization, persistence, fences, idempotency records, route validation
and domain behavior. Certificate, traffic, agent and identity operations
remain outside this candidate.

After an interrupted submit, discover the current serving run and look up
the original provider, target, version, action and operation ID. Validate
the status response against that current run while retaining the initiation
run. A changed run expires an unsubmitted preview without invalidating a
durable receipt. A lost response or missing, denied, expired or indeterminate
receipt requires scoped status reconciliation or independent provider
evidence before considering a new decision. Retryability permits bounded
caller-owned status reads, never automatic replay of an uncertain submit.

## Acceptance for a separate implementation

1. Verify old and new readers and providers in both mixed directions.
   Preserve read shapes, feature graphs and existing exhaustive error
   matching. Incompatible majors and missing declarations leave writes
   unavailable while baseline reads remain usable.
2. Publish a language-neutral wire description and synthetic request/reply
   vectors sufficient for an SDK-free implementer. Keep private endpoints
   and provider-specific fields out of the shared contract. Compare the
   baseline and candidate consumers with the same unchanged SDK-free worker
   or independently authored SDK-free fixtures.
3. Exercise request/response/status separation, wrong target and run,
   independent grants, expired or mismatched confirmation, additive fields,
   malformed phases and parser bounds. Recover original status after a
   committed lost reply and restart without resubmission. Verify a permitted
   exact duplicate has one effect and uncertain receipts remain safe.
4. For the follow-on projection, independently confirm commit and actual
   application, unsupported verification, separate ownership epochs and a
   rollback published as a new revision.
5. Check empty-default Core, unchanged read/native HTTPS/browser graphs,
   native and Wasm builds of the new optional feature with and without the
   existing read features, and absence of implicit HTTP, TLS, runtime or
   Browser dependencies. Providers remain free to implement the wire
   without the SDK. Implementation review and release qualification are
   separate gates.

After verified publication, coordinate provider and consumer adoption of the
same exact released SDK pin. Repeat the mixed SDK and SDK-free pairing and
rollback checks against that published version before updating the baseline.

## Checkout implementation checkpoint

The opt-in `management-operations` feature now checks discovery, preview,
confirmation, submit and retained status. The generic envelope keeps
action-specific payloads opaque and leaves HTTP, authorization and
persistence with callers. See the [operation wire and synthetic vectors](../crates/yetlet/guides/management.md#optional-operation-wire).

The checkout request helper checks safe integer tokens before JSON numeric
normalization. Fractional, exponent, negative-zero and out-of-range tokens
are refused within reviewed inputs, including nested values. Action codecs
can use their own declared string schemas or separately qualified encodings
for other numeric domains. The wire version and generic reply decoding keep
their existing contracts.

The focused suite passed 9 library, 12 management-client integration and
8 operations integration tests. The request precision regression also passed
with `serde_json/arbitrary_precision` enabled. Native Linux x86_64 and Wasm
compile checks passed with the new feature alone and combined with the
existing management and HTTPS read features. Formatting and strict Clippy
passed. Existing dependency graphs were unchanged, and the operations
graph matched `management-client`.

The isolated verified-HTTPS rehearsal was repeated with the request precision
fix. The published `1.0.0-rc.10` reader and the checkout consumer used the
same unchanged standard-library provider.
The existing consumer enrolled the node, then the checkout recovered that
original receipt. One publication was submitted and its initial response
was deliberately left unread. Independent readback confirmed commit and
application of revision 1 and the expected HTTP 503 behavior. After restart
on the same store, status checked the newly discovered serving run and
recovered the original operation ID and submission time without resubmission.
Separately confirmed rollback restored HTTP 200 as revision 2. An authorized
exact duplicate recovered the same receipt without adding state rows.

The published reader accepted additive operation discovery on a valid read
payload. Both decoders rejected the unchanged provider's incomplete resource
payload. Missing declarations and an unsupported action major left reads
usable with the action unavailable. The rehearsal removed its owned services
and listeners. At this first checkpoint, typed managed-node observations
were still deferred. Publication, coordinated adoption and production
qualification remained separate.

## Managed Node checkout checkpoint

The default-off `management-node` feature decodes the read-only Managed Node
v1 extension against current read discovery. It preserves independent stage
observations and differentiates current ownership from publication history.
The [wire guide and synthetic vectors](../crates/yetlet/guides/management.md#managed-node-v1-readback)
describe lagging stages and explicit unsupported verification. Those cases
are covered by synthetic checks rather than inferred from the live worker.

On Linux x86_64, all 37 focused tests passed, including 9 provider unit,
12 baseline read, 8 Managed Node and 8 operation checks. Native and Wasm
target checks passed with the new feature alone and with the existing read,
operations and HTTPS read features. Formatting and strict Clippy passed.
Existing feature graphs were unchanged, and `management-node` matched
`management-client`.

With the unchanged SDK-free standard-library provider on isolated verified
HTTPS, the published `1.0.0-rc.10` reader and the checkout reader agreed on
ordinary reads and rejected the same incomplete resources payload. The
checkout decoded applied and matching verified readback as publication
advanced to revision 1 and live behavior changed from HTTP 200 to 503.
After restart on the same store, revision 1 and HTTP 503 persisted. The
checkout rejected crossed discovery and readback from different runs in
both directions.
Rollback published revision 2 and restored HTTP 200. Managed authority
returned to the local owner at epoch 3 while the carried publication
kept epoch 2 and continued serving HTTP 200. The scope is checkout-only.
Publication, coordinated adoption and production qualification remain separate.

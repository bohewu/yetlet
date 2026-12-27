# Experimental resilience helpers

For a native application using Yetlet `1.0.0-rc.11`, enable the default-off
`resilience` feature. The helper is exposed on native targets.
Run it within an application-owned Tokio runtime with time enabled. Retry is
appropriate for transient failures when repeating the operation is safe. The
application classifies each error and owns external effects and cancellation.

```rust
use std::time::Duration;
use yetlet::resilience::{Jitter, RetryPolicy};

let policy = RetryPolicy::new(
    3,
    Duration::from_secs(2),
    Duration::from_millis(50),
    Duration::from_millis(250),
    Jitter::Equal,
)?;
let response = policy
    .retry(|_attempt| read_status(), |error| error.is_transient())
    .await?;
```

Here `read_status` and its classification are application-defined. The
policy requires at least one attempt and counts the first call toward that
limit. The callback receives a one-based attempt number. Initial backoff,
maximum backoff and timeout each range from 1 ms through 24 hours, and
initial backoff cannot exceed its cap. The constructor returns
`InvalidPolicy` for an invalid budget.

On a retryable error, the delay starts at the initial backoff and doubles
up to the cap. `Jitter::None` uses that delay exactly. `Jitter::Equal` chooses
from its upper half, with a 1 ms floor, and uses the full capped delay if OS
randomness is unavailable. The helper classifies each error received before
the deadline, including the final attempt. Error outcomes are distinct.

| Result | Meaning |
| --- | --- |
| `RetryError::Stopped(error)` | The caller declined another attempt. |
| `RetryError::Exhausted(error)` | The caller classified the final error as retryable, and no attempts remain. |
| `RetryError::DeadlineExceeded` | The total budget expired. |

The timeout starts when first polled and spans attempts, classification and
waiting. The deadline takes precedence over a result at or after it. The
application may drop the retry future or select cancellation against it with
`tokio::select!`. This cooperatively drops local work. Blocking synchronous
work and remote peers require their own cancellation mechanisms. The helper
starts no background worker and provides no operation rollback.

An operation whose reply was lost can already have taken effect. Reconcile
an indeterminate write through the application's status or idempotency
mechanism before deciding whether another attempt is safe.

use super::{
    CaptureError, FieldPolicy, LogIdentity, RecordLimits,
    record::{Config, Fields, Rejection, Selected},
};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::SystemTime,
};
use tracing::{
    Event, Subscriber,
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{Layer, layer::Context};

thread_local! { static SUPPRESSED: Cell<bool> = const { Cell::new(false) }; }

/// Scope suppression to this worker thread across all SDK logging layers.
/// Restore the previous state even if the callback unwinds.
pub(super) fn suppress_capture<T>(callback: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SUPPRESSED.set(self.0);
        }
    }
    let _restore = Restore(SUPPRESSED.replace(true));
    callback()
}

/// Saturating counts before fan-out. No event data is retained in status.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CaptureSnapshot {
    pub invalid: u64,
    pub oversized: u64,
    /// Context lost to capacity, depth or contention.
    pub omitted_context: u64,
}

#[derive(Default)]
struct Counters {
    invalid: AtomicU64,
    oversized: AtomicU64,
    omitted_context: AtomicU64,
}

fn increment(counter: &AtomicU64) {
    let _ = counter.try_update(Relaxed, Relaxed, |n| n.checked_add(1));
}

/// Read-only observations shared with the logging layer.
#[derive(Clone, Default)]
pub struct CaptureStatus(Arc<Counters>);

impl CaptureStatus {
    pub fn snapshot(&self) -> CaptureSnapshot {
        CaptureSnapshot {
            invalid: self.0.invalid.load(Relaxed),
            oversized: self.0.oversized.load(Relaxed),
            omitted_context: self.0.omitted_context.load(Relaxed),
        }
    }
}

struct Span {
    parent: Option<Id>,
    fields: Result<Fields, Rejection>,
}

/// Attach to an application-owned subscriber with the application's filter.
/// Only adjacent approved spans supply context. An untracked span ends the walk.
pub struct LoggingLayer {
    config: Config,
    spans: Mutex<HashMap<Id, Span>>,
    status: CaptureStatus,
    admit: Box<dyn Fn(Arc<[u8]>) + Send + Sync>,
}

impl LoggingLayer {
    pub(super) fn new(
        identity: LogIdentity,
        limits: RecordLimits,
        policy: FieldPolicy,
        admit: impl Fn(Arc<[u8]>) + Send + Sync + 'static,
    ) -> Result<(Self, CaptureStatus), CaptureError> {
        let config = Config {
            identity,
            limits,
            policy,
        };
        config.validate()?;
        let status = CaptureStatus::default();
        Ok((
            Self {
                config,
                spans: Mutex::default(),
                status: status.clone(),
                admit: Box::new(admit),
            },
            status,
        ))
    }

    fn inherit(&self, mut parent: Option<Id>, fields: &mut Fields) -> Result<(), Rejection> {
        if parent.is_none() {
            return Ok(());
        }
        let Ok(spans) = self.spans.try_lock() else {
            increment(&self.status.0.omitted_context);
            return Ok(());
        };
        for _ in 0..self.config.limits.max_depth {
            let Some(span) = parent.as_ref().and_then(|id| spans.get(id)) else {
                return Ok(());
            };
            for (name, value) in span.fields.as_ref().map_err(|reason| *reason)? {
                if !fields.contains_key(name) {
                    if fields.len() == self.config.limits.max_fields {
                        return Err(Rejection::Oversized);
                    }
                    fields.insert(name.clone(), value.clone());
                }
            }
            parent = span.parent.clone();
        }
        if parent.is_some() {
            increment(&self.status.0.omitted_context);
        }
        Ok(())
    }

    fn capture(&self, event: &Event<'_>, parent: Option<Id>) -> Result<Arc<[u8]>, Rejection> {
        let meta = event.metadata();
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| Rejection::Invalid)?
            .as_millis()
            .try_into()
            .map_err(|_| Rejection::Invalid)?;
        let mut selected = Selected::new(&self.config);
        event.record(&mut selected);
        let name = selected.event_name(meta)?;
        self.inherit(parent, &mut selected.fields)?;
        self.config.encode(
            meta.target(),
            name,
            meta.level().as_str(),
            timestamp,
            selected.fields,
        )
    }
}

impl<S: Subscriber> Layer<S> for LoggingLayer {
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if SUPPRESSED.get()
            || !self
                .config
                .policy
                .targets
                .contains(&attrs.metadata().target())
        {
            return;
        }
        let parent = if attrs.is_contextual() {
            ctx.current_span().id().cloned()
        } else {
            attrs.parent().cloned()
        };
        let mut selected = Selected::new(&self.config);
        attrs.record(&mut selected);
        if let Ok(mut spans) = self.spans.try_lock()
            && spans.len() < self.config.limits.max_spans
        {
            spans.insert(
                id.clone(),
                Span {
                    parent,
                    fields: selected.span_fields(),
                },
            );
        } else {
            increment(&self.status.0.omitted_context);
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, _: Context<'_, S>) {
        if SUPPRESSED.get() {
            return;
        }
        let mut selected = Selected::new(&self.config);
        values.record(&mut selected);
        let mut spans = self.spans.lock().unwrap();
        let Some(span) = spans.get_mut(id) else {
            return;
        };
        let Ok(fields) = &mut span.fields else {
            return;
        };
        match selected.span_fields() {
            Err(reason) => span.fields = Err(reason),
            Ok(update) => {
                for (name, value) in update {
                    if fields.len() == self.config.limits.max_fields && !fields.contains_key(&name)
                    {
                        span.fields = Err(Rejection::Oversized);
                        break;
                    }
                    fields.insert(name, value);
                }
            }
        }
    }

    fn on_close(&self, id: Id, _: Context<'_, S>) {
        self.spans.lock().unwrap().remove(&id);
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        if SUPPRESSED.get()
            || !self
                .config
                .policy
                .targets
                .contains(&event.metadata().target())
        {
            return;
        }
        let parent = if event.is_contextual() {
            ctx.current_span().id().cloned()
        } else {
            event.parent().cloned()
        };
        match self.capture(event, parent) {
            Ok(record) => (self.admit)(record),
            Err(Rejection::Invalid) => increment(&self.status.0.invalid),
            Err(Rejection::Oversized) => increment(&self.status.0.oversized),
        }
    }
}

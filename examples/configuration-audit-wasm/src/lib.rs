//! An ephemeral local preference store using portable Yetlet values.
#![cfg(any(target_arch = "wasm32", test))]

use yetlet::audit::{AuditEvent, AuditFields, AuditOutcome};
use yetlet::config::revision::{Preview, ScopedRevision, TypedIntent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FontSize(u32);

impl FontSize {
    fn new(value: u32) -> Option<Self> {
        match value {
            14 | 16 | 18 | 20 | 22 => Some(Self(value)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    before: FontSize,
    after: FontSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Status {
    PreviewReady = 1,
    Committed = 2,
    NoChange = 3,
    Conflict = 4,
    Invalid = 5,
    NoPreview = 6,
    Failed = 7,
}

struct Preferences {
    revision: ScopedRevision,
    size: FontSize,
    pending: Option<Preview<FontSize, Change>>,
    latest: Option<AuditEvent<Change>>,
}

impl Preferences {
    fn new() -> Self {
        // One isolated store per Wasm instance. The synthetic scope never
        // leaves that instance as an authoritative cross-session reference.
        let revision = ScopedRevision::new("0123456789abcdef0123456789abcdef", 1)
            .expect("constant valid scope and generation");
        Self {
            revision,
            size: FontSize(16),
            pending: None,
            latest: None,
        }
    }

    fn preview(&mut self, size: u32) -> Status {
        self.pending = None;
        let Some(proposed) = FontSize::new(size) else {
            return Status::Invalid;
        };
        let intent = TypedIntent::new(self.revision.clone(), proposed);
        match intent.preview(&self.revision, &self.size, |before, after| Change {
            before: *before,
            after: *after,
        }) {
            Ok(preview) => {
                self.pending = Some(preview);
                Status::PreviewReady
            }
            Err(_) => Status::Failed,
        }
    }

    fn apply(&mut self, recorded_at: i64) -> Status {
        let Some(preview) = self.pending.take() else {
            return Status::NoPreview;
        };
        self.commit(preview.intent(), recorded_at)
    }

    fn other_edit(&mut self, recorded_at: i64) -> Status {
        // Model a second operation on the same app-owned store. Retain the
        // pending preview so its subsequent application must check freshness.
        let size = FontSize(if self.size.0 == 18 { 20 } else { 18 });
        let intent = TypedIntent::new(self.revision.clone(), size);
        self.commit(&intent, recorded_at)
    }

    fn commit(&mut self, intent: &TypedIntent<FontSize>, recorded_at: i64) -> Status {
        if intent.check_current(&self.revision).is_err() {
            return Status::Conflict;
        }
        let proposed = *intent.proposed();
        if proposed == self.size {
            return Status::NoChange;
        }
        let Ok(next) = self.revision.checked_next() else {
            return Status::Failed;
        };
        let change = Change {
            before: self.size,
            after: proposed,
        };
        let correlation = format!("{}:{}", next.scope(), next.generation());
        let Ok(event) = AuditEvent::new(
            AuditFields {
                actor: "local_preferences",
                action: "set_font_size",
                target: "display_preferences",
                outcome: AuditOutcome::Committed,
                correlation: Some(&correlation),
                recorded_at_unix_seconds: recorded_at,
            },
            change,
        ) else {
            return Status::Failed;
        };

        // All fallible checks are complete. The caller owns this single
        // in-memory update, including its local committed history value.
        self.revision = next;
        self.size = proposed;
        self.latest = Some(event);
        Status::Committed
    }

    fn readback(&self) -> String {
        let preview = match &self.pending {
            Some(preview) => {
                let change = preview.changes();
                let base = preview.intent().base_revision();
                format!(
                    "revision {}: {}px → {}px",
                    base.generation(),
                    change.before.0,
                    change.after.0
                )
            }
            None => "none".into(),
        };
        let audit = match &self.latest {
            Some(event) => {
                let fields = event.fields();
                let change = event.payload();
                format!(
                    "{} / {} / {}\nOutcome: {}\nCorrelation: {}\nRecorded at: {} (Unix seconds)\nChange: {}px → {}px",
                    fields.actor,
                    fields.action,
                    fields.target,
                    fields.outcome.as_str(),
                    fields.correlation.unwrap_or("none"),
                    fields.recorded_at_unix_seconds,
                    change.before.0,
                    change.after.0
                )
            }
            None => "none".into(),
        };
        format!(
            "Current preference: {}px\nRevision: {}\nPending preview: {}\n\nLatest committed local event\n{}",
            self.size.0,
            self.revision.generation(),
            preview,
            audit
        )
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::Preferences;
    use std::cell::RefCell;

    thread_local! {
        static STORE: RefCell<Preferences> = RefCell::new(Preferences::new());
        static READBACK: RefCell<String> = const { RefCell::new(String::new()) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn preview(size: u32) -> u32 {
        STORE.with(|store| store.borrow_mut().preview(size) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn apply(recorded_at: i64) -> u32 {
        STORE.with(|store| store.borrow_mut().apply(recorded_at) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn other_edit(recorded_at: i64) -> u32 {
        STORE.with(|store| store.borrow_mut().other_edit(recorded_at) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn font_size() -> u32 {
        STORE.with(|store| store.borrow().size.0)
    }

    // JavaScript must synchronously copy this UTF-8 buffer and then drop
    // its memory view before calling other exports.
    #[unsafe(no_mangle)]
    pub extern "C" fn readback_ptr() -> *const u8 {
        READBACK.with(|buffer| {
            let mut buffer = buffer.borrow_mut();
            *buffer = STORE.with(|store| store.borrow().readback());
            buffer.as_ptr()
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn readback_len() -> usize {
        READBACK.with(|buffer| buffer.borrow().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_binds_change_and_commit_records_local_effect() {
        let mut app = Preferences::new();
        assert_eq!(app.apply(1), Status::NoPreview);
        assert_eq!(app.preview(20), Status::PreviewReady);
        assert_eq!(app.size, FontSize(16));
        assert_eq!(app.revision.generation(), 1);
        assert!(app.latest.is_none());
        let preview = app.pending.as_ref().unwrap();
        assert_eq!(preview.changes().before, FontSize(16));
        assert_eq!(preview.changes().after, FontSize(20));
        assert_eq!(app.apply(7), Status::Committed);
        assert_eq!(app.size, FontSize(20));
        assert_eq!(app.revision.generation(), 2);
        let event = app.latest.as_ref().unwrap();
        assert_eq!(event.fields().outcome, AuditOutcome::Committed);
        assert_eq!(event.fields().recorded_at_unix_seconds, 7);
        assert_eq!(
            event.fields().correlation,
            Some("0123456789abcdef0123456789abcdef:2")
        );
        assert_eq!(event.payload().before, FontSize(16));
        assert_eq!(event.payload().after, FontSize(20));
        assert!(app.readback().contains("Outcome: committed"));
        assert!(app.readback().contains("Change: 16px → 20px"));
    }

    #[test]
    fn intervening_edit_prevents_stale_apply_and_preserves_history() {
        let mut app = Preferences::new();
        assert_eq!(app.preview(22), Status::PreviewReady);
        assert_eq!(app.other_edit(11), Status::Committed);
        let before = app.readback();
        assert!(before.contains("Pending preview: revision 1: 16px → 22px"));
        assert_eq!(app.apply(12), Status::Conflict);
        assert_eq!(app.size, FontSize(18));
        assert_eq!(app.revision.generation(), 2);
        let event = app.latest.as_ref().unwrap();
        assert_eq!(event.fields().recorded_at_unix_seconds, 11);
        assert_eq!(event.payload().after, FontSize(18));
        assert!(app.pending.is_none());
        assert_eq!(app.preview(22), Status::PreviewReady);
        assert_eq!(app.apply(13), Status::Committed);
        assert_eq!(app.revision.generation(), 3);
    }

    #[test]
    fn invalid_and_unchanged_inputs_leave_revision_and_history_unchanged() {
        let mut app = Preferences::new();
        assert_eq!(app.preview(20), Status::PreviewReady);
        assert_eq!(app.preview(0), Status::Invalid);
        assert_eq!(app.apply(1), Status::NoPreview);
        assert_eq!(app.preview(16), Status::PreviewReady);
        assert_eq!(app.apply(2), Status::NoChange);
        assert_eq!(app.revision.generation(), 1);
        assert!(app.latest.is_none());
        assert_eq!(app.preview(18), Status::PreviewReady);
        assert_eq!(app.apply(3), Status::Committed);
        let committed = app.readback();
        assert_eq!(app.preview(18), Status::PreviewReady);
        assert_eq!(app.apply(4), Status::NoChange);
        assert_eq!(app.readback(), committed);
    }
}

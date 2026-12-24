//! Scoped generations and typed edit proposals for application-owned stores.
//!
//! The application assigns a distinct, non-secret scope to each logical
//! configuration object and epoch. It supplies coherent snapshots and owns
//! authorization, validation, atomic comparison/write, revision issuance and
//! commit confirmation. This module performs no IO or automatic apply.
//!
//! ```
//! use yetlet::config::revision::{ScopedRevision, TypedIntent};
//!
//! let base = ScopedRevision::new("0123456789abcdef0123456789abcdef", 1).unwrap();
//! let intent = TypedIntent::new(base.clone(), 8_u32);
//! let preview = intent.preview(&base, &3, |before, after| (*before, *after)).unwrap();
//! assert_eq!(*preview.changes(), (3, 8));
//! assert_eq!(*preview.intent().proposed(), 8);
//! // In the real app, repeat this check on the authoritative revision inside
//! // the transaction and enforce the application's authorization policy.
//! assert!(preview.intent().check_current(&base).is_ok());
//! ```

use std::fmt;

/// Bounded, input-free errors for the scoped generation profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionError {
    InvalidScope,
    InvalidGeneration,
    ScopeMismatch,
    Stale,
    Exhausted,
}

impl fmt::Display for RevisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidScope => "invalid revision scope",
            Self::InvalidGeneration => "invalid revision generation",
            Self::ScopeMismatch => "revision scope differs",
            Self::Stale => "revision generation differs",
            Self::Exhausted => "revision generation exhausted",
        })
    }
}

impl std::error::Error for RevisionError {}

/// A canonical lowercase hexadecimal 128-bit scope and positive `i64`
/// generation supplied by the application. It carries no authority or proof
/// of freshness. Wire encodings, scope issuance and recovery are app-owned.
#[derive(Clone, PartialEq, Eq)]
pub struct ScopedRevision {
    scope: String,
    generation: i64,
}

impl fmt::Debug for ScopedRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ScopedRevision { .. }")
    }
}

impl ScopedRevision {
    /// Construct a revision from authoritative, application-supplied parts.
    pub fn new(scope: &str, generation: i64) -> Result<Self, RevisionError> {
        if scope.len() != 32
            || !scope
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(RevisionError::InvalidScope);
        }
        if generation < 1 {
            return Err(RevisionError::InvalidGeneration);
        }
        Ok(Self {
            scope: scope.to_owned(),
            generation,
        })
    }

    /// Parse an application-decoded pair with a canonical positive decimal
    /// generation. The application owns the token delimiter/encoding.
    pub fn parse_parts(scope: &str, generation: &str) -> Result<Self, RevisionError> {
        if generation.is_empty()
            || generation.len() > 19
            || generation.starts_with('0')
            || !generation.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(RevisionError::InvalidGeneration);
        }
        let generation = generation
            .parse::<i64>()
            .map_err(|_| RevisionError::InvalidGeneration)?;
        Self::new(scope, generation)
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn generation(&self) -> i64 {
        self.generation
    }

    /// Compute a same-scope candidate successor. This does not issue it or
    /// imply that a transaction has committed.
    pub fn checked_next(&self) -> Result<Self, RevisionError> {
        Ok(Self {
            scope: self.scope.clone(),
            generation: self
                .generation
                .checked_add(1)
                .ok_or(RevisionError::Exhausted)?,
        })
    }

    /// Compare this expected revision with a current authoritative revision.
    /// The caller must serialize comparison and mutation at its store boundary.
    pub fn check_current(&self, current: &Self) -> Result<(), RevisionError> {
        if self.scope != current.scope {
            return Err(RevisionError::ScopeMismatch);
        }
        if self.generation != current.generation {
            return Err(RevisionError::Stale);
        }
        Ok(())
    }
}

/// An owned, complete typed proposed value bound to its expected revision.
/// The caller validates the value and selects stable value semantics; a
/// generic wrapper cannot freeze shared handles or interior mutability.
pub struct TypedIntent<T> {
    base_revision: ScopedRevision,
    proposed: T,
}

impl<T> fmt::Debug for TypedIntent<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TypedIntent { .. }")
    }
}

impl<T> TypedIntent<T> {
    pub fn new(base_revision: ScopedRevision, proposed: T) -> Self {
        Self {
            base_revision,
            proposed,
        }
    }

    pub fn base_revision(&self) -> &ScopedRevision {
        &self.base_revision
    }

    pub fn proposed(&self) -> &T {
        &self.proposed
    }

    pub fn check_current(&self, current: &ScopedRevision) -> Result<(), RevisionError> {
        self.base_revision.check_current(current)
    }

    /// Bind a caller-projected comparison to this exact owned intent. A stale
    /// or cross-scope base skips the callback. The caller must supply the value
    /// and revision from one coherent snapshot, and a side-effect-free,
    /// deterministic and appropriately redacted comparison. This creates no
    /// persisted approval or permission to write.
    pub fn preview<C>(
        self,
        current_revision: &ScopedRevision,
        current: &T,
        compare: impl FnOnce(&T, &T) -> C,
    ) -> Result<Preview<T, C>, RevisionError> {
        self.check_current(current_revision)?;
        let changes = compare(current, self.proposed());
        Ok(Preview {
            intent: self,
            changes,
        })
    }
}

/// A comparison bound to its exact typed intent, with explicit borrowed
/// access. No automatic rendering or serialization of either payload occurs.
pub struct Preview<T, C> {
    intent: TypedIntent<T>,
    changes: C,
}

impl<T, C> fmt::Debug for Preview<T, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Preview { .. }")
    }
}

impl<T, C> Preview<T, C> {
    pub fn intent(&self) -> &TypedIntent<T> {
        &self.intent
    }

    pub fn changes(&self) -> &C {
        &self.changes
    }
}

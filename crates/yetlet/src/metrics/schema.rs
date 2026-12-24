use super::MetricsError::{self, InvalidSchema, LimitExceeded};

pub(super) const LABELS: usize = 4;

/// Owner budgets. The defaults are hard ceilings and may only be lowered.
#[derive(Clone, Copy, Debug)]
pub struct MetricsLimits {
    /// Number of declared families (64).
    pub max_families: usize,
    /// Sum of all declared domain products (8,192).
    pub max_series: usize,
    /// Exposed samples including all histogram buckets, counts and sums (16,384).
    pub max_samples: usize,
    /// Finite bounds per histogram (32).
    pub max_buckets: usize,
    /// Label keys per family (4).
    pub max_labels: usize,
    /// Bytes per name, unit or label value (128).
    pub max_string_bytes: usize,
    /// Bytes per help string (256).
    pub max_help_bytes: usize,
    /// Total bytes in all declared strings (64 KiB).
    pub max_schema_bytes: usize,
    /// Maximum size of a complete encoded response (2 MiB).
    pub max_response_bytes: usize,
}

impl Default for MetricsLimits {
    fn default() -> Self {
        Self {
            max_families: 64,
            max_series: 8192,
            max_samples: 16384,
            max_buckets: 32,
            max_labels: LABELS,
            max_string_bytes: 128,
            max_help_bytes: 256,
            max_schema_bytes: 64 * 1024,
            max_response_bytes: 2 * 1024 * 1024,
        }
    }
}

/// A fixed classification. Use application-approved constants only.
#[derive(Clone, Debug)]
pub struct LabelDomain {
    /// Unique identifier. `le` and names starting with `__` are reserved.
    pub name: String,
    /// Nonempty list of distinct, nonempty values.
    pub values: Vec<String>,
}

/// The recording operation and storage type of a family.
#[derive(Clone, Debug)]
pub enum MetricKind {
    /// Cumulative unsigned count.
    Counter,
    /// Current signed value, absent until explicitly set.
    Gauge,
    /// Strictly increasing finite nonnegative bounds. Supply at least one.
    /// The backend adds the infinite bucket.
    Histogram(Vec<f64>),
}

/// An application-owned family definition. Identifiers use ASCII letters,
/// digits and underscores and cannot start with a digit.
#[derive(Clone, Debug)]
pub struct MetricFamily {
    /// Unique metric identifier, including any namespace and unit suffix.
    pub name: String,
    /// Public description included in scrapes.
    pub help: String,
    /// Base unit identifier, e.g. `seconds` or `count`. Does not rename samples.
    pub unit: String,
    /// Scalar type or explicit histogram bounds.
    pub kind: MetricKind,
    /// Label order for every operation on this family.
    pub labels: Vec<LabelDomain>,
}

fn identifier(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn product(mut sizes: impl Iterator<Item = usize>) -> Result<usize, MetricsError> {
    sizes.try_fold(1usize, |n, size| n.checked_mul(size).ok_or(LimitExceeded))
}

impl MetricsLimits {
    pub(super) fn validate(&self, families: &mut [MetricFamily]) -> Result<(), MetricsError> {
        let hard = Self::default();
        if self.max_families > hard.max_families
            || self.max_series > hard.max_series
            || self.max_samples > hard.max_samples
            || self.max_buckets > hard.max_buckets
            || self.max_labels > hard.max_labels
            || self.max_string_bytes > hard.max_string_bytes
            || self.max_help_bytes > hard.max_help_bytes
            || self.max_schema_bytes > hard.max_schema_bytes
            || self.max_response_bytes > hard.max_response_bytes
            || self.max_response_bytes == 0
            || families.len() > self.max_families
        {
            return Err(LimitExceeded);
        }
        if families.is_empty() {
            return Err(InvalidSchema);
        }

        let mut remaining_series = self.max_series;
        let mut remaining_samples = self.max_samples;
        let mut remaining_bytes = self.max_schema_bytes;
        let mut charge = |s: &str, limit| {
            if s.len() > limit {
                return Err(LimitExceeded);
            }
            remaining_bytes = remaining_bytes.checked_sub(s.len()).ok_or(LimitExceeded)?;
            if s.is_empty() || s.chars().any(char::is_control) {
                return Err(InvalidSchema);
            }
            Ok(())
        };

        for family in families.iter_mut() {
            charge(&family.name, self.max_string_bytes)?;
            charge(&family.help, self.max_help_bytes)?;
            charge(&family.unit, self.max_string_bytes)?;
            if !identifier(&family.name)
                || !identifier(&family.unit)
                || family.help.trim().is_empty()
            {
                return Err(InvalidSchema);
            }
            if family.labels.len() > self.max_labels {
                return Err(LimitExceeded);
            }
            let width = match &family.kind {
                MetricKind::Histogram(buckets) => {
                    if buckets.len() > self.max_buckets
                        || family.name.len() + "_bucket".len() > self.max_string_bytes
                    {
                        return Err(LimitExceeded);
                    }
                    if buckets.is_empty()
                        || buckets.iter().any(|v| !v.is_finite() || *v < 0.)
                        || buckets.windows(2).any(|w| w[0] >= w[1])
                    {
                        return Err(InvalidSchema);
                    }
                    buckets.len() + 3
                }
                _ => 1,
            };
            if family.labels.iter().any(|label| label.values.is_empty()) {
                return Err(InvalidSchema);
            }
            let series = product(family.labels.iter().map(|label| label.values.len()))?;
            remaining_series = remaining_series.checked_sub(series).ok_or(LimitExceeded)?;
            remaining_samples = remaining_samples
                .checked_sub(series.checked_mul(width).ok_or(LimitExceeded)?)
                .ok_or(LimitExceeded)?;

            for label in &mut family.labels {
                charge(&label.name, self.max_string_bytes)?;
                if !identifier(&label.name) || label.name == "le" || label.name.starts_with("__") {
                    return Err(InvalidSchema);
                }
                for value in &label.values {
                    charge(value, self.max_string_bytes)?;
                }
                // Sort in place, preserving the declared order of the label keys.
                label.values.sort_unstable();
                if label.values.windows(2).any(|w| w[0] == w[1]) {
                    return Err(InvalidSchema);
                }
            }
            for (i, label) in family.labels.iter().enumerate() {
                if family.labels[..i]
                    .iter()
                    .any(|other| other.name == label.name)
                {
                    return Err(InvalidSchema);
                }
            }
        }
        for (i, family) in families.iter().enumerate() {
            if families[..i].iter().any(|other| other.name == family.name)
                || (matches!(family.kind, MetricKind::Histogram(_))
                    && families.iter().any(|other| {
                        matches!(
                            other.name.strip_prefix(&family.name),
                            Some("_bucket" | "_count" | "_sum")
                        )
                    }))
            {
                return Err(InvalidSchema);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn product_rejects_overflow_before_allocation() {
    assert_eq!(product([usize::MAX, 2].into_iter()), Err(LimitExceeded));
}

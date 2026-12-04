use std::time::{Duration, SystemTime};

/// How long a query result stays cached: the counterpart of the argument of `cacheFor()` (a number of seconds or a
/// `DateTime`) and of `cacheForever()`.
///
/// ```
/// use std::time::Duration;
/// use laravel_query_cache::CacheFor;
///
/// let ten_minutes = CacheFor::minutes(10);
/// assert_eq!(CacheFor::from(Duration::from_secs(600)), ten_minutes);
/// assert_eq!(CacheFor::seconds(90), CacheFor::For(Duration::from_secs(90)));
/// ```
///
/// A lifetime of zero (or a moment in the past) caches nothing: the query runs every time. The PHP package keeps a zero
/// lifetime forever instead, which is rarely what anyone means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheFor {
    /// Keep the result until its tags are flushed (`cacheForever()`).
    Forever,
    /// Keep the result for this long, counted from the moment it is stored.
    For(Duration),
    /// Keep the result until this moment (the `DateTime` form of `cacheFor()`).
    Until(SystemTime),
}

/// What [`CacheFor::resolve`] decided for one store operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resolved {
    /// Do not store the result.
    Skip,
    /// Store it with no expiry.
    Forever,
    /// Store it for this long.
    For(Duration),
}

impl CacheFor {
    /// A lifetime in seconds.
    #[must_use]
    pub const fn seconds(seconds: u64) -> Self {
        Self::For(Duration::from_secs(seconds))
    }

    /// A lifetime in minutes.
    #[must_use]
    pub const fn minutes(minutes: u64) -> Self {
        Self::seconds(minutes.saturating_mul(60))
    }

    /// A lifetime in hours.
    #[must_use]
    pub const fn hours(hours: u64) -> Self {
        Self::seconds(hours.saturating_mul(3600))
    }

    /// A lifetime in days.
    #[must_use]
    pub const fn days(days: u64) -> Self {
        Self::seconds(days.saturating_mul(86_400))
    }

    pub(crate) fn resolve(self, now: SystemTime) -> Resolved {
        let lifetime = match self {
            Self::Forever => return Resolved::Forever,
            Self::For(duration) => duration,
            Self::Until(moment) => moment.duration_since(now).unwrap_or(Duration::ZERO),
        };

        if lifetime.is_zero() {
            Resolved::Skip
        } else {
            Resolved::For(lifetime)
        }
    }
}

impl From<Duration> for CacheFor {
    fn from(duration: Duration) -> Self {
        Self::For(duration)
    }
}

impl From<SystemTime> for CacheFor {
    fn from(moment: SystemTime) -> Self {
        Self::Until(moment)
    }
}

impl From<u64> for CacheFor {
    /// A number of seconds, as in `cacheFor(60)`.
    fn from(seconds: u64) -> Self {
        Self::seconds(seconds)
    }
}

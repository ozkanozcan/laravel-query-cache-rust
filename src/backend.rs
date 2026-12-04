use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::error::Result;

/// A cache that keeps strings by key. The query cache is generic over it, so the engine works without a framework.
///
/// Implement it for your own cache, or use [`MemoryBackend`]. With the `laravel` feature, `laravel::cache::Repository`
/// implements it, so any store configured in Laravel Rust (memory, database, Redis, failover) works.
///
/// The backend does not need to know about tags: [`QueryCache`](crate::QueryCache) emulates them with namespace keys,
/// the way Laravel's tagged cache does, so tags also work on stores that have no native tag support.
pub trait CacheBackend: Send + Sync {
    /// The value of a key, or `None` when it is missing or expired.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be read.
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<String>>> + Send;

    /// Store a value. `ttl` of `None` keeps it until it is forgotten.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be written.
    fn put(&self, key: &str, value: String, ttl: Option<Duration>) -> impl Future<Output = Result<()>> + Send;

    /// Remove a key and say whether it had a value.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be written.
    fn forget(&self, key: &str) -> impl Future<Output = Result<bool>> + Send;
}

impl<B: CacheBackend> CacheBackend for Arc<B> {
    fn get(&self, key: &str) -> impl Future<Output = Result<Option<String>>> + Send {
        (**self).get(key)
    }

    fn put(&self, key: &str, value: String, ttl: Option<Duration>) -> impl Future<Output = Result<()>> + Send {
        (**self).put(key, value, ttl)
    }

    fn forget(&self, key: &str) -> impl Future<Output = Result<bool>> + Send {
        (**self).forget(key)
    }
}

/// A process-local cache with expiry, for tests and for plain Rust programs. Clones share the same entries.
#[derive(Debug, Clone, Default)]
pub struct MemoryBackend {
    entries: Arc<Mutex<HashMap<String, Entry>>>,
}

#[derive(Debug, Clone)]
struct Entry {
    value: String,
    expires_at: Option<Instant>,
}

impl Entry {
    fn is_live(&self, now: Instant) -> bool {
        self.expires_at.is_none_or(|at| at > now)
    }
}

impl MemoryBackend {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of entries that have not expired.
    #[must_use]
    pub fn len(&self) -> usize {
        let now = Instant::now();
        self.lock().values().filter(|entry| entry.is_live(now)).count()
    }

    /// Whether the cache holds no live entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Remove every entry.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl CacheBackend for MemoryBackend {
    async fn get(&self, key: &str) -> Result<Option<String>> {
        let now = Instant::now();
        let mut entries = self.lock();
        match entries.get(key) {
            Some(entry) if entry.is_live(now) => Ok(Some(entry.value.clone())),
            Some(_) => {
                entries.remove(key);
                Ok(None)
            }
            None => Ok(None),
        }
    }

    async fn put(&self, key: &str, value: String, ttl: Option<Duration>) -> Result<()> {
        // A lifetime too long to represent is the same as no expiry...
        let expires_at = ttl.and_then(|ttl| Instant::now().checked_add(ttl));
        self.lock().insert(key.to_owned(), Entry { value, expires_at });
        Ok(())
    }

    async fn forget(&self, key: &str) -> Result<bool> {
        let now = Instant::now();
        Ok(self.lock().remove(key).is_some_and(|entry| entry.is_live(now)))
    }
}

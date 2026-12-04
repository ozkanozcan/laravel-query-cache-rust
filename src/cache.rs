use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::backend::CacheBackend;
use crate::error::{Error, Result};
use crate::key::{QueryKey, hex};
use crate::lifetime::{CacheFor, Resolved};

/// The prefix of every cache key, `leqc` like the PHP package.
pub const DEFAULT_PREFIX: &str = "leqc";

/// Query result caching on top of a [`CacheBackend`]: the counterpart of the `QueryCacheModule` trait.
///
/// The value holds the caching options of one query (how long, which tags, which prefix, plain or hashed keys) and
/// the backend that stores the results. The methods keep the names of the PHP package in snake case.
///
/// ```
/// use laravel_query_cache::{MemoryBackend, QueryCache, QueryKey};
///
/// # #[tokio::main(flavor = "current_thread")]
/// # async fn main() -> Result<(), laravel_query_cache::Error> {
/// let cache = QueryCache::new(MemoryBackend::new())
///     .cache_for(60)
///     .cache_base_tags(["posts"]);
///
/// let key = QueryKey::new("app", "get", "select * from `posts`");
/// let posts: Vec<String> = cache
///     .remember(&key, || async { Ok::<_, laravel_query_cache::Error>(vec!["Hello".to_owned()]) })
///     .await?;
/// assert_eq!(posts, ["Hello"]);
///
/// // The second read is served from the cache, the closure does not run.
/// let again: Vec<String> = cache
///     .remember(&key, || async { Ok::<_, laravel_query_cache::Error>(Vec::new()) })
///     .await?;
/// assert_eq!(again, ["Hello"]);
///
/// // Forget everything tagged `posts`.
/// cache.flush_query_cache(&[]).await?;
/// # Ok(()) }
/// ```
///
/// # Tags
///
/// Tags work on every backend. Like Laravel's tagged cache, each tag has a random id kept in the backend, an entry is
/// stored under a hash of the ids of its tags, and flushing a tag replaces its id, which orphans every entry that had
/// the tag. Orphaned entries are never read again and expire with their lifetime (a forever entry stays in the store
/// until the store is cleared).
#[derive(Clone)]
pub struct QueryCache<B> {
    backend: B,
    cache_for: Option<CacheFor>,
    tags: Vec<String>,
    base_tags: Vec<String>,
    prefix: String,
    plain_key: bool,
    avoid: bool,
}

impl<B: fmt::Debug> fmt::Debug for QueryCache<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QueryCache")
            .field("backend", &self.backend)
            .field("cache_for", &self.cache_for)
            .field("tags", &self.tags)
            .field("base_tags", &self.base_tags)
            .field("prefix", &self.prefix)
            .field("plain_key", &self.plain_key)
            .field("avoid", &self.avoid)
            .finish()
    }
}

impl QueryCache<()> {
    /// The options of a query before a backend is chosen. Use [`with_backend`](Self::with_backend) to get a cache that
    /// can store results, which lets a query be configured first and bound to a store later.
    #[must_use]
    pub fn detached() -> Self {
        Self::new(())
    }
}

impl<B> QueryCache<B> {
    /// A query cache that does not cache until [`cache_for`](Self::cache_for) or
    /// [`cache_forever`](Self::cache_forever) is called, like the PHP builder.
    #[must_use]
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            cache_for: None,
            tags: Vec::new(),
            base_tags: Vec::new(),
            prefix: DEFAULT_PREFIX.to_owned(),
            plain_key: false,
            avoid: true,
        }
    }

    /// Keep every option and use another backend.
    ///
    /// ```
    /// use laravel_query_cache::{MemoryBackend, QueryCache};
    ///
    /// let options = QueryCache::detached().cache_for(60).cache_tags(["posts"]);
    /// let cache = options.with_backend(MemoryBackend::new());
    /// assert_eq!(cache.get_cache_tags(), ["posts"]);
    /// ```
    #[must_use]
    pub fn with_backend<C>(self, backend: C) -> QueryCache<C> {
        QueryCache {
            backend,
            cache_for: self.cache_for,
            tags: self.tags,
            base_tags: self.base_tags,
            prefix: self.prefix,
            plain_key: self.plain_key,
            avoid: self.avoid,
        }
    }

    /// The backend this cache stores to.
    #[must_use]
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Cache the result for `lifetime`: seconds, a [`Duration`](std::time::Duration), a
    /// [`SystemTime`](std::time::SystemTime) or a [`CacheFor`].
    #[must_use]
    pub fn cache_for(mut self, lifetime: impl Into<CacheFor>) -> Self {
        self.cache_for = Some(lifetime.into());
        self.avoid = false;
        self
    }

    /// Cache the result until its tags are flushed.
    #[must_use]
    pub fn cache_forever(self) -> Self {
        self.cache_for(CacheFor::Forever)
    }

    /// Do not cache this query. `cache_for` turns caching on again.
    #[must_use]
    pub fn dont_cache(self) -> Self {
        self.avoid_cache(true)
    }

    /// Alias for [`dont_cache`](Self::dont_cache).
    #[must_use]
    pub fn do_not_cache(self) -> Self {
        self.dont_cache()
    }

    /// Set whether the cache is avoided (`dontCache($avoidCache)`).
    #[must_use]
    pub fn avoid_cache(mut self, avoid: bool) -> Self {
        self.avoid = avoid;
        self
    }

    /// Set the prefix of the cache keys (`cachePrefix()`).
    #[must_use]
    pub fn cache_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Replace the tags of this query (`cacheTags()`).
    #[must_use]
    pub fn cache_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Add tags to the ones this query has, without duplicates (`appendCacheTags()`).
    #[must_use]
    pub fn append_cache_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for tag in tags {
            let tag = tag.into();
            if !self.tags.contains(&tag) {
                self.tags.push(tag);
            }
        }
        self
    }

    /// Replace the base tags, the tags every cached query of a model carries (`cacheBaseTags()`).
    #[must_use]
    pub fn cache_base_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.base_tags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Use the readable key instead of its hash (`withPlainKey()`).
    #[must_use]
    pub fn with_plain_key(mut self, plain: bool) -> Self {
        self.plain_key = plain;
        self
    }

    /// Whether this query skips the cache (`shouldAvoidCache()`). A query with no lifetime skips it too.
    #[must_use]
    pub fn should_avoid_cache(&self) -> bool {
        self.avoid || self.cache_for.is_none()
    }

    /// Whether keys are plain (`shouldUsePlainKey()`).
    #[must_use]
    pub fn should_use_plain_key(&self) -> bool {
        self.plain_key
    }

    /// The lifetime, when one is set (`getCacheFor()`).
    #[must_use]
    pub fn get_cache_for(&self) -> Option<CacheFor> {
        self.cache_for
    }

    /// The tags of this query (`getCacheTags()`).
    #[must_use]
    pub fn get_cache_tags(&self) -> &[String] {
        &self.tags
    }

    /// The base tags (`getCacheBaseTags()`).
    #[must_use]
    pub fn get_cache_base_tags(&self) -> &[String] {
        &self.base_tags
    }

    /// The key prefix (`getCachePrefix()`).
    #[must_use]
    pub fn get_cache_prefix(&self) -> &str {
        &self.prefix
    }

    /// The key without its tag namespace: the prefix, a colon, and the hashed or plain key (`getCacheKey()`).
    #[must_use]
    pub fn get_cache_key(&self, key: &QueryKey) -> String {
        format!("{}:{}", self.prefix, self.generate_cache_key(key))
    }

    /// The hashed or plain key without the prefix (`generateCacheKey()`).
    #[must_use]
    pub fn generate_cache_key(&self, key: &QueryKey) -> String {
        if self.plain_key { key.plain() } else { key.hashed() }
    }

    /// The tags the entries of this query are stored under: its own tags and the base tags, sorted, without
    /// duplicates.
    #[must_use]
    pub fn effective_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.tags.iter().chain(&self.base_tags).cloned().collect();
        tags.sort();
        tags.dedup();
        tags
    }
}

impl<B: CacheBackend> QueryCache<B> {
    /// The cached result of `key`, or else the closure's result, which is then cached.
    ///
    /// A query that skips the cache runs the closure every time. A cached value that cannot be read as a `T` counts as
    /// missing and is replaced. The closure's error comes back as it is; a cache failure converts through
    /// `E: From<Error>`.
    ///
    /// # Errors
    ///
    /// Fails with the closure's error, or with a cache error when the backend cannot be read or written.
    pub async fn remember<T, E, F, Fut>(&self, key: &QueryKey, callback: F) -> Result<T, E>
    where
        T: Serialize + DeserializeOwned,
        E: From<Error>,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let ttl = match self.cache_for.map(|lifetime| lifetime.resolve(SystemTime::now())) {
            Some(resolved) if !self.avoid => resolved,
            _ => return callback().await,
        };
        if ttl == Resolved::Skip {
            return callback().await;
        }

        // The tag ids are read before the query runs. A flush that lands while the query runs replaces an id, so the
        // result is stored under a namespace nobody reads, never under the new one...
        let storage_key = self.storage_key(key).await?;

        if let Some(raw) = self.backend.get(&storage_key).await?
            && let Ok(value) = serde_json::from_str(&raw)
        {
            return Ok(value);
        }

        let value = callback().await?;
        let raw = serde_json::to_string(&value).map_err(Error::from)?;
        let ttl = match ttl {
            Resolved::For(duration) => Some(duration),
            Resolved::Forever | Resolved::Skip => None,
        };
        self.backend.put(&storage_key, raw, ttl).await?;

        Ok(value)
    }

    /// Forget the cached result of one key, whatever its lifetime.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be read or written.
    pub async fn forget(&self, key: &QueryKey) -> Result<bool> {
        let storage_key = self.storage_key(key).await?;
        self.backend.forget(&storage_key).await
    }

    /// Flush the entries that carry `tags`, or the base tags when `tags` is empty (`flushQueryCache()`).
    ///
    /// Returns the number of tags that were flushed.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be written.
    pub async fn flush_query_cache(&self, tags: &[&str]) -> Result<usize> {
        self.flush_tags(tags.iter().copied()).await
    }

    /// [`flush_query_cache`](Self::flush_query_cache) for any collection of tags, such as a `Vec<String>`.
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be written.
    pub async fn flush_tags<I, S>(&self, tags: I) -> Result<usize>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut tags: Vec<String> = tags.into_iter().map(|tag| tag.as_ref().to_owned()).collect();
        if tags.is_empty() {
            tags.clone_from(&self.base_tags);
        }

        for tag in &tags {
            self.flush_query_cache_with_tag(tag).await?;
        }

        Ok(tags.len())
    }

    /// Flush the entries that carry one tag (`flushQueryCacheWithTag()`).
    ///
    /// # Errors
    ///
    /// Fails when the backend cannot be written.
    pub async fn flush_query_cache_with_tag(&self, tag: &str) -> Result<()> {
        self.backend.put(&tag_key(tag), new_id(), None).await
    }

    async fn storage_key(&self, key: &QueryKey) -> Result<String> {
        let key = self.get_cache_key(key);
        let tags = self.effective_tags();
        if tags.is_empty() {
            return Ok(key);
        }

        let mut ids = Vec::with_capacity(tags.len());
        for tag in &tags {
            ids.push(self.tag_id(tag).await?);
        }
        let namespace = hex(&Sha256::digest(ids.join("|")));

        Ok(format!("{namespace}:{key}"))
    }

    async fn tag_id(&self, tag: &str) -> Result<String> {
        let key = tag_key(tag);
        if let Some(id) = self.backend.get(&key).await? {
            return Ok(id);
        }

        let id = new_id();
        self.backend.put(&key, id.clone(), None).await?;

        Ok(id)
    }
}

fn tag_key(tag: &str) -> String {
    format!("tag:{tag}:key")
}

/// A unique id for a tag: the time, the process, and a counter, hashed.
fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());

    hex(&hasher.finalize()[..16])
}

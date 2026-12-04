use ::laravel::config::Section;

/// The `query_cache` configuration section, read from the environment (the PHP package has no config file, so these
/// are additions for Laravel Rust).
///
/// These are the defaults of every cached query. A query or a model overrides them. Change single fields in
/// `src/app.rs` with `config.section_mut::<QueryCacheConfig>().prefix = "app".into()`.
#[derive(Debug, Clone, Section)]
pub struct QueryCacheConfig {
    /// Turn query caching off everywhere (every query runs against the database). Handy in tests and while debugging.
    #[env("QUERY_CACHE_ENABLED", default = true)]
    pub enabled: bool,
    /// The cache store results go to, by its name in `config.cache.stores`. Unset means the default store.
    #[env("QUERY_CACHE_STORE")]
    pub store: Option<String>,
    /// The prefix of every cache key.
    #[env("QUERY_CACHE_PREFIX", default = "leqc")]
    pub prefix: String,
    /// The lifetime in seconds that `cached()` uses when a model does not set its own. Unset means `cached()` caches
    /// nothing unless the model has a lifetime.
    #[env("QUERY_CACHE_TTL")]
    pub ttl: Option<u64>,
    /// Keep readable keys instead of hashed ones.
    #[env("QUERY_CACHE_PLAIN_KEY", default = false)]
    pub plain_key: bool,
}

impl QueryCacheConfig {
    /// The section of the running application, or the defaults when
    /// [`QueryCacheServiceProvider`](super::QueryCacheServiceProvider) is not registered.
    ///
    /// Call it inside the application (a handler, a job, a test with an `Application`).
    #[must_use]
    pub fn current() -> Self {
        ::laravel::config().get::<Self>().cloned().unwrap_or_default()
    }
}

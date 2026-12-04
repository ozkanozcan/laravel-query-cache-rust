use std::time::Duration;

use ::laravel::cache::Repository;

use crate::backend::CacheBackend;
use crate::error::{Error, Result};

/// Laravel Rust's cache API has no "forever" lifetime, so a result cached forever gets ten years.
const FOREVER: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

/// A cache store of Laravel Rust as a backend: memory, database, Redis and failover stores all work.
impl CacheBackend for Repository {
    async fn get(&self, key: &str) -> Result<Option<String>> {
        Repository::get::<String>(self, key).await.map_err(failed)
    }

    async fn put(&self, key: &str, value: String, ttl: Option<Duration>) -> Result<()> {
        Repository::put(self, key, value, ttl.unwrap_or(FOREVER))
            .await
            .map_err(failed)
    }

    async fn forget(&self, key: &str) -> Result<bool> {
        Repository::forget(self, key).await.map_err(failed)
    }
}

fn failed(error: ::laravel::Error) -> Error {
    Error::backend(error.to_string())
}

/// The cache store a query uses: the named one, else the configured one, else the application's default store.
pub(super) fn repository(store: Option<&str>) -> ::laravel::Result<Repository> {
    let manager = ::laravel::cache::manager();
    let configured;
    let name = match store {
        Some(name) => Some(name),
        None => {
            configured = super::QueryCacheConfig::current().store;
            configured.as_deref()
        }
    };

    match name {
        Some(name) => manager.store(name),
        None => manager.default_store(),
    }
}

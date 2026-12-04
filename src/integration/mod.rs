//! The Laravel Rust integration, behind the `laravel` feature.
//!
//! Everything that touches the framework's API lives in this module so beta changes stay local. The core
//! ([`crate::QueryCache`], [`crate::QueryKey`], [`crate::CacheBackend`]) never depends on it.

mod backend;
mod command;
mod config;
mod model;
mod provider;
mod query;

pub use config::QueryCacheConfig;
pub use model::{QueryCacheable, flush_model_cache, flush_query_cache, flush_query_cache_with_tag, observe};
pub use provider::QueryCacheServiceProvider;
pub use query::{CacheQuery, CacheTable, CachedQuery};

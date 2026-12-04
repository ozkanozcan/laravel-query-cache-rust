//! Cache query results for Laravel Rust: `cache_for`, `cache_forever`, tags, prefixes, the cache store to use,
//! `flush_query_cache`, automatic flushing on model events and `dont_cache`.
//!
//! The Laravel Rust counterpart of [rennokki/laravel-eloquent-query-cache](https://github.com/renoki-co/laravel-eloquent-query-cache)
//! (created by Alex Renoki, Apache-2.0).
//!
//! The crate has two layers:
//!
//! - The core ([`QueryCache`], [`QueryKey`], [`CacheBackend`], [`MemoryBackend`], [`CacheFor`]) works without any
//!   framework: it builds cache keys, emulates tags and remembers results in any backend.
//! - The `laravel` feature (on by default) adds the Laravel Rust integration in the `integration` module: the
//!   [`CachedQuery`](integration::CachedQuery) wrapper for the framework's query builder, the
//!   [`QueryCacheable`](integration::QueryCacheable) model trait, flushing on model events, the `query_cache` config
//!   section, the service provider and the `query-cache:flush` command.
//!
//! > Laravel Rust is in beta, so everything that touches the framework lives in the `integration` module.

mod backend;
mod cache;
mod error;
mod key;
mod lifetime;

pub use backend::{CacheBackend, MemoryBackend};
pub use cache::{DEFAULT_PREFIX, QueryCache};
pub use error::{Error, Result};
pub use key::QueryKey;
pub use lifetime::CacheFor;

#[cfg(feature = "laravel")]
pub mod integration;
#[cfg(feature = "laravel")]
pub use integration::*;

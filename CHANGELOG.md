# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/) (0.x releases may change the API between minor versions).

## [0.1.4] - 2026-12-25

### Changed

- Accept Laravel Rust 0.5 as well as 0.1 to 0.4 (`laravel-rust = ">=0.1, <0.6"`). No code changes; the package builds
  and its tests pass on 0.5.

## [0.1.3] - 2026-12-18

### Changed

- The `laravel` feature now accepts Laravel Rust 0.4 as well as 0.1 to 0.3 (`laravel-rust = ">=0.1, <0.5"`). No
  code changes; the package builds and its tests pass on 0.4.

## [0.1.2] - 2026-12-09

### Changed

- The `laravel` feature now accepts Laravel Rust 0.3 as well as 0.1 and 0.2 (`laravel-rust = ">=0.1, <0.4"`). No
  code changes; the package builds and its tests pass on 0.3.

## [0.1.1] - 2026-12-05

### Changed

- The `laravel` feature now accepts Laravel Rust 0.2 as well as 0.1 (`laravel-rust = ">=0.1, <0.3"`). No code
  changes; the package builds and its tests pass on both lines.

## [0.1.0] - 2026-12-04

### Added

- The framework-independent core: `QueryCache` (cache_for, cache_forever, dont_cache, cache_prefix, cache_tags,
  append_cache_tags, cache_base_tags, with_plain_key, flush_query_cache, flush_query_cache_with_tag), `QueryKey`
  (SHA-256 or plain keys), `CacheFor` (seconds, a duration, a moment or forever), the `CacheBackend` trait and a
  `MemoryBackend`.
- Tags on every backend, emulated with namespace ids the way Laravel's tagged cache works.
- The `laravel` feature: `CachedQuery` for the framework's query builder (`get`, `first`, `find`, `find_many`,
  `paginate`, `count`, `exists`, `sum`, `min`, `max`, `avg`, `pluck`, `value`), the `CacheQuery` and `CacheTable`
  extension traits, the `QueryCacheable` model trait and `cached()`, flushing on `Created`, `Updated` and `Deleted`
  model events (`observe`, `QueryCacheServiceProvider::observe`), the `query_cache` config section
  (`QUERY_CACHE_ENABLED`, `QUERY_CACHE_STORE`, `QUERY_CACHE_PREFIX`, `QUERY_CACHE_TTL`, `QUERY_CACHE_PLAIN_KEY`), the
  `QueryCacheServiceProvider` and the `query-cache:flush` command.
- A `CacheBackend` implementation for `laravel::cache::Repository`, so memory, database, Redis and failover stores work.

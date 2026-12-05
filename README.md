# laravel-query-cache

> Part of **OzSuite**, open-source packages for Laravel Rust by Özkan Özcan. A community package, not an official Laravel package. See [all OzSuite packages](https://github.com/ozkanozcan/laravel-rust-packages).

The Laravel Rust counterpart of [rennokki/laravel-eloquent-query-cache](https://github.com/renoki-co/laravel-eloquent-query-cache)
(created by Alex Renoki and Renoki Co., Apache-2.0): cache the results of database queries in the framework cache with
`cache_for`, `cache_forever`, tags, prefixes, a cache store of your choice, `flush_query_cache`, automatic flushing when
a model is written, and `dont_cache`.

A community package, not an official Laravel package.

> **Beta notice.** Laravel Rust (`laravel-rust` 0.1.x and 0.2.x) is in beta and its API may change before 1.0. All framework code in
> this crate lives in the `integration` module behind the `laravel` feature, so a framework change only touches that
> layer. The cache engine (keys, lifetimes, tags) does not depend on the framework.

## Installation

```shell
cargo add laravel-query-cache
```

The default features are `laravel` and `sqlite`. The framework's `database` feature needs a backend, so pick one:

```toml
laravel-query-cache = { version = "0.1", default-features = false, features = ["laravel", "postgres"] }
```

Use only the cache engine, without Laravel Rust:

```shell
cargo add laravel-query-cache --no-default-features
```

## Register the provider

```rust
use laravel::Application;
use laravel_query_cache::QueryCacheServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(
        QueryCacheServiceProvider::new()
            .observe::<Post>(), // flush Post's cache when a Post is created, updated or deleted
    );
});
```

The provider registers the `query_cache` config section and the `query-cache:flush` command, and listens to the model
events of the models you pass to `observe`. It is optional: without it every query uses the defaults and nothing
flushes on its own.

## Configuration

The PHP package has no config file. These variables are additions for Laravel Rust.

| Variable | Default | Meaning |
| --- | --- | --- |
| `QUERY_CACHE_ENABLED` | `true` | Turn query caching off everywhere. Every query then runs against the database. |
| `QUERY_CACHE_STORE` | the default store | The cache store results go to, by its name in `config.cache.stores`. |
| `QUERY_CACHE_PREFIX` | `leqc` | The prefix of every cache key. |
| `QUERY_CACHE_TTL` | unset | Seconds that `cached()` uses when the model sets no lifetime. |
| `QUERY_CACHE_PLAIN_KEY` | `false` | Readable keys instead of hashed ones. |

## Usage

### Cache a query

```rust
use laravel_query_cache::{CacheFor, CacheQuery};

// The same query for ten minutes: the first call hits the database, the next ones read the cache.
let posts = Post::query()
    .filter(Post::published.eq(true))
    .cache_for(CacheFor::minutes(10))
    .get()
    .await?;

let total = Post::query().cache_forever().count().await?;
let page = Post::query().cache_for(60).paginate(15).await?;
let live = Post::query().cache_for(60).dont_cache().get().await?; // skip the cache
```

`cache_for` takes seconds, a `Duration`, a `SystemTime` (the `DateTime` form) or a `CacheFor`. A lifetime of zero caches
nothing (the PHP package keeps it forever, which is rarely intended). The cached methods are `get`, `first`, `find`,
`find_many`, `paginate`, `count`, `exists`, `sum`, `min`, `max`, `avg`, `pluck` and `value`.

Results are stored as JSON. A model needs `Serialize` (the `#[model]` macro derives it) and `Deserialize` (derive it
yourself: `#[model] #[derive(Deserialize)] pub struct Post { .. }`).

### Tags, prefixes, stores and keys

```rust
Post::query()
    .cache_for(60)
    .cache_tags(["homepage"])         // cacheTags(): replace the tags of this query
    .append_cache_tags(["featured"])  // appendCacheTags()
    .cache_prefix("app")              // cachePrefix()
    .cache_driver("redis")            // cacheDriver(): a store from config.cache.stores
    .with_plain_key(true)             // withPlainKey()
    .get()
    .await?;
```

Every query of a model carries the model's name as its base tag (`cache_base_tags` replaces it). Flush by tag:

```rust
use laravel_query_cache::{flush_query_cache, flush_query_cache_with_tag};

flush_query_cache(&["homepage", "Post"]).await?;   // Model::flushQueryCache(['homepage', Post::class])
flush_query_cache_with_tag("homepage").await?;     // Model::flushQueryCacheWithTag('homepage')
```

```shell
cargo run -- query-cache:flush Post homepage --store=redis
```

Tags work on every store. Laravel Rust's cache has no tag support, so the crate emulates it the way Laravel's tagged
cache does: each tag has an id in the store, an entry lives under a hash of its tags' ids, and flushing a tag replaces its
id. (In PHP, `flushQueryCache()` returns `false` on stores without tags such as `file`.) Flushed entries are orphaned,
never read again, and go away with their lifetime. A result cached forever stays in the store until the store is cleared.

### Model settings and automatic flushing

```rust
use laravel_query_cache::{CacheFor, CacheQuery, QueryCacheable};

impl QueryCacheable for Post {
    fn cache_for() -> Option<CacheFor> {
        Some(CacheFor::minutes(10))         // protected $cacheFor = 600;
    }

    fn cache_tags() -> Vec<String> {
        vec!["posts".into()]                // protected $cacheTags = ['posts'];
    }
    // cache_prefix(), cache_driver(), cache_use_plain_key(), cache_base_tags() and
    // cache_tags_to_invalidate_on_update() work the same way.
}

let posts = Post::query().cached().get().await?; // lifetime, tags, prefix, store and key style from the model
```

`observe::<Post>()` is `static $flushCacheOnUpdate = true`: the model's `Created`, `Updated` and `Deleted` events flush
the tags returned by `cache_tags_to_invalidate_on_update` (the base tags by default). As in PHP, a model that returns no
tag fails the write with a clear error. Writes through a query (`Post::query().delete()`, `insert`, `upsert`) dispatch no
model events: call `flush_model_cache(&post)` or `flush_query_cache(..)` after them.

### Queries without a model

```rust
use laravel_query_cache::CacheTable;

let rows: Vec<Row> = db::table("posts").cache_for(60).cache_tags(["raw"]).get_as().await?;
```

### Plain Rust

```rust
use laravel_query_cache::{CacheFor, Error, MemoryBackend, QueryCache, QueryKey};

let cache = QueryCache::new(MemoryBackend::new())
    .cache_for(CacheFor::minutes(10))
    .cache_base_tags(["posts"]);

let key = QueryKey::new("app", "get", "select * from `posts`").bindings(["1"]);
let posts: Vec<String> = cache.remember(&key, || async { Ok::<_, Error>(load_posts().await) }).await?;

cache.flush_query_cache(&[]).await?; // no tags given: the base tags
```

Implement `CacheBackend` (three async methods) to use any other cache.

## Differences from the PHP package

- Tags work on every store (see above), so `flush_query_cache` never returns `false`.
- A zero lifetime caches nothing; PHP keeps it forever.
- Cache keys hash length-prefixed parts, so two different queries cannot collide by concatenation. Keys are not
  compatible with the PHP package's, and values are JSON, so Rust and PHP applications must not share a store.
- "Forever" is ten years on the framework's stores, because `laravel::cache` has no forever lifetime.
- Settings are methods of `QueryCacheable`, not properties. `cache_for()` covers both `$cacheFor` and `cacheForValue()`.
- Pivot events (`belongsToManyAttached` and the other five) and `restored`/`forceDeleted` are not reported by Laravel Rust
  0.1.x, so they cannot flush on their own. `useWritePdo()` has no counterpart either: queries that must not be cached
  should call `dont_cache()`.

## Coverage of the PHP package

| Feature of `rennokki/laravel-eloquent-query-cache` | Status |
| --- | --- |
| `cacheFor()` with seconds or a `DateTime` | done (`cache_for`) |
| `cacheFor(null)`, `dontCache()`, `doNotCache()` | done (`dont_cache`, `do_not_cache`) |
| `cacheForever()` | done |
| `cachePrefix()` | done |
| `cacheTags()`, `appendCacheTags()`, `cacheBaseTags()` | done |
| `cacheDriver()` | done (`cache_driver`, a store name) |
| `withPlainKey()`, hashed keys | done (SHA-256) |
| `flushQueryCache()`, `flushQueryCacheWithTag()` | done |
| `getCacheKey()`, `generateCacheKey()`, `generatePlainCacheKey()` | done |
| The `get*` and `shouldAvoidCache()` / `shouldUsePlainKey()` accessors | done |
| `QueryCacheable` model trait, `$cacheFor` `$cacheTags` `$cachePrefix` `$cacheDriver` `$cacheUsePlainKey` and the `*Value()` methods | done (trait methods) |
| `getCacheBaseTags()`, `getCacheTagsToInvalidateOnUpdate()` | done |
| `$flushCacheOnUpdate` and the observer for created, updated, deleted | done (`observe`) |
| Cached `get`, `first`, `find`, `pluck`, `value`, `count`, `sum`, `min`, `max`, `avg`, `exists`, `paginate` | done |
| Query builder (`DB::table`) caching | done (`CacheTable`) |
| Config, service provider, console command | added (`query_cache` section, provider, `query-cache:flush`) |
| `simplePaginate()` | not done: the framework's `SimplePaginator` cannot be built outside the framework |
| `selectSub()` merging the subquery's tags | not done: add them with `append_cache_tags` |
| Observer for `forceDeleted`, `restored`, `belongsToMany` / `morphToMany` attach, detach, update pivot | not applicable: Laravel Rust has no such events |
| `useWritePdo()` disables the cache | not applicable: the query builder does not expose it |
| Livewire support, `QueryCacheModuleInterface` | not applicable in Rust |

**Estimated coverage: about 85% of the PHP package's features, including its Laravel integration.**

## Feature flags

| Feature | Meaning |
| --- | --- |
| `laravel` (default) | The Laravel Rust integration: config section, provider, cached queries, model events, command. |
| `sqlite` (default), `postgres`, `mysql` | The database backend of `laravel-rust` the integration builds on. |

## Testing

```shell
cargo test
cargo test --no-default-features
```

The core is covered by pure unit tests (keys, lifetimes, tags, flushing). The integration runs against the framework's
in-memory SQLite and memory cache. No external service is used.

## OzSuite packages

OzSuite is a family of open-source packages for Laravel Rust, maintained by Özkan Özcan. The full, up-to-date list lives at [ozkanozcan/laravel-rust-packages](https://github.com/ozkanozcan/laravel-rust-packages).

## Support and custom work

This package is built and maintained by [Özkan Özcan](https://ozkanozcan.com). See it running in the
[live demo](https://rustdemo.ozkanozcan.com).

Need a fix sooner, a custom feature, a port of another Laravel package, or a project moved to Laravel Rust?
[Hire me](https://ozkanozcan.com/laravel-rust/?utm_source=github&utm_medium=readme&utm_campaign=laravel-query-cache-rust): I reply within one working day.

## License

MIT. See [LICENSE](LICENSE). The API mirrors `rennokki/laravel-eloquent-query-cache` (Apache-2.0, Copyright Renoki Co.);
its notice is in [NOTICE](NOTICE) and the license text in [LICENSE-APACHE](LICENSE-APACHE).

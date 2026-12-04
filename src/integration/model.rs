use ::laravel::event::{Dispatcher, Event};
use ::laravel::model::{Created, Deleted, Model, Updated};

use super::backend::repository;
use crate::{CacheFor, QueryCache};

/// What a model tells the query cache: the counterpart of the `QueryCacheable` trait of the PHP package and of the
/// properties and `*Value()` methods it reads.
///
/// Every method has a default, so an empty `impl QueryCacheable for Post {}` is enough:
///
/// ```ignore
/// impl QueryCacheable for Post {
///     fn cache_for() -> Option<CacheFor> {
///         Some(CacheFor::minutes(10)) // `protected $cacheFor = 600;`
///     }
///
///     fn cache_tags() -> Vec<String> {
///         vec!["posts".into()] // `protected $cacheTags = ['posts'];`
///     }
/// }
///
/// let posts = Post::query().cached().get().await?; // lifetime and tags come from the model
/// ```
///
/// Methods instead of properties, because Rust has no per-instance property defaults: `cache_for()` is both
/// `$cacheFor` and `cacheForValue()`.
pub trait QueryCacheable: Model {
    /// How long queries of this model are cached when they use [`cached`](super::CacheQuery::cached) (`$cacheFor`).
    /// `None` falls back to the `QUERY_CACHE_TTL` configuration.
    #[must_use]
    fn cache_for() -> Option<CacheFor> {
        None
    }

    /// Tags added to every query of this model (`$cacheTags`).
    #[must_use]
    fn cache_tags() -> Vec<String> {
        Vec::new()
    }

    /// The key prefix of this model's queries (`$cachePrefix`). `None` falls back to the configuration.
    #[must_use]
    fn cache_prefix() -> Option<String> {
        None
    }

    /// The cache store of this model's queries (`$cacheDriver`). `None` falls back to the configuration.
    #[must_use]
    fn cache_driver() -> Option<String> {
        None
    }

    /// Use readable keys for this model's queries (`$cacheUsePlainKey`).
    #[must_use]
    fn cache_use_plain_key() -> bool {
        false
    }

    /// The tags that every query of this model carries (`getCacheBaseTags()`): the model's name.
    #[must_use]
    fn cache_base_tags() -> Vec<String> {
        vec![Self::META.name.to_owned()]
    }

    /// The tags to flush when a model is written (`getCacheTagsToInvalidateOnUpdate()`). `relation` names the relation
    /// of a pivot change, which Laravel Rust does not report yet, so it is always `None` today.
    #[must_use]
    fn cache_tags_to_invalidate_on_update(&self, relation: Option<&str>) -> Vec<String> {
        let _ = relation;

        Self::cache_base_tags()
    }
}

/// Flush the cache of `model` after it was created, updated or deleted.
///
/// This is what [`observe`] runs, exposed for writes that dispatch no model events (`Post::query().delete()`,
/// `insert`, `upsert`) and for a transaction's own timing.
///
/// # Errors
///
/// Fails when the model names no tag to flush (the PHP package throws too), or when the cache store cannot be written.
pub async fn flush_model_cache<M: QueryCacheable>(model: &M) -> ::laravel::Result<usize> {
    let tags = model.cache_tags_to_invalidate_on_update(None);
    if tags.is_empty() {
        return Err(::laravel::Error::msg(format!(
            "automatic invalidation for {} works only if at least one tag to be invalidated is specified",
            M::META.name
        )));
    }

    flush_query_cache_in(M::cache_driver().as_deref(), &tags).await
}

/// Flush the cache of a model after `Created`, `Updated` and `Deleted` events: the counterpart of
/// `static $flushCacheOnUpdate = true` and the `FlushQueryCacheObserver`.
///
/// Register it for each model on the event dispatcher, usually through
/// [`QueryCacheServiceProvider::observe`](super::QueryCacheServiceProvider::observe):
///
/// ```ignore
/// Application::configure().with_events(|events, _| {
///     laravel_query_cache::observe::<Post>(events);
/// })
/// ```
///
/// Writes through a query (`Post::query().delete()`, `insert`, `upsert`) dispatch no model events. Call
/// [`flush_query_cache`] after them.
pub fn observe<M: QueryCacheable>(events: &mut Dispatcher) {
    events.listen(|event: Event<Created<M>>| async move { flush_model_cache(&event.model).await.map(drop) });
    events.listen(|event: Event<Updated<M>>| async move { flush_model_cache(&event.model).await.map(drop) });
    events.listen(|event: Event<Deleted<M>>| async move { flush_model_cache(&event.model).await.map(drop) });
}

/// Flush the entries that carry any of `tags` in the configured cache store (`Model::flushQueryCache($tags)`).
///
/// # Errors
///
/// Fails when the store does not exist or cannot be written.
pub async fn flush_query_cache<S: AsRef<str>>(tags: &[S]) -> ::laravel::Result<usize> {
    flush_query_cache_in(None, tags).await
}

/// Flush the entries that carry one tag (`Model::flushQueryCacheWithTag($tag)`).
///
/// # Errors
///
/// Fails when the store does not exist or cannot be written.
pub async fn flush_query_cache_with_tag(tag: &str) -> ::laravel::Result<()> {
    flush_query_cache_in(None, &[tag]).await.map(drop)
}

pub(super) async fn flush_query_cache_in<S: AsRef<str>>(store: Option<&str>, tags: &[S]) -> ::laravel::Result<usize> {
    let cache = QueryCache::detached().with_backend(repository(store)?);

    Ok(cache.flush_tags(tags).await?)
}

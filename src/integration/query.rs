use std::borrow::Borrow;
use std::future::Future;

use ::laravel::db::{self, Builder, Decode, FromRow, IntoColumn, IntoExpr, Value};
use ::laravel::model::{Column, Model, QueryTable};
use ::laravel::pagination::{Paginator, current_page};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::backend::repository;
use super::config::QueryCacheConfig;
use super::model::QueryCacheable;
use crate::{CacheFor, QueryCache, QueryKey};

/// A query whose results go through the cache: the counterpart of the `Rennokki\QueryCache\Query\Builder`.
///
/// Start from a query with [`CacheQuery::cache_for`] (or `cache_forever`, `cached`), chain the options, then run the
/// query with the methods below. Results are stored as JSON, so a model needs `Serialize` (the `#[model]` macro
/// derives it) and `Deserialize` (derive it yourself) to be cached.
///
/// ```ignore
/// use laravel_query_cache::CacheQuery;
///
/// let posts = Post::query()
///     .filter(Post::published.eq(true))
///     .cache_for(CacheFor::minutes(10))
///     .cache_tags(["homepage"])
///     .get()
///     .await?;
/// ```
///
/// What the PHP package has as `cacheDriver()` is [`cache_driver`](Self::cache_driver): the name of a store in
/// `config.cache.stores`.
#[must_use = "a query does nothing until it runs"]
pub struct CachedQuery<M = ()> {
    query: Builder<M>,
    cache: QueryCache<()>,
    store: Option<String>,
    connection: Option<String>,
    enabled: bool,
}

impl<M> std::fmt::Debug for CachedQuery<M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedQuery")
            .field("cache", &self.cache)
            .field("store", &self.store)
            .field("connection", &self.connection)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

impl<M> CachedQuery<M> {
    /// Wrap a query. It does not cache until [`cache_for`](Self::cache_for) or
    /// [`cache_forever`](Self::cache_forever) is called. Defaults come from the `query_cache` config section.
    ///
    /// Call it inside the application.
    pub fn new(query: Builder<M>) -> Self {
        let config = QueryCacheConfig::current();

        Self {
            query,
            cache: QueryCache::detached()
                .cache_prefix(config.prefix)
                .with_plain_key(config.plain_key),
            store: None,
            connection: None,
            enabled: config.enabled,
        }
    }

    /// Cache the result for `lifetime`: a `Duration`, a number of seconds, a `SystemTime` or a [`CacheFor`].
    pub fn cache_for(mut self, lifetime: impl Into<CacheFor>) -> Self {
        self.cache = self.cache.cache_for(lifetime);
        self
    }

    /// Cache the result until its tags are flushed (`cacheForever()`).
    pub fn cache_forever(mut self) -> Self {
        self.cache = self.cache.cache_forever();
        self
    }

    /// Do not cache this query (`dontCache()`).
    pub fn dont_cache(mut self) -> Self {
        self.cache = self.cache.dont_cache();
        self
    }

    /// Alias for [`dont_cache`](Self::dont_cache) (`doNotCache()`).
    pub fn do_not_cache(self) -> Self {
        self.dont_cache()
    }

    /// Set the key prefix (`cachePrefix()`).
    pub fn cache_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.cache = self.cache.cache_prefix(prefix);
        self
    }

    /// Replace the tags of this query (`cacheTags()`).
    pub fn cache_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.cache = self.cache.cache_tags(tags);
        self
    }

    /// Add tags to this query's (`appendCacheTags()`).
    pub fn append_cache_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.cache = self.cache.append_cache_tags(tags);
        self
    }

    /// Replace the base tags, the ones every cached query of a model carries (`cacheBaseTags()`).
    pub fn cache_base_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.cache = self.cache.cache_base_tags(tags);
        self
    }

    /// Use the named cache store for this query (`cacheDriver()`).
    pub fn cache_driver(mut self, store: impl Into<String>) -> Self {
        self.store = Some(store.into());
        self
    }

    /// Use readable keys instead of hashed ones (`withPlainKey()`).
    pub fn with_plain_key(mut self, plain: bool) -> Self {
        self.cache = self.cache.with_plain_key(plain);
        self
    }

    /// Run the query on a named database connection. The connection name is part of the cache key.
    pub fn connection(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        self.query = self.query.connection(name.clone());
        self.connection = Some(name);
        self
    }

    /// Change the underlying query, such as adding clauses after the cache options.
    pub fn scope(mut self, clauses: impl FnOnce(Builder<M>) -> Builder<M>) -> Self {
        self.query = clauses(self.query);
        self
    }

    /// The underlying query.
    #[must_use]
    pub fn query(&self) -> &Builder<M> {
        &self.query
    }

    /// The caching options, for inspection (`getCacheFor()`, `getCacheTags()` and friends).
    #[must_use]
    pub fn options(&self) -> &QueryCache<()> {
        &self.cache
    }

    /// Whether this query skips the cache (`shouldAvoidCache()`): it was not given a lifetime, it was told not to
    /// cache, or `QUERY_CACHE_ENABLED` is off.
    #[must_use]
    pub fn should_avoid_cache(&self) -> bool {
        !self.enabled || self.cache.should_avoid_cache()
    }

    /// The cache key of the query read with `method` (`getCacheKey()`), for debugging and for
    /// [`flush`](Self::forget).
    ///
    /// # Errors
    ///
    /// Fails when the query cannot compile or its connection cannot be resolved.
    pub fn cache_key(&self, method: &str) -> ::laravel::Result<String> {
        Ok(self.cache.get_cache_key(&self.key(method, &self.query)?))
    }

    /// Forget the cached result of the query read with `method` (`get`, `first`, `count` ...).
    ///
    /// # Errors
    ///
    /// Fails when the query cannot compile or the cache store cannot be written.
    pub async fn forget(&self, method: &str) -> ::laravel::Result<bool> {
        let key = self.key(method, &self.query)?;

        Ok(self
            .cache
            .clone()
            .with_backend(repository(self.store.as_deref())?)
            .forget(&key)
            .await?)
    }

    /// Flush the cache entries that carry this query's tags and base tags.
    ///
    /// # Errors
    ///
    /// Fails when the cache store cannot be written.
    pub async fn flush_query_cache(&self) -> ::laravel::Result<usize> {
        let cache = self.cache.clone().with_backend(repository(self.store.as_deref())?);

        Ok(cache.flush_tags(self.cache.effective_tags()).await?)
    }

    fn key<N>(&self, method: &str, keyed: &Builder<N>) -> ::laravel::Result<QueryKey> {
        let sql = keyed.to_sql()?;
        let connection = match &self.connection {
            Some(name) => name.clone(),
            None => db::default_connection()?.name().to_owned(),
        };

        Ok(QueryKey::new(connection, method, sql.text())
            .bindings(sql.bindings().iter().map(|value: &Value<'static>| format!("{value:?}"))))
    }

    /// Run `run` through the cache, keyed by `keyed` read with `method`.
    async fn through<N, T, F, Fut>(&self, method: &str, keyed: &Builder<N>, run: F) -> ::laravel::Result<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce() -> Fut,
        Fut: Future<Output = ::laravel::Result<T>>,
    {
        if self.should_avoid_cache() {
            return run().await;
        }

        let key = self.key(method, keyed)?;
        let cache = self.cache.clone().with_backend(repository(self.store.as_deref())?);

        cache.remember(&key, run).await
    }
}

/// Reads that work for every query.
impl<M> CachedQuery<M> {
    /// The number of rows, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn count(&self) -> ::laravel::Result<u64> {
        self.through("count", &self.query, || self.query.count()).await
    }

    /// Whether any row matches, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn exists(&self) -> ::laravel::Result<bool> {
        self.through("exists", &self.query, || self.query.exists()).await
    }

    /// The sum of a column, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn sum<T, C>(&self, column: C) -> ::laravel::Result<Option<T>>
    where
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
        C: IntoColumn + Clone,
    {
        let method = format!("sum:{:?}", column.clone().into_column());

        self.through(&method, &self.query, || self.query.sum::<T>(column)).await
    }

    /// The smallest value of a column, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn min<T, C>(&self, column: C) -> ::laravel::Result<Option<T>>
    where
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
        C: IntoColumn + Clone,
    {
        let method = format!("min:{:?}", column.clone().into_column());

        self.through(&method, &self.query, || self.query.min::<T>(column)).await
    }

    /// The largest value of a column, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn max<T, C>(&self, column: C) -> ::laravel::Result<Option<T>>
    where
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
        C: IntoColumn + Clone,
    {
        let method = format!("max:{:?}", column.clone().into_column());

        self.through(&method, &self.query, || self.query.max::<T>(column)).await
    }

    /// The average of a column, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn avg<C: IntoColumn + Clone>(&self, column: C) -> ::laravel::Result<Option<f64>> {
        let method = format!("avg:{:?}", column.clone().into_column());

        self.through(&method, &self.query, || self.query.avg(column)).await
    }
}

/// Reads of a model query.
impl<M> CachedQuery<M>
where
    M: Model + Serialize + DeserializeOwned,
{
    /// Every matching model, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn get(&self) -> ::laravel::Result<Vec<M>> {
        self.through("get", &self.query, || self.query.get()).await
    }

    /// The first matching model, cached (a miss is cached too).
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn first(&self) -> ::laravel::Result<Option<M>> {
        let keyed = self.query.clone().limit(1);

        self.through("first", &keyed, || self.query.first()).await
    }

    /// The model with this key, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn find(&self, key: impl IntoExpr) -> ::laravel::Result<Option<M>> {
        let found = self.query.clone().filter(M::META.key.expr().eq(key));
        let keyed = found.clone().limit(1);

        self.through("first", &keyed, || found.first()).await
    }

    /// The models with these keys, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn find_many<K>(&self, keys: K) -> ::laravel::Result<Vec<M>>
    where
        K: IntoIterator<Item: Borrow<M::Key> + IntoExpr>,
    {
        let keys: Vec<_> = keys.into_iter().map(IntoExpr::into_expr).collect();
        let found = self.query.clone().filter(M::META.key.expr().is_in(keys));

        self.through("get", &found, || found.get()).await
    }

    /// One page of models with the total count, both cached. The page comes from the current request's `page` query
    /// parameter, as it does for the framework's `paginate`.
    ///
    /// A flush forgets the pages and the count together, because they carry the same tags.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn paginate(&self, per_page: u64) -> ::laravel::Result<Paginator<M>> {
        let per_page = per_page.max(1);
        let page = current_page();
        let total = self.count().await?;
        let offset = (page - 1).saturating_mul(per_page);

        let items = if offset < total {
            let paged = self.query.clone().offset(offset).limit(per_page);

            self.through("get", &paged, || paged.get()).await?
        } else {
            Vec::new()
        };

        Ok(Paginator::new(items, total, per_page, page))
    }

    /// One column of every matching row, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn pluck<C, T>(&self, column: Column<C, T>) -> ::laravel::Result<Vec<T>>
    where
        C: QueryTable<M>,
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
    {
        let method = format!("pluck:{}", column.name());

        self.through(&method, &self.query, || self.query.pluck(column)).await
    }

    /// One column of the first matching row, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn value<C, T>(&self, column: Column<C, T>) -> ::laravel::Result<Option<T>>
    where
        C: QueryTable<M>,
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
    {
        let method = format!("value:{}", column.name());
        let keyed = self.query.clone().limit(1);

        self.through(&method, &keyed, || self.query.value(column)).await
    }
}

/// Reads of a query on a table, which maps its rows into a type of your choice.
impl CachedQuery<()> {
    /// Every matching row as `T`, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn get_as<T>(&self) -> ::laravel::Result<Vec<T>>
    where
        T: FromRow + Serialize + DeserializeOwned,
    {
        self.through("get", &self.query, || self.query.get::<T>()).await
    }

    /// The first matching row as `T`, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn first_as<T>(&self) -> ::laravel::Result<Option<T>>
    where
        T: FromRow + Serialize + DeserializeOwned,
    {
        let keyed = self.query.clone().limit(1);

        self.through("first", &keyed, || self.query.first::<T>()).await
    }

    /// One column of every matching row, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn pluck_column<T, C>(&self, column: C) -> ::laravel::Result<Vec<T>>
    where
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
        C: IntoColumn + Clone,
    {
        let method = format!("pluck:{:?}", column.clone().into_column());

        self.through(&method, &self.query, || self.query.pluck::<T>(column))
            .await
    }

    /// One column of the first matching row, cached.
    ///
    /// # Errors
    ///
    /// Fails when the query or the cache store fails.
    pub async fn value_of<T, C>(&self, column: C) -> ::laravel::Result<Option<T>>
    where
        T: Decode + Send + Serialize + DeserializeOwned + 'static,
        C: IntoColumn + Clone,
    {
        let method = format!("value:{:?}", column.clone().into_column());
        let keyed = self.query.clone().limit(1);

        self.through(&method, &keyed, || self.query.value::<T>(column)).await
    }
}

/// Start caching a model query: the counterpart of `Model::cacheFor(...)` on the Eloquent builder.
///
/// The cached query carries the model's name as its base tag, so [`observe`](super::observe) and
/// [`flush_model_cache`](super::flush_model_cache) flush it.
pub trait CacheQuery<M>: Sized {
    /// Cache the result for `lifetime` (`cacheFor()`).
    fn cache_for(self, lifetime: impl Into<CacheFor>) -> CachedQuery<M>;

    /// Cache the result until its tags are flushed (`cacheForever()`).
    fn cache_forever(self) -> CachedQuery<M>;

    /// Cache with the model's own settings: the lifetime, tags, prefix, store and key style of its
    /// [`QueryCacheable`] implementation. Without a lifetime there or in `QUERY_CACHE_TTL` the query is not cached.
    fn cached(self) -> CachedQuery<M>
    where
        M: QueryCacheable;

    /// A cached query that does not cache until it gets a lifetime (`dontCache()`).
    fn dont_cache(self) -> CachedQuery<M>;
}

impl<M: Model> CacheQuery<M> for Builder<M> {
    fn cache_for(self, lifetime: impl Into<CacheFor>) -> CachedQuery<M> {
        CachedQuery::new(self)
            .cache_base_tags([M::META.name])
            .cache_for(lifetime)
    }

    fn cache_forever(self) -> CachedQuery<M> {
        CachedQuery::new(self).cache_base_tags([M::META.name]).cache_forever()
    }

    fn cached(self) -> CachedQuery<M>
    where
        M: QueryCacheable,
    {
        let mut cached = CachedQuery::new(self)
            .cache_base_tags(M::cache_base_tags())
            .cache_tags(M::cache_tags());

        if let Some(prefix) = M::cache_prefix() {
            cached = cached.cache_prefix(prefix);
        }
        if let Some(store) = M::cache_driver() {
            cached = cached.cache_driver(store);
        }
        if M::cache_use_plain_key() {
            cached = cached.with_plain_key(true);
        }

        match M::cache_for().or_else(|| QueryCacheConfig::current().ttl.map(CacheFor::seconds)) {
            Some(lifetime) => cached.cache_for(lifetime),
            None => cached,
        }
    }

    fn dont_cache(self) -> CachedQuery<M> {
        CachedQuery::new(self).cache_base_tags([M::META.name]).dont_cache()
    }
}

/// Start caching a query on a table (`db::table("posts")`), which has no model.
///
/// There is no model name to tag it with, so give it tags with [`CachedQuery::cache_tags`] and flush them with
/// [`flush_query_cache`](super::flush_query_cache).
pub trait CacheTable: Sized {
    /// Cache the result for `lifetime`.
    fn cache_for(self, lifetime: impl Into<CacheFor>) -> CachedQuery<()>;

    /// Cache the result until its tags are flushed.
    fn cache_forever(self) -> CachedQuery<()>;
}

impl CacheTable for Builder {
    fn cache_for(self, lifetime: impl Into<CacheFor>) -> CachedQuery<()> {
        CachedQuery::new(self).cache_for(lifetime)
    }

    fn cache_forever(self) -> CachedQuery<()> {
        CachedQuery::new(self).cache_forever()
    }
}

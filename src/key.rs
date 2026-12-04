use std::fmt::Write as _;

use sha2::{Digest, Sha256};

/// The parts of a query that make its cache key: the counterpart of `generatePlainCacheKey()`.
///
/// The key is built from the connection name, the method that reads the result (`get`, `first`, `count` ...), an
/// optional id, the SQL text and its bindings, and an optional suffix. Two queries share a cache entry only when all of
/// them are equal.
///
/// ```
/// use laravel_query_cache::QueryKey;
///
/// let key = QueryKey::new("app", "get", "select * from `posts` where `id` = ?").bindings(["1"]);
///
/// assert_eq!(key.plain(), "app|get||select * from `posts` where `id` = ?|[\"1\"]|");
/// assert_eq!(key.hashed().len(), 64);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QueryKey {
    connection: String,
    method: String,
    id: Option<String>,
    sql: String,
    bindings: Vec<String>,
    appends: Option<String>,
}

impl QueryKey {
    /// A key for `sql` read by `method` on `connection`.
    #[must_use]
    pub fn new(connection: impl Into<String>, method: impl Into<String>, sql: impl Into<String>) -> Self {
        Self {
            connection: connection.into(),
            method: method.into(),
            id: None,
            sql: sql.into(),
            bindings: Vec::new(),
            appends: None,
        }
    }

    /// The bound values of the query, as text, in placeholder order.
    #[must_use]
    pub fn bindings<I, S>(mut self, bindings: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.bindings = bindings.into_iter().map(Into::into).collect();
        self
    }

    /// An id that tells apart two reads of the same query (the `$id` argument of `getCacheKey()`).
    #[must_use]
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// A suffix for the key (the `$appends` argument of `getCacheKey()`).
    #[must_use]
    pub fn appends(mut self, appends: impl Into<String>) -> Self {
        self.appends = Some(appends.into());
        self
    }

    /// The readable key, used when [`QueryCache::with_plain_key`](crate::QueryCache::with_plain_key) is on.
    #[must_use]
    pub fn plain(&self) -> String {
        let bindings = serde_json::to_string(&self.bindings).unwrap_or_default();

        format!(
            "{}|{}|{}|{}|{}|{}",
            self.connection,
            self.method,
            self.id.as_deref().unwrap_or_default(),
            self.sql,
            bindings,
            self.appends.as_deref().unwrap_or_default()
        )
    }

    /// The SHA-256 hash of the key as 64 hex characters, the default form in the cache.
    ///
    /// Every part is length-prefixed before hashing, so `("ab", "c")` and `("a", "bc")` never collide.
    #[must_use]
    pub fn hashed(&self) -> String {
        let mut hasher = Sha256::new();
        let mut part = |text: &str| {
            hasher.update(u64::try_from(text.len()).unwrap_or(u64::MAX).to_le_bytes());
            hasher.update(text.as_bytes());
        };

        part(&self.connection);
        part(&self.method);
        part(self.id.as_deref().unwrap_or_default());
        part(&self.sql);
        part(&self.bindings.len().to_string());
        for binding in &self.bindings {
            part(binding);
        }
        part(self.appends.as_deref().unwrap_or_default());

        hex(&hasher.finalize())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a String cannot fail...
        let _ = write!(text, "{byte:02x}");
    }
    text
}

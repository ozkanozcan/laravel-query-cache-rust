use thiserror::Error;

/// Everything that can go wrong in the query cache.
///
/// Messages never contain cached values, so the error is safe to log.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// The cache backend failed to read or write.
    #[error("cache backend failed: {0}")]
    Backend(String),
    /// A value could not be turned into JSON, or the cached JSON could not be read back.
    #[error("cache value could not be encoded or decoded: {0}")]
    Codec(#[from] serde_json::Error),
}

impl Error {
    /// A backend error with a message, for [`CacheBackend`](crate::CacheBackend) implementations.
    pub fn backend(message: impl Into<String>) -> Self {
        Self::Backend(message.into())
    }
}

/// The result type of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

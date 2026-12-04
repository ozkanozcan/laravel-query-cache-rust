use ::laravel::console::{Console, command};

use super::model::flush_query_cache_in;

/// Flush the query cache entries that carry the given tags.
///
/// A model's tag is its name, for example `query-cache:flush Post User`.
#[command("query-cache:flush")]
pub async fn query_cache_flush(
    /// The tags to flush.
    #[arg(required = true)]
    tags: Vec<String>,
    /// The cache store to flush, instead of the configured one.
    #[arg(long)]
    store: Option<String>,
    console: &mut Console,
) -> u8 {
    match flush_query_cache_in(store.as_deref(), &tags).await {
        Ok(count) => {
            console.success(format!("Flushed {count} query cache tag(s): {}.", tags.join(", ")));

            0
        }
        Err(error) => {
            console.error(format!("Could not flush the query cache: {error}"));

            1
        }
    }
}

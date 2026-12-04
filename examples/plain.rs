//! The query cache without any framework: results of a pretend "database" call, cached with tags.
//!
//! ```shell
//! cargo run --example plain --no-default-features
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use laravel_query_cache::{CacheFor, Error, MemoryBackend, QueryCache, QueryKey};

static QUERIES: AtomicUsize = AtomicUsize::new(0);

async fn load_posts() -> Result<Vec<String>, Error> {
    QUERIES.fetch_add(1, Ordering::SeqCst);
    Ok(vec!["Hello, World!".to_owned()])
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(CacheFor::minutes(10))
        .cache_base_tags(["App\\Models\\Post"]);

    let key = QueryKey::new("app", "get", "select * from `posts`");

    for _ in 0..3 {
        let posts = cache.remember(&key, load_posts).await?;
        println!("{posts:?}");
    }
    println!("queries run: {}", QUERIES.load(Ordering::SeqCst));

    // Something changed: flush the base tags and the next read runs the query again.
    cache.flush_query_cache(&[]).await?;
    cache.remember(&key, load_posts).await?;
    println!("queries run after the flush: {}", QUERIES.load(Ordering::SeqCst));

    Ok(())
}

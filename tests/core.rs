//! The framework-independent engine: keys, lifetimes, tags and flushing.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use laravel_query_cache::{CacheBackend, CacheFor, Error, MemoryBackend, QueryCache, QueryKey};

fn key(sql: &str) -> QueryKey {
    QueryKey::new("app", "get", sql)
}

/// Runs the query through the cache and counts how often the "database" was hit.
async fn run(cache: &QueryCache<MemoryBackend>, key: &QueryKey, calls: &AtomicUsize) -> Vec<String> {
    cache
        .remember(key, || async {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            Ok::<_, Error>(vec![format!("row-{n}")])
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_cached_query_runs_once() {
    let cache = QueryCache::new(MemoryBackend::new()).cache_for(60);
    let calls = AtomicUsize::new(0);
    let key = key("select * from posts");

    assert_eq!(run(&cache, &key, &calls).await, ["row-1"]);
    assert_eq!(run(&cache, &key, &calls).await, ["row-1"]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_new_cache_does_not_cache_until_it_has_a_lifetime() {
    let calls = AtomicUsize::new(0);
    let key = key("select 1");

    let cache = QueryCache::new(MemoryBackend::new());
    assert!(cache.should_avoid_cache());
    run(&cache, &key, &calls).await;
    run(&cache, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(cache.backend().is_empty());

    let cache = cache.cache_for(60);
    assert!(!cache.should_avoid_cache());
}

#[tokio::test]
async fn dont_cache_skips_the_cache_and_cache_for_turns_it_back_on() {
    let calls = AtomicUsize::new(0);
    let key = key("select 1");

    let cache = QueryCache::new(MemoryBackend::new()).cache_for(60).dont_cache();
    assert!(cache.should_avoid_cache());
    run(&cache, &key, &calls).await;
    run(&cache, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let cache = cache.do_not_cache().cache_for(60);
    run(&cache, &key, &calls).await;
    run(&cache, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let cache = cache.avoid_cache(true);
    run(&cache, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn different_queries_have_different_entries() {
    let cache = QueryCache::new(MemoryBackend::new()).cache_for(60);
    let calls = AtomicUsize::new(0);

    let a = run(&cache, &key("select * from a"), &calls).await;
    let b = run(&cache, &key("select * from b"), &calls).await;
    let c = run(&cache, &key("select * from a").bindings(["1"]), &calls).await;
    let d = run(&cache, &QueryKey::new("other", "get", "select * from a"), &calls).await;
    let e = run(&cache, &QueryKey::new("app", "first", "select * from a"), &calls).await;

    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert_eq!([a, b, c, d, e].concat(), ["row-1", "row-2", "row-3", "row-4", "row-5"]);
}

#[tokio::test]
async fn an_entry_expires_after_its_lifetime() {
    let cache = QueryCache::new(MemoryBackend::new()).cache_for(Duration::from_millis(40));
    let calls = AtomicUsize::new(0);
    let key = key("select 1");

    run(&cache, &key, &calls).await;
    run(&cache, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(run(&cache, &key, &calls).await, ["row-2"]);
}

#[tokio::test]
async fn a_moment_is_a_lifetime_too() {
    let calls = AtomicUsize::new(0);
    let key = key("select 1");

    let later = QueryCache::new(MemoryBackend::new()).cache_for(SystemTime::now() + Duration::from_secs(60));
    run(&later, &key, &calls).await;
    run(&later, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A moment that has passed, and a zero lifetime, cache nothing...
    let past = QueryCache::new(MemoryBackend::new()).cache_for(SystemTime::now() - Duration::from_secs(5));
    run(&past, &key, &calls).await;
    run(&past, &key, &calls).await;
    let zero = QueryCache::new(MemoryBackend::new()).cache_for(CacheFor::seconds(0));
    run(&zero, &key, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert!(past.backend().is_empty() && zero.backend().is_empty());
}

#[tokio::test]
async fn forever_has_no_expiry_and_lifetime_helpers_add_up() {
    assert_eq!(CacheFor::minutes(2), CacheFor::seconds(120));
    assert_eq!(CacheFor::hours(1), CacheFor::seconds(3600));
    assert_eq!(CacheFor::days(1), CacheFor::seconds(86_400));
    assert_eq!(CacheFor::from(30_u64), CacheFor::For(Duration::from_secs(30)));

    let cache = QueryCache::new(MemoryBackend::new()).cache_forever();
    assert_eq!(cache.get_cache_for(), Some(CacheFor::Forever));
    let calls = AtomicUsize::new(0);
    run(&cache, &key("select 1"), &calls).await;
    run(&cache, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn flushing_a_tag_forgets_the_entries_that_carry_it() {
    let backend = MemoryBackend::new();
    let posts = QueryCache::new(backend.clone())
        .cache_for(60)
        .cache_base_tags(["posts"]);
    let users = QueryCache::new(backend.clone())
        .cache_for(60)
        .cache_base_tags(["users"]);
    let calls = AtomicUsize::new(0);

    run(&posts, &key("select * from posts"), &calls).await;
    run(&users, &key("select * from users"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    assert_eq!(posts.flush_query_cache(&["posts"]).await.unwrap(), 1);

    run(&posts, &key("select * from posts"), &calls).await;
    run(&users, &key("select * from users"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3, "only the posts query ran again");
}

#[tokio::test]
async fn flushing_without_tags_flushes_the_base_tags() {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(60)
        .cache_base_tags(["posts", "all"]);
    let calls = AtomicUsize::new(0);

    run(&cache, &key("select 1"), &calls).await;
    assert_eq!(cache.flush_query_cache(&[]).await.unwrap(), 2);
    run(&cache, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_entry_with_two_tags_dies_when_either_is_flushed() {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(60)
        .cache_base_tags(["posts"])
        .cache_tags(["featured"]);
    let calls = AtomicUsize::new(0);

    run(&cache, &key("select 1"), &calls).await;
    cache.flush_query_cache_with_tag("featured").await.unwrap();
    run(&cache, &key("select 1"), &calls).await;
    cache.flush_query_cache_with_tag("posts").await.unwrap();
    run(&cache, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // A tag the entry does not carry leaves it alone.
    cache.flush_query_cache_with_tag("comments").await.unwrap();
    run(&cache, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn tag_order_and_duplicates_do_not_change_the_entry() {
    let backend = MemoryBackend::new();
    let a = QueryCache::new(backend.clone()).cache_for(60).cache_tags(["x", "y"]);
    let b = QueryCache::new(backend)
        .cache_for(60)
        .cache_tags(["y"])
        .append_cache_tags(["x", "y"]);
    assert_eq!(b.get_cache_tags(), ["y", "x"]);

    let calls = AtomicUsize::new(0);
    run(&a, &key("select 1"), &calls).await;
    run(&b, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn tags_and_no_tags_are_separate_entries() {
    let backend = MemoryBackend::new();
    let tagged = QueryCache::new(backend.clone()).cache_for(60).cache_tags(["posts"]);
    let plain = QueryCache::new(backend).cache_for(60);
    let calls = AtomicUsize::new(0);

    run(&tagged, &key("select 1"), &calls).await;
    run(&plain, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Flushing the tag does not touch the untagged entry.
    tagged.flush_query_cache(&["posts"]).await.unwrap();
    run(&plain, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_flush_during_the_query_keeps_the_stale_result_out_of_the_cache() {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(60)
        .cache_base_tags(["posts"]);
    let key = key("select 1");

    let stale: Vec<String> = cache
        .remember(&key, || async {
            // The data changes while the query runs.
            cache.flush_query_cache(&[]).await?;
            Ok::<_, Error>(vec!["stale".to_owned()])
        })
        .await
        .unwrap();
    assert_eq!(stale, ["stale"]);

    let calls = AtomicUsize::new(0);
    assert_eq!(
        run(&cache, &key, &calls).await,
        ["row-1"],
        "the stale result was not served"
    );
}

#[tokio::test]
async fn prefixes_change_the_key_but_not_the_tags() {
    let backend = MemoryBackend::new();
    let one = QueryCache::new(backend.clone())
        .cache_for(60)
        .cache_prefix("one")
        .cache_tags(["posts"]);
    let two = QueryCache::new(backend)
        .cache_for(60)
        .cache_prefix("two")
        .cache_tags(["posts"]);
    let calls = AtomicUsize::new(0);

    run(&one, &key("select 1"), &calls).await;
    run(&two, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(one.get_cache_prefix(), "one");
    assert!(one.get_cache_key(&key("select 1")).starts_with("one:"));

    // The tag is shared, so one flush reaches both prefixes...
    one.flush_query_cache(&["posts"]).await.unwrap();
    run(&one, &key("select 1"), &calls).await;
    run(&two, &key("select 1"), &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn plain_keys_are_readable_and_hashed_keys_are_not() {
    let query = key("select * from posts").bindings(["7"]);
    let hashed = QueryCache::new(MemoryBackend::new()).cache_for(60);
    let plain = QueryCache::new(MemoryBackend::new()).cache_for(60).with_plain_key(true);

    assert!(plain.should_use_plain_key() && !hashed.should_use_plain_key());
    assert_eq!(
        plain.get_cache_key(&query),
        "leqc:app|get||select * from posts|[\"7\"]|"
    );
    assert_eq!(hashed.get_cache_key(&query).len(), "leqc:".len() + 64);

    let calls = AtomicUsize::new(0);
    run(&plain, &query, &calls).await;
    assert_eq!(
        plain
            .backend()
            .get(&plain.get_cache_key(&query))
            .await
            .unwrap()
            .as_deref(),
        Some("[\"row-1\"]")
    );
}

#[tokio::test]
async fn the_hash_is_stable_and_covers_every_part() {
    let base = QueryKey::new("app", "get", "select 1");
    assert_eq!(base.hashed(), QueryKey::new("app", "get", "select 1").hashed());
    // SHA-256 over length-prefixed parts (8-byte little-endian lengths): part of the contract, so cache entries
    // survive upgrades.
    assert_eq!(
        base.hashed(),
        "3fb4d83b34afa08f1a56344aec00ee109b52e92fd0f2669d7fae3dd5ef13bb28"
    );
    assert_eq!(
        QueryKey::new("app", "get", "select * from posts")
            .id("7")
            .bindings(["1", "x"])
            .appends("p=2")
            .hashed(),
        "e44e1866827c6c00c1c3fae3c50ecb31a4b43cb87ee18ba41d022d9d350f6fde"
    );

    let variants = [
        QueryKey::new("app2", "get", "select 1"),
        QueryKey::new("app", "first", "select 1"),
        QueryKey::new("app", "get", "select 2"),
        base.clone().id("1"),
        base.clone().bindings(["1"]),
        base.clone().appends("page=2"),
    ];
    let mut seen = vec![base.hashed()];
    for variant in variants {
        let hash = variant.hashed();
        assert!(!seen.contains(&hash), "{variant:?} collides");
        seen.push(hash);
    }

    // Moving a character from one part to the next changes the hash.
    assert_ne!(
        QueryKey::new("ab", "c", "").hashed(),
        QueryKey::new("a", "bc", "").hashed()
    );
    assert_ne!(
        base.clone().bindings(["a", "b"]).hashed(),
        base.bindings(["ab"]).hashed()
    );
}

#[tokio::test]
async fn an_option_result_is_cached_even_when_it_is_none() {
    let cache = QueryCache::new(MemoryBackend::new()).cache_for(60);
    let calls = AtomicUsize::new(0);
    let key = key("select 1");

    for _ in 0..3 {
        let value: Option<String> = cache
            .remember(&key, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok::<_, Error>(None)
            })
            .await
            .unwrap();
        assert_eq!(value, None);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_value_that_cannot_be_read_back_is_replaced() {
    let backend = MemoryBackend::new();
    let cache = QueryCache::new(backend.clone()).cache_for(60).with_plain_key(true);
    let key = key("select 1");
    backend
        .put(&cache.get_cache_key(&key), "not json".to_owned(), None)
        .await
        .unwrap();

    let calls = AtomicUsize::new(0);
    assert_eq!(run(&cache, &key, &calls).await, ["row-1"]);
    assert_eq!(run(&cache, &key, &calls).await, ["row-1"]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_callback_error_comes_back_unchanged_and_is_not_cached() {
    #[derive(Debug, PartialEq)]
    enum MyError {
        Database,
        Cache,
    }
    impl From<Error> for MyError {
        fn from(_: Error) -> Self {
            Self::Cache
        }
    }

    let cache = QueryCache::new(MemoryBackend::new()).cache_for(60);
    let key = key("select 1");

    let failed: Result<Vec<String>, MyError> = cache.remember(&key, || async { Err(MyError::Database) }).await;
    assert_eq!(failed, Err(MyError::Database));
    assert!(cache.backend().is_empty());

    let calls = AtomicUsize::new(0);
    assert_eq!(run(&cache, &key, &calls).await, ["row-1"]);
}

#[tokio::test]
async fn forget_removes_one_entry() {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(60)
        .cache_base_tags(["posts"]);
    let calls = AtomicUsize::new(0);
    let (a, b) = (key("select a"), key("select b"));

    run(&cache, &a, &calls).await;
    run(&cache, &b, &calls).await;
    assert!(cache.forget(&a).await.unwrap());
    assert!(!cache.forget(&a).await.unwrap());

    run(&cache, &a, &calls).await;
    run(&cache, &b, &calls).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_failing_backend_fails_the_query_and_never_leaks_a_value() {
    struct Broken;
    impl CacheBackend for Broken {
        async fn get(&self, _: &str) -> Result<Option<String>, Error> {
            Err(Error::backend("connection refused"))
        }
        async fn put(&self, _: &str, _: String, _: Option<Duration>) -> Result<(), Error> {
            Err(Error::backend("connection refused"))
        }
        async fn forget(&self, _: &str) -> Result<bool, Error> {
            Err(Error::backend("connection refused"))
        }
    }

    let cache = QueryCache::new(Broken).cache_for(60);
    let result: Result<Vec<String>, Error> = cache
        .remember(&key("select secret"), || async { Ok(vec!["secret-value".to_owned()]) })
        .await;

    let error = result.unwrap_err();
    assert_eq!(error.to_string(), "cache backend failed: connection refused");
    assert!(!format!("{error:?}").contains("secret-value"));
}

#[tokio::test]
async fn the_getters_report_what_was_set() {
    let cache = QueryCache::new(MemoryBackend::new())
        .cache_for(CacheFor::minutes(5))
        .cache_tags(["a"])
        .append_cache_tags(["b"])
        .cache_base_tags(["base"])
        .cache_prefix("p");

    assert_eq!(cache.get_cache_for(), Some(CacheFor::minutes(5)));
    assert_eq!(cache.get_cache_tags(), ["a", "b"]);
    assert_eq!(cache.get_cache_base_tags(), ["base"]);
    assert_eq!(cache.effective_tags(), ["a", "b", "base"]);
    assert_eq!(cache.get_cache_prefix(), "p");
    assert!(format!("{cache:?}").contains("QueryCache"));
}

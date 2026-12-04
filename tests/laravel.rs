//! The Laravel Rust integration against the framework's in-memory SQLite and memory cache: cached reads, tags, stores,
//! flushing on model events, the config section and the command.
#![cfg(feature = "laravel")]

use laravel::config::cache::StoreConfig;
use laravel::config::database::ConnectionConfig;
use laravel::db::{self, FromRow};
use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, model, update, without_events};
use laravel::testing::prelude::*;
use laravel_query_cache::{
    CacheFor, CacheQuery, CacheTable, QueryCacheConfig, QueryCacheServiceProvider, QueryCacheable, flush_model_cache,
    flush_query_cache, flush_query_cache_with_tag,
};
use serde::{Deserialize, Serialize};

/// A model with no settings: only the base tag (its name) is there.
#[model]
#[derive(Deserialize)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub views: i64,
}

impl QueryCacheable for Post {}

/// A model with every setting: a lifetime, tags, a prefix, its own store and plain keys.
#[model]
#[derive(Deserialize)]
pub struct Page {
    pub id: i64,
    pub title: String,
}

impl QueryCacheable for Page {
    fn cache_for() -> Option<CacheFor> {
        Some(CacheFor::minutes(10))
    }

    fn cache_tags() -> Vec<String> {
        vec!["pages".into()]
    }

    fn cache_prefix() -> Option<String> {
        Some("page".into())
    }

    fn cache_driver() -> Option<String> {
        Some("alt".into())
    }

    fn cache_use_plain_key() -> bool {
        true
    }

    fn cache_tags_to_invalidate_on_update(&self, _relation: Option<&str>) -> Vec<String> {
        vec!["Page".into(), format!("page:{}", self.id)]
    }
}

/// A model that names no tag to flush.
#[model]
#[derive(Deserialize)]
pub struct Ghost {
    pub id: i64,
    pub name: String,
}

impl QueryCacheable for Ghost {
    fn cache_tags_to_invalidate_on_update(&self, _relation: Option<&str>) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, FromRow)]
struct Row {
    id: i64,
    title: String,
}

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(
                QueryCacheServiceProvider::new()
                    .observe::<Post>()
                    .observe::<Page>()
                    .observe::<Ghost>(),
            );
        })
        .with_config(|config, _| {
            let mut connection = ConnectionConfig::new("sqlite::memory:");
            connection.max_connections = 1;
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
            config.cache.add_store("alt", StoreConfig::Memory);
        })
}

async fn create_tables() -> laravel::Result<()> {
    let connection = db::default_connection()?;

    connection
        .schema()
        .create("posts", |table| {
            table.id();
            table.string("title");
            table.big_integer("views").default(0);
        })
        .await?;
    connection
        .schema()
        .create("pages", |table| {
            table.id();
            table.string("title");
        })
        .await?;
    connection
        .schema()
        .create("ghosts", |table| {
            table.id();
            table.string("name");
        })
        .await?;

    Ok(())
}

/// Writes a post without dispatching events, so nothing flushes the cache.
async fn quiet_post(title: &str, views: i64) -> laravel::Result<Post> {
    without_events(async {
        create!(Post {
            title: title,
            views: views
        })
        .await
    })
    .await
}

fn titles(posts: &[Post]) -> Vec<&str> {
    posts.iter().map(|post| post.title.as_str()).collect()
}

#[tokio::test]
async fn a_cached_query_does_not_see_later_writes() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        let cached = Post::query().cache_for(60).get().await?;
        assert_eq!(titles(&cached), ["first"]);

        quiet_post("second", 2).await?;

        assert_eq!(
            titles(&Post::query().cache_for(60).get().await?),
            ["first"],
            "served from the cache"
        );
        assert_eq!(
            titles(&Post::query().get().await?),
            ["first", "second"],
            "the plain query is untouched"
        );
        assert_eq!(
            titles(&Post::query().cache_for(60).dont_cache().get().await?),
            ["first", "second"],
            "dont_cache skips the cache"
        );

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_query_without_a_lifetime_runs_every_time() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        let query = Post::query().dont_cache();
        assert!(query.should_avoid_cache());
        assert_eq!(query.get().await?.len(), 1);
        quiet_post("second", 2).await?;
        assert_eq!(query.get().await?.len(), 2);

        assert!(!Post::query().cache_for(10).should_avoid_cache());
        assert!(!Post::query().cache_forever().should_avoid_cache());

        Ok(())
    })
    .await
}

#[tokio::test]
async fn different_queries_are_different_entries() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        let a = quiet_post("a", 1).await?;
        let b = quiet_post("b", 2).await?;

        let only_a = Post::query().filter(Post::id.eq(a.id)).cache_for(60).get().await?;
        let only_b = Post::query().filter(Post::id.eq(b.id)).cache_for(60).get().await?;

        assert_eq!(titles(&only_a), ["a"]);
        assert_eq!(titles(&only_b), ["b"]);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn flushing_a_tag_refreshes_the_cache() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;
        let query = || Post::query().cache_for(60).cache_tags(["homepage"]);

        assert_eq!(query().get().await?.len(), 1);
        quiet_post("second", 2).await?;
        assert_eq!(query().get().await?.len(), 1);

        // An unrelated tag leaves the entry alone, the model's base tag and the query's own tag drop it.
        flush_query_cache_with_tag("unrelated").await?;
        assert_eq!(query().get().await?.len(), 1);

        assert_eq!(flush_query_cache(&["homepage"]).await?, 1);
        assert_eq!(query().get().await?.len(), 2);

        quiet_post("third", 3).await?;
        assert_eq!(query().get().await?.len(), 2);
        flush_query_cache_with_tag("Post").await?;
        assert_eq!(query().get().await?.len(), 3);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_cached_query_can_flush_its_own_tags() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        let query = Post::query()
            .cache_for(60)
            .append_cache_tags(["a"])
            .append_cache_tags(["b"]);
        assert_eq!(query.options().get_cache_tags(), ["a", "b"]);
        assert_eq!(query.get().await?.len(), 1);

        quiet_post("second", 2).await?;
        assert_eq!(query.get().await?.len(), 1);
        assert_eq!(query.flush_query_cache().await?, 3, "a, b and the base tag");
        assert_eq!(query.get().await?.len(), 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn model_events_flush_the_model_cache() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        let query = || Post::query().cache_for(60);

        let first = create!(Post {
            title: "first",
            views: 1
        })
        .await?;
        assert_eq!(titles(&query().get().await?), ["first"]);

        // Created.
        let second = create!(Post {
            title: "second",
            views: 2
        })
        .await?;
        assert_eq!(titles(&query().get().await?), ["first", "second"]);

        // Updated.
        let mut renamed = second.clone();
        update!(renamed { title: "renamed" }).await?;
        assert_eq!(titles(&query().get().await?), ["first", "renamed"]);

        // Deleted.
        first.delete().await?;
        assert_eq!(titles(&query().get().await?), ["renamed"]);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn writes_without_events_do_not_flush_until_asked() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        let post = quiet_post("first", 1).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);

        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);

        assert_eq!(flush_model_cache(&post).await?, 1);
        assert_eq!(Post::query().cache_for(60).count().await?, 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn first_find_and_find_many_are_cached() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        let a = quiet_post("a", 1).await?;
        let b = quiet_post("b", 2).await?;
        let ordered = || Post::query().order_by(Post::id.asc()).cache_for(60);

        assert_eq!(ordered().first().await?.map(|post| post.title), Some("a".into()));
        assert_eq!(ordered().find(b.id).await?.map(|post| post.title), Some("b".into()));
        assert_eq!(ordered().find(999).await?.map(|post| post.title), None);
        assert_eq!(titles(&ordered().find_many([a.id, b.id]).await?), ["a", "b"]);

        // The row disappears, the cached answers stay.
        without_events(async { Post::query().delete().await }).await?;
        assert_eq!(ordered().first().await?.map(|post| post.title), Some("a".into()));
        assert_eq!(ordered().find(b.id).await?.map(|post| post.title), Some("b".into()));
        assert_eq!(ordered().find(999).await?.map(|post| post.title), None);
        assert_eq!(ordered().find_many([a.id, b.id]).await?.len(), 2);

        // The misses were cached too, and a different key is a different entry.
        assert_eq!(ordered().find(a.id + 1000).await?.map(|post| post.title), None);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn aggregates_and_columns_are_cached() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("a", 10).await?;
        quiet_post("b", 30).await?;
        let query = || Post::query().cache_for(60);

        assert_eq!(query().count().await?, 2);
        assert!(query().exists().await?);
        assert_eq!(query().sum::<i64, _>(Post::views).await?, Some(40));
        assert_eq!(query().min::<i64, _>(Post::views).await?, Some(10));
        assert_eq!(query().max::<i64, _>(Post::views).await?, Some(30));
        assert_eq!(query().avg(Post::views).await?, Some(20.0));
        assert_eq!(query().pluck(Post::title).await?, ["a", "b"]);
        assert_eq!(query().value(Post::title).await?, Some("a".to_owned()));

        without_events(async { Post::query().delete().await }).await?;
        assert_eq!(Post::query().count().await?, 0);

        assert_eq!(query().count().await?, 2);
        assert!(query().exists().await?);
        assert_eq!(query().sum::<i64, _>(Post::views).await?, Some(40));
        assert_eq!(query().min::<i64, _>(Post::views).await?, Some(10));
        assert_eq!(query().max::<i64, _>(Post::views).await?, Some(30));
        assert_eq!(query().avg(Post::views).await?, Some(20.0));
        assert_eq!(query().pluck(Post::title).await?, ["a", "b"]);
        assert_eq!(query().value(Post::title).await?, Some("a".to_owned()));

        // A different column is a different entry.
        assert_eq!(query().sum::<i64, _>("id").await?, None);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn paginate_caches_the_page_and_the_total() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        for n in 1..=5 {
            quiet_post(&format!("post {n}"), n).await?;
        }
        let paginate = || async { Post::query().order_by(Post::id.asc()).cache_for(60).paginate(2).await };

        let page = paginate().await?;
        assert_eq!(page.items().len(), 2);
        assert_eq!(page.last_page(), 3);

        without_events(async { Post::query().delete().await }).await?;
        let page = paginate().await?;
        assert_eq!(page.items().len(), 2, "the cached page");
        assert_eq!(page.last_page(), 3, "the cached total");

        Ok(())
    })
    .await
}

#[tokio::test]
async fn the_cached_method_uses_the_model_settings() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        without_events(async { create!(Page { title: "about" }).await }).await?;

        let query = Page::query().cached();
        assert!(!query.should_avoid_cache());
        assert_eq!(query.options().get_cache_for(), Some(CacheFor::minutes(10)));
        assert_eq!(query.options().get_cache_tags(), ["pages"]);
        assert_eq!(query.options().get_cache_base_tags(), ["Page"]);
        assert_eq!(query.options().get_cache_prefix(), "page");
        assert!(query.options().should_use_plain_key());

        // A plain key carries the SQL and the prefix.
        let key = query.cache_key("get")?;
        assert!(key.starts_with("page:app|get||select * from `pages`"), "{key}");

        assert_eq!(query.get().await?.len(), 1);
        without_events(async { create!(Page { title: "contact" }).await }).await?;
        assert_eq!(Page::query().cached().get().await?.len(), 1);

        // The model's own store is `alt`: flushing in the default store does nothing to it...
        flush_query_cache(&["Page"]).await?;
        assert_eq!(Page::query().cached().get().await?.len(), 1);

        // ...while the model's observer flushes `alt`, where its entries live.
        create!(Page { title: "faq" }).await?;
        assert_eq!(Page::query().cached().get().await?.len(), 3);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_cached_query_without_any_lifetime_does_not_cache() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        // `Post` sets no lifetime and the configuration has no `QUERY_CACHE_TTL`.
        assert!(Post::query().cached().should_avoid_cache());
        assert_eq!(Post::query().cached().get().await?.len(), 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cached().get().await?.len(), 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn the_ttl_environment_variable_is_the_default_lifetime() -> laravel::Result<()> {
    let app = configure().with_env("QUERY_CACHE_TTL", "120").create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        let query = Post::query().cached();
        assert_eq!(query.options().get_cache_for(), Some(CacheFor::seconds(120)));
        assert_eq!(query.get().await?.len(), 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cached().get().await?.len(), 1);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn the_config_section_reads_the_environment() -> laravel::Result<()> {
    let app = configure()
        .with_env("QUERY_CACHE_STORE", "alt")
        .with_env("QUERY_CACHE_PREFIX", "app")
        .with_env("QUERY_CACHE_PLAIN_KEY", "true")
        .create();

    app.scope(async || {
        let config = QueryCacheConfig::current();
        assert_eq!(config.store.as_deref(), Some("alt"));
        assert_eq!(config.prefix, "app");
        assert!(config.plain_key && config.enabled);
        assert_eq!(config.ttl, None);

        create_tables().await?;
        let query = Post::query().cache_for(60);
        assert_eq!(query.options().get_cache_prefix(), "app");
        assert!(
            query
                .cache_key("get")?
                .starts_with("app:app|get||select * from `posts`")
        );

        // The query goes to the configured store: a flush on `alt` reaches it, the default store's does not.
        quiet_post("first", 1).await?;
        assert_eq!(query.get().await?.len(), 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).get().await?.len(), 1);
        assert_eq!(
            laravel_query_cache::QueryCache::detached()
                .with_backend(laravel::cache::store("alt")?)
                .flush_tags(["Post"])
                .await?,
            1
        );
        assert_eq!(Post::query().cache_for(60).get().await?.len(), 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn without_the_provider_the_defaults_apply() -> laravel::Result<()> {
    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_config(|config, _| {
            let mut connection = ConnectionConfig::new("sqlite::memory:");
            connection.max_connections = 1;
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
        })
        .create();

    app.scope(async || {
        let config = QueryCacheConfig::current();
        assert_eq!(
            (config.prefix.as_str(), config.enabled, config.plain_key),
            ("leqc", true, false)
        );
        assert_eq!(config.prefix, laravel_query_cache::DEFAULT_PREFIX);

        create_tables().await?;
        quiet_post("first", 1).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn caching_can_be_turned_off() -> laravel::Result<()> {
    let app = configure().with_env("QUERY_CACHE_ENABLED", "false").create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        assert!(Post::query().cache_for(60).should_avoid_cache());
        assert_eq!(Post::query().cache_for(60).count().await?, 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_named_store_keeps_the_entries_apart() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        assert_eq!(Post::query().cache_for(60).cache_driver("alt").count().await?, 1);
        quiet_post("second", 2).await?;

        assert_eq!(
            Post::query().cache_for(60).cache_driver("alt").count().await?,
            1,
            "cached in alt"
        );
        assert_eq!(
            Post::query().cache_for(60).count().await?,
            2,
            "the default store never saw it"
        );

        let missing = Post::query().cache_for(60).cache_driver("nowhere").count().await;
        assert!(missing.is_err());

        Ok(())
    })
    .await
}

#[tokio::test]
async fn prefixes_and_plain_keys_change_the_entries() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;

        assert_eq!(Post::query().cache_for(60).cache_prefix("one").count().await?, 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).cache_prefix("one").count().await?, 1);
        assert_eq!(Post::query().cache_for(60).cache_prefix("two").count().await?, 2);
        assert_eq!(Post::query().cache_for(60).with_plain_key(true).count().await?, 2);

        let hashed = Post::query().cache_for(60).cache_key("get")?;
        assert_eq!(hashed.len(), "leqc:".len() + 64);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn forget_removes_one_entry() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;
        let query = || Post::query().cache_for(60);

        assert_eq!(query().count().await?, 1);
        quiet_post("second", 2).await?;
        assert_eq!(query().count().await?, 1);
        assert!(query().forget("count").await?);
        assert!(!query().forget("count").await?);
        assert_eq!(query().count().await?, 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_table_query_can_be_cached_with_tags() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        without_events(async { create!(Page { title: "about" }).await }).await?;
        let query = || db::table("pages").cache_for(60).cache_tags(["raw"]);

        let rows: Vec<Row> = query().get_as().await?;
        assert_eq!(
            rows,
            [Row {
                id: 1,
                title: "about".into()
            }]
        );
        assert_eq!(query().count().await?, 1);
        assert_eq!(query().first_as::<Row>().await?.map(|row| row.id), Some(1));
        assert_eq!(query().pluck_column::<String, _>("title").await?, ["about"]);
        assert_eq!(query().value_of::<String, _>("title").await?, Some("about".to_owned()));

        without_events(async { create!(Page { title: "contact" }).await }).await?;
        assert_eq!(query().count().await?, 1);
        let rows: Vec<Row> = query().get_as().await?;
        assert_eq!(rows.len(), 1);

        flush_query_cache(&["raw"]).await?;
        assert_eq!(query().count().await?, 2);
        assert_eq!(db::table("pages").cache_forever().cache_tags(["raw"]).count().await?, 2);

        Ok(())
    })
    .await
}

#[tokio::test]
async fn a_model_without_tags_cannot_be_invalidated() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;

        let error = create!(Ghost { name: "boo" }).await.unwrap_err();
        assert!(error.to_string().contains("at least one tag"), "{error}");

        let ghost = without_events(async { create!(Ghost { name: "boo" }).await }).await?;
        assert!(flush_model_cache(&ghost).await.is_err());

        Ok(())
    })
    .await
}

#[tokio::test]
async fn the_flush_command_flushes_tags() -> laravel::Result<()> {
    let app = configure().create();

    app.scope(async || {
        create_tables().await?;
        quiet_post("first", 1).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);
        quiet_post("second", 2).await?;
        assert_eq!(Post::query().cache_for(60).count().await?, 1);
        Ok::<(), laravel::Error>(())
    })
    .await?;

    app.command("query-cache:flush Post User")
        .await
        .assert_successful()
        .assert_error_output_contains("Flushed 2 query cache tag(s): Post, User.");

    app.scope(async || {
        assert_eq!(Post::query().cache_for(60).count().await?, 2);
        Ok::<(), laravel::Error>(())
    })
    .await?;

    app.command("query-cache:flush Post --store=nowhere")
        .await
        .assert_failed();

    app.command("query-cache:flush").await.assert_failed();

    Ok(())
}

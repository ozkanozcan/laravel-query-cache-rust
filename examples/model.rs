//! Cached queries on a model, flushed automatically when the model is written.
//!
//! ```shell
//! cargo run --example model
//! ```
//!
//! The example boots a tiny application with an in-memory SQLite database and the memory cache. In a real application
//! you register `QueryCacheServiceProvider` in `src/app.rs`, create the table in a migration and use the model from
//! your handlers.

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::db;
use laravel::model::{create, model};
use laravel_query_cache::{CacheFor, CacheQuery, QueryCacheServiceProvider, QueryCacheable};
use serde::Deserialize;

// The model needs `Deserialize` to be read back from the cache (`#[model]` derives `Serialize` itself).
#[model]
#[derive(Deserialize)]
pub struct Post {
    pub id: i64,
    pub title: String,
}

// `static $flushCacheOnUpdate = true;` is the `observe::<Post>()` call below, the settings are methods.
impl QueryCacheable for Post {
    fn cache_for() -> Option<CacheFor> {
        Some(CacheFor::minutes(10))
    }
}

#[tokio::main]
async fn main() -> laravel::Result<()> {
    let app = Application::configure()
        .with_providers(|providers| {
            providers.add(QueryCacheServiceProvider::new().observe::<Post>());
        })
        .with_config(|config, _| {
            let mut connection = ConnectionConfig::new("sqlite::memory:");
            connection.max_connections = 1;
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
        })
        .create();

    app.scope(async || {
        db::default_connection()?
            .schema()
            .create("posts", |table| {
                table.id();
                table.string("title");
            })
            .await?;

        create!(Post { title: "Hello, World!" }).await?;

        // The first read runs the query, the next ones come from the cache. The lifetime comes from the model.
        println!("{} post(s)", Post::query().cached().count().await?);
        println!("{} post(s)", Post::query().cached().count().await?);

        // A model event flushes the model's tag, so the next read sees the new row.
        create!(Post { title: "Second" }).await?;
        println!("{} post(s) after a create", Post::query().cached().count().await?);

        // The explicit form: a lifetime for this query only, plus a tag of its own.
        let titles = Post::query()
            .cache_for(CacheFor::seconds(30))
            .cache_tags(["homepage"])
            .pluck(Post::title)
            .await?;
        println!("{titles:?}");

        Ok(())
    })
    .await
}

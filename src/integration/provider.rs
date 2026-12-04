use ::laravel::config::{Config, Env};
use ::laravel::container::Registrar;
use ::laravel::event::Dispatcher;
use ::laravel::foundation::ServiceProvider;

use super::model::{QueryCacheable, observe};

/// Registers the `query_cache` config section and `query-cache:flush`, and optionally the models whose cache is
/// flushed when they are written.
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(
///         laravel_query_cache::QueryCacheServiceProvider::new()
///             .observe::<Post>() // the counterpart of `static $flushCacheOnUpdate = true`
///             .observe::<Comment>(),
///     );
/// })
/// ```
///
/// The provider is optional: without it every query uses the built-in defaults and nothing flushes on its own.
#[derive(Debug, Clone, Default)]
pub struct QueryCacheServiceProvider {
    observers: Vec<fn(&mut Dispatcher)>,
}

impl QueryCacheServiceProvider {
    /// A provider that flushes no model's cache on its own.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Flush the cache of `M` after it is created, updated or deleted (see [`observe`]).
    #[must_use]
    pub fn observe<M>(mut self) -> Self
    where
        M: QueryCacheable,
    {
        self.observers.push(observe::<M>);
        self
    }
}

impl ServiceProvider for QueryCacheServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        for observer in &self.observers {
            observer(app.events());
        }

        app.discover(env!("CARGO_CRATE_NAME"));
    }
}

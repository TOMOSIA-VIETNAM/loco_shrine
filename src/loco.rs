//! Loco integration: register a [`Shrine`] in the app context.

use std::sync::Arc;

use async_trait::async_trait;
use loco_rs::{
    app::{AppContext, Initializer},
    Result,
};

use crate::Shrine;

type Factory = dyn Fn(&AppContext) -> crate::Result<Shrine> + Send + Sync;

/// Builds the [`Shrine`] on startup and stores it in `ctx.shared_store`.
///
/// Runs in `before_run`, i.e. *after* the routes were built. If a route needs
/// the shrine while it is being built (to mount `upload_endpoint`), insert it
/// in `Hooks::after_context` instead: `ctx.shared_store.insert(shrine)`.
///
/// ```ignore
/// // app.rs
/// async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
///     Ok(vec![Box::new(ShrineInitializer::new(|ctx| crate::initializers::shrine::build(ctx)))])
/// }
///
/// // anywhere with an AppContext
/// let shrine = ctx.shared_store.get::<Shrine>().expect("shrine");
/// ```
pub struct ShrineInitializer {
    factory: Arc<Factory>,
}

impl ShrineInitializer {
    pub fn new(
        factory: impl Fn(&AppContext) -> crate::Result<Shrine> + Send + Sync + 'static,
    ) -> Self {
        Self {
            factory: Arc::new(factory),
        }
    }
}

#[async_trait]
impl Initializer for ShrineInitializer {
    fn name(&self) -> String {
        "shrine".to_owned()
    }

    async fn before_run(&self, ctx: &AppContext) -> Result<()> {
        let shrine = (self.factory)(ctx)?;
        ctx.shared_store.insert(shrine);
        Ok(())
    }
}

/// Convenience accessor.
pub trait ShrineExt {
    /// The registered [`Shrine`].
    ///
    /// # Errors
    /// When [`ShrineInitializer`] wasn't added.
    fn shrine(&self) -> Result<Shrine>;
}

impl ShrineExt for AppContext {
    fn shrine(&self) -> Result<Shrine> {
        self.shared_store
            .get::<Shrine>()
            .ok_or_else(|| loco_rs::Error::string("Shrine isn't registered, add ShrineInitializer"))
    }
}

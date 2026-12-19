//! Background deletion with loco workers (`backgrounding` plugin).
//!
//! Register [`DeleteWorker`] in `Hooks::connect_workers` and enqueue it
//! instead of deleting in the request:
//!
//! ```ignore
//! DeleteWorker::perform_later(&ctx, DeleteArgs::from_attacher(&attacher)).await?;
//! ```
//!
//! Promotion is record specific, so write a small worker of your own that
//! loads the record and calls `Attacher::atomic_promote` (see the demo app).

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Attacher, Shrine};

/// Files to delete: the attachment JSON as produced by [`Attacher::data`]
/// (derivatives are deleted too).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteArgs {
    pub data: Value,
}

impl DeleteArgs {
    /// `None` when nothing is attached.
    #[must_use]
    pub fn from_attacher(attacher: &Attacher) -> Option<Self> {
        attacher.data().map(|data| Self { data })
    }
}

/// Deletes the files of [`DeleteArgs`]. Needs a [`Shrine`] in the shared
/// store (see [`crate::ShrineInitializer`]).
pub struct DeleteWorker {
    ctx: AppContext,
}

#[async_trait]
impl BackgroundWorker<DeleteArgs> for DeleteWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    async fn perform(&self, args: DeleteArgs) -> loco_rs::Result<()> {
        let shrine = self.ctx.shared_store.get::<Shrine>().ok_or_else(|| {
            loco_rs::Error::string("Shrine isn't registered, add ShrineInitializer")
        })?;
        let attacher = Attacher::from_data(&shrine, Some(&args.data))?;
        attacher.destroy_attached().await?;
        Ok(())
    }
}

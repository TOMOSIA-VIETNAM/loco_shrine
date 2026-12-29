//! Creates the thumbnails of a todo's image after it was promoted.

use loco_rs::prelude::*;
use loco_shrine::ShrineExt;
use serde::{Deserialize, Serialize};

use crate::models::todos;

pub struct DerivativesWorker {
    pub ctx: AppContext,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct DerivativesArgs {
    pub todo_id: i64,
}

#[async_trait]
impl BackgroundWorker<DerivativesArgs> for DerivativesWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    async fn perform(&self, args: DerivativesArgs) -> Result<()> {
        let shrine = self.ctx.shrine()?;
        // the todo may have been deleted in the meantime
        let Ok(todo) = todos::Model::find_by_id(&self.ctx.db, args.todo_id).await else {
            return Ok(());
        };
        let mut attacher = todo.image_attacher(&shrine)?;
        if !attacher.stored() || !attacher.derivatives().is_empty() {
            return Ok(()); // nothing to do, or still cached
        }
        let before = attacher.data();
        attacher.create_derivatives("thumbnails").await?;

        // Persist only if the attachment is still the one we processed;
        // otherwise throw the derivatives away.
        let saved =
            todos::Model::swap_image_data(&self.ctx.db, todo.id, before, attacher.data()).await?;
        if !saved {
            let names: Vec<String> = attacher.derivatives().keys().cloned().collect();
            for name in names {
                attacher.remove_derivative(&name).await?;
            }
        }
        Ok(())
    }
}

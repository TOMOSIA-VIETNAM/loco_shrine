use loco_rs::prelude::*;
use loco_shrine::{Assign, Attacher, Context, Shrine};
use sea_orm::{entity::prelude::*, ActiveValue, QueryOrder};

pub use super::_entities::todos::{self, ActiveModel, Entity, Model};
use crate::workers::derivatives::{DerivativesArgs, DerivativesWorker};
use crate::workers::shrine_cleanup::{DeleteArgs, DeleteWorker};

pub type Todos = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

/// Input for creating / updating a todo.
#[derive(Debug, Default)]
pub struct TodoParams {
    pub title: Option<String>,
    pub completed: Option<bool>,
    /// New file (multipart upload) or the JSON of an already cached file
    /// (direct upload).
    pub image: Option<Assign>,
    pub remove_image: bool,
}

impl Model {
    /// All todos, newest first.
    pub async fn recent(db: &DatabaseConnection) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .order_by_desc(todos::Column::Id)
            .all(db)
            .await?)
    }

    pub async fn find_by_id(db: &DatabaseConnection, id: i64) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// The `image` attachment of this todo.
    pub fn image_attacher(&self, shrine: &Shrine) -> Result<Attacher> {
        let attacher = Attacher::from_data(shrine, self.image_data.as_ref())?;
        Ok(attacher.context(
            Context::new()
                .record("todos", Some(self.id.to_string()))
                .name("image"),
        ))
    }

    /// Create the todo and attach its image: cache -> save -> promote -> save.
    pub async fn create_with(
        ctx: &AppContext,
        shrine: &Shrine,
        params: TodoParams,
    ) -> Result<Self> {
        let title = params.title.clone().filter(|t| !t.trim().is_empty());
        let Some(title) = title else {
            return Err(Error::BadRequest("title can't be blank".into()));
        };
        let todo = ActiveModel {
            title: ActiveValue::Set(title),
            completed: ActiveValue::Set(Some(params.completed.unwrap_or(false))),
            ..Default::default()
        }
        .insert(&ctx.db)
        .await?;
        todo.apply_attachment(ctx, shrine, params).await
    }

    /// Update the todo, replacing / removing the image if requested.
    pub async fn update_with(
        self,
        ctx: &AppContext,
        shrine: &Shrine,
        params: TodoParams,
    ) -> Result<Self> {
        let mut active: ActiveModel = self.clone().into();
        if let Some(title) = params.title.clone() {
            if title.trim().is_empty() {
                return Err(Error::BadRequest("title can't be blank".into()));
            }
            active.title = ActiveValue::Set(title);
        }
        if let Some(completed) = params.completed {
            active.completed = ActiveValue::Set(Some(completed));
        }
        let todo = active.update(&ctx.db).await?;
        todo.apply_attachment(ctx, shrine, params).await
    }

    async fn apply_attachment(
        self,
        ctx: &AppContext,
        shrine: &Shrine,
        params: TodoParams,
    ) -> Result<Self> {
        let mut attacher = self.image_attacher(shrine)?;
        if let Some(image) = params.image {
            let direct = matches!(image, Assign::Cached(_) | Assign::CachedJson(_));
            // uploads to the cache (or reuses the cached file) and validates
            attacher.assign(image).await?;
            if direct && attacher.changed() && attacher.attached() {
                // The file was uploaded straight to the storage (presigned
                // URL), so its metadata comes from the browser: re-extract it
                // from the content and validate again.
                attacher.refresh_metadata().await?;
                attacher.validate().await?;
            }
            if let Err(err) = attacher.ensure_valid() {
                // `remove_invalid` already deleted the bad file
                return Err(err.into());
            }
        } else if params.remove_image {
            attacher.remove();
        }
        if !attacher.changed() {
            return Ok(self);
        }

        // 1. persist the cached reference
        let mut active: ActiveModel = self.into();
        active.image_data = ActiveValue::Set(attacher.data());
        let todo = active.update(&ctx.db).await?;

        // 2. after "commit": delete the old file, promote cache -> store
        attacher.finalize().await?;
        let mut active: ActiveModel = todo.into();
        active.image_data = ActiveValue::Set(attacher.data());
        let todo = active.update(&ctx.db).await?;

        // 3. thumbnails are generated in the background
        if attacher.attached() {
            DerivativesWorker::perform_later(ctx, DerivativesArgs { todo_id: todo.id }).await?;
        }
        Ok(todo)
    }

    /// Delete the todo; its files are removed by a background job.
    pub async fn destroy_with(self, ctx: &AppContext) -> Result<()> {
        let data = self.image_data.clone();
        self.delete(&ctx.db).await?;
        if let Some(data) = data {
            DeleteWorker::perform_later(ctx, DeleteArgs { data }).await?;
        }
        Ok(())
    }

    /// Store `new` as `image_data` only if it still equals `expected`
    /// (compare-and-set used by background jobs). Returns whether it changed.
    pub async fn swap_image_data(
        db: &DatabaseConnection,
        id: i64,
        expected: Option<serde_json::Value>,
        new: Option<serde_json::Value>,
    ) -> ModelResult<bool> {
        let mut query = Entity::update_many()
            .col_expr(todos::Column::ImageData, Expr::value(new))
            .filter(todos::Column::Id.eq(id));
        query = match expected {
            Some(expected) => query.filter(todos::Column::ImageData.eq(expected)),
            None => query.filter(todos::Column::ImageData.is_null()),
        };
        Ok(query.exec(db).await?.rows_affected == 1)
    }
}

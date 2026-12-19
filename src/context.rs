//! Context passed along an upload (Shrine's "upload options / context").

use serde_json::{Map, Value};

/// What triggered the upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Uploaded to the temporary storage.
    Cache,
    /// Uploaded (promoted) to the permanent storage.
    Store,
    /// Derivative created by a processor.
    Derivatives,
}

/// Reference to the record the file belongs to.
#[derive(Debug, Clone, Default)]
pub struct Record {
    /// Model name, e.g. `"todos"` or `"Todo"`.
    pub class: String,
    /// Primary key, if the record is persisted.
    pub id: Option<String>,
}

/// Context available to location generators, validators and plugins.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub record: Option<Record>,
    /// Attachment name, e.g. `"image"`.
    pub name: Option<String>,
    pub action: Option<Action>,
    /// Name of the derivative being uploaded.
    pub derivative: Option<String>,
    /// Who is uploading (set by an endpoint `authorize` hook); used by
    /// locations configured with `per_user(true)`.
    pub user: Option<String>,
    /// Free-form values for custom plugins.
    pub extra: Map<String, Value>,
}

impl Context {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn record(mut self, class: impl Into<String>, id: Option<String>) -> Self {
        self.record = Some(Record {
            class: class.into(),
            id,
        });
        self
    }

    #[must_use]
    pub fn user(mut self, user: impl Into<String>) -> Self {
        self.user = Some(user.into());
        self
    }

    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

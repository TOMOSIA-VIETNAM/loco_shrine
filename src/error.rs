//! Error type shared by every part of the crate.

/// Result alias used across `loco_shrine`.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Errors raised while uploading, reading or deleting files.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The storage key isn't registered on the [`crate::Shrine`] instance.
    #[error("storage {0:?} isn't registered")]
    MissingStorage(String),

    /// The file doesn't exist on the storage.
    #[error("file {0:?} not found on storage")]
    FileNotFound(String),

    /// The uploaded file data (usually JSON from a form field) is malformed.
    #[error("{0}")]
    InvalidData(String),

    /// The operation isn't supported by the storage.
    #[error("{0}")]
    Unsupported(String),

    /// Misuse of the API, or a failed precondition.
    #[error("{0}")]
    Invalid(String),

    /// No file is attached to the attacher.
    #[error("no file is attached")]
    NotAttached,

    /// The attached file failed validation.
    #[error("validation failed: {}", .0.join(", "))]
    Validation(Vec<String>),

    /// The record's attachment changed while a background job was running.
    #[error("attachment changed")]
    AttachmentChanged,

    /// A storage specific failure.
    #[error("storage error: {0}")]
    Storage(String),

    /// IO failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// JSON (de)serialization failure.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<Error> for loco_rs::Error {
    fn from(err: Error) -> Self {
        match err {
            Error::FileNotFound(_) => Self::NotFound,
            Error::InvalidData(_) | Error::Validation(_) | Error::Unsupported(_) => {
                Self::BadRequest(err.to_string())
            }
            other => Self::wrap(other),
        }
    }
}

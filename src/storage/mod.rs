//! Storage backends. Equivalent of `Shrine::Storage::*`.

mod file_system;
mod memory;
#[cfg(feature = "object_store")]
mod object_store;

use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::{Map, Value};

use crate::{Error, Result};

#[cfg(feature = "object_store")]
pub use self::object_store::ObjectStoreStorage;
pub use file_system::FileSystem;
pub use memory::Memory;

/// Extra data given to [`Storage::upload`].
#[derive(Debug, Clone, Default)]
pub struct UploadOptions {
    /// The file metadata (`shrine_metadata`), handy for `Content-Type` headers.
    pub metadata: Map<String, Value>,
}

/// Options for [`Storage::url`].
#[derive(Debug, Clone, Default)]
pub struct UrlOptions {
    /// Prepended to the path by [`FileSystem`] (e.g. a CDN host).
    pub host: Option<String>,
    /// Lifetime of signed URLs.
    pub expires_in: Option<Duration>,
    /// Force a download with this filename on signed URLs.
    pub download_as: Option<String>,
}

/// A presigned upload request, see [`Storage::presign`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct Presign {
    pub method: String,
    pub url: String,
    pub fields: Map<String, Value>,
    pub headers: Map<String, Value>,
}

/// The contract every storage implements.
///
/// Locations (`id`) always use `/` as separator.
#[async_trait]
pub trait Storage: Send + Sync + 'static {
    /// Store `data` at `id`, overwriting whatever is there.
    async fn upload(&self, data: Bytes, id: &str, options: &UploadOptions) -> Result<()>;

    /// Read the file. Fails with [`Error::FileNotFound`] when missing.
    async fn open(&self, id: &str) -> Result<Bytes>;

    async fn exists(&self, id: &str) -> Result<bool>;

    /// Deleting a missing file is not an error.
    async fn delete(&self, id: &str) -> Result<()>;

    /// URL (or path) the file can be reached at.
    async fn url(&self, id: &str, options: &UrlOptions) -> Result<String>;

    /// Delete everything below `prefix`.
    async fn delete_prefixed(&self, _prefix: &str) -> Result<()> {
        Err(Error::Unsupported(
            "delete_prefixed isn't supported by this storage".into(),
        ))
    }

    /// Delete every file. Meant for tests and cleanup tasks.
    async fn clear(&self) -> Result<()> {
        Err(Error::Unsupported(
            "clear isn't supported by this storage".into(),
        ))
    }

    /// Generate data for a direct upload from the browser (`presign_endpoint`).
    async fn presign(&self, _id: &str, _options: &PresignOptions) -> Result<Presign> {
        Err(Error::Unsupported(
            "presign isn't supported by this storage".into(),
        ))
    }
}

/// Options for [`Storage::presign`].
#[derive(Debug, Clone, Default)]
pub struct PresignOptions {
    pub expires_in: Option<Duration>,
    pub content_type: Option<String>,
}

//! [`UploadedFile`]: a reference to a file living on a storage.

use std::path::Path;

use bytes::Bytes;
use serde::Serialize;
use serde_json::Value;

use crate::{shrine::file_extension, Metadata, Result, Shrine, UploadOpts, UrlOptions};

/// A file that has been uploaded to a storage.
///
/// Serializes to the Shrine compatible JSON
/// `{"id": "...", "storage": "store", "metadata": {...}}`, which is what you
/// keep in the database column.
#[derive(Clone)]
pub struct UploadedFile {
    shrine: Shrine,
    id: String,
    storage: String,
    metadata: Metadata,
}

impl UploadedFile {
    pub(crate) fn new(shrine: Shrine, id: String, storage: String, metadata: Metadata) -> Self {
        Self {
            shrine,
            id,
            storage,
            metadata,
        }
    }

    /// Location on the storage.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Key of the storage the file lives on.
    #[must_use]
    pub fn storage_key(&self) -> &str {
        &self.storage
    }

    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// A metadata value.
    #[must_use]
    pub fn meta(&self, key: &str) -> Option<&Value> {
        self.metadata.get(key)
    }

    #[must_use]
    pub fn original_filename(&self) -> Option<&str> {
        self.metadata.get("filename").and_then(Value::as_str)
    }

    /// Lowercase extension from the location, falling back to the original filename.
    #[must_use]
    pub fn extension(&self) -> Option<String> {
        file_extension(&self.id).or_else(|| self.original_filename().and_then(file_extension))
    }

    #[must_use]
    pub fn size(&self) -> Option<u64> {
        match self.metadata.get("size")? {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }

    #[must_use]
    pub fn mime_type(&self) -> Option<&str> {
        self.metadata.get("mime_type").and_then(Value::as_str)
    }

    /// Image width, needs the `StoreDimensions` plugin.
    #[must_use]
    pub fn width(&self) -> Option<u64> {
        self.metadata.get("width").and_then(Value::as_u64)
    }

    /// Image height, needs the `StoreDimensions` plugin.
    #[must_use]
    pub fn height(&self) -> Option<u64> {
        self.metadata.get("height").and_then(Value::as_u64)
    }

    /// `type_predicates` plugin: does the MIME type start with `prefix`
    /// (`"image/"`) or equal it (`"application/pdf"`)?
    #[must_use]
    pub fn is_mime(&self, prefix_or_type: &str) -> bool {
        self.mime_type()
            .is_some_and(|m| m.starts_with(prefix_or_type))
    }

    #[must_use]
    pub fn is_image(&self) -> bool {
        self.is_mime("image/")
    }

    #[must_use]
    pub fn is_video(&self) -> bool {
        self.is_mime("video/")
    }

    #[must_use]
    pub fn is_audio(&self) -> bool {
        self.is_mime("audio/")
    }

    #[must_use]
    pub fn is_text(&self) -> bool {
        self.is_mime("text/")
    }

    #[must_use]
    pub fn is_pdf(&self) -> bool {
        self.is_mime("application/pdf")
    }

    /// Read the whole file.
    ///
    /// # Errors
    /// [`crate::Error::FileNotFound`] when it's gone.
    pub async fn open(&self) -> Result<Bytes> {
        let started = std::time::Instant::now();
        let data = self.shrine.storage(&self.storage)?.open(&self.id).await?;
        tracing::debug!(
            target: "shrine",
            storage = %self.storage,
            location = %self.id,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "open"
        );
        Ok(data)
    }

    /// Copy the file to `path`.
    ///
    /// # Errors
    /// On storage or IO failures.
    pub async fn download_to(&self, path: impl AsRef<Path>) -> Result<()> {
        tokio::fs::write(path, self.open().await?).await?;
        Ok(())
    }

    /// # Errors
    /// On storage failures.
    pub async fn exists(&self) -> Result<bool> {
        self.shrine.storage(&self.storage)?.exists(&self.id).await
    }

    /// URL with the default options of the storage.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn url(&self) -> Result<String> {
        self.url_with(&self.shrine.url_options_for(&self.storage))
            .await
    }

    /// # Errors
    /// On storage failures.
    pub async fn url_with(&self, options: &UrlOptions) -> Result<String> {
        self.shrine
            .storage(&self.storage)?
            .url(&self.id, options)
            .await
    }

    /// Delete the file (and its mirrors).
    ///
    /// # Errors
    /// On storage failures.
    pub async fn delete(&self) -> Result<()> {
        let started = std::time::Instant::now();
        self.shrine.storage(&self.storage)?.delete(&self.id).await?;
        if let Some(mirrors) = self.shrine.inner.options.mirrors.get(&self.storage) {
            for mirror in mirrors {
                self.shrine.storage(mirror)?.delete(&self.id).await?;
            }
        }
        tracing::debug!(
            target: "shrine",
            storage = %self.storage,
            location = %self.id,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "delete"
        );
        Ok(())
    }

    /// Overwrite the file at the same location with new content.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn replace(&self, upload: crate::Upload) -> Result<Self> {
        let opts = UploadOpts {
            location: Some(self.id.clone()),
            ..UploadOpts::default()
        };
        self.shrine.upload(upload, &self.storage, opts).await
    }

    /// The Shrine compatible JSON.
    #[must_use]
    pub fn data(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "storage": self.storage,
            "metadata": self.metadata,
        })
    }

    #[must_use]
    pub fn shrine(&self) -> &Shrine {
        &self.shrine
    }
}

impl Serialize for UploadedFile {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.data().serialize(s)
    }
}

impl PartialEq for UploadedFile {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.storage == other.storage
    }
}

impl Eq for UploadedFile {}

impl std::fmt::Debug for UploadedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadedFile")
            .field("storage", &self.storage)
            .field("id", &self.id)
            .field("metadata", &self.metadata)
            .finish()
    }
}

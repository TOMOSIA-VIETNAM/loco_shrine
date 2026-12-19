//! The "IO" handed to an uploader.

use std::path::Path;

use base64::Engine as _;
use bytes::Bytes;

use crate::{Error, Result, UploadedFile};

/// Raw file contents plus the client supplied name and content type.
///
/// This is the Rust counterpart of the `io` object (`Rack::Multipart` file,
/// `File`, `StringIO`) that Shrine accepts. The content is buffered in memory.
#[derive(Debug, Clone, Default)]
pub struct Upload {
    pub data: Bytes,
    pub filename: Option<String>,
    pub content_type: Option<String>,
}

impl Upload {
    pub fn new(data: impl Into<Bytes>) -> Self {
        Self {
            data: data.into(),
            filename: None,
            content_type: None,
        }
    }

    #[must_use]
    pub fn filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }

    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.data.len() as u64
    }

    /// Read a file from disk. The filename is taken from the path.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub async fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let data = tokio::fs::read(path).await?;
        let mut upload = Self::new(data);
        upload.filename = path.file_name().map(|n| n.to_string_lossy().into_owned());
        Ok(upload)
    }

    /// Parse a `data:[<mime>][;base64],<payload>` URI (`data_uri` plugin).
    ///
    /// # Errors
    /// When the URI is malformed.
    pub fn from_data_uri(uri: &str) -> Result<Self> {
        let invalid = || Error::InvalidData("data URI has invalid format".into());
        let rest = uri.strip_prefix("data:").ok_or_else(invalid)?;
        let (header, payload) = rest.split_once(',').ok_or_else(invalid)?;
        let mut parts = header.split(';');
        let mime = parts.next().filter(|m| !m.is_empty());
        let base64 = parts.any(|p| p.eq_ignore_ascii_case("base64"));
        let data = if base64 {
            base64::engine::general_purpose::STANDARD
                .decode(payload.trim())
                .map_err(|_| invalid())?
        } else {
            percent_encoding::percent_decode_str(payload).collect::<Vec<u8>>()
        };
        let mut upload = Self::new(data);
        upload.content_type = Some(mime.unwrap_or("text/plain").to_owned());
        Ok(upload)
    }
}

impl From<Vec<u8>> for Upload {
    fn from(v: Vec<u8>) -> Self {
        Self::new(v)
    }
}

impl From<Bytes> for Upload {
    fn from(v: Bytes) -> Self {
        Self::new(v)
    }
}

/// Anything [`crate::Shrine::upload`] accepts.
#[derive(Debug, Clone)]
pub enum Input {
    /// Fresh bytes, e.g. from a multipart request.
    Raw(Upload),
    /// An already uploaded file, e.g. promoting from cache to store.
    File(UploadedFile),
}

impl From<Upload> for Input {
    fn from(v: Upload) -> Self {
        Self::Raw(v)
    }
}

impl From<UploadedFile> for Input {
    fn from(v: UploadedFile) -> Self {
        Self::File(v)
    }
}

impl From<&UploadedFile> for Input {
    fn from(v: &UploadedFile) -> Self {
        Self::File(v.clone())
    }
}

impl From<Vec<u8>> for Input {
    fn from(v: Vec<u8>) -> Self {
        Self::Raw(v.into())
    }
}

use base64::Engine as _;
use md5::Md5;
use sha2::{Digest, Sha256, Sha512};

use super::{MetadataExtractor, Plugin};
use crate::{Metadata, Result, ShrineBuilder, Upload};

/// Detects the real MIME type from the file's magic bytes (`determine_mime_type`).
///
/// Order: magic bytes, then the extension of the filename, then the
/// `Content-Type` sent by the client. Never trust the last one for security.
#[derive(Debug, Clone, Copy, Default)]
pub struct DetermineMimeType;

impl DetermineMimeType {
    /// Detect the MIME type of `data`/`filename`.
    #[must_use]
    pub fn detect(data: &[u8], filename: Option<&str>) -> Option<String> {
        if let Some(kind) = infer::get(data) {
            return Some(kind.mime_type().to_owned());
        }
        if std::str::from_utf8(&data[..data.len().min(8192)]).is_ok() && !data.is_empty() {
            // Plain text: the extension may refine it (csv, json, html...), but
            // never into a binary type such as image/png.
            let guess = filename
                .and_then(|f| mime_guess::from_path(f).first())
                .filter(|m| {
                    m.type_() == mime_guess::mime::TEXT
                        || matches!(m.subtype().as_str(), "json" | "xml" | "javascript")
                        || m.suffix()
                            .is_some_and(|s| matches!(s.as_str(), "json" | "xml"))
                });
            return Some(
                guess.map_or_else(|| "text/plain".to_owned(), |m| m.essence_str().to_owned()),
            );
        }
        filename
            .and_then(|f| mime_guess::from_path(f).first())
            .map(|m| m.essence_str().to_owned())
    }
}

impl MetadataExtractor for DetermineMimeType {
    fn extract(&self, upload: &Upload, metadata: &mut Metadata) -> Result<()> {
        if let Some(mime) = Self::detect(&upload.data, upload.filename.as_deref()) {
            metadata.insert("mime_type".into(), mime.into());
        }
        Ok(())
    }
}

impl Plugin for DetermineMimeType {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.metadata_extractor(self));
    }
}

/// Stores `width` and `height` of images (`store_dimensions`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StoreDimensions;

impl MetadataExtractor for StoreDimensions {
    fn extract(&self, upload: &Upload, metadata: &mut Metadata) -> Result<()> {
        if let Ok(size) = imagesize::blob_size(&upload.data) {
            metadata.insert("width".into(), size.width.into());
            metadata.insert("height".into(), size.height.into());
        }
        Ok(())
    }
}

impl Plugin for StoreDimensions {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.metadata_extractor(self));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureAlgorithm {
    Md5,
    Sha256,
    Sha512,
}

impl SignatureAlgorithm {
    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "md5",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }

    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            // md-5 0.11 uses digest 0.11, sha2 0.10 digest 0.10: name the trait explicitly
            Self::Md5 => <Md5 as md5::Digest>::digest(data).to_vec(),
            Self::Sha256 => Sha256::digest(data).to_vec(),
            Self::Sha512 => Sha512::digest(data).to_vec(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureFormat {
    Hex,
    Base64,
}

/// Stores a checksum of the content under the algorithm's name, e.g. `"sha256"`
/// (`signature` plugin).
#[derive(Debug, Clone, Copy)]
pub struct Signature {
    pub algorithm: SignatureAlgorithm,
    pub format: SignatureFormat,
}

impl Signature {
    #[must_use]
    pub fn new(algorithm: SignatureAlgorithm) -> Self {
        Self {
            algorithm,
            format: SignatureFormat::Hex,
        }
    }

    #[must_use]
    pub fn sha256() -> Self {
        Self::new(SignatureAlgorithm::Sha256)
    }

    #[must_use]
    pub fn md5() -> Self {
        Self::new(SignatureAlgorithm::Md5)
    }

    #[must_use]
    pub fn format(mut self, format: SignatureFormat) -> Self {
        self.format = format;
        self
    }

    /// Calculate the signature of `data`.
    #[must_use]
    pub fn calculate(&self, data: &[u8]) -> String {
        let digest = self.algorithm.digest(data);
        match self.format {
            SignatureFormat::Hex => hex::encode(digest),
            SignatureFormat::Base64 => base64::engine::general_purpose::STANDARD.encode(digest),
        }
    }
}

impl MetadataExtractor for Signature {
    fn extract(&self, upload: &Upload, metadata: &mut Metadata) -> Result<()> {
        metadata.insert(
            self.algorithm.name().into(),
            self.calculate(&upload.data).into(),
        );
        Ok(())
    }
}

impl Plugin for Signature {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.metadata_extractor(self));
    }
}

/// Run a by-value builder method on a `&mut` builder.
pub(super) fn take(builder: &mut ShrineBuilder, f: impl FnOnce(ShrineBuilder) -> ShrineBuilder) {
    let current = std::mem::take(builder);
    *builder = f(current);
}

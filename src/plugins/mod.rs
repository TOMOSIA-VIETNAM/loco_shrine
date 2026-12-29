//! Plugins. Shrine mixes modules into its classes; here every plugin is a
//! small type that registers itself on the [`ShrineBuilder`] (hooks:
//! [`MetadataExtractor`], [`LocationGenerator`], [`Validator`], processors).
//!
//! | Shrine plugin | here |
//! |---|---|
//! | `determine_mime_type` | [`DetermineMimeType`] |
//! | `store_dimensions` | [`StoreDimensions`] |
//! | `signature` | [`Signature`] |
//! | `add_metadata` | closure passed to [`ShrineBuilder::metadata_extractor`] |
//! | `pretty_location` | [`PrettyLocation`] |
//! | `infer_extension` | [`DefaultLocation::infer_extension`] |
//! | `validation_helpers` | [`Validation`] |
//! | `derivatives` | [`derivatives`] + `Attacher::create_derivatives` |
//! | `data_uri` | [`Upload::from_data_uri`](crate::Upload::from_data_uri) |
//! | `remote_url` | [`remote_url`] (feature `remote_url`) |
//! | `upload_endpoint` | [`upload_endpoint`] |
//! | `presign_endpoint` | [`presign_endpoint`] |
//! | `download_endpoint` | [`download_endpoint`] |
//! | signed URLs (`derivation_endpoint`'s `secret_key`, `expires_in`) | [`UrlSigner`], `download_endpoint::handler_signed` |
//! | endpoint authentication / `upload_context` | none built in, like Shrine: wrap the routes with a middleware, or use [`Authorizer`] to reject and set the upload [`Context`] |
//! | mounting all endpoints | [`ShrineRoutes`] |
//! | `backgrounding` / `atomic_helpers` | [`backgrounding`], `Attacher::atomic_promote` |
//! | `keep_files`, `remove_invalid`, `default_url`, `url_options`, `mirroring`, `default_storage` | [`ShrineBuilder`] settings |
//! | `type_predicates` | `UploadedFile::is_image` & co |
//! | `refresh_metadata` | `Attacher::refresh_metadata` |
//! | `restore_cached_data` | [`ShrineBuilder::restore_cached_data`] |
//! | `cached_attachment_data` | `Attacher::cached_data` |
//! | `remove_attachment` | `Attacher::remove` |
//! | `instrumentation` | `tracing` events, target `shrine` |

mod authorize;
pub mod backgrounding;
pub mod derivatives;
pub mod download_endpoint;
#[cfg(feature = "image")]
pub mod image;
mod location;
mod metadata;
pub mod presign_endpoint;
#[cfg(feature = "remote_url")]
pub mod remote_url;
mod routes;
mod signed_url;
pub mod upload_endpoint;
mod validation;

pub use authorize::{Authorizer, RequestHead};
pub use location::{DefaultLocation, PrettyLocation};
pub use metadata::{
    DetermineMimeType, Signature, SignatureAlgorithm, SignatureFormat, StoreDimensions,
};
pub use routes::ShrineRoutes;
pub use signed_url::{SignedUrlError, UrlSigner};
pub use validation::Validation;

use crate::{Context, Metadata, Result, ShrineBuilder, Upload, UploadedFile};

/// Something that registers itself on a [`ShrineBuilder`].
pub trait Plugin {
    fn install(self, builder: &mut ShrineBuilder);
}

/// Adds fields to the file metadata while uploading.
pub trait MetadataExtractor: Send + Sync + 'static {
    /// # Errors
    /// Fails the upload.
    fn extract(&self, upload: &Upload, metadata: &mut Metadata) -> Result<()>;
}

impl<F> MetadataExtractor for F
where
    F: Fn(&Upload, &mut Metadata) -> Result<()> + Send + Sync + 'static,
{
    fn extract(&self, upload: &Upload, metadata: &mut Metadata) -> Result<()> {
        self(upload, metadata)
    }
}

/// Input of a [`LocationGenerator`].
pub struct LocationRequest<'a> {
    pub metadata: &'a Metadata,
    /// Lowercase extension without a dot.
    pub extension: Option<&'a str>,
    pub context: &'a Context,
}

/// Decides where a file is stored.
pub trait LocationGenerator: Send + Sync + 'static {
    fn generate(&self, request: &LocationRequest<'_>) -> String;
}

impl<F> LocationGenerator for F
where
    F: Fn(&LocationRequest<'_>) -> String + Send + Sync + 'static,
{
    fn generate(&self, request: &LocationRequest<'_>) -> String {
        self(request)
    }
}

/// Returns a list of error messages for the file; empty means valid.
pub trait Validator: Send + Sync + 'static {
    fn validate(&self, file: &UploadedFile) -> Vec<String>;
}

impl<F> Validator for F
where
    F: Fn(&UploadedFile) -> Vec<String> + Send + Sync + 'static,
{
    fn validate(&self, file: &UploadedFile) -> Vec<String> {
        self(file)
    }
}

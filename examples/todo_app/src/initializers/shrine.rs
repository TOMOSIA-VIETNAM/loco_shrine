//! Configures the app's [`Shrine`]: storages, plugins, validations and the
//! thumbnail processor. Settings live under `settings.shrine` in `config/*.yaml`.

use std::collections::BTreeMap;

use loco_rs::{app::AppContext, Error, Result};
use loco_shrine::{
    plugins::{
        image::resize_to_limit, DetermineMimeType, PrettyLocation, Signature, StoreDimensions,
        UrlSigner, Validation,
    },
    storage::{FileSystem, Memory, ObjectStoreStorage},
    Shrine, Upload,
};
use serde::Deserialize;

pub const MAX_SIZE_DEFAULT: u64 = 5 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct Settings {
    #[serde(default = "default_driver")]
    driver: String,
    #[serde(default = "default_cache_dir")]
    cache_dir: String,
    #[serde(default = "default_store_dir")]
    store_dir: String,
    #[serde(default = "default_max_size")]
    max_size: u64,
    #[serde(default)]
    s3: S3Settings,
    /// Require a valid JWT (`Authorization: Bearer`) for uploads and presigns.
    #[serde(default)]
    require_auth: bool,
    /// When set, download URLs are HMAC signed and expire.
    #[serde(default)]
    url_secret: Option<String>,
    #[serde(default = "default_url_expires_in")]
    url_expires_in: u64,
}

fn default_url_expires_in() -> u64 {
    3600
}

/// Access rules for the shrine endpoints, read from `settings.shrine`.
#[derive(Clone)]
pub struct Policy {
    pub require_auth: bool,
    /// `Some` => downloads need a signed, unexpired URL.
    pub signer: Option<UrlSigner>,
}

/// Build the [`Policy`] from the app config.
///
/// # Errors
/// On invalid settings.
pub fn policy(ctx: &AppContext) -> Result<Policy> {
    let settings = settings(ctx)?;
    Ok(Policy {
        require_auth: settings.require_auth,
        signer: settings.url_secret.filter(|s| !s.is_empty()).map(|secret| {
            UrlSigner::new(secret)
                .expires_in(std::time::Duration::from_secs(settings.url_expires_in))
        }),
    })
}

/// S3 compatible endpoint; the defaults match `docker-compose.yml`.
#[derive(Debug, Deserialize)]
#[serde(default)]
struct S3Settings {
    endpoint: String,
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
}

impl Default for S3Settings {
    fn default() -> Self {
        Self {
            endpoint: "http://localhost:9000".into(),
            bucket: "shrine-demo".into(),
            region: "us-east-1".into(),
            access_key: "rustfsadmin".into(),
            secret_key: "rustfsadmin".into(),
        }
    }
}

impl S3Settings {
    fn storage(&self, prefix: &str) -> loco_shrine::Result<ObjectStoreStorage> {
        let s3 = object_store::aws::AmazonS3Builder::new()
            .with_endpoint(&self.endpoint)
            .with_allow_http(self.endpoint.starts_with("http://"))
            .with_bucket_name(&self.bucket)
            .with_region(&self.region)
            .with_access_key_id(&self.access_key)
            .with_secret_access_key(&self.secret_key)
            .build()
            .map_err(|e| loco_shrine::Error::Storage(e.to_string()))?;
        Ok(ObjectStoreStorage::s3(s3).prefix(prefix))
    }
}

fn default_driver() -> String {
    "file_system".into()
}
fn default_cache_dir() -> String {
    "uploads/cache".into()
}
fn default_store_dir() -> String {
    "uploads/store".into()
}
fn default_max_size() -> u64 {
    MAX_SIZE_DEFAULT
}

fn settings(ctx: &AppContext) -> Result<Settings> {
    match ctx.config.settings.clone() {
        Some(value) => match value.get("shrine") {
            Some(shrine) => serde_json::from_value(shrine.clone()).map_err(Error::from),
            None => Ok(serde_json::from_value(serde_json::json!({}))?),
        },
        None => Ok(serde_json::from_value(serde_json::json!({}))?),
    }
}

/// Build the shrine from the app config.
///
/// # Errors
/// On invalid settings or unusable upload directories.
pub fn build(ctx: &AppContext) -> loco_shrine::Result<Shrine> {
    let settings = settings(ctx).map_err(|e| loco_shrine::Error::Invalid(e.to_string()))?;

    let builder = Shrine::builder();
    let builder = match settings.driver.as_str() {
        "memory" => builder
            .storage("cache", Memory::new())
            .storage("store", Memory::new()),
        // one bucket, `cache/` and `store/` prefixes
        "s3" => builder
            .storage("cache", settings.s3.storage("cache")?)
            .storage("store", settings.s3.storage("store")?),
        _ => builder
            .storage("cache", FileSystem::new(&settings.cache_dir)?)
            .storage("store", FileSystem::new(&settings.store_dir)?),
    };

    builder
        // metadata
        .plugin(DetermineMimeType)
        .plugin(StoreDimensions)
        .plugin(Signature::sha256())
        // uploads/store/todos/<id>/image/<uid>.png
        .plugin(PrettyLocation::new().infer_extension(true).per_user(true))
        // validation_helpers
        .plugin(
            Validation::new()
                .max_size(settings.max_size)
                .allowed_mime_types(["image/jpeg", "image/png", "image/gif", "image/webp"])
                .allowed_extensions(["jpg", "jpeg", "png", "gif", "webp"]),
        )
        .remove_invalid(true)
        .default_url(|_| Some("/assets/no-image.svg".to_owned()))
        // derivatives
        .derivatives("thumbnails", |data, file| async move {
            let mut derivatives = BTreeMap::new();
            if file.is_image() {
                derivatives.insert(
                    "small".to_owned(),
                    resize_to_limit(data.clone(), 150, 150).await?,
                );
                derivatives.insert("medium".to_owned(), resize_to_limit(data, 600, 600).await?);
            }
            Ok::<BTreeMap<String, Upload>, loco_shrine::Error>(derivatives)
        })
        .build()
}

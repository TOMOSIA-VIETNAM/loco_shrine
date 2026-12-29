//! The uploader: [`Shrine`] and its [`ShrineBuilder`].

use std::{collections::BTreeMap, collections::HashMap, future::Future, sync::Arc, time::Instant};

use bytes::Bytes;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{
    plugins::{
        derivatives::{Processor, ProcessorFn},
        DefaultLocation, LocationGenerator, LocationRequest, MetadataExtractor, Plugin, Validator,
    },
    storage::{Storage, UploadOptions, UrlOptions},
    Context, Error, Input, Result, Upload, UploadedFile,
};

/// Metadata of an uploaded file: `filename`, `size`, `mime_type` plus whatever
/// the registered extractors add.
pub type Metadata = Map<String, Value>;

type DefaultUrl = dyn Fn(&Context) -> Option<String> + Send + Sync;

pub(crate) struct Options {
    pub cache_key: String,
    pub store_key: String,
    pub remove_invalid: bool,
    pub restore_cached_data: bool,
    pub keep_destroyed: bool,
    pub keep_replaced: bool,
    pub default_url: Option<Arc<DefaultUrl>>,
    pub url_options: HashMap<String, UrlOptions>,
    pub mirrors: HashMap<String, Vec<String>>,
}

pub(crate) struct Inner {
    pub storages: HashMap<String, Arc<dyn Storage>>,
    pub extractors: Vec<Box<dyn MetadataExtractor>>,
    pub location: Box<dyn LocationGenerator>,
    pub validators: Vec<Box<dyn Validator>>,
    pub processors: HashMap<String, Box<dyn Processor>>,
    pub options: Options,
}

/// How [`Shrine::upload`] treats metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtractMetadata {
    /// Extract for raw uploads, copy for already uploaded files.
    #[default]
    Auto,
    /// Always run the extractors, even for uploaded files (`refresh_metadata`).
    Always,
    /// Don't extract anything.
    Never,
}

/// Per-upload settings.
#[derive(Debug, Clone, Default)]
pub struct UploadOpts {
    pub extract_metadata: ExtractMetadata,
    /// Merged over the extracted metadata (`add_metadata`).
    pub metadata: Metadata,
    /// Use this location instead of generating one.
    pub location: Option<String>,
    pub context: Context,
}

/// The central handle: registered storages, plugins and settings.
///
/// Cheap to clone (it's an `Arc`), so keep it in the app's shared store and
/// hand it out freely.
#[derive(Clone)]
pub struct Shrine {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Shrine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut keys: Vec<_> = self.inner.storages.keys().collect();
        keys.sort();
        f.debug_struct("Shrine")
            .field("storages", &keys)
            .finish_non_exhaustive()
    }
}

impl Shrine {
    #[must_use]
    pub fn builder() -> ShrineBuilder {
        ShrineBuilder::default()
    }

    /// Key of the temporary storage (default `"cache"`).
    #[must_use]
    pub fn cache_key(&self) -> &str {
        &self.inner.options.cache_key
    }

    /// Key of the permanent storage (default `"store"`).
    #[must_use]
    pub fn store_key(&self) -> &str {
        &self.inner.options.store_key
    }

    /// Look a registered storage up.
    ///
    /// # Errors
    /// [`Error::MissingStorage`] when the key isn't registered.
    pub fn storage(&self, key: &str) -> Result<&Arc<dyn Storage>> {
        self.inner
            .storages
            .get(key)
            .ok_or_else(|| Error::MissingStorage(key.to_owned()))
    }

    /// Upload `input` to the storage registered as `storage_key`.
    ///
    /// # Errors
    /// When the storage is unknown or the upload fails.
    pub async fn upload(
        &self,
        input: impl Into<Input>,
        storage_key: &str,
        opts: UploadOpts,
    ) -> Result<UploadedFile> {
        let started = Instant::now();
        let storage = self.storage(storage_key)?.clone();
        let input = input.into();

        let (upload, source) = match input {
            Input::Raw(upload) => (upload, None),
            Input::File(file) => {
                let data = file.open().await?;
                let upload = Upload {
                    data,
                    filename: file.original_filename().map(str::to_owned),
                    content_type: file.mime_type().map(str::to_owned),
                };
                (upload, Some(file))
            }
        };

        let metadata = self.build_metadata(&upload, source.as_ref(), &opts)?;
        let extension = source
            .as_ref()
            .and_then(UploadedFile::extension)
            .or_else(|| {
                metadata
                    .get("filename")
                    .and_then(Value::as_str)
                    .and_then(file_extension)
            });
        let location = match &opts.location {
            Some(location) => location.clone(),
            None => self.inner.location.generate(&LocationRequest {
                metadata: &metadata,
                extension: extension.as_deref(),
                context: &opts.context,
            }),
        };

        let options = UploadOptions {
            metadata: metadata.clone(),
        };
        storage
            .upload(upload.data.clone(), &location, &options)
            .await?;

        if let Some(mirrors) = self.inner.options.mirrors.get(storage_key) {
            for mirror in mirrors {
                self.storage(mirror)?
                    .upload(upload.data.clone(), &location, &options)
                    .await?;
            }
        }

        tracing::debug!(
            target: "shrine",
            storage = storage_key,
            location = %location,
            size = upload.data.len(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "upload"
        );
        Ok(UploadedFile::new(
            self.clone(),
            location,
            storage_key.to_owned(),
            metadata,
        ))
    }

    pub(crate) fn build_metadata(
        &self,
        upload: &Upload,
        source: Option<&UploadedFile>,
        opts: &UploadOpts,
    ) -> Result<Metadata> {
        let started = Instant::now();
        let copy = source.is_some() && opts.extract_metadata == ExtractMetadata::Auto;
        let mut metadata = if copy {
            source.map(|f| f.metadata().clone()).unwrap_or_default()
        } else if opts.extract_metadata == ExtractMetadata::Never {
            Metadata::new()
        } else {
            let mut metadata = Metadata::new();
            metadata.insert("filename".into(), upload.filename.clone().into());
            metadata.insert("size".into(), upload.size().into());
            metadata.insert(
                "mime_type".into(),
                upload
                    .content_type
                    .as_deref()
                    .map(|ct| ct.split(';').next().unwrap_or(ct).trim().to_owned())
                    .into(),
            );
            for extractor in &self.inner.extractors {
                extractor.extract(upload, &mut metadata)?;
            }
            metadata
        };
        for (k, v) in &opts.metadata {
            metadata.insert(k.clone(), v.clone());
        }
        tracing::debug!(
            target: "shrine",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "metadata"
        );
        Ok(metadata)
    }

    /// Build an [`UploadedFile`] from its JSON data (`{"id", "storage", "metadata"}`).
    ///
    /// # Errors
    /// [`Error::InvalidData`] for malformed data, [`Error::MissingStorage`]
    /// for unknown storages.
    pub fn uploaded_file(&self, data: &Value) -> Result<UploadedFile> {
        let invalid = || Error::InvalidData(format!("{data} isn't valid uploaded file data"));
        let obj = data.as_object().ok_or_else(invalid)?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)?;
        let storage = obj
            .get("storage")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)?;
        let metadata = obj
            .get("metadata")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        self.storage(storage)?;
        Ok(UploadedFile::new(
            self.clone(),
            id.to_owned(),
            storage.to_owned(),
            metadata,
        ))
    }

    /// Like [`Shrine::uploaded_file`] for a JSON string, e.g. a hidden form field.
    ///
    /// # Errors
    /// See [`Shrine::uploaded_file`].
    pub fn uploaded_file_from_str(&self, json: &str) -> Result<UploadedFile> {
        let value: Value = serde_json::from_str(json)
            .map_err(|e| Error::InvalidData(format!("invalid uploaded file JSON: {e}")))?;
        self.uploaded_file(&value)
    }

    /// Resolve the URL of a file, applying the per-storage `url_options`.
    pub(crate) fn url_options_for(&self, storage: &str) -> UrlOptions {
        self.inner
            .options
            .url_options
            .get(storage)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn processor(&self, name: &str) -> Result<&dyn Processor> {
        self.inner
            .processors
            .get(name)
            .map(AsRef::as_ref)
            .ok_or_else(|| {
                Error::Invalid(format!("derivatives processor {name:?} isn't registered"))
            })
    }
}

/// Configures a [`Shrine`]. Every method matches a Shrine plugin or setting.
pub struct ShrineBuilder {
    storages: HashMap<String, Arc<dyn Storage>>,
    extractors: Vec<Box<dyn MetadataExtractor>>,
    location: Box<dyn LocationGenerator>,
    validators: Vec<Box<dyn Validator>>,
    processors: HashMap<String, Box<dyn Processor>>,
    options: Options,
}

impl Default for ShrineBuilder {
    fn default() -> Self {
        Self {
            storages: HashMap::new(),
            extractors: Vec::new(),
            location: Box::new(DefaultLocation::default()),
            validators: Vec::new(),
            processors: HashMap::new(),
            options: Options {
                cache_key: "cache".into(),
                store_key: "store".into(),
                remove_invalid: false,
                restore_cached_data: false,
                keep_destroyed: false,
                keep_replaced: false,
                default_url: None,
                url_options: HashMap::new(),
                mirrors: HashMap::new(),
            },
        }
    }
}

impl ShrineBuilder {
    /// Register a storage under `key`.
    #[must_use]
    pub fn storage(mut self, key: impl Into<String>, storage: impl Storage) -> Self {
        self.storages.insert(key.into(), Arc::new(storage));
        self
    }

    /// Register an already shared storage under `key`.
    #[must_use]
    pub fn shared_storage(mut self, key: impl Into<String>, storage: Arc<dyn Storage>) -> Self {
        self.storages.insert(key.into(), storage);
        self
    }

    /// Storage key used for temporary uploads (`default_storage` plugin).
    #[must_use]
    pub fn cache(mut self, key: impl Into<String>) -> Self {
        self.options.cache_key = key.into();
        self
    }

    /// Storage key used for permanent files (`default_storage` plugin).
    #[must_use]
    pub fn store(mut self, key: impl Into<String>) -> Self {
        self.options.store_key = key.into();
        self
    }

    /// Install a plugin, e.g. `.plugin(DetermineMimeType)`.
    #[must_use]
    pub fn plugin(mut self, plugin: impl Plugin) -> Self {
        plugin.install(&mut self);
        self
    }

    /// Add a metadata extractor; runs after the built-in ones, in order.
    /// Closures `Fn(&Upload, &mut Metadata) -> Result<()>` work too
    /// (`add_metadata` plugin).
    #[must_use]
    pub fn metadata_extractor(mut self, extractor: impl MetadataExtractor) -> Self {
        self.extractors.push(Box::new(extractor));
        self
    }

    /// Replace the location generator (`pretty_location` plugin).
    #[must_use]
    pub fn location(mut self, generator: impl LocationGenerator) -> Self {
        self.location = Box::new(generator);
        self
    }

    /// Add a validator (`validation_helpers` plugin).
    #[must_use]
    pub fn validator(mut self, validator: impl Validator) -> Self {
        self.validators.push(Box::new(validator));
        self
    }

    /// Register a derivatives processor (`derivatives` plugin).
    ///
    /// ```ignore
    /// builder.derivatives("thumbnails", |data, file| async move {
    ///     Ok(BTreeMap::from([("small".to_owned(), resize(data)?)]))
    /// })
    /// ```
    #[must_use]
    pub fn derivatives<F, Fut>(mut self, name: impl Into<String>, processor: F) -> Self
    where
        F: Fn(Bytes, UploadedFile) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<BTreeMap<String, Upload>>> + Send + 'static,
    {
        let processor: ProcessorFn = Box::new(move |data, file| Box::pin(processor(data, file)));
        self.processors.insert(name.into(), Box::new(processor));
        self
    }

    /// URL returned by [`crate::Attacher::url`] when nothing is attached
    /// (`default_url` plugin).
    #[must_use]
    pub fn default_url(
        mut self,
        resolver: impl Fn(&Context) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.options.default_url = Some(Arc::new(resolver));
        self
    }

    /// Default URL options per storage (`url_options` plugin).
    #[must_use]
    pub fn url_options(mut self, storage: impl Into<String>, options: UrlOptions) -> Self {
        self.options.url_options.insert(storage.into(), options);
        self
    }

    /// Re-extract the metadata of a cached file assigned from data, before
    /// validating it (`restore_cached_data` plugin). Enable it whenever
    /// clients submit file JSON; it reads the file from the cache.
    #[must_use]
    pub fn restore_cached_data(mut self, enabled: bool) -> Self {
        self.options.restore_cached_data = enabled;
        self
    }

    /// Delete invalid files and revert to the previous one (`remove_invalid`).
    #[must_use]
    pub fn remove_invalid(mut self, enabled: bool) -> Self {
        self.options.remove_invalid = enabled;
        self
    }

    /// Don't delete files on destroy / on replace (`keep_files` plugin).
    #[must_use]
    pub fn keep_files(mut self, destroyed: bool, replaced: bool) -> Self {
        self.options.keep_destroyed = destroyed;
        self.options.keep_replaced = replaced;
        self
    }

    /// Replicate uploads and deletes on `storage` to the `mirrors` too
    /// (`mirroring` plugin).
    #[must_use]
    pub fn mirror(mut self, storage: impl Into<String>, mirrors: &[&str]) -> Self {
        self.options.mirrors.insert(
            storage.into(),
            mirrors.iter().map(|m| (*m).to_owned()).collect(),
        );
        self
    }

    /// Finish the configuration.
    ///
    /// # Errors
    /// When the cache/store storages, or a mirror, aren't registered.
    pub fn build(self) -> Result<Shrine> {
        for key in [&self.options.cache_key, &self.options.store_key] {
            if !self.storages.contains_key(key) {
                return Err(Error::MissingStorage(key.clone()));
            }
        }
        for (source, mirrors) in &self.options.mirrors {
            for key in std::iter::once(source).chain(mirrors) {
                if !self.storages.contains_key(key) {
                    return Err(Error::MissingStorage(key.clone()));
                }
            }
        }
        Ok(Shrine {
            inner: Arc::new(Inner {
                storages: self.storages,
                extractors: self.extractors,
                location: self.location,
                validators: self.validators,
                processors: self.processors,
                options: self.options,
            }),
        })
    }
}

/// Lowercased extension of `name` without the dot.
pub(crate) fn file_extension(name: &str) -> Option<String> {
    let name = name.rsplit('/').next().unwrap_or(name);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
}

pub(crate) fn new_uid() -> String {
    Uuid::new_v4().simple().to_string()
}

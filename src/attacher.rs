//! [`Attacher`]: manages the file attached to one attribute of one record.

use std::{collections::BTreeMap, future::Future};

use serde_json::Value;

use crate::{
    Action, Context, Error, ExtractMetadata, Input, Result, Shrine, Upload, UploadOpts,
    UploadedFile, UrlOptions,
};

/// What [`Attacher::assign`] accepts: the equivalent of a model's
/// `image=` setter receiving a form value.
#[derive(Debug, Clone)]
pub enum Assign {
    /// A freshly uploaded file: cached.
    Upload(Upload),
    /// JSON of a file that was already cached (hidden form field). Empty
    /// strings are ignored.
    Cached(String),
    /// Parsed JSON of a cached file.
    CachedJson(Value),
}

impl From<Upload> for Assign {
    fn from(v: Upload) -> Self {
        Self::Upload(v)
    }
}

impl From<&str> for Assign {
    fn from(v: &str) -> Self {
        Self::Cached(v.to_owned())
    }
}

impl From<String> for Assign {
    fn from(v: String) -> Self {
        Self::Cached(v)
    }
}

impl From<Value> for Assign {
    fn from(v: Value) -> Self {
        Self::CachedJson(v)
    }
}

#[derive(Clone)]
struct Snapshot {
    file: Option<UploadedFile>,
    derivatives: BTreeMap<String, UploadedFile>,
}

/// Holds the attachment state of a record attribute and implements the
/// cache -> store lifecycle.
///
/// ```ignore
/// let mut attacher = Attacher::from_data(&shrine, todo.image_data.as_ref())?;
/// attacher.assign(upload).await?;           // cached, validated
/// attacher.ensure_valid()?;
/// todo.image_data = attacher.data();        // persist the cached file
/// todo.update(&db).await?;
/// attacher.finalize().await?;               // promote to store, delete old
/// todo.image_data = attacher.data();
/// todo.update(&db).await?;
/// ```
#[derive(Clone)]
pub struct Attacher {
    shrine: Shrine,
    cache_key: String,
    store_key: String,
    file: Option<UploadedFile>,
    derivatives: BTreeMap<String, UploadedFile>,
    context: Context,
    previous: Option<Snapshot>,
    /// Files this attacher uploaded itself: the only ones `remove_invalid`
    /// may delete.
    uploaded: Vec<UploadedFile>,
    errors: Vec<String>,
}

impl std::fmt::Debug for Attacher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attacher")
            .field("file", &self.file)
            .field("derivatives", &self.derivatives.keys().collect::<Vec<_>>())
            .field("changed", &self.changed())
            .finish()
    }
}

impl Attacher {
    /// Empty attacher using the shrine's default cache/store storages.
    #[must_use]
    pub fn new(shrine: &Shrine) -> Self {
        Self {
            cache_key: shrine.cache_key().to_owned(),
            store_key: shrine.store_key().to_owned(),
            shrine: shrine.clone(),
            file: None,
            derivatives: BTreeMap::new(),
            context: Context::default(),
            previous: None,
            uploaded: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Attacher loaded from the database column value.
    ///
    /// # Errors
    /// When the data is malformed or references an unknown storage.
    pub fn from_data(shrine: &Shrine, data: Option<&Value>) -> Result<Self> {
        let mut attacher = Self::new(shrine);
        attacher.load_data(data)?;
        Ok(attacher)
    }

    /// Use other storages than the shrine defaults (`attacher(cache:, store:)`).
    #[must_use]
    pub fn storages(mut self, cache: impl Into<String>, store: impl Into<String>) -> Self {
        self.cache_key = cache.into();
        self.store_key = store.into();
        self
    }

    /// Record/attachment info for location generators (`pretty_location`).
    #[must_use]
    pub fn context(mut self, context: Context) -> Self {
        self.context = context;
        self
    }

    pub fn context_mut(&mut self) -> &mut Context {
        &mut self.context
    }

    #[must_use]
    pub fn shrine(&self) -> &Shrine {
        &self.shrine
    }

    // ---- state -----------------------------------------------------------

    #[must_use]
    pub fn file(&self) -> Option<&UploadedFile> {
        self.file.as_ref()
    }

    /// # Errors
    /// [`Error::NotAttached`] when nothing is attached.
    pub fn file_or_err(&self) -> Result<&UploadedFile> {
        self.file.as_ref().ok_or(Error::NotAttached)
    }

    #[must_use]
    pub fn attached(&self) -> bool {
        self.file.is_some()
    }

    /// Whether the attachment changed since loading (new upload or removal).
    #[must_use]
    pub fn changed(&self) -> bool {
        self.previous.is_some()
    }

    #[must_use]
    pub fn cached(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| f.storage_key() == self.cache_key)
    }

    #[must_use]
    pub fn stored(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| f.storage_key() == self.store_key)
    }

    /// Validation errors of the last [`Attacher::validate`].
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    // ---- data (de)serialization -----------------------------------------

    /// The value for the database column: the file JSON plus `derivatives`,
    /// `None` when nothing is attached.
    #[must_use]
    pub fn data(&self) -> Option<Value> {
        let mut data = self.file.as_ref()?.data();
        if !self.derivatives.is_empty() {
            let derivatives: serde_json::Map<String, Value> = self
                .derivatives
                .iter()
                .map(|(name, file)| (name.clone(), file.data()))
                .collect();
            data["derivatives"] = Value::Object(derivatives);
        }
        Some(data)
    }

    /// Load the column value, forgetting any pending change.
    ///
    /// # Errors
    /// When the data is malformed or references an unknown storage.
    pub fn load_data(&mut self, data: Option<&Value>) -> Result<()> {
        self.file = None;
        self.derivatives.clear();
        self.previous = None;
        self.errors.clear();
        let Some(data) = data.filter(|d| !d.is_null()) else {
            return Ok(());
        };
        self.file = Some(self.shrine.uploaded_file(data)?);
        if let Some(derivatives) = data.get("derivatives").and_then(Value::as_object) {
            for (name, d) in derivatives {
                self.derivatives
                    .insert(name.clone(), self.shrine.uploaded_file(d)?);
            }
        }
        Ok(())
    }

    /// JSON to put in a hidden form field so a cached file survives a failed
    /// submission (`cached_attachment_data` plugin).
    #[must_use]
    pub fn cached_data(&self) -> Option<String> {
        if self.cached() {
            self.file.as_ref().map(|f| f.data().to_string())
        } else {
            None
        }
    }

    // ---- attaching ---------------------------------------------------------

    /// Form-style assignment: uploads to the cache, or reuses an already
    /// cached file given as JSON. Runs the validations.
    ///
    /// # Errors
    /// On upload failure, or when the JSON doesn't point at a cached file.
    pub async fn assign(&mut self, value: impl Into<Assign>) -> Result<()> {
        match value.into() {
            Assign::Upload(upload) => {
                self.attach_to(upload, &self.cache_key.clone(), Some(Action::Cache))
                    .await
            }
            Assign::Cached(json) => {
                if json.trim().is_empty() {
                    return Ok(()); // empty hidden field
                }
                let value: Value = serde_json::from_str(&json)
                    .map_err(|e| Error::InvalidData(format!("invalid uploaded file JSON: {e}")))?;
                self.attach_cached_json(&value).await
            }
            Assign::CachedJson(value) => self.attach_cached_json(&value).await,
        }
    }

    async fn attach_cached_json(&mut self, value: &Value) -> Result<()> {
        let mut file = self.shrine.uploaded_file(value)?;
        if self.file.as_ref() == Some(&file) {
            return Ok(()); // same file as the current one
        }
        if file.storage_key() != self.cache_key {
            return Err(Error::InvalidData(format!(
                "expected cached file, got file on storage {:?}",
                file.storage_key()
            )));
        }
        if self.shrine.inner.options.restore_cached_data {
            file = self.with_extracted_metadata(&file).await?;
        }
        self.change(Some(file));
        self.validate().await
    }

    /// Upload straight to the permanent storage.
    ///
    /// # Errors
    /// On upload failure.
    pub async fn attach(&mut self, input: impl Into<Input>) -> Result<()> {
        let store = self.store_key.clone();
        self.attach_input(input.into(), &store, Some(Action::Store))
            .await
    }

    async fn attach_to(
        &mut self,
        upload: Upload,
        storage: &str,
        action: Option<Action>,
    ) -> Result<()> {
        self.attach_input(Input::Raw(upload), storage, action).await
    }

    async fn attach_input(
        &mut self,
        input: Input,
        storage: &str,
        action: Option<Action>,
    ) -> Result<()> {
        let file = self.upload(input, storage, action, None).await?;
        self.uploaded.push(file.clone());
        self.change(Some(file));
        self.validate().await
    }

    /// Remove the attachment (`remove_attachment` plugin). The file is
    /// deleted on [`Attacher::finalize`].
    pub fn remove(&mut self) {
        self.change(None);
    }

    fn change(&mut self, file: Option<UploadedFile>) {
        if self.file != file {
            self.previous = Some(Snapshot {
                file: self.file.take(),
                derivatives: std::mem::take(&mut self.derivatives),
            });
            self.file = file;
        }
        self.errors.clear();
    }

    async fn upload(
        &self,
        input: impl Into<Input>,
        storage: &str,
        action: Option<Action>,
        derivative: Option<&str>,
    ) -> Result<UploadedFile> {
        let mut context = self.context.clone();
        context.action = action;
        context.derivative = derivative.map(str::to_owned);
        self.shrine
            .upload(
                input,
                storage,
                UploadOpts {
                    context,
                    ..UploadOpts::default()
                },
            )
            .await
    }

    // ---- validation ------------------------------------------------------

    /// Validate the newly attached file. Returns `Ok(())` even if invalid,
    /// check [`Attacher::errors`] / [`Attacher::ensure_valid`]. With
    /// `remove_invalid` the previous file is restored, and the invalid one is
    /// deleted if this attacher uploaded it. A cached file assigned from data
    /// could belong to someone else, so it is only deassigned.
    ///
    /// # Errors
    /// Only storage failures while removing an invalid file.
    pub async fn validate(&mut self) -> Result<()> {
        self.errors.clear();
        if !self.changed() {
            return Ok(());
        }
        let Some(file) = self.file.clone() else {
            return Ok(());
        };
        for validator in &self.shrine.inner.validators {
            self.errors.extend(validator.validate(&file));
        }
        if !self.errors.is_empty() && self.shrine.inner.options.remove_invalid {
            if self.uploaded.contains(&file) {
                file.delete().await?;
            }
            let errors = std::mem::take(&mut self.errors);
            if let Some(previous) = self.previous.take() {
                self.file = previous.file;
                self.derivatives = previous.derivatives;
            }
            self.errors = errors;
        }
        Ok(())
    }

    /// # Errors
    /// [`Error::Validation`] when [`Attacher::errors`] isn't empty.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Validation(self.errors.clone()))
        }
    }

    // ---- lifecycle ---------------------------------------------------------

    /// To run after the record was saved: delete the replaced file, promote a
    /// cached file to the store.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn finalize(&mut self) -> Result<()> {
        self.destroy_previous().await?;
        self.promote_cached().await?;
        self.previous = None;
        Ok(())
    }

    /// Delete the file that was replaced (skips cached files and honours
    /// `keep_files`).
    ///
    /// # Errors
    /// On storage failures.
    pub async fn destroy_previous(&mut self) -> Result<()> {
        if !self.changed() || self.shrine.inner.options.keep_replaced {
            return Ok(());
        }
        if let Some(previous) = self.previous.clone() {
            Self::delete_snapshot(&previous, &self.cache_key).await?;
        }
        Ok(())
    }

    async fn delete_snapshot(snapshot: &Snapshot, cache_key: &str) -> Result<()> {
        if let Some(file) = &snapshot.file {
            if file.storage_key() != cache_key {
                file.delete().await?;
                for derivative in snapshot.derivatives.values() {
                    derivative.delete().await?;
                }
            }
        }
        Ok(())
    }

    /// Promote the file to the store if it's cached.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn promote_cached(&mut self) -> Result<()> {
        if self.changed() && self.cached() {
            self.promote().await?;
        }
        Ok(())
    }

    /// Upload the current file to the store, replacing the reference.
    /// Doesn't touch the previous file.
    ///
    /// # Errors
    /// [`Error::NotAttached`] / storage failures.
    pub async fn promote(&mut self) -> Result<()> {
        self.upload_promoted().await?;
        Ok(())
    }

    /// Upload the current file to the store and point at the copy.
    async fn upload_promoted(&mut self) -> Result<()> {
        let cached = self.file_or_err()?.clone();
        let store = self.store_key.clone();
        let promoted = self
            .upload(cached, &store, Some(Action::Store), None)
            .await?;
        self.file = Some(promoted);
        Ok(())
    }

    /// Promote in a background job without races (`atomic_helpers`).
    ///
    /// `persist(expected, new)` must write `new` to the record **only if**
    /// its column still equals `expected` (e.g. `UPDATE ... WHERE image_data = $expected`)
    /// and return whether it did. When the attachment changed meanwhile the
    /// promoted copy is deleted and `Ok(false)` returned.
    ///
    /// # Errors
    /// On storage failures or whatever `persist` fails with.
    pub async fn atomic_promote<F, Fut>(&mut self, persist: F) -> Result<bool>
    where
        F: FnOnce(Option<Value>, Option<Value>) -> Fut,
        Fut: Future<Output = Result<bool>>,
    {
        if !self.cached() {
            return Ok(false);
        }
        let expected = self.data();
        let cached = self.file_or_err()?.clone();
        self.upload_promoted().await?;
        let new_data = self.data();
        if persist(expected, new_data).await? {
            Ok(true)
        } else {
            if let Some(promoted) = self.file.take() {
                promoted.delete().await?;
            }
            self.file = Some(cached);
            Ok(false)
        }
    }

    /// Delete the attached file and derivatives (record destroyed). Honours
    /// `keep_files`.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn destroy_attached(&self) -> Result<()> {
        if self.shrine.inner.options.keep_destroyed {
            return Ok(());
        }
        Self::delete_snapshot(
            &Snapshot {
                file: self.file.clone(),
                derivatives: self.derivatives.clone(),
            },
            &self.cache_key,
        )
        .await
    }

    /// Re-extract the metadata from the attached file's content
    /// (`refresh_metadata` plugin), without re-uploading it.
    ///
    /// Use it for files uploaded straight to the storage (presigned
    /// uploads): their metadata comes from the client and can't be trusted.
    /// Call [`Attacher::validate`] afterwards.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn refresh_metadata(&mut self) -> Result<()> {
        let file = self.file_or_err()?.clone();
        self.file = Some(self.with_extracted_metadata(&file).await?);
        Ok(())
    }

    /// `file` with its metadata extracted again from the stored content.
    async fn with_extracted_metadata(&self, file: &UploadedFile) -> Result<UploadedFile> {
        let upload = Upload {
            data: file.open().await?,
            filename: file.original_filename().map(str::to_owned),
            content_type: file.mime_type().map(str::to_owned),
        };
        let opts = UploadOpts {
            extract_metadata: ExtractMetadata::Always,
            context: self.context.clone(),
            ..UploadOpts::default()
        };
        let metadata = self.shrine.build_metadata(&upload, Some(file), &opts)?;
        Ok(UploadedFile::new(
            self.shrine.clone(),
            file.id().to_owned(),
            file.storage_key().to_owned(),
            metadata,
        ))
    }

    // ---- urls --------------------------------------------------------------

    /// URL of the attached file, or the shrine's `default_url`.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn url(&self) -> Result<Option<String>> {
        match &self.file {
            Some(file) => file.url().await.map(Some),
            None => Ok(self
                .shrine
                .inner
                .options
                .default_url
                .as_ref()
                .and_then(|f| f(&self.context))),
        }
    }

    /// # Errors
    /// On storage failures.
    pub async fn url_with(&self, options: &UrlOptions) -> Result<Option<String>> {
        match &self.file {
            Some(file) => file.url_with(options).await.map(Some),
            None => Ok(self
                .shrine
                .inner
                .options
                .default_url
                .as_ref()
                .and_then(|f| f(&self.context))),
        }
    }

    // ---- derivatives -------------------------------------------------------

    #[must_use]
    pub fn derivatives(&self) -> &BTreeMap<String, UploadedFile> {
        &self.derivatives
    }

    #[must_use]
    pub fn derivative(&self, name: &str) -> Option<&UploadedFile> {
        self.derivatives.get(name)
    }

    /// URL of the derivative, `None` when it doesn't exist.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn derivative_url(&self, name: &str) -> Result<Option<String>> {
        match self.derivative(name) {
            Some(file) => file.url().await.map(Some),
            None => Ok(None),
        }
    }

    /// Derivative URL falling back to the original (`fallback_to_original`).
    ///
    /// # Errors
    /// On storage failures.
    pub async fn derivative_url_or_original(&self, name: &str) -> Result<Option<String>> {
        match self.derivative_url(name).await? {
            Some(url) => Ok(Some(url)),
            None => self.url().await,
        }
    }

    /// Run the processor registered with `ShrineBuilder::derivatives` and
    /// upload its results to the store. Existing derivatives with the same
    /// names are replaced, see [`Attacher::add_derivatives`].
    ///
    /// # Errors
    /// [`Error::NotAttached`], unknown processor, or processing/storage failures.
    pub async fn create_derivatives(&mut self, processor: &str) -> Result<()> {
        let file = self.file_or_err()?.clone();
        let data = file.open().await?;
        let processed = self
            .shrine
            .processor(processor)?
            .process(data, file)
            .await?;
        self.add_derivatives(processed).await
    }

    /// Upload `derivatives` (name -> content) to the store.
    ///
    /// A replaced derivative is **not** deleted, so the saved record stays
    /// valid if persisting fails. Keep a clone of the old one and call
    /// [`UploadedFile::delete`] after the record was saved.
    ///
    /// # Errors
    /// On upload failure.
    pub async fn add_derivatives(&mut self, derivatives: BTreeMap<String, Upload>) -> Result<()> {
        let store = self.store_key.clone();
        for (name, upload) in derivatives {
            let uploaded = self
                .upload(upload, &store, Some(Action::Derivatives), Some(&name))
                .await?;
            self.derivatives.insert(name, uploaded);
        }
        Ok(())
    }

    /// Delete one derivative.
    ///
    /// # Errors
    /// On storage failures.
    pub async fn remove_derivative(&mut self, name: &str) -> Result<()> {
        if let Some(file) = self.derivatives.remove(name) {
            file.delete().await?;
        }
        Ok(())
    }
}

//! Storage on top of the [`object_store`] crate: S3, GCS, Azure, local disk...

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use axum::http::Method;
use bytes::Bytes;
use futures_util::TryStreamExt;
use object_store::{path::Path, signer::Signer, ObjectStore, ObjectStoreExt, PutPayload};
use serde_json::Map;

use super::{Presign, PresignOptions, Storage, UploadOptions, UrlOptions};
use crate::{Error, Result};

fn map_err(id: &str, e: object_store::Error) -> Error {
    match e {
        object_store::Error::NotFound { .. } => Error::FileNotFound(id.to_owned()),
        e => Error::Storage(e.to_string()),
    }
}

/// Generic [`ObjectStore`] backed storage (the equivalent of
/// `Shrine::Storage::S3`).
///
/// * `public_base_url`: when set, [`Storage::url`] returns
///   `<public_base_url>/<key>` (public bucket / CDN) instead of a signed URL.
/// * a signer (see [`ObjectStoreStorage::s3`]) enables signed URLs and
///   [`Storage::presign`].
#[derive(Clone)]
pub struct ObjectStoreStorage {
    store: Arc<dyn ObjectStore>,
    signer: Option<Arc<dyn Signer>>,
    prefix: Option<String>,
    public_base_url: Option<String>,
}

impl ObjectStoreStorage {
    pub fn new(store: impl ObjectStore) -> Self {
        Self {
            store: Arc::new(store),
            signer: None,
            prefix: None,
            public_base_url: None,
        }
    }

    /// An `AmazonS3` client; enables signed URLs and direct uploads.
    #[cfg(feature = "s3")]
    #[must_use]
    pub fn s3(store: object_store::aws::AmazonS3) -> Self {
        let store = Arc::new(store);
        Self {
            store: store.clone(),
            signer: Some(store),
            prefix: None,
            public_base_url: None,
        }
    }

    /// Key prefix inside the bucket.
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = Some(prefix.into().trim_matches('/').to_owned()).filter(|p| !p.is_empty());
        self
    }

    #[must_use]
    pub fn public_base_url(mut self, url: impl Into<String>) -> Self {
        self.public_base_url = Some(url.into().trim_end_matches('/').to_owned());
        self
    }

    fn key(&self, id: &str) -> String {
        match &self.prefix {
            Some(p) => format!("{p}/{id}"),
            None => id.to_owned(),
        }
    }

    fn path(&self, id: &str) -> Path {
        Path::from(self.key(id))
    }
}

#[async_trait]
impl Storage for ObjectStoreStorage {
    async fn upload(&self, data: Bytes, id: &str, _: &UploadOptions) -> Result<()> {
        self.store
            .put(&self.path(id), PutPayload::from_bytes(data))
            .await
            .map_err(|e| map_err(id, e))?;
        Ok(())
    }

    async fn open(&self, id: &str) -> Result<Bytes> {
        let result = self
            .store
            .get(&self.path(id))
            .await
            .map_err(|e| map_err(id, e))?;
        result.bytes().await.map_err(|e| map_err(id, e))
    }

    async fn exists(&self, id: &str) -> Result<bool> {
        match self.store.head(&self.path(id)).await {
            Ok(_) => Ok(true),
            Err(object_store::Error::NotFound { .. }) => Ok(false),
            Err(e) => Err(map_err(id, e)),
        }
    }

    async fn delete(&self, id: &str) -> Result<()> {
        match self.store.delete(&self.path(id)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(map_err(id, e)),
        }
    }

    async fn url(&self, id: &str, options: &UrlOptions) -> Result<String> {
        if let Some(base) = &self.public_base_url {
            return Ok(format!("{base}/{}", self.key(id)));
        }
        let signer = self.signer.as_ref().ok_or_else(|| {
            Error::Unsupported("storage cannot sign URLs, set public_base_url".into())
        })?;
        let expires = options.expires_in.unwrap_or(Duration::from_secs(900));
        let url = signer
            .signed_url(Method::GET, &self.path(id), expires)
            .await
            .map_err(|e| map_err(id, e))?;
        Ok(url.to_string())
    }

    async fn delete_prefixed(&self, prefix: &str) -> Result<()> {
        let path = self.path(prefix.trim_end_matches('/'));
        let locations = self
            .store
            .list(Some(&path))
            .map_ok(|meta| meta.location)
            .map_err(|e| e);
        self.store
            .delete_stream(Box::pin(locations))
            .try_collect::<Vec<_>>()
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(())
    }

    async fn clear(&self) -> Result<()> {
        let root = self.prefix.as_ref().map(|p| Path::from(p.as_str()));
        let locations = self.store.list(root.as_ref()).map_ok(|meta| meta.location);
        self.store
            .delete_stream(Box::pin(locations))
            .try_collect::<Vec<_>>()
            .await
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(())
    }

    async fn presign(&self, id: &str, options: &PresignOptions) -> Result<Presign> {
        let signer = self
            .signer
            .as_ref()
            .ok_or_else(|| Error::Unsupported("storage cannot sign URLs".into()))?;
        let expires = options.expires_in.unwrap_or(Duration::from_secs(900));
        let url = signer
            .signed_url(Method::PUT, &self.path(id), expires)
            .await
            .map_err(|e| map_err(id, e))?;
        let mut headers = Map::new();
        if let Some(ct) = &options.content_type {
            headers.insert("Content-Type".into(), ct.clone().into());
        }
        Ok(Presign {
            method: "PUT".into(),
            url: url.to_string(),
            fields: Map::new(),
            headers,
        })
    }
}

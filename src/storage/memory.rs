use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use bytes::Bytes;
use tokio::sync::RwLock;

use super::{Storage, UploadOptions, UrlOptions};
use crate::{Error, Result};

/// In-memory storage, intended for tests. Clones share the same data.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    store: Arc<RwLock<HashMap<String, Bytes>>>,
}

impl Memory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored files.
    pub async fn len(&self) -> usize {
        self.store.read().await.len()
    }

    pub async fn is_empty(&self) -> bool {
        self.store.read().await.is_empty()
    }

    /// Sorted list of the stored locations.
    pub async fn ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.store.read().await.keys().cloned().collect();
        ids.sort();
        ids
    }
}

#[async_trait]
impl Storage for Memory {
    async fn upload(&self, data: Bytes, id: &str, _: &UploadOptions) -> Result<()> {
        self.store.write().await.insert(id.to_owned(), data);
        Ok(())
    }

    async fn open(&self, id: &str) -> Result<Bytes> {
        self.store
            .read()
            .await
            .get(id)
            .cloned()
            .ok_or_else(|| Error::FileNotFound(id.to_owned()))
    }

    async fn exists(&self, id: &str) -> Result<bool> {
        Ok(self.store.read().await.contains_key(id))
    }

    async fn delete(&self, id: &str) -> Result<()> {
        self.store.write().await.remove(id);
        Ok(())
    }

    async fn url(&self, id: &str, _: &UrlOptions) -> Result<String> {
        Ok(id.to_owned())
    }

    async fn delete_prefixed(&self, prefix: &str) -> Result<()> {
        let prefix = format!("{}/", prefix.trim_end_matches('/'));
        self.store
            .write()
            .await
            .retain(|k, _| !k.starts_with(&prefix));
        Ok(())
    }

    async fn clear(&self) -> Result<()> {
        self.store.write().await.clear();
        Ok(())
    }
}

use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use bytes::Bytes;

use super::{Storage, UploadOptions, UrlOptions};
use crate::{Error, Result};

/// Stores files on the local disk below a directory.
///
/// With a `prefix` the files live in `<directory>/<prefix>` and [`Storage::url`]
/// returns `/<prefix>/<id>`, so pointing `directory` at a statically served
/// folder (e.g. `public`) makes the files directly reachable.
#[derive(Debug, Clone)]
pub struct FileSystem {
    directory: PathBuf,
    prefix: Option<String>,
    clean: bool,
}

impl FileSystem {
    /// Create the storage, creating the directory if needed.
    ///
    /// # Errors
    /// When the directory cannot be created.
    pub fn new(directory: impl AsRef<Path>) -> Result<Self> {
        Self::build(directory.as_ref(), None)
    }

    /// Like [`FileSystem::new`] with a URL prefix (see type docs).
    ///
    /// # Errors
    /// When the directory cannot be created.
    pub fn with_prefix(directory: impl AsRef<Path>, prefix: &str) -> Result<Self> {
        let prefix = prefix.trim_matches('/').to_owned();
        Self::build(directory.as_ref(), Some(prefix).filter(|p| !p.is_empty()))
    }

    fn build(directory: &Path, prefix: Option<String>) -> Result<Self> {
        let directory = match &prefix {
            Some(p) => directory.join(p),
            None => directory.to_path_buf(),
        };
        std::fs::create_dir_all(&directory)?;
        let directory = std::path::absolute(&directory)?;
        Ok(Self {
            directory,
            prefix,
            clean: true,
        })
    }

    /// Whether empty parent directories are removed after a delete
    /// (default `true`).
    #[must_use]
    pub fn clean(mut self, clean: bool) -> Self {
        self.clean = clean;
        self
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Absolute path of `id`, refusing locations that escape the directory.
    ///
    /// # Errors
    /// When the location resolves outside of the storage directory.
    pub fn path(&self, id: &str) -> Result<PathBuf> {
        let relative = Path::new(id);
        let escapes = relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)) && !matches!(c, Component::CurDir));
        if id.is_empty() || escapes {
            return Err(Error::Invalid(format!(
                "path {id:?} doesn't resolve to a location inside the storage directory"
            )));
        }
        Ok(self.directory.join(relative))
    }

    async fn clean_parents(&self, path: &Path) {
        let mut dir = path.parent();
        while let Some(d) = dir {
            if d == self.directory || !d.starts_with(&self.directory) {
                break;
            }
            if tokio::fs::remove_dir(d).await.is_err() {
                break; // not empty (or already gone)
            }
            dir = d.parent();
        }
    }
}

#[async_trait]
impl Storage for FileSystem {
    async fn upload(&self, data: Bytes, id: &str, _: &UploadOptions) -> Result<()> {
        let path = self.path(id)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&path, &data).await?;
        Ok(())
    }

    async fn open(&self, id: &str) -> Result<Bytes> {
        match tokio::fs::read(self.path(id)?).await {
            Ok(data) => Ok(data.into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(Error::FileNotFound(id.to_owned()))
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn exists(&self, id: &str) -> Result<bool> {
        Ok(tokio::fs::metadata(self.path(id)?)
            .await
            .is_ok_and(|m| m.is_file()))
    }

    async fn delete(&self, id: &str) -> Result<()> {
        let path = self.path(id)?;
        if tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_dir()) {
            return Err(Error::Invalid(format!(
                "cannot delete {id:?}, it's a directory"
            )));
        }
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {
                if self.clean {
                    self.clean_parents(&path).await;
                }
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    async fn url(&self, id: &str, options: &UrlOptions) -> Result<String> {
        let path = match &self.prefix {
            Some(prefix) => format!("/{prefix}/{id}"),
            None => self.path(id)?.to_string_lossy().into_owned(),
        };
        Ok(match &options.host {
            Some(host) => format!("{}{path}", host.trim_end_matches('/')),
            None => path,
        })
    }

    async fn delete_prefixed(&self, prefix: &str) -> Result<()> {
        let path = self.path(prefix.trim_end_matches('/'))?;
        match tokio::fs::remove_dir_all(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    async fn clear(&self) -> Result<()> {
        let mut entries = tokio::fs::read_dir(&self.directory).await?;
        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if entry.file_type().await?.is_dir() {
                tokio::fs::remove_dir_all(path).await?;
            } else {
                tokio::fs::remove_file(path).await?;
            }
        }
        Ok(())
    }
}

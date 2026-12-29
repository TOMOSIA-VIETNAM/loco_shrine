use std::collections::BTreeMap;

use loco_rs::Result;
use loco_shrine::{
    plugins::{download_endpoint, UrlSigner},
    Shrine, UploadedFile,
};
use serde::Serialize;

use crate::models::todos;

/// Where `download_endpoint` is mounted.
pub const ATTACHMENTS_PREFIX: &str = "/attachments";

#[derive(Debug, Serialize)]
pub struct FileResponse {
    pub url: String,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
    pub size: Option<u64>,
    pub width: Option<u64>,
    pub height: Option<u64>,
}

/// Link to a file: signed and expiring when a signer is configured.
#[must_use]
pub fn file_url(file: &UploadedFile, signer: Option<&UrlSigner>) -> String {
    match signer {
        Some(signer) => download_endpoint::signed_url(ATTACHMENTS_PREFIX, file, signer, None),
        None => download_endpoint::url(ATTACHMENTS_PREFIX, file),
    }
}

impl FileResponse {
    fn new(file: &UploadedFile, signer: Option<&UrlSigner>) -> Self {
        Self {
            url: file_url(file, signer),
            filename: file.original_filename().map(str::to_owned),
            mime_type: file.mime_type().map(str::to_owned),
            size: file.size(),
            width: file.width(),
            height: file.height(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ImageResponse {
    #[serde(flatten)]
    pub file: FileResponse,
    pub thumbnails: BTreeMap<String, FileResponse>,
}

#[derive(Debug, Serialize)]
pub struct TodoResponse {
    pub id: i64,
    pub title: String,
    pub completed: bool,
    pub image: Option<ImageResponse>,
    /// Image to display: the thumbnail when ready, else the original, else a placeholder.
    pub image_url: String,
}

impl TodoResponse {
    pub async fn build(
        todo: &todos::Model,
        shrine: &Shrine,
        signer: Option<&UrlSigner>,
    ) -> Result<Self> {
        let attacher = todo.image_attacher(shrine)?;
        let image = attacher.file().map(|file| ImageResponse {
            file: FileResponse::new(file, signer),
            thumbnails: attacher
                .derivatives()
                .iter()
                .map(|(name, d)| (name.clone(), FileResponse::new(d, signer)))
                .collect(),
        });
        let image_url = match attacher.derivative("small").or(attacher.file()) {
            Some(file) => file_url(file, signer),
            None => attacher.url().await?.unwrap_or_default(),
        };
        Ok(Self {
            id: todo.id,
            title: todo.title.clone(),
            completed: todo.completed.unwrap_or(false),
            image,
            image_url,
        })
    }

    pub async fn build_all(
        todos: &[todos::Model],
        shrine: &Shrine,
        signer: Option<&UrlSigner>,
    ) -> Result<Vec<Self>> {
        let mut out = Vec::with_capacity(todos.len());
        for todo in todos {
            out.push(Self::build(todo, shrine, signer).await?);
        }
        Ok(out)
    }
}

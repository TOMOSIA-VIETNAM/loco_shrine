//! Attach a file from a URL (`remote_url` plugin). Needs feature `remote_url`.

use crate::{Error, Result, Upload};

/// Download `url`, refusing responses bigger than `max_size` bytes.
///
/// Only `http`/`https` are accepted. Note: this follows redirects and makes
/// server side requests to user supplied URLs, so restrict hosts before
/// exposing it (SSRF).
///
/// # Errors
/// On invalid URLs, HTTP errors or oversized bodies.
pub async fn download(url: &str, max_size: u64) -> Result<Upload> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| Error::InvalidData("remote URL is invalid".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::InvalidData(
            "remote URL must be http or https".into(),
        ));
    }
    let mut response = reqwest::get(parsed.clone())
        .await
        .map_err(|e| Error::Storage(format!("download failed: {e}")))?;
    if !response.status().is_success() {
        return Err(Error::Storage(format!(
            "download failed with status {}",
            response.status()
        )));
    }
    if response.content_length().is_some_and(|len| len > max_size) {
        return Err(Error::InvalidData("remote file is too large".into()));
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| Error::Storage(format!("download failed: {e}")))?
    {
        if (data.len() + chunk.len()) as u64 > max_size {
            return Err(Error::InvalidData("remote file is too large".into()));
        }
        data.extend_from_slice(&chunk);
    }
    let filename = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut upload = Upload::new(data);
    upload.filename = filename;
    upload.content_type = content_type;
    Ok(upload)
}

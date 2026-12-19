//! Serving files through the app (`download_endpoint` plugin), handy for
//! storages without public URLs (memory, private disk).
//!
//! Mount [`handler`] at `/<prefix>/{storage}/{*id}` and build links with
//! [`url`].

use std::{collections::HashMap, time::Duration};

use axum::{
    body::Body,
    extract::{Path, Query},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, MethodRouter},
};

use super::UrlSigner;
use crate::{Error, Shrine, UploadedFile};

/// Link to the endpoint for `file`, `prefix` being where it is mounted
/// (e.g. `"/attachments"`).
#[must_use]
pub fn url(prefix: &str, file: &UploadedFile) -> String {
    format!(
        "{}/{}/{}",
        prefix.trim_end_matches('/'),
        file.storage_key(),
        file.id()
    )
}

/// Like [`url`] with an HMAC signature (and expiry) appended, to be served by
/// [`handler_signed`]. `expires_in: None` uses the signer's default.
#[must_use]
pub fn signed_url(
    prefix: &str,
    file: &UploadedFile,
    signer: &UrlSigner,
    expires_in: Option<Duration>,
) -> String {
    let resource = format!("{}/{}", file.storage_key(), file.id());
    format!(
        "{}?{}",
        url(prefix, file),
        signer.sign(&resource, expires_in)
    )
}

/// Like [`handler`], but only serves requests carrying a valid, unexpired
/// signature made by [`signed_url`]; anything else gets `403`.
pub fn handler_signed<S>(
    shrine: Shrine,
    allowed_storages: Vec<String>,
    signer: UrlSigner,
) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    get(
        move |Path((storage, id)): Path<(String, String)>,
              Query(params): Query<HashMap<String, String>>| {
            let shrine = shrine.clone();
            let allowed = allowed_storages.clone();
            let signer = signer.clone();
            async move {
                if let Err(e) = signer.verify(&format!("{storage}/{id}"), &params) {
                    return (StatusCode::FORBIDDEN, e.to_string()).into_response();
                }
                serve(&shrine, &allowed, &storage, &id).await
            }
        },
    )
}

/// A `GET` handler expecting the path params `storage` and `id`
/// (`/{storage}/{*id}`). Only `allowed_storages` are served.
pub fn handler<S>(shrine: Shrine, allowed_storages: Vec<String>) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    get(move |Path((storage, id)): Path<(String, String)>| {
        let shrine = shrine.clone();
        let allowed = allowed_storages.clone();
        async move { serve(&shrine, &allowed, &storage, &id).await }
    })
}

async fn serve(shrine: &Shrine, allowed: &[String], storage: &str, id: &str) -> Response {
    if !allowed.iter().any(|a| a == storage) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(backend) = shrine.storage(storage) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let data = match backend.open(id).await {
        Ok(data) => data,
        Err(Error::FileNotFound(_)) => return StatusCode::NOT_FOUND.into_response(),
        Err(Error::Invalid(_)) => return StatusCode::BAD_REQUEST.into_response(),
        Err(e) => {
            tracing::error!(target: "shrine", error = %e, "download failed");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let mime = mime_guess::from_path(id).first_or_octet_stream();
    let mut response = Response::new(Body::from(data));
    let headers = response.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime.essence_str()) {
        headers.insert(header::CONTENT_TYPE, v);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

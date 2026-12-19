//! Direct-to-storage uploads (`presign_endpoint` plugin): the browser
//! uploads straight to S3 with the returned request, then submits the file
//! JSON (`{"id", "storage", "metadata"}`) with the form.

use std::collections::HashMap;

use axum::{
    extract::Query,
    http::{request::Parts, StatusCode},
    routing::{get, MethodRouter},
    Json,
};
use serde_json::{json, Value};

use super::{upload_endpoint::HttpError, Authorizer, RequestHead};
use crate::{
    plugins::LocationRequest, shrine::file_extension, storage::PresignOptions, Context, Metadata,
    Shrine,
};

/// A `GET` handler accepting `?filename=...&type=...`, returning
/// `{"method", "url", "headers", "fields", "id", "storage"}`.
pub fn handler<S>(shrine: Shrine, storage_key: Option<String>) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    handler_with(shrine, storage_key, None)
}

/// Like [`handler`], running `authorizer` first; the context it returns is
/// used to generate the location (e.g. `per_user`).
pub fn handler_with<S>(
    shrine: Shrine,
    storage_key: Option<String>,
    authorizer: Option<Authorizer>,
) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    get(
        move |parts: Parts, Query(params): Query<HashMap<String, String>>| {
            let shrine = shrine.clone();
            let storage_key = storage_key.clone();
            let authorizer = authorizer.clone();
            async move {
                let context = match &authorizer {
                    Some(a) => a.authorize(RequestHead::from_parts(&parts)).await?,
                    None => Context::default(),
                };
                presign_with(&shrine, storage_key.as_deref(), &params, context)
                    .await
                    .map(Json)
            }
        },
    )
}

/// Build the presign response for `params` (`filename`, `type`).
///
/// # Errors
/// When the storage can't presign.
pub async fn presign(
    shrine: &Shrine,
    storage_key: Option<&str>,
    params: &HashMap<String, String>,
) -> Result<Value, HttpError> {
    presign_with(shrine, storage_key, params, Context::default()).await
}

/// Like [`presign`], generating the location with `context`.
///
/// # Errors
/// When the storage can't presign.
pub async fn presign_with(
    shrine: &Shrine,
    storage_key: Option<&str>,
    params: &HashMap<String, String>,
    context: Context,
) -> Result<Value, HttpError> {
    let storage_key = storage_key.unwrap_or_else(|| shrine.cache_key());
    let filename = params.get("filename").map(String::as_str);
    let extension = filename.and_then(file_extension);
    let mut metadata = Metadata::new();
    if let Some(ct) = params.get("type") {
        metadata.insert("mime_type".into(), ct.clone().into());
    }
    let id = shrine.inner.location.generate(&LocationRequest {
        metadata: &metadata,
        extension: extension.as_deref(),
        context: &context,
    });
    let options = PresignOptions {
        expires_in: None,
        content_type: params.get("type").cloned(),
    };
    let presign = shrine
        .storage(storage_key)?
        .presign(&id, &options)
        .await
        .map_err(|e| match e {
            crate::Error::Unsupported(m) => HttpError::new(StatusCode::NOT_IMPLEMENTED, m),
            e => e.into(),
        })?;
    let mut body = serde_json::to_value(presign).map_err(crate::Error::from)?;
    body["id"] = json!(id);
    body["storage"] = json!(storage_key);
    Ok(body)
}

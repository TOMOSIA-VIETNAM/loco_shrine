//! Direct uploads over HTTP (`upload_endpoint` plugin).
//!
//! Mount it on a loco route; the client gets the file JSON and sends it back
//! (e.g. in a hidden field) so the record can pick the cached file up.
//!
//! ```ignore
//! Routes::new().add("/upload", upload_endpoint::handler(shrine, UploadEndpoint::default()))
//! ```

use axum::{
    extract::{Multipart, Request},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{post, MethodRouter},
    Json,
};
use serde_json::json;

use crate::{Action, Context, Error, Shrine, Upload, UploadOpts};

/// Endpoint settings.
#[derive(Debug, Clone)]
pub struct UploadEndpoint {
    /// Storage key to upload to; defaults to the cache.
    pub storage: Option<String>,
    /// Name of the multipart field (default `"file"`).
    pub field: String,
    /// Reject bigger files with `413`.
    pub max_size: Option<u64>,
    /// Lowercase extensions (no dot) accepted, `None` = anything.
    pub allowed_extensions: Option<Vec<String>>,
}

impl Default for UploadEndpoint {
    fn default() -> Self {
        Self {
            storage: None,
            field: "file".into(),
            max_size: None,
            allowed_extensions: None,
        }
    }
}

impl UploadEndpoint {
    /// Handle a multipart request.
    ///
    /// # Errors
    /// [`HttpError`] with the right status code.
    pub async fn handle(
        &self,
        shrine: &Shrine,
        mut multipart: Multipart,
    ) -> Result<serde_json::Value, HttpError> {
        let mut found = None;
        while let Some(field) = multipart
            .next_field()
            .await
            .map_err(|e| HttpError::new(StatusCode::BAD_REQUEST, e.body_text()))?
        {
            if field.name() == Some(self.field.as_str()) {
                let filename = field.file_name().map(str::to_owned);
                let content_type = field.content_type().map(str::to_owned);
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| HttpError::new(e.status(), e.body_text()))?;
                found = Some(Upload {
                    data,
                    filename,
                    content_type,
                });
                break;
            }
        }
        let upload = found.ok_or_else(|| {
            HttpError::new(
                StatusCode::BAD_REQUEST,
                format!("expected multipart field {:?}", self.field),
            )
        })?;
        if self.max_size.is_some_and(|max| upload.size() > max) {
            return Err(HttpError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "upload is too large",
            ));
        }
        if let Some(allowed) = &self.allowed_extensions {
            let ext = upload
                .filename
                .as_deref()
                .and_then(crate::shrine::file_extension);
            if !ext.is_some_and(|e| allowed.contains(&e)) {
                return Err(HttpError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("extension must be one of: {}", allowed.join(", ")),
                ));
            }
        }
        let storage = self
            .storage
            .as_deref()
            .unwrap_or_else(|| shrine.cache_key());
        let opts = UploadOpts {
            context: Context {
                action: Some(Action::Cache),
                ..Context::default()
            },
            ..UploadOpts::default()
        };
        let file = shrine.upload(upload, storage, opts).await?;
        Ok(file.data())
    }
}

/// Error mapped to a JSON `{"error": "..."}` response.
#[derive(Debug)]
pub struct HttpError {
    pub status: StatusCode,
    pub message: String,
}

impl HttpError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl From<Error> for HttpError {
    fn from(e: Error) -> Self {
        let status = match e {
            Error::FileNotFound(_) => StatusCode::NOT_FOUND,
            Error::InvalidData(_) | Error::Validation(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.to_string())
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

/// A `POST` handler for loco's `Routes::add` / an axum `Router`.
pub fn handler<S>(shrine: Shrine, endpoint: UploadEndpoint) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    use axum::extract::FromRequest;
    post(move |request: Request| {
        let shrine = shrine.clone();
        let endpoint = endpoint.clone();
        async move {
            let multipart = Multipart::from_request(request, &())
                .await
                .map_err(|e| HttpError::new(StatusCode::BAD_REQUEST, e.body_text()))?;
            let data = endpoint.handle(&shrine, multipart).await?;
            Ok::<_, HttpError>(Json(data))
        }
    })
}

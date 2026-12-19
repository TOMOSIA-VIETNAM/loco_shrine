//! Direct uploads over HTTP (`upload_endpoint` plugin).
//!
//! Mount it on a loco route; the client gets the file JSON and sends it back
//! (e.g. in a hidden field) so the record can pick the cached file up.
//!
//! ```ignore
//! Routes::new().add("/upload", upload_endpoint::handler(shrine, UploadEndpoint::default()))
//! ```
//!
//! # Authentication
//!
//! Like Shrine, the endpoints do no authentication themselves: they are plain
//! axum handlers, so protect them with the framework. In Loco, wrap the route
//! in a middleware that uses an auth extractor:
//!
//! ```ignore
//! async fn require_jwt(_auth: auth::JWT, req: Request, next: Next) -> Response {
//!     next.run(req).await // reached only with a valid token
//! }
//! Routes::new()
//!     .add("/upload", upload_endpoint::handler(shrine, UploadEndpoint::default()))
//!     .layer(axum::middleware::from_fn_with_state(ctx.clone(), require_jwt))
//! ```
//!
//! Or give the endpoint an [`Authorizer`] (async hook that can reject the
//! request and returns the upload `Context`, e.g. the current user for
//! `per_user` locations), the equivalent of Shrine's `upload_context`:
//!
//! ```ignore
//! UploadEndpoint::default().authorize(Authorizer::new(|head| async move { ... }))
//! ```
//!
//! For finer control (per-user limits, roles) write your own handler and call
//! [`UploadEndpoint::handle_with`] after the checks. The same applies to
//! `presign_endpoint` and `download_endpoint`; for expiring download links see
//! `download_endpoint::handler_signed`.

use axum::{
    extract::{Multipart, Request},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{post, MethodRouter},
    Json,
};
use serde_json::json;

use super::{Authorizer, RequestHead};
use crate::{Action, Context, Error, Shrine, Upload, UploadOpts};

/// Endpoint settings.
#[derive(Debug, Clone)]
pub struct UploadEndpoint {
    /// Optional hook run first; see [`Authorizer`].
    pub authorizer: Option<Authorizer>,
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
            authorizer: None,
            storage: None,
            field: "file".into(),
            max_size: None,
            allowed_extensions: None,
        }
    }
}

impl UploadEndpoint {
    /// Run `authorizer` before every upload (see [`Authorizer`]).
    #[must_use]
    pub fn authorize(mut self, authorizer: Authorizer) -> Self {
        self.authorizer = Some(authorizer);
        self
    }

    /// Handle a multipart request.
    ///
    /// # Errors
    /// [`HttpError`] with the right status code.
    pub async fn handle(
        &self,
        shrine: &Shrine,
        multipart: Multipart,
    ) -> Result<serde_json::Value, HttpError> {
        self.handle_with(shrine, multipart, Context::default())
            .await
    }

    /// Like [`handle`](Self::handle), uploading with `context` (what an
    /// [`Authorizer`] returned, for custom handlers).
    ///
    /// # Errors
    /// [`HttpError`] with the right status code.
    pub async fn handle_with(
        &self,
        shrine: &Shrine,
        mut multipart: Multipart,
        context: Context,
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
                ..context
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
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    /// `401`
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }

    /// `403`
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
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
            let (parts, body) = request.into_parts();
            let context = match &endpoint.authorizer {
                Some(authorizer) => {
                    authorizer
                        .authorize(RequestHead::from_parts(&parts))
                        .await?
                }
                None => Context::default(),
            };
            let request = Request::from_parts(parts, body);
            let multipart = Multipart::from_request(request, &())
                .await
                .map_err(|e| HttpError::new(StatusCode::BAD_REQUEST, e.body_text()))?;
            let data = endpoint.handle_with(&shrine, multipart, context).await?;
            Ok::<_, HttpError>(Json(data))
        }
    })
}

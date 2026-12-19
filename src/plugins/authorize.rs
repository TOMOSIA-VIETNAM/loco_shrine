//! Endpoint authorization hook.
//!
//! Shrine leaves endpoint authentication to the host framework and only lets
//! you shape the upload through `upload_context`. [`Authorizer`] is both in
//! one: an async closure that sees the request head, may reject it (`401`,
//! `403`...) and returns the [`Context`] the upload runs with (e.g. the
//! current user, so locations can be scoped per user).
//!
//! ```ignore
//! let authorizer = Authorizer::new(|head| async move {
//!     let user = my_auth(&head.headers).await.ok_or_else(|| HttpError::unauthorized("login"))?;
//!     Ok(Context::new().user(user.pid))
//! });
//! ```

use std::{future::Future, pin::Pin, sync::Arc};

use axum::http::{request::Parts, HeaderMap, Method, Uri};

use super::upload_endpoint::HttpError;
use crate::Context;

/// The parts of a request an [`Authorizer`] can look at.
#[derive(Debug, Clone)]
pub struct RequestHead {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
}

impl RequestHead {
    #[must_use]
    pub fn from_parts(parts: &Parts) -> Self {
        Self {
            method: parts.method.clone(),
            uri: parts.uri.clone(),
            headers: parts.headers.clone(),
        }
    }
}

type AuthFuture = Pin<Box<dyn Future<Output = Result<Context, HttpError>> + Send>>;

/// Async hook run before an upload / presign request is handled.
#[derive(Clone)]
pub struct Authorizer(Arc<dyn Fn(RequestHead) -> AuthFuture + Send + Sync>);

impl std::fmt::Debug for Authorizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Authorizer(..)")
    }
}

impl Authorizer {
    pub fn new<F, Fut>(hook: F) -> Self
    where
        F: Fn(RequestHead) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Context, HttpError>> + Send + 'static,
    {
        Self(Arc::new(move |head| Box::pin(hook(head))))
    }

    /// Run the hook.
    ///
    /// # Errors
    /// Whatever the hook rejects with.
    pub async fn authorize(&self, head: RequestHead) -> Result<Context, HttpError> {
        (self.0)(head).await
    }
}

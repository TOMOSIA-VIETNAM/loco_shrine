//! One-stop mounting of the endpoints on a Loco [`Routes`], the counterpart
//! of mounting Shrine's Rack apps in `routes.rb`.
//!
//! ```ignore
//! // controllers/files.rs
//! pub fn routes(shrine: Shrine, signer: Option<UrlSigner>) -> Routes {
//!     ShrineRoutes::new(shrine)
//!         .prefix("/files")
//!         .upload(UploadEndpoint { max_size: Some(5 << 20), ..Default::default() })
//!         .presign()
//!         .download(["cache", "store"])
//!         .signer_opt(signer)
//!         .authorize(Authorizer::new(|head| async move { /* check JWT */ Ok(Context::new()) }))
//!         .routes()
//! }
//! ```
//!
//! Mounted paths (under the prefix): `POST /upload`, `GET /presign`,
//! `GET /{storage}/{*id}` (so [`download_endpoint::url`] works with the same
//! prefix). The authorizer guards upload and presign; downloads are public
//! unless a signer is set. To guard everything with a framework middleware
//! instead, call `.layer(...)` on the returned `Routes`.

use loco_rs::controller::Routes;

use super::{
    download_endpoint, presign_endpoint, upload_endpoint, upload_endpoint::UploadEndpoint,
    Authorizer, UrlSigner,
};
use crate::Shrine;

/// Builder for the endpoint [`Routes`].
#[derive(Debug)]
pub struct ShrineRoutes {
    shrine: Shrine,
    prefix: String,
    upload: Option<UploadEndpoint>,
    presign: Option<Option<String>>,
    download: Option<Vec<String>>,
    signer: Option<UrlSigner>,
    authorizer: Option<Authorizer>,
}

impl ShrineRoutes {
    #[must_use]
    pub fn new(shrine: Shrine) -> Self {
        Self {
            shrine,
            prefix: "/shrine".into(),
            upload: None,
            presign: None,
            download: None,
            signer: None,
            authorizer: None,
        }
    }

    /// Path prefix (default `/shrine`).
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Mount `POST /upload`.
    #[must_use]
    pub fn upload(mut self, endpoint: UploadEndpoint) -> Self {
        self.upload = Some(endpoint);
        self
    }

    /// Mount `GET /presign` for the cache storage.
    #[must_use]
    pub fn presign(mut self) -> Self {
        self.presign = Some(None);
        self
    }

    /// Mount `GET /presign` for another storage.
    #[must_use]
    pub fn presign_to(mut self, storage: impl Into<String>) -> Self {
        self.presign = Some(Some(storage.into()));
        self
    }

    /// Mount `GET /{storage}/{*id}` serving these storages.
    #[must_use]
    pub fn download<I, T>(mut self, storages: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        self.download = Some(storages.into_iter().map(Into::into).collect());
        self
    }

    /// Only serve downloads with a valid signed URL.
    #[must_use]
    pub fn signer(mut self, signer: UrlSigner) -> Self {
        self.signer = Some(signer);
        self
    }

    /// [`signer`](Self::signer) when `Some`.
    #[must_use]
    pub fn signer_opt(mut self, signer: Option<UrlSigner>) -> Self {
        self.signer = signer;
        self
    }

    /// Guard upload and presign with `authorizer`.
    #[must_use]
    pub fn authorize(mut self, authorizer: Authorizer) -> Self {
        self.authorizer = Some(authorizer);
        self
    }

    /// Build the routes.
    #[must_use]
    pub fn routes(self) -> Routes {
        let mut routes = Routes::new().prefix(&self.prefix);
        if let Some(mut endpoint) = self.upload {
            if self.authorizer.is_some() {
                endpoint.authorizer = self.authorizer.clone();
            }
            routes = routes.add(
                "/upload",
                upload_endpoint::handler(self.shrine.clone(), endpoint),
            );
        }
        if let Some(storage) = self.presign {
            routes = routes.add(
                "/presign",
                presign_endpoint::handler_with(self.shrine.clone(), storage, self.authorizer),
            );
        }
        if let Some(storages) = self.download {
            let handler = match self.signer {
                Some(signer) => download_endpoint::handler_signed(self.shrine, storages, signer),
                None => download_endpoint::handler(self.shrine, storages),
            };
            routes = routes.add("/{storage}/{*id}", handler);
        }
        routes
    }
}

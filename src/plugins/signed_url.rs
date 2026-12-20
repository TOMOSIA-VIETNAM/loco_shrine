use std::{
    collections::HashMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Why a signed URL was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignedUrlError {
    #[error("missing signature")]
    Missing,
    #[error("invalid signature")]
    Invalid,
    #[error("request has expired")]
    Expired,
}

/// Signs and verifies URLs with an HMAC-SHA256 secret, optionally with an
/// expiry, like Shrine's `derivation_endpoint` (`secret_key`, `expires_in`).
///
/// The signature covers the *resource* (`"<storage>/<id>"`) and `expires_at`,
/// not the host or the mount point, so it keeps working behind proxies.
///
/// ```
/// use loco_shrine::plugins::UrlSigner;
/// let signer = UrlSigner::new("a-long-random-secret");
/// let query = signer.sign("store/a.png", Some(std::time::Duration::from_secs(60)));
/// // => "expires_at=1766116800&signature=..."
/// let params = query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
/// assert!(signer.verify("store/a.png", &params).is_ok());
/// assert!(signer.verify("store/b.png", &params).is_err());
/// ```
#[derive(Clone)]
pub struct UrlSigner {
    secret: Vec<u8>,
    default_expires_in: Option<Duration>,
}

impl std::fmt::Debug for UrlSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UrlSigner").finish_non_exhaustive()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl UrlSigner {
    #[must_use]
    pub fn new(secret: impl AsRef<[u8]>) -> Self {
        Self {
            secret: secret.as_ref().to_vec(),
            default_expires_in: None,
        }
    }

    /// Expiry applied when [`UrlSigner::sign`] gets `None`.
    #[must_use]
    pub fn expires_in(mut self, duration: Duration) -> Self {
        self.default_expires_in = Some(duration);
        self
    }

    fn mac(&self, resource: &str, expires_at: Option<u64>) -> HmacSha256 {
        let mut mac = HmacSha256::new_from_slice(&self.secret).expect("HMAC takes any key length");
        mac.update(resource.as_bytes());
        mac.update(b"\n");
        if let Some(at) = expires_at {
            mac.update(at.to_string().as_bytes());
        }
        mac
    }

    /// The query string (without `?`) authorizing `resource`.
    #[must_use]
    pub fn sign(&self, resource: &str, expires_in: Option<Duration>) -> String {
        let expires_at = expires_in
            .or(self.default_expires_in)
            .map(|d| now() + d.as_secs());
        let signature = hex::encode(self.mac(resource, expires_at).finalize().into_bytes());
        match expires_at {
            Some(at) => format!("expires_at={at}&signature={signature}"),
            None => format!("signature={signature}"),
        }
    }

    /// Check the `signature` / `expires_at` query params for `resource`.
    ///
    /// # Errors
    /// [`SignedUrlError`] when missing, forged or expired.
    pub fn verify(
        &self,
        resource: &str,
        params: &HashMap<String, String>,
    ) -> Result<(), SignedUrlError> {
        let signature = params.get("signature").ok_or(SignedUrlError::Missing)?;
        let expires_at = match params.get("expires_at") {
            Some(v) => Some(v.parse::<u64>().map_err(|_| SignedUrlError::Invalid)?),
            None => None,
        };
        let expected = hex::decode(signature).map_err(|_| SignedUrlError::Invalid)?;
        // constant time comparison
        self.mac(resource, expires_at)
            .verify_slice(&expected)
            .map_err(|_| SignedUrlError::Invalid)?;
        if expires_at.is_some_and(|at| at <= now()) {
            return Err(SignedUrlError::Expired);
        }
        Ok(())
    }
}

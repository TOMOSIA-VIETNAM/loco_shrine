use super::{metadata::take, LocationGenerator, LocationRequest, Plugin};
use crate::{shrine::new_uid, ShrineBuilder};

/// Random 32 hex chars plus the original extension: `"9f2c...e1.jpg"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultLocation {
    infer_extension: bool,
    per_user: bool,
}

impl DefaultLocation {
    /// When the file has no extension, derive one from the MIME type
    /// (`infer_extension` plugin).
    #[must_use]
    pub fn infer_extension(mut self, enabled: bool) -> Self {
        self.infer_extension = enabled;
        self
    }

    /// Prefix locations with `users/<id>/` when the context carries a user
    /// (see `Context::user` and the endpoint `authorize` hook).
    #[must_use]
    pub fn per_user(mut self, enabled: bool) -> Self {
        self.per_user = enabled;
        self
    }

    fn user_prefix(&self, request: &LocationRequest<'_>) -> Option<String> {
        let user = request.context.user.as_deref().filter(|_| self.per_user)?;
        // user ids come from the host app, but keep them a single safe segment
        let safe: String = user
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Some(format!("users/{safe}"))
    }

    fn basename(&self, request: &LocationRequest<'_>) -> String {
        let mut name = new_uid();
        if let Some(derivative) = &request.context.derivative {
            name = format!("{name}-{derivative}");
        }
        let extension = request.extension.map(str::to_owned).or_else(|| {
            if !self.infer_extension {
                return None;
            }
            let mime = request.metadata.get("mime_type")?.as_str()?;
            let mime: mime_guess::mime::Mime = mime.parse().ok()?;
            mime_guess::get_mime_extensions(&mime)?
                .iter()
                .find(|e| {
                    matches!(
                        **e,
                        "jpg" | "png" | "gif" | "webp" | "pdf" | "txt" | "csv" | "json" | "mp4"
                    )
                })
                .or_else(|| mime_guess::get_mime_extensions(&mime)?.first())
                .map(|e| (*e).to_owned())
        });
        match extension {
            Some(ext) => format!("{name}.{ext}"),
            None => name,
        }
    }
}

impl LocationGenerator for DefaultLocation {
    fn generate(&self, request: &LocationRequest<'_>) -> String {
        match self.user_prefix(request) {
            Some(prefix) => format!("{prefix}/{}", self.basename(request)),
            None => self.basename(request),
        }
    }
}

impl Plugin for DefaultLocation {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.location(self));
    }
}

/// Organizes files by record: `<class>/<id>/<name>/<uid>.<ext>`
/// (`pretty_location` plugin). Falls back to the plain location when the
/// context has no record.
#[derive(Debug, Clone, Copy, Default)]
pub struct PrettyLocation {
    base: DefaultLocation,
}

impl PrettyLocation {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn infer_extension(mut self, enabled: bool) -> Self {
        self.base = self.base.infer_extension(enabled);
        self
    }

    /// See [`DefaultLocation::per_user`].
    #[must_use]
    pub fn per_user(mut self, enabled: bool) -> Self {
        self.base = self.base.per_user(enabled);
        self
    }
}

impl LocationGenerator for PrettyLocation {
    fn generate(&self, request: &LocationRequest<'_>) -> String {
        let mut parts: Vec<String> = Vec::new();
        parts.extend(self.base.user_prefix(request));
        if let Some(record) = &request.context.record {
            parts.push(record.class.to_lowercase().replace("::", "/"));
            if let Some(id) = &record.id {
                parts.push(id.clone());
            }
        }
        if let Some(name) = &request.context.name {
            parts.push(name.clone());
        }
        parts.push(self.base.basename(request));
        parts.join("/")
    }
}

impl Plugin for PrettyLocation {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.location(self));
    }
}

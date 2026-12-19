use super::{metadata::take, LocationGenerator, LocationRequest, Plugin};
use crate::{shrine::new_uid, ShrineBuilder};

/// Random 32 hex chars plus the original extension: `"9f2c...e1.jpg"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultLocation {
    infer_extension: bool,
}

impl DefaultLocation {
    /// When the file has no extension, derive one from the MIME type
    /// (`infer_extension` plugin).
    #[must_use]
    pub fn infer_extension(mut self, enabled: bool) -> Self {
        self.infer_extension = enabled;
        self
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
        self.basename(request)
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
}

impl LocationGenerator for PrettyLocation {
    fn generate(&self, request: &LocationRequest<'_>) -> String {
        let mut parts: Vec<String> = Vec::new();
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

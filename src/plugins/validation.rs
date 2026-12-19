use super::{metadata::take, Plugin, Validator};
use crate::{ShrineBuilder, UploadedFile};

/// Declarative validations (`validation_helpers` plugin).
///
/// ```ignore
/// Validation::new()
///     .max_size(5 * 1024 * 1024)
///     .allowed_mime_types(["image/jpeg", "image/png"])
///     .allowed_extensions(["jpg", "jpeg", "png"])
/// ```
#[derive(Debug, Clone, Default)]
pub struct Validation {
    max_size: Option<u64>,
    min_size: Option<u64>,
    allowed_mime_types: Option<Vec<String>>,
    rejected_mime_types: Vec<String>,
    allowed_extensions: Option<Vec<String>>,
    rejected_extensions: Vec<String>,
    max_width: Option<u64>,
    min_width: Option<u64>,
    max_height: Option<u64>,
    min_height: Option<u64>,
}

fn list<I, S>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    items.into_iter().map(Into::into).collect()
}

fn human_size(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

impl Validation {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    #[must_use]
    pub fn min_size(mut self, bytes: u64) -> Self {
        self.min_size = Some(bytes);
        self
    }

    #[must_use]
    pub fn allowed_mime_types<I, S>(mut self, types: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_mime_types = Some(list(types));
        self
    }

    #[must_use]
    pub fn rejected_mime_types<I, S>(mut self, types: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.rejected_mime_types = list(types);
        self
    }

    /// Extensions without a dot, compared case-insensitively.
    #[must_use]
    pub fn allowed_extensions<I, S>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_extensions = Some(
            list(extensions)
                .into_iter()
                .map(|e| e.to_lowercase())
                .collect(),
        );
        self
    }

    #[must_use]
    pub fn rejected_extensions<I, S>(mut self, extensions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.rejected_extensions = list(extensions)
            .into_iter()
            .map(|e| e.to_lowercase())
            .collect();
        self
    }

    /// Needs the `StoreDimensions` plugin.
    #[must_use]
    pub fn max_dimensions(mut self, width: u64, height: u64) -> Self {
        self.max_width = Some(width);
        self.max_height = Some(height);
        self
    }

    /// Needs the `StoreDimensions` plugin.
    #[must_use]
    pub fn min_dimensions(mut self, width: u64, height: u64) -> Self {
        self.min_width = Some(width);
        self.min_height = Some(height);
        self
    }
}

impl Validator for Validation {
    fn validate(&self, file: &UploadedFile) -> Vec<String> {
        let mut errors = Vec::new();
        if let (Some(max), Some(size)) = (self.max_size, file.size()) {
            if size > max {
                errors.push(format!("size must not be greater than {}", human_size(max)));
            }
        }
        if let (Some(min), Some(size)) = (self.min_size, file.size()) {
            if size < min {
                errors.push(format!("size must not be less than {}", human_size(min)));
            }
        }
        if let Some(allowed) = &self.allowed_mime_types {
            if !file
                .mime_type()
                .is_some_and(|m| allowed.iter().any(|a| a == m))
            {
                errors.push(format!("must be of allowed type: {}", allowed.join(", ")));
            }
        }
        if file
            .mime_type()
            .is_some_and(|m| self.rejected_mime_types.iter().any(|r| r == m))
        {
            errors.push(format!(
                "must not be of type: {}",
                self.rejected_mime_types.join(", ")
            ));
        }
        let ext = file.extension();
        if let Some(allowed) = &self.allowed_extensions {
            if !ext.as_ref().is_some_and(|e| allowed.contains(e)) {
                errors.push(format!(
                    "must have allowed extension: {}",
                    allowed.join(", ")
                ));
            }
        }
        if ext
            .as_ref()
            .is_some_and(|e| self.rejected_extensions.contains(e))
        {
            errors.push(format!(
                "must not have extension: {}",
                self.rejected_extensions.join(", ")
            ));
        }
        let (w, h) = (file.width(), file.height());
        if let (Some(max), Some(w)) = (self.max_width, w) {
            if w > max {
                errors.push(format!("width must not be greater than {max}px"));
            }
        }
        if let (Some(min), Some(w)) = (self.min_width, w) {
            if w < min {
                errors.push(format!("width must not be less than {min}px"));
            }
        }
        if let (Some(max), Some(h)) = (self.max_height, h) {
            if h > max {
                errors.push(format!("height must not be greater than {max}px"));
            }
        }
        if let (Some(min), Some(h)) = (self.min_height, h) {
            if h < min {
                errors.push(format!("height must not be less than {min}px"));
            }
        }
        errors
    }
}

impl Plugin for Validation {
    fn install(self, builder: &mut ShrineBuilder) {
        take(builder, |b| b.validator(self));
    }
}

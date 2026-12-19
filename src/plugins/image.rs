//! Image helpers for derivatives. Needs the `image` feature.

use std::io::Cursor;

use bytes::Bytes;
use image::{ImageFormat, ImageReader};

use crate::{Error, Result, Upload};

/// Resize so the image fits inside `width` x `height`, keeping the aspect
/// ratio and never upscaling (ImageMagick's `resize_to_limit`). The output
/// keeps JPEG/GIF/PNG; anything else becomes PNG.
///
/// Decoding is CPU bound, so it runs on the blocking thread pool.
///
/// # Errors
/// When the data isn't a decodable image.
pub async fn resize_to_limit(data: Bytes, width: u32, height: u32) -> Result<Upload> {
    run(data, move |img| {
        if img.width() <= width && img.height() <= height {
            img
        } else {
            img.resize(width, height, image::imageops::FilterType::Lanczos3)
        }
    })
    .await
}

/// Resize and crop to exactly `width` x `height` (`resize_to_fill`).
///
/// # Errors
/// When the data isn't a decodable image.
pub async fn resize_to_fill(data: Bytes, width: u32, height: u32) -> Result<Upload> {
    run(data, move |img| {
        img.resize_to_fill(width, height, image::imageops::FilterType::Lanczos3)
    })
    .await
}

async fn run(
    data: Bytes,
    op: impl FnOnce(image::DynamicImage) -> image::DynamicImage + Send + 'static,
) -> Result<Upload> {
    tokio::task::spawn_blocking(move || {
        let reader = ImageReader::new(Cursor::new(&data))
            .with_guessed_format()
            .map_err(Error::Io)?;
        let format = match reader.format() {
            Some(f @ (ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Gif)) => f,
            _ => ImageFormat::Png,
        };
        let img = op(reader
            .decode()
            .map_err(|e| Error::Invalid(format!("cannot decode image: {e}")))?);
        // JPEG has no alpha channel
        let img = if format == ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(img.to_rgb8())
        } else {
            img
        };
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format)
            .map_err(|e| Error::Invalid(format!("cannot encode image: {e}")))?;
        let mime = format.to_mime_type();
        Ok(Upload::new(out.into_inner()).content_type(mime))
    })
    .await
    .map_err(|e| Error::Invalid(format!("image task failed: {e}")))?
}

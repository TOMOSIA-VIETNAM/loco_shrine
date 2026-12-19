//! Derivative processors (`derivatives` plugin): thumbnails, transcodes...

use std::{collections::BTreeMap, future::Future, pin::Pin};

use bytes::Bytes;

use crate::{Result, Upload, UploadedFile};

/// Future returned by processors: derivative name -> content.
pub type ProcessFuture = Pin<Box<dyn Future<Output = Result<BTreeMap<String, Upload>>> + Send>>;

/// Turns the original file into named derivatives.
pub trait Processor: Send + Sync + 'static {
    fn process(&self, original: Bytes, file: UploadedFile) -> ProcessFuture;
}

/// Boxed closure processor, built by `ShrineBuilder::derivatives`.
pub type ProcessorFn = Box<dyn Fn(Bytes, UploadedFile) -> ProcessFuture + Send + Sync>;

impl Processor for ProcessorFn {
    fn process(&self, original: Bytes, file: UploadedFile) -> ProcessFuture {
        self(original, file)
    }
}

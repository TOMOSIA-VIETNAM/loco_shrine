//! # loco_shrine
//!
//! File attachments for [Loco](https://loco.rs), modelled after Ruby's
//! [Shrine](https://shrinerb.com).
//!
//! * [`Shrine`] is the uploader: it owns the [`storage`]s (`cache`, `store`)
//!   and the plugins (metadata extraction, locations, validations,
//!   derivatives...).
//! * [`UploadedFile`] points at a stored file and serializes to the Shrine
//!   JSON you keep in a database column.
//! * [`Attacher`] implements the attachment lifecycle of a record attribute:
//!   assign -> cache -> validate -> promote to the store -> clean up.
//!
//! ```no_run
//! # async fn demo() -> loco_shrine::Result<()> {
//! use loco_shrine::{plugins::*, storage::Memory, Attacher, Shrine, Upload};
//!
//! let shrine = Shrine::builder()
//!     .storage("cache", Memory::new())
//!     .storage("store", Memory::new())
//!     .plugin(DetermineMimeType)
//!     .plugin(Validation::new().max_size(5 * 1024 * 1024))
//!     .build()?;
//!
//! let mut attacher = Attacher::new(&shrine);
//! attacher.assign(Upload::new(&b"hello"[..]).filename("hello.txt")).await?;
//! attacher.ensure_valid()?;
//! attacher.finalize().await?; // cache -> store
//! assert!(attacher.stored());
//! # Ok(()) }
//! ```

mod attacher;
mod context;
mod error;
mod loco;
pub mod plugins;
mod shrine;
pub mod storage;
mod upload;
mod uploaded_file;

pub use attacher::{Assign, Attacher};
pub use context::{Action, Context, Record};
pub use error::{Error, Result};
pub use loco::{ShrineExt, ShrineInitializer};
pub use shrine::{ExtractMetadata, Metadata, Shrine, ShrineBuilder, UploadOpts};
pub use storage::{Storage, UrlOptions};
pub use upload::{Input, Upload};
pub use uploaded_file::UploadedFile;

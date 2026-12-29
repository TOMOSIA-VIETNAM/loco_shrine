# loco_shrine

[![CI](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml/badge.svg)](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![docs.rs](https://img.shields.io/docsrs/loco_shrine)](https://docs.rs/loco_shrine)
[![Downloads](https://img.shields.io/crates/d/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**English** | [Tiếng Việt](README.vi.md) | [日本語](README.ja.md)

File attachments for [Loco](https://loco.rs), a Rust port of Ruby's [Shrine](https://shrinerb.com).

## Installation

Requires a [Loco](https://loco.rs) app (`loco-rs` 1.4+). In your app's directory:

```sh
cargo add loco_shrine --features image
```

or add it to `Cargo.toml` by hand:

```toml
[dependencies]
loco_shrine = { version = "0.2", features = ["image"] }
```

Features (all off by default, enable only what you need):

| Feature | Adds |
|---|---|
| `image` | resize helpers for derivatives (thumbnails) |
| `object_store` | S3/GCS/Azure/... storage via the `object_store` crate |
| `s3` | `object_store` + S3 presigned URLs |
| `remote_url` | download files from a URL (`remote_url` plugin) |

For example, an app with thumbnails stored on S3: `features = ["image", "s3"]`.

Then wire it into the app: see [Usage](#usage) below.

## Concepts (same as Shrine)

| Shrine (Ruby) | loco_shrine |
|---|---|
| `Shrine` uploader + `plugin :x` | `Shrine::builder()....plugin(X).build()` → cheap-to-clone `Shrine` |
| `Shrine::Storage::{FileSystem,Memory,S3}` | `storage::{FileSystem, Memory, ObjectStoreStorage}` (`Storage` trait, async) |
| `Shrine::UploadedFile` | `UploadedFile` (JSON `{"id","storage","metadata"}`, compatible with Shrine) |
| `Shrine::Attacher` | `Attacher` (assign → cache → validate → finalize → promote to store) |
| `cache` / `store` storages | `shrine.cache_key()` / `store_key()` |

Plugin mapping is documented in [`plugins`](src/plugins/mod.rs): `determine_mime_type`, `store_dimensions`,
`signature`, `add_metadata`, `pretty_location`, `infer_extension`, `validation_helpers`, `derivatives`,
`data_uri`, `remote_url`, `upload_endpoint`, `presign_endpoint`, `download_endpoint`, `backgrounding`,
`atomic_helpers`, `keep_files`, `remove_invalid`, `default_url`, `url_options`,
`mirroring`, `type_predicates`, `refresh_metadata`, `restore_cached_data`, `cached_attachment_data`, `remove_attachment`,
`instrumentation` (`tracing`, target `shrine`).

Not ported because Ruby-specific or covered by Loco/SeaORM: `activerecord`/`sequel`/`entity`/`model`
(use `Attacher::from_data` + a JSON column), `column`, `module_include`, `rack_file`, `rack_response`,
`form_assign`, `included`, `dynamic_storage`, `fallback_storage`, `multi_cache`, `versions`, `tempfile`,
`delete_promoted` (removed from Shrine 3), `upload_options`, `delete_raw`, `metadata_attributes`.

## Usage

```rust
// app.rs
async fn after_context(ctx: AppContext) -> Result<AppContext> {
    ctx.shared_store.insert(initializers::shrine::build(&ctx)?);
    Ok(ctx)
}

// initializers/shrine.rs
Shrine::builder()
    .storage("cache", FileSystem::new("uploads/cache")?)
    .storage("store", FileSystem::new("uploads/store")?)
    .plugin(DetermineMimeType).plugin(StoreDimensions).plugin(PrettyLocation::new())
    .plugin(Validation::new().max_size(5 << 20).allowed_mime_types(["image/png", "image/jpeg"]))
    .remove_invalid(true)
    .derivatives("thumbnails", |data, _file| async move {
        Ok(BTreeMap::from([("small".into(), resize_to_limit(data, 150, 150).await?)]))
    })
    .build()?;

// model: a nullable JSON column `image_data`
let mut attacher = Attacher::from_data(&shrine, todo.image_data.as_ref())?;
attacher.assign(upload).await?;       // Upload from multipart, or cached JSON from a direct upload
attacher.ensure_valid()?;
active.image_data = Set(attacher.data()); active.update(db).await?;   // save the cached file
attacher.finalize().await?;           // delete replaced file, promote cache -> store
active.image_data = Set(attacher.data()); active.update(db).await?;
attacher.create_derivatives("thumbnails").await?;   // typically in a worker
```

A complete demo app (todos with an image, Uppy, S3/RustFS, JWT-protected uploads, signed URLs) lives in the
`todo_app` example of the project repository.

## Authentication & signed URLs

Same model as Shrine: the endpoints (`upload_endpoint`, `presign_endpoint`, `download_endpoint`) do **no**
authentication themselves, the host framework does. Shrine gets there by mounting its Rack apps behind the
app's own auth (`authenticate :user { mount ... }`) and by `upload_context` to shape the upload. In Loco:

1. **Framework middleware.** The handlers are plain axum handlers: put them in a `Routes` and call
   `.layer(from_fn_with_state(ctx, require_jwt))`, with a middleware that uses a Loco extractor such as
   `auth::JWT` / `auth::JWTWithUser<users::Model>`.
2. **`Authorizer` hook** (Shrine's `upload_context`). An async closure receiving the `RequestHead`
   (method, URI, headers); it can reject (`HttpError::unauthorized` / `forbidden`) and returns the upload
   `Context` (e.g. `Context::new().user(pid)`). Use it with `UploadEndpoint::authorize(..)`,
   `presign_endpoint::handler_with(..)`, or in your own handler via `UploadEndpoint::handle_with`.
3. **Per-user locations.** `PrettyLocation::new().per_user(true)` (or `DefaultLocation`) stores cache files
   under `users/<id>/...` when the context has a user.
4. **`ShrineRoutes`** mounts everything at once, like mounting the Rack apps in `routes.rb`:

```rust
ShrineRoutes::new(shrine)
    .prefix("/files")                       // POST /files/upload, GET /files/presign, GET /files/{storage}/{*id}
    .upload(UploadEndpoint { max_size: Some(5 << 20), ..Default::default() })
    .presign()
    .download(["cache", "store"])
    .signer_opt(signer)                     // optional: signed download URLs
    .authorize(Authorizer::new(|head| async move { /* check the JWT */ Ok(Context::new().user("42")) }))
    .routes()                               // -> loco Routes, add .layer(..) for a global guard
```

For downloads, `<img src>` can't send a JWT, so hand out expiring links: `UrlSigner` (HMAC-SHA256 over
`<storage>/<id>` + `expires_at`, constant-time verification) with `download_endpoint::signed_url` and
`download_endpoint::handler_signed` (403 for missing, forged or expired signatures). This is the port of
`derivation_endpoint`'s `secret_key` / `expires_in`. With S3, `Storage::url` already returns presigned URLs.

The `todo_app` example wires it up with `settings.shrine.require_auth` and `settings.shrine.url_secret`.

## Notes / differences from Shrine

* Files are buffered in memory (`bytes::Bytes`), no streaming; use `upload_endpoint`'s `max_size`
  and `Validation::max_size`.
* Presigned uploads bypass `UploadEndpoint::allowed_extensions` (as in Shrine). If downloads serve the
  cache storage from your app's origin, restrict what can be presigned or served, or HTML/SVG can run there.
* `DetermineMimeType` uses magic bytes (`infer`); unknown binary content is `application/octet-stream`.
  Shrine uses `file(1)`.
* Cached files are not auto-expired; clean the cache storage with a scheduled task
  (`Storage::clear`, or lifecycle rules on S3).
* `Attacher::atomic_promote` is compare-and-set: your `persist(expected, new)` closure must do a
  conditional `UPDATE ... WHERE column = expected` (Shrine locks the row instead).

## Tests

`cargo test --features "image s3 remote_url"`

## Project

[Contributing](CONTRIBUTING.md) | [Security policy](SECURITY.md) | [MIT License](LICENSE)

# loco_shrine

File attachments for [Loco](https://loco.rs), a Rust port of Ruby's [Shrine](https://shrinerb.com).

```toml
loco_shrine = { path = "../loco_shrine", features = ["image"] }
```

Features: `image` (resize helpers), `object_store` (S3/GCS/Azure/... storage), `s3` (adds presigned URLs), `remote_url`.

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
`atomic_helpers`, `keep_files`, `delete_promoted`, `remove_invalid`, `default_url`, `url_options`,
`mirroring`, `type_predicates`, `refresh_metadata`, `cached_attachment_data`, `remove_attachment`,
`instrumentation` (`tracing`, target `shrine`).

Not ported because Ruby-specific or covered by Loco/SeaORM: `activerecord`/`sequel`/`entity`/`model`
(use `Attacher::from_data` + a JSON column), `column`, `module_include`, `rack_file`, `rack_response`,
`form_assign`, `included`, `dynamic_storage`, `fallback_storage`, `multi_cache`, `versions`, `tempfile`,
`restore_cached_data`, `upload_options`, `delete_raw`, `metadata_attributes`.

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

A complete working app lives in `../todo_app` (`src/models/todos.rs`, `src/controllers/todos.rs`,
`src/workers/derivatives.rs`, `assets/index.html`): `cd ../todo_app && cargo loco start`, open <http://localhost:5150>.

## Notes / differences from Shrine

* Files are buffered in memory (`bytes::Bytes`), no streaming; use `upload_endpoint`'s `max_size`
  and `Validation::max_size`.
* `DetermineMimeType` uses magic bytes (`infer`), then falls back to the extension. Shrine uses `file(1)`.
* Cached files are not auto-expired; clean the cache storage with a scheduled task
  (`Storage::clear`, or lifecycle rules on S3).
* `Attacher::atomic_promote` is compare-and-set: your `persist(expected, new)` closure must do a
  conditional `UPDATE ... WHERE column = expected` (Shrine locks the row instead).

## Tests

`cargo test --features "image s3 remote_url"`

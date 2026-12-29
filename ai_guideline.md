# loco_shrine: AI Implementation Guide

Audience: AI agents implementing file attachments in a Loco app with `loco_shrine`.
Based on version `0.2.0` (`loco-rs` 1.4+). If this document and the source disagree, **the source wins**.

## 0. Mandatory rules (read first)

1. Do not guess APIs. Use only what is in this document or in `src/`.
2. `assign()` returns `Ok` even when validation fails. Always call `ensure_valid()?` right after it.
3. The order is `assign` → `ensure_valid` → **save to DB** → `finalize` → **save to DB**.
4. Never call `assign` / `remove` twice before `finalize()` (see §8.1).
5. If clients send cached file JSON (direct upload, hidden field), enable `.restore_cached_data(true)` and check ownership **before** `assign` (see §8.2, §8.3).
6. Endpoints have no built-in authentication. You must add it.
7. Do not write Rails / Ruby Shrine APIs as-is (see §9).

## 1. Installation

```toml
[dependencies]
loco_shrine = { version = "0.2", features = ["image"] }
```

| Feature | Adds |
|---|---|
| `image` | `plugins::image::{resize_to_limit, resize_to_fill}` |
| `object_store` | `storage::ObjectStoreStorage` |
| `s3` | `object_store` + `ObjectStoreStorage::s3` (signed URLs, presign) |
| `remote_url` | `plugins::remote_url::download` |

All features are off by default.

## 2. Core concepts

| Type | Role |
|---|---|
| `Shrine` | The uploader: owns storages and plugins. Cheap to clone |
| `Upload` | Raw input (`data: Bytes`, `filename`, `content_type`) |
| `UploadedFile` | Reference to a stored file |
| `Attacher` | Attachment lifecycle of one attribute on one record |
| `Storage` | Backend trait (`Memory`, `FileSystem`, `ObjectStoreStorage`) |

- Two storages are required: `cache` (temporary) and `store` (permanent). `build()` fails without them.
- The DB needs one **nullable JSON column** (convention: `<name>_data`).

```json
{"id":"todos/1/image/ab12.png","storage":"store",
 "metadata":{"filename":"a.png","size":123,"mime_type":"image/png"},
 "derivatives":{"small":{"id":"...","storage":"store","metadata":{}}}}
```

- `finalize()` keeps the cached file. Expire the `cache` storage yourself (§8.7).
- Files are fully buffered in memory (no streaming), so a size limit is mandatory.

## 3. Setup

```rust
// src/initializers/shrine.rs
use loco_shrine::{plugins::*, storage::FileSystem, Shrine};

pub fn build() -> loco_shrine::Result<Shrine> {
    Shrine::builder()
        .storage("cache", FileSystem::new("uploads/cache")?)
        .storage("store", FileSystem::new("uploads/store")?)
        .plugin(DetermineMimeType)      // MIME from magic bytes / text check (register first)
        .plugin(StoreDimensions)
        .plugin(PrettyLocation::new().infer_extension(true))
        .plugin(
            Validation::new()
                .max_size(5 * 1024 * 1024)
                .allowed_mime_types(["image/png", "image/jpeg"])
                .allowed_extensions(["png", "jpg", "jpeg"]),
        )
        .remove_invalid(true)
        .restore_cached_data(true)  // never trust metadata sent by clients
        .build()
}
```

```rust
// src/app.rs (impl Hooks)
async fn after_context(ctx: AppContext) -> Result<AppContext> {
    ctx.shared_store.insert(crate::initializers::shrine::build()?);
    Ok(ctx)
}
```

Access it with `use loco_shrine::ShrineExt;` then `ctx.shrine()?`.

`ShrineInitializer` runs in `before_run`, **after** routes are built. If `routes()` needs the `Shrine`, use `after_context` as above.

## 4. Attachment lifecycle

```rust
let mut attacher = Attacher::from_data(&shrine, model.image_data.as_ref())?
    .context(Context::new().record("todos", Some(model.id.to_string())).name("image"));

attacher.assign(upload).await?;   // store in cache + validate
attacher.ensure_valid()?;

// 1) persist the cached reference
active.image_data = Set(attacher.data());
let model = active.update(db).await?;

// 2) delete the old stored file + promote cache -> store
attacher.finalize().await?;
let mut active: ActiveModel = model.into();
active.image_data = Set(attacher.data());
active.update(db).await?;
```

| Operation | Method | Notes |
|---|---|---|
| Attach | `assign(Upload / &str / String / Value)` | Empty string is ignored. JSON must point to a file on `cache` |
| Straight to store | `attach(upload)` | Validates too; `remove_invalid` deletes an invalid one |
| Remove | `remove()` → save to DB → `finalize()` | |
| Delete record | delete row → `destroy_attached()` | Derivatives are deleted too |
| Redisplay form | `cached_data()` | JSON for a hidden field |
| State | `attached()` `changed()` `cached()` `stored()` `errors()` | |
| Read | `file()` `file_or_err()` `url()` `derivative(name)` | `url()` falls back to `default_url` when nothing is attached |

## 5. Plugins and settings

| Purpose | Code |
|---|---|
| MIME detection | `.plugin(DetermineMimeType)` |
| Image dimensions | `.plugin(StoreDimensions)` |
| Checksum | `.plugin(Signature::sha256())` / `Signature::md5()` |
| Custom metadata | `.metadata_extractor(\|upload: &Upload, meta: &mut Metadata\| -> loco_shrine::Result<()> { ... })` |
| File location | `.plugin(PrettyLocation::new())` / `.plugin(DefaultLocation::default())` / `.location(closure)` |
| Validation | `.plugin(Validation::new()...)` / `.validator(\|f: &UploadedFile\| -> Vec<String> { ... })` |
| Delete invalid files | `.remove_invalid(true)` |
| Re-extract metadata of assigned cached files | `.restore_cached_data(true)` |
| Keep files | `.keep_files(destroyed, replaced)` |
| Mirroring | `.mirror("store", &["backup"])` |
| URL defaults | `.default_url(\|ctx\| ...)` / `.url_options("store", UrlOptions { .. })` |
| Rename storage keys | `.cache("tmp")` / `.store("main")` |

- Metadata extractors run in registration order.
- `remove_invalid(true)` restores the previous attachment. It deletes the invalid file only if this attacher uploaded it; an assigned cached file is just deassigned.
- `DetermineMimeType` always replaces the client's content type: unknown binary is `application/octet-stream`, empty data is `null`. Magic bytes identify a header, not a valid file.
- `Validation` methods: `max_size` `min_size` `allowed_mime_types` `rejected_mime_types` `allowed_extensions` `rejected_extensions` `max_dimensions` `min_dimensions`.
- Dimension checks need `StoreDimensions`. Files with no readable dimensions **pass**, so also set a MIME allow-list.
- `PrettyLocation` uses `record` / `name` from `Context`.

## 6. Derivatives (thumbnails)

```rust
// add to the builder
.derivatives("thumbnails", |data, file| async move {
    let mut out = BTreeMap::new();
    if file.is_image() {
        out.insert("small".to_owned(), resize_to_limit(data, 150, 150).await?);
    }
    Ok::<_, loco_shrine::Error>(out)
})
```

```rust
// inside a worker
let mut attacher = model.image_attacher(&shrine)?;   // helper defined by the app
if !attacher.stored() { return Ok(()); }
let before = attacher.data();
attacher.create_derivatives("thumbnails").await?;
// Save attacher.data() only if image_data still equals `before`.
// If not saved, remove_derivative(name) deletes the new upload;
// the record still points at the old one.
```

- Derivatives have no `filename`, so without `infer_extension(true)` they get no extension. `download_endpoint` derives Content-Type from the extension and would serve `application/octet-stream`.
- `Validation` is not applied to derivatives.
- Replacing a derivative does **not** delete the old file. Clone it first and delete it after the save succeeds:
  ```rust
  let old = attacher.derivative("small").cloned();
  attacher.create_derivatives("thumbnails").await?;
  // persist attacher.data(); only when that succeeded:
  if let Some(old) = old { old.delete().await?; }
  ```

### Background promotion

```rust
attacher.destroy_previous().await?;            // delete the old file in the request
// in the job: reload from the DB, then
attacher.atomic_promote(|expected, new| async move {
    // UPDATE ... SET image_data = new WHERE id = ? AND image_data = expected
    Ok(updated_rows == 1)
}).await?;
```

- `atomic_promote` does not delete the previous file.
- For async deletion, register `plugins::backgrounding::DeleteWorker` in `connect_workers` and enqueue `DeleteArgs`.

## 7. Endpoints

```rust
ShrineRoutes::new(shrine)
    .prefix("/files")
    .upload(UploadEndpoint {
        max_size: Some(5 << 20),
        allowed_extensions: Some(vec!["png".into(), "jpg".into()]),
        ..Default::default()
    })
    .presign()                          // signing-capable storages only (S3...), otherwise 501
    .download(["cache", "store"])
    .signer_opt(signer)                 // Some => signed URL required
    .authorize(Authorizer::new(|head| async move {
        // verify head.headers; on failure return HttpError::unauthorized("...")
        Ok(Context::new().user("user-id"))
    }))
    .routes()
```

| Path | Behaviour |
|---|---|
| `POST /upload` | multipart (field `file`) → file JSON |
| `GET /presign?filename=&type=` | `{method,url,headers,fields,id,storage}` |
| `GET /{storage}/{*id}` | download |

- `authorize` guards **only** upload and presign. Protect downloads with a `signer` or middleware (`.layer(...)`).
- The upload endpoint does **not** run the builder's `Validation` (that happens on `assign`). Always set `max_size` and `allowed_extensions`.
- Loco's `limit_payload` defaults to 2MB. For bigger files raise `server.middlewares.limit_payload.body_limit`.
- Serving downloads without restricting extensions lets `.html` / `.svg` render on your app's origin (XSS).
- `allowed_extensions` does **not** apply to presign. With a presign-capable `cache`, do at least one of: leave `cache` out of `.download(..)`, serve it from another origin, or reject unwanted filenames in your own handler before calling `presign_endpoint::presign`. A signed download URL does not make HTML safe.
- Build URLs with `download_endpoint::url(prefix, &file)` / `download_endpoint::signed_url(prefix, &file, &signer, expires_in)`.
- Give `UrlSigner::new(secret)` an `.expires_in(...)`. A signature with no expiry never expires.

## 8. Pitfalls

1. **Attaching twice orphans the old file.** A second `assign` / `remove` before `finalize()` overwrites the "previous" snapshot, so the original file on `store` is never deleted.
2. **Direct-upload metadata can be forged.** With `restore_cached_data(true)`, `assign` reads the cached file and replaces its metadata before validating. It needs `DetermineMimeType`, and fails if the file does not exist. Without the setting, client metadata is trusted as-is.
3. **Cached JSON has no ownership check.** A client can send another user's cache file id, which would then be copied into their record. Check **before** `assign` (works with `per_user(true)` and a context user at upload time):
   ```rust
   let file = shrine.uploaded_file_from_str(&json)?;
   if !file.id().starts_with(&format!("users/{user_id}/")) {
       return Err(Error::BadRequest("unknown file".into()));   // loco_rs::Error
   }
   attacher.assign(json).await?;
   ```
4. **Presign does not limit size.** `assign` then loads the whole object into memory to restore metadata, so enforce a size limit on the bucket or proxy.
5. **`FileSystem::url` without a prefix returns the server's absolute path.** Do not send it to clients; use `download_endpoint` or `FileSystem::with_prefix`. `Memory::url` returns just the `id`.
6. **`ObjectStoreStorage` does not store Content-Type.** `url` only uses `expires_in` (`host` and `download_as` are ignored). Without `public_base_url` or a signer it errors.
7. **Cache is never cleaned automatically.** Use a scheduled task or S3 lifecycle rules.
8. **`remote_url::download(url, max_size)` is an SSRF risk.** It also follows redirects. Restrict allowed hosts.

## 9. Differences from Ruby Shrine (not ported)

There is no `activerecord` / `sequel` / `model` / `entity` / `column` / `versions` / `dynamic_storage` / `fallback_storage` / `multi_cache` / `upload_options`. `delete_promoted` does not exist (removed in 0.2.0).
Integrate with models via `Attacher::from_data` and a JSON column; use `derivatives` for multiple sizes.

## 10. Errors

| `loco_shrine::Error` | Converted to `loco_rs::Error` |
|---|---|
| `FileNotFound` | `NotFound` |
| `InvalidData` `Validation` `Unsupported` | `BadRequest` |
| others | internal error |

## 11. Testing and definition of done

- Use `storage::Memory` in tests.
- Cover at least:
  1. Happy path: `assign` → `finalize` gives `stored()`
  2. Replace and remove delete the old stored file
  3. Forged metadata on assigned cached JSON is rejected
  4. Invalid MIME / size is rejected
  5. Unauthenticated upload returns 401
  6. Unsigned / expired download returns 403

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

## 12. References

| Topic | File |
|---|---|
| builder / upload | `src/shrine.rs` |
| lifecycle | `src/attacher.rs` |
| plugin list | `src/plugins/mod.rs` |
| storages | `src/storage/` |
| examples | `tests/shrine.rs`, the `todo_app` sample app |

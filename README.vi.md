# loco_shrine

[![CI](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml/badge.svg)](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![docs.rs](https://img.shields.io/docsrs/loco_shrine)](https://docs.rs/loco_shrine)
[![Downloads](https://img.shields.io/crates/d/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) | **Tiếng Việt** | [日本語](README.ja.md)

Quản lý file đính kèm cho [Loco](https://loco.rs), bản port Rust của [Shrine](https://shrinerb.com) (Ruby).

## Cài đặt

Cần một app [Loco](https://loco.rs) (`loco-rs` 1.4+). Trong thư mục app, chạy:

```sh
cargo add loco_shrine --features image
```

hoặc thêm thủ công vào `Cargo.toml`:

```toml
[dependencies]
loco_shrine = { version = "0.2", features = ["image"] }
```

Feature (mặc định đều tắt, chỉ bật cái cần dùng):

| Feature | Bổ sung |
|---|---|
| `image` | helper resize cho derivative (thumbnail) |
| `object_store` | storage S3/GCS/Azure/... qua crate `object_store` |
| `s3` | `object_store` + presigned URL của S3 |
| `remote_url` | tải file từ URL (plugin `remote_url`) |

Ví dụ app dùng thumbnail và lưu trên S3: `features = ["image", "s3"]`.

Sau đó tích hợp vào app: xem [Cách dùng](#cách-dùng) bên dưới.

## Khái niệm (giống Shrine)

| Shrine (Ruby) | loco_shrine |
|---|---|
| `Shrine` uploader + `plugin :x` | `Shrine::builder()....plugin(X).build()` → `Shrine` clone rẻ |
| `Shrine::Storage::{FileSystem,Memory,S3}` | `storage::{FileSystem, Memory, ObjectStoreStorage}` (trait `Storage`, async) |
| `Shrine::UploadedFile` | `UploadedFile` (JSON `{"id","storage","metadata"}`, tương thích Shrine) |
| `Shrine::Attacher` | `Attacher` (assign → cache → validate → finalize → promote sang store) |
| storage `cache` / `store` | `shrine.cache_key()` / `store_key()` |

Bảng ánh xạ plugin nằm trong [`plugins`](src/plugins/mod.rs): `determine_mime_type`, `store_dimensions`,
`signature`, `add_metadata`, `pretty_location`, `infer_extension`, `validation_helpers`, `derivatives`,
`data_uri`, `remote_url`, `upload_endpoint`, `presign_endpoint`, `download_endpoint`, `backgrounding`,
`atomic_helpers`, `keep_files`, `remove_invalid`, `default_url`, `url_options`,
`mirroring`, `type_predicates`, `refresh_metadata`, `restore_cached_data`, `cached_attachment_data`, `remove_attachment`,
`instrumentation` (`tracing`, target `shrine`).

Không port vì đặc thù Ruby hoặc đã có Loco/SeaORM: `activerecord`/`sequel`/`entity`/`model`
(dùng `Attacher::from_data` + cột JSON), `column`, `module_include`, `rack_file`, `rack_response`,
`form_assign`, `included`, `dynamic_storage`, `fallback_storage`, `multi_cache`, `versions`, `tempfile`,
`delete_promoted` (Shrine 3 đã bỏ), `upload_options`, `delete_raw`, `metadata_attributes`.

## Cách dùng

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

// model: cột JSON nullable `image_data`
let mut attacher = Attacher::from_data(&shrine, todo.image_data.as_ref())?;
attacher.assign(upload).await?;       // Upload từ multipart, hoặc JSON cached từ direct upload
attacher.ensure_valid()?;
active.image_data = Set(attacher.data()); active.update(db).await?;   // lưu file cached
attacher.finalize().await?;           // xóa file cũ, promote cache -> store
active.image_data = Set(attacher.data()); active.update(db).await?;
attacher.create_derivatives("thumbnails").await?;   // thường chạy trong worker
```

App demo đầy đủ (todo có ảnh, Uppy, S3/RustFS, upload bảo vệ bằng JWT, URL có chữ ký) nằm ở ví dụ `todo_app`
trong repository của dự án.

## Xác thực & URL có chữ ký

Cùng mô hình với Shrine: các endpoint (`upload_endpoint`, `presign_endpoint`, `download_endpoint`) **không** tự
xác thực, framework chủ lo. Shrine mount Rack app phía sau cơ chế auth của app (`authenticate :user { mount ... }`)
và dùng `upload_context` để định hình upload. Trong Loco:

1. **Middleware của framework.** Handler là axum handler thuần: đưa vào `Routes` rồi gọi
   `.layer(from_fn_with_state(ctx, require_jwt))`, middleware dùng extractor của Loco như `auth::JWT` /
   `auth::JWTWithUser<users::Model>`.
2. **Hook `Authorizer`** (tương đương `upload_context`). Closure async nhận `RequestHead` (method, URI, header);
   có thể từ chối (`HttpError::unauthorized` / `forbidden`) và trả về `Context` của lần upload
   (vd `Context::new().user(pid)`). Dùng với `UploadEndpoint::authorize(..)`, `presign_endpoint::handler_with(..)`,
   hoặc trong handler tự viết qua `UploadEndpoint::handle_with`.
3. **Location theo user.** `PrettyLocation::new().per_user(true)` (hoặc `DefaultLocation`) lưu file cache dưới
   `users/<id>/...` khi context có user.
4. **`ShrineRoutes`** mount tất cả một lần, giống mount các Rack app trong `routes.rb`:

```rust
ShrineRoutes::new(shrine)
    .prefix("/files")                       // POST /files/upload, GET /files/presign, GET /files/{storage}/{*id}
    .upload(UploadEndpoint { max_size: Some(5 << 20), ..Default::default() })
    .presign()
    .download(["cache", "store"])
    .signer_opt(signer)                     // tùy chọn: URL tải có chữ ký
    .authorize(Authorizer::new(|head| async move { /* kiểm tra JWT */ Ok(Context::new().user("42")) }))
    .routes()                               // -> Routes của loco, thêm .layer(..) nếu cần guard chung
```

Với download, `<img src>` không gửi được JWT nên cấp link có hạn: `UrlSigner` (HMAC-SHA256 trên
`<storage>/<id>` + `expires_at`, so sánh constant-time) cùng `download_endpoint::signed_url` và
`download_endpoint::handler_signed` (403 nếu thiếu, giả hoặc hết hạn chữ ký). Đây là bản port của `secret_key` /
`expires_in` trong `derivation_endpoint`. Với S3, `Storage::url` đã trả presigned URL.

Ví dụ `todo_app` cấu hình qua `settings.shrine.require_auth` và `settings.shrine.url_secret`.

## Lưu ý / khác biệt so với Shrine

* File được buffer trong RAM (`bytes::Bytes`), không streaming; dùng `max_size` của `upload_endpoint`
  và `Validation::max_size`.
* Upload qua presign không bị `UploadEndpoint::allowed_extensions` kiểm tra (giống Shrine). Nếu cho tải
  storage cache từ cùng origin với app, hãy giới hạn loại file được presign hoặc được phục vụ, nếu không HTML/SVG có thể chạy trên đó.
* `DetermineMimeType` dùng magic bytes (`infer`); nội dung binary không nhận dạng được là `application/octet-stream`.
  Shrine dùng `file(1)`.
* File cached không tự hết hạn; dọn storage cache bằng scheduled task (`Storage::clear`, hoặc lifecycle rule của S3).
* `Attacher::atomic_promote` là compare-and-set: closure `persist(expected, new)` phải chạy
  `UPDATE ... WHERE column = expected` (Shrine thì khóa dòng).

## Test

`cargo test --features "image s3 remote_url"`

## Dự án

[Đóng góp](CONTRIBUTING.md) | [Chính sách bảo mật](SECURITY.md) | [Giấy phép MIT](LICENSE)

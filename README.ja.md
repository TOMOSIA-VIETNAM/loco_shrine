# loco_shrine

[![CI](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml/badge.svg)](https://github.com/TOMOSIA-VIETNAM/loco_shrine/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![docs.rs](https://img.shields.io/docsrs/loco_shrine)](https://docs.rs/loco_shrine)
[![Downloads](https://img.shields.io/crates/d/loco_shrine.svg)](https://crates.io/crates/loco_shrine)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[English](README.md) | [Tiếng Việt](README.vi.md) | **日本語**

[Loco](https://loco.rs) 向けのファイル添付ライブラリです。Ruby の [Shrine](https://shrinerb.com) を Rust に移植しました。

## インストール

[Loco](https://loco.rs) アプリ（`loco-rs` 1.4 以上）が必要です。アプリのディレクトリで次を実行します。

```sh
cargo add loco_shrine --features image
```

または `Cargo.toml` に直接追加します。

```toml
[dependencies]
loco_shrine = { version = "0.2", features = ["image"] }
```

フィーチャー（デフォルトはすべて無効。必要なものだけ有効化してください）:

| フィーチャー | 追加される機能 |
|---|---|
| `image` | derivative（サムネイル）用のリサイズヘルパー |
| `object_store` | `object_store` クレート経由の S3/GCS/Azure などのストレージ |
| `s3` | `object_store` + S3 の署名付き URL |
| `remote_url` | URL からのファイル取得（`remote_url` プラグイン） |

例: サムネイルを S3 に保存するアプリでは `features = ["image", "s3"]` を指定します。

その後アプリに組み込みます。下の[使い方](#使い方)を参照してください。

## 概念（Shrine と同じ）

| Shrine (Ruby) | loco_shrine |
|---|---|
| `Shrine` アップローダー + `plugin :x` | `Shrine::builder()....plugin(X).build()` → 安価にクローンできる `Shrine` |
| `Shrine::Storage::{FileSystem,Memory,S3}` | `storage::{FileSystem, Memory, ObjectStoreStorage}`（非同期の `Storage` トレイト） |
| `Shrine::UploadedFile` | `UploadedFile`（JSON `{"id","storage","metadata"}`、Shrine と互換） |
| `Shrine::Attacher` | `Attacher`（assign → cache → validate → finalize → store へ promote） |
| `cache` / `store` ストレージ | `shrine.cache_key()` / `store_key()` |

プラグインの対応表は [`plugins`](src/plugins/mod.rs) にあります: `determine_mime_type`, `store_dimensions`,
`signature`, `add_metadata`, `pretty_location`, `infer_extension`, `validation_helpers`, `derivatives`,
`data_uri`, `remote_url`, `upload_endpoint`, `presign_endpoint`, `download_endpoint`, `backgrounding`,
`atomic_helpers`, `keep_files`, `remove_invalid`, `default_url`, `url_options`,
`mirroring`, `type_predicates`, `refresh_metadata`, `restore_cached_data`, `cached_attachment_data`, `remove_attachment`,
`instrumentation`（`tracing`、target は `shrine`）。

Ruby 固有、または Loco/SeaORM で代替できるため移植していないもの: `activerecord`/`sequel`/`entity`/`model`
（`Attacher::from_data` + JSON カラムを使用）、`column`、`module_include`、`rack_file`、`rack_response`、
`form_assign`、`included`、`dynamic_storage`、`fallback_storage`、`multi_cache`、`versions`、`tempfile`、
`delete_promoted`（Shrine 3 で廃止）、`upload_options`、`delete_raw`、`metadata_attributes`。

## 使い方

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

// モデル: NULL 許容の JSON カラム `image_data`
let mut attacher = Attacher::from_data(&shrine, todo.image_data.as_ref())?;
attacher.assign(upload).await?;       // multipart の Upload、またはダイレクトアップロードの cached JSON
attacher.ensure_valid()?;
active.image_data = Set(attacher.data()); active.update(db).await?;   // cache 済みファイルを保存
attacher.finalize().await?;           // 置き換え前のファイルを削除し、cache -> store へ promote
active.image_data = Set(attacher.data()); active.update(db).await?;
attacher.create_derivatives("thumbnails").await?;   // 通常は worker で実行
```

完全なデモアプリ（画像付き Todo、Uppy、S3/RustFS、JWT で保護されたアップロード、署名付き URL）は、
プロジェクトリポジトリの `todo_app` サンプルにあります。

## 認証と署名付き URL

Shrine と同じ考え方です。エンドポイント（`upload_endpoint`、`presign_endpoint`、`download_endpoint`）自体は
認証を**行いません**。認証はホストのフレームワークが担当します。Shrine は Rack アプリをアプリ側の認証の内側に
マウントし（`authenticate :user { mount ... }`）、`upload_context` でアップロードの内容を調整します。Loco では次の方法を使います。

1. **フレームワークのミドルウェア。** ハンドラーは素の axum ハンドラーです。`Routes` に追加し、
   `auth::JWT` / `auth::JWTWithUser<users::Model>` などの Loco のエクストラクターを使うミドルウェアを
   `.layer(from_fn_with_state(ctx, require_jwt))` で適用します。
2. **`Authorizer` フック**（`upload_context` に相当）。`RequestHead`（メソッド、URI、ヘッダー）を受け取る
   非同期クロージャで、リクエストを拒否（`HttpError::unauthorized` / `forbidden`）でき、アップロードの
   `Context`（例: `Context::new().user(pid)`）を返します。`UploadEndpoint::authorize(..)`、
   `presign_endpoint::handler_with(..)`、または独自ハンドラー内で `UploadEndpoint::handle_with` と組み合わせて使います。
3. **ユーザー別の保存先。** `PrettyLocation::new().per_user(true)`（または `DefaultLocation`）を指定すると、
   コンテキストにユーザーがある場合、cache のファイルが `users/<id>/...` に保存されます。
4. **`ShrineRoutes`** は `routes.rb` で Rack アプリをマウントするのと同様に、すべてを一度にマウントします。

```rust
ShrineRoutes::new(shrine)
    .prefix("/files")                       // POST /files/upload, GET /files/presign, GET /files/{storage}/{*id}
    .upload(UploadEndpoint { max_size: Some(5 << 20), ..Default::default() })
    .presign()
    .download(["cache", "store"])
    .signer_opt(signer)                     // 任意: 署名付きダウンロード URL
    .authorize(Authorizer::new(|head| async move { /* JWT を検証 */ Ok(Context::new().user("42")) }))
    .routes()                               // -> loco の Routes。全体を守るなら .layer(..) を追加
```

ダウンロードでは `<img src>` から JWT を送れないため、有効期限付きリンクを発行します。`UrlSigner`
（`<storage>/<id>` + `expires_at` に対する HMAC-SHA256、定数時間での検証）を
`download_endpoint::signed_url` と `download_endpoint::handler_signed`（署名が無い・偽造・期限切れの場合は 403）
と組み合わせます。これは `derivation_endpoint` の `secret_key` / `expires_in` の移植です。S3 では
`Storage::url` がすでに署名付き URL を返します。

`todo_app` サンプルでは `settings.shrine.require_auth` と `settings.shrine.url_secret` で有効にします。

## 注意点 / Shrine との違い

* ファイルはメモリ上にバッファされ（`bytes::Bytes`）、ストリーミングはしません。`upload_endpoint` の
  `max_size` と `Validation::max_size` を使ってください。
* presign 経由のアップロードには `UploadEndpoint::allowed_extensions` が適用されません（Shrine と同じ）。
  cache ストレージをアプリと同じオリジンで配信する場合は、presign や配信の対象を制限してください。制限しないと HTML/SVG が実行される恐れがあります。
* `DetermineMimeType` はマジックバイト（`infer`）で判定し、不明なバイナリは `application/octet-stream` になります。
  Shrine は `file(1)` を使います。
* cache のファイルは自動では期限切れになりません。スケジュールタスク（`Storage::clear`、または S3 のライフサイクルルール）で
  cache ストレージを掃除してください。
* `Attacher::atomic_promote` は compare-and-set です。`persist(expected, new)` クロージャでは
  `UPDATE ... WHERE column = expected` の条件付き更新を行う必要があります（Shrine は行をロックします）。

## テスト

`cargo test --features "image s3 remote_url"`

## プロジェクト

[コントリビュート](CONTRIBUTING.md) | [セキュリティポリシー](SECURITY.md) | [MIT ライセンス](LICENSE)

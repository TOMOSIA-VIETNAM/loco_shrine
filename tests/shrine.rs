use std::collections::BTreeMap;

use axum::{body::Body, http::Request, Router};
use http_body_util::BodyExt;
use loco_shrine::{
    plugins::{
        download_endpoint, presign_endpoint, upload_endpoint, Authorizer, DetermineMimeType,
        PrettyLocation, Signature, StoreDimensions, Validation,
    },
    storage::{FileSystem, Memory},
    Attacher, Context, Error, Shrine, ShrineBuilder, Upload, UploadOpts,
};
use serde_json::json;
use tower::ServiceExt;

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn base() -> (ShrineBuilder, Memory, Memory) {
    let (cache, store) = (Memory::new(), Memory::new());
    let builder = Shrine::builder()
        .storage("cache", cache.clone())
        .storage("store", store.clone());
    (builder, cache, store)
}

fn text(name: &str, body: &'static str) -> Upload {
    Upload::new(body.as_bytes())
        .filename(name)
        .content_type("text/plain")
}

#[tokio::test]
async fn upload_extracts_metadata_and_location() {
    let (b, _cache, store) = base();
    let shrine = b.build().unwrap();
    let file = shrine
        .upload(text("Hello.TXT", "hello"), "store", UploadOpts::default())
        .await
        .unwrap();
    assert_eq!(file.original_filename(), Some("Hello.TXT"));
    assert_eq!(file.size(), Some(5));
    assert_eq!(file.mime_type(), Some("text/plain"));
    assert_eq!(file.extension().as_deref(), Some("txt"));
    assert_eq!(file.id().len(), 32 + 4);
    assert_eq!(&file.open().await.unwrap()[..], b"hello");
    assert!(file.exists().await.unwrap());
    assert_eq!(store.len().await, 1);
    file.delete().await.unwrap();
    assert!(!file.exists().await.unwrap());
    assert!(matches!(file.open().await, Err(Error::FileNotFound(_))));
}

#[tokio::test]
async fn plugins_detect_mime_dimensions_and_signature() {
    let (b, _, _) = base();
    let shrine = b
        .plugin(DetermineMimeType)
        .plugin(StoreDimensions)
        .plugin(Signature::sha256())
        .build()
        .unwrap();
    // lies about being a text file, content is a PNG
    let upload = Upload::from_data_uri(PNG)
        .unwrap()
        .filename("evil.txt")
        .content_type("text/plain");
    let file = shrine
        .upload(upload, "cache", UploadOpts::default())
        .await
        .unwrap();
    assert_eq!(file.mime_type(), Some("image/png"));
    assert!(file.is_image());
    assert_eq!((file.width(), file.height()), (Some(1), Some(1)));
    assert_eq!(file.meta("sha256").unwrap().as_str().unwrap().len(), 64);
}

#[tokio::test]
async fn attacher_lifecycle_cache_promote_replace_remove() {
    let (b, cache, store) = base();
    let shrine = b.build().unwrap();

    let mut a = Attacher::new(&shrine);
    a.assign(text("a.txt", "A")).await.unwrap();
    assert!(a.cached() && a.changed());
    assert_eq!((cache.len().await, store.len().await), (1, 0));
    let cached_json = a.cached_data().unwrap();

    // a failed form re-submits the cached data through the hidden field
    let mut again = Attacher::new(&shrine);
    again.assign(cached_json.as_str()).await.unwrap();
    assert_eq!(again.file(), a.file());

    a.finalize().await.unwrap();
    assert!(a.stored() && !a.changed());
    assert_eq!(store.len().await, 1);
    let stored_data = a.data().unwrap();

    // reload from the database column, replace the file
    let mut b2 = Attacher::from_data(&shrine, Some(&stored_data)).unwrap();
    let old = b2.file().unwrap().clone();
    b2.assign(text("b.txt", "B")).await.unwrap();
    b2.finalize().await.unwrap();
    assert!(!old.exists().await.unwrap(), "replaced file is deleted");
    assert_eq!(store.len().await, 1);

    // remove
    let current = b2.file().unwrap().clone();
    b2.remove();
    assert!(!b2.attached());
    b2.finalize().await.unwrap();
    assert!(!current.exists().await.unwrap());
    assert!(b2.data().is_none());

    // cannot assign a stored file as cached data
    let mut c = Attacher::new(&shrine);
    let err = c.assign(stored_data).await.unwrap_err();
    assert!(matches!(err, Error::InvalidData(_)));
    // empty hidden field is ignored
    c.assign("").await.unwrap();
    assert!(!c.attached());
}

#[tokio::test]
async fn validation_and_remove_invalid() {
    let (b, cache, _) = base();
    let shrine = b
        .plugin(DetermineMimeType)
        .plugin(Validation::new().max_size(3).allowed_extensions(["txt"]))
        .build()
        .unwrap();
    let mut a = Attacher::new(&shrine);
    a.assign(text("big.png", "toolong")).await.unwrap();
    assert_eq!(a.errors().len(), 2, "{:?}", a.errors());
    assert!(a.errors()[0].starts_with("size must not be greater than"));
    assert!(matches!(a.ensure_valid(), Err(Error::Validation(_))));
    assert_eq!(cache.len().await, 1);

    let (b, cache, _) = base();
    let shrine = b
        .plugin(Validation::new().max_size(3))
        .remove_invalid(true)
        .build()
        .unwrap();
    let mut a = Attacher::new(&shrine);
    a.assign(text("big.txt", "toolong")).await.unwrap();
    assert!(!a.errors().is_empty());
    assert!(
        !a.attached() && cache.is_empty().await,
        "invalid file removed"
    );
}

#[tokio::test]
async fn derivatives_are_created_stored_and_deleted_with_original() {
    let (b, _, store) = base();
    let shrine = b
        .derivatives("variants", |data, _file| async move {
            let upper = Upload::new(data.to_ascii_uppercase()).content_type("text/plain");
            Ok(BTreeMap::from([("upper".to_owned(), upper)]))
        })
        .build()
        .unwrap();
    let mut a = Attacher::new(&shrine);
    a.assign(text("a.txt", "abc")).await.unwrap();
    a.finalize().await.unwrap();
    a.create_derivatives("variants").await.unwrap();
    assert_eq!(
        &a.derivative("upper").unwrap().open().await.unwrap()[..],
        b"ABC"
    );
    assert!(a.derivative("upper").unwrap().id().contains("-upper"));
    assert_eq!(store.len().await, 2);

    // survives a database round trip
    let data = a.data().unwrap();
    assert!(data["derivatives"]["upper"]["id"].is_string());
    let loaded = Attacher::from_data(&shrine, Some(&data)).unwrap();
    assert_eq!(loaded.derivatives().len(), 1);
    assert!(loaded
        .derivative_url_or_original("nope")
        .await
        .unwrap()
        .is_some());

    loaded.destroy_attached().await.unwrap();
    assert!(store.is_empty().await);
    assert!(a.create_derivatives("missing").await.is_err());
}

#[tokio::test]
async fn pretty_location_and_context() {
    let (b, _, _) = base();
    let shrine = b.plugin(PrettyLocation::new()).build().unwrap();
    let mut a = Attacher::new(&shrine).context(
        Context::new()
            .record("Todo", Some("7".into()))
            .name("image"),
    );
    a.assign(text("x.txt", "x")).await.unwrap();
    assert!(
        a.file().unwrap().id().starts_with("todo/7/image/"),
        "{}",
        a.file().unwrap().id()
    );
}

#[tokio::test]
async fn invalid_uploaded_file_data_is_rejected() {
    let (b, _, _) = base();
    let shrine = b.build().unwrap();
    assert!(matches!(
        shrine.uploaded_file(&json!({"id": "x"})),
        Err(Error::InvalidData(_))
    ));
    assert!(matches!(
        shrine.uploaded_file(&json!({"id": "x", "storage": "nope"})),
        Err(Error::MissingStorage(_))
    ));
    assert!(shrine.uploaded_file_from_str("not json").is_err());
}

#[tokio::test]
async fn file_system_storage_is_safe_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let fs = FileSystem::with_prefix(dir.path(), "uploads").unwrap();
    let shrine = Shrine::builder()
        .storage("cache", Memory::new())
        .storage("store", fs)
        .build()
        .unwrap();
    let opts = UploadOpts {
        location: Some("a/b/c.txt".into()),
        ..UploadOpts::default()
    };
    let file = shrine
        .upload(text("c.txt", "c"), "store", opts)
        .await
        .unwrap();
    assert!(dir.path().join("uploads/a/b/c.txt").is_file());
    assert_eq!(file.url().await.unwrap(), "/uploads/a/b/c.txt");
    file.delete().await.unwrap();
    assert!(!dir.path().join("uploads/a").exists(), "empty dirs cleaned");

    for evil in ["../x", "/etc/passwd", "a/../../x", ""] {
        let opts = UploadOpts {
            location: Some(evil.into()),
            ..UploadOpts::default()
        };
        assert!(
            shrine.upload(text("x", "x"), "store", opts).await.is_err(),
            "{evil}"
        );
    }
}

#[tokio::test]
async fn mirroring_and_atomic_promote() {
    let (cache, store, backup) = (Memory::new(), Memory::new(), Memory::new());
    let shrine = Shrine::builder()
        .storage("cache", cache)
        .storage("store", store.clone())
        .storage("backup", backup.clone())
        .mirror("store", &["backup"])
        .build()
        .unwrap();
    let mut a = Attacher::new(&shrine);
    a.assign(text("a.txt", "a")).await.unwrap();

    // someone else replaced the attachment meanwhile: promotion is rolled back
    assert!(!a
        .atomic_promote(|_old, _new| async { Ok(false) })
        .await
        .unwrap());
    assert!(a.cached() && store.is_empty().await && backup.is_empty().await);

    let mut seen = None;
    let ok = a
        .atomic_promote(|old, new| {
            seen = Some((old, new));
            async { Ok(true) }
        })
        .await
        .unwrap();
    assert!(ok && a.stored());
    let (old, new) = seen.unwrap();
    assert_eq!(old.unwrap()["storage"], "cache");
    assert_eq!(new.unwrap()["storage"], "store");
    assert_eq!((store.len().await, backup.len().await), (1, 1));
    a.destroy_attached().await.unwrap();
    assert_eq!((store.len().await, backup.len().await), (0, 0));
}

#[tokio::test]
async fn keep_files_and_default_url() {
    let (b, _, store) = base();
    let shrine = b
        .keep_files(true, true)
        .default_url(|_| Some("/missing.png".into()))
        .build()
        .unwrap();
    let mut a = Attacher::new(&shrine);
    assert_eq!(a.url().await.unwrap().as_deref(), Some("/missing.png"));
    a.attach(text("a.txt", "a")).await.unwrap();
    a.destroy_attached().await.unwrap();
    assert_eq!(store.len().await, 1, "kept");
}

fn multipart(name: &str, filename: &str, body: &str) -> Request<Body> {
    let b = "XBOUNDARY";
    let payload = format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: text/plain\r\n\r\n{body}\r\n--{b}--\r\n"
    );
    Request::post("/upload")
        .header("content-type", format!("multipart/form-data; boundary={b}"))
        .body(Body::from(payload))
        .unwrap()
}

#[tokio::test]
async fn upload_and_download_endpoints() {
    let (b, cache, _) = base();
    let shrine = b.build().unwrap();
    let app: Router = Router::new()
        .route(
            "/upload",
            upload_endpoint::handler(
                shrine.clone(),
                upload_endpoint::UploadEndpoint {
                    max_size: Some(10),
                    allowed_extensions: Some(vec!["txt".into()]),
                    ..Default::default()
                },
            ),
        )
        .route(
            "/attachments/{storage}/{*id}",
            download_endpoint::handler(shrine.clone(), vec!["cache".into()]),
        );

    let res = app
        .clone()
        .oneshot(multipart("file", "hi.txt", "hello"))
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: serde_json::Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["storage"], "cache");
    assert_eq!(body["metadata"]["filename"], "hi.txt");
    assert_eq!(cache.len().await, 1);

    // the JSON can be assigned to an attacher
    let mut a = Attacher::new(&shrine);
    a.assign(body.clone()).await.unwrap();
    let file = a.file().unwrap().clone();

    let res = app
        .clone()
        .oneshot(
            Request::get(download_endpoint::url("/attachments", &file))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(
        &res.into_body().collect().await.unwrap().to_bytes()[..],
        b"hello"
    );

    let res = app
        .clone()
        .oneshot(multipart("file", "big.txt", "way too large"))
        .await
        .unwrap();
    assert_eq!(res.status(), 413);
    let res = app
        .clone()
        .oneshot(multipart("file", "x.exe", "x"))
        .await
        .unwrap();
    assert_eq!(res.status(), 422);
    let res = app
        .clone()
        .oneshot(multipart("other", "x.txt", "x"))
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
    let res = app
        .oneshot(
            Request::get("/attachments/store/x.txt")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), 404, "storage not exposed");
}

#[test]
fn data_uri_parsing() {
    let up = Upload::from_data_uri("data:text/plain;base64,aGVsbG8=").unwrap();
    assert_eq!(&up.data[..], b"hello");
    assert_eq!(up.content_type.as_deref(), Some("text/plain"));
    let up = Upload::from_data_uri("data:,a%20b").unwrap();
    assert_eq!(&up.data[..], b"a b");
    assert!(Upload::from_data_uri("nope").is_err());
}

#[tokio::test]
async fn refresh_metadata_replaces_forged_client_metadata() {
    let (b, cache, _) = base();
    let shrine = b
        .plugin(DetermineMimeType)
        .plugin(Validation::new().allowed_mime_types(["image/png"]))
        .remove_invalid(true)
        .build()
        .unwrap();
    // a file uploaded "directly" to the cache, with metadata made up by the client
    use loco_shrine::storage::{Storage, UploadOptions};
    cache
        .upload("just text".into(), "abc.png", &UploadOptions::default())
        .await
        .unwrap();
    let forged = json!({"id": "abc.png", "storage": "cache",
        "metadata": {"filename": "abc.png", "size": 9, "mime_type": "image/png"}});
    let mut a = Attacher::new(&shrine);
    a.assign(forged).await.unwrap();
    assert!(
        a.errors().is_empty(),
        "client metadata is trusted until refreshed"
    );
    a.refresh_metadata().await.unwrap();
    assert_eq!(a.file().unwrap().mime_type(), Some("text/plain"));
    a.validate().await.unwrap();
    assert_eq!(a.errors().len(), 1);
    assert!(!a.attached(), "invalid file deassigned");
    assert_eq!(cache.len().await, 1, "a client-named file is never deleted");
}

#[tokio::test]
async fn restore_cached_data_validates_the_real_content() {
    use loco_shrine::storage::{Storage, UploadOptions};

    let (b, cache, _) = base();
    let shrine = b
        .plugin(DetermineMimeType)
        .plugin(Validation::new().allowed_mime_types(["image/png"]))
        .remove_invalid(true)
        .restore_cached_data(true)
        .build()
        .unwrap();
    let png = Upload::from_data_uri(PNG).unwrap().data;
    for (id, data) in [("ok", png), ("bad", "just text".into())] {
        cache
            .upload(data, id, &UploadOptions::default())
            .await
            .unwrap();
    }

    // no metadata at all, as after a presigned upload
    let mut a = Attacher::new(&shrine);
    a.assign(json!({"id": "ok", "storage": "cache"}))
        .await
        .unwrap();
    a.ensure_valid().unwrap();
    assert_eq!(a.file().unwrap().mime_type(), Some("image/png"));

    // forged metadata is replaced before validating
    let mut b2 = Attacher::new(&shrine);
    b2.assign(json!({"id": "bad", "storage": "cache", "metadata": {"mime_type": "image/png"}}))
        .await
        .unwrap();
    assert!(!b2.errors().is_empty() && !b2.attached());
    assert_eq!(cache.len().await, 2);
}

#[tokio::test]
async fn replaced_derivatives_are_kept_until_deleted_by_the_caller() {
    let (b, _, store) = base();
    let shrine = b.build().unwrap();
    let mut a = Attacher::new(&shrine);
    a.attach(text("a.txt", "a")).await.unwrap();
    let derivative = || BTreeMap::from([("d".to_owned(), text("d.txt", "d"))]);
    a.add_derivatives(derivative()).await.unwrap();
    let old = a.derivative("d").unwrap().clone();
    a.add_derivatives(derivative()).await.unwrap();
    assert!(old.exists().await.unwrap());
    assert_eq!(store.len().await, 3);
}

#[test]
fn unknown_binary_is_not_typed_by_its_extension() {
    let binary = [0u8, 159, 146, 150];
    assert_eq!(
        DetermineMimeType::detect(&binary, Some("file.png")).as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(DetermineMimeType::detect(b"", Some("file.png")), None);
}

#[tokio::test]
async fn signed_download_urls_expire_and_cannot_be_forged() {
    use loco_shrine::plugins::{SignedUrlError, UrlSigner};
    use std::time::Duration;

    let (b, _, _) = base();
    let shrine = b.build().unwrap();
    let signer = UrlSigner::new("secret-1");
    let app: Router = Router::new().route(
        "/attachments/{storage}/{*id}",
        download_endpoint::handler_signed(shrine.clone(), vec!["store".into()], signer.clone()),
    );
    let file = shrine
        .upload(text("a.txt", "secret data"), "store", UploadOpts::default())
        .await
        .unwrap();
    let get = |uri: String| {
        let app = app.clone();
        async move {
            app.oneshot(Request::get(uri).body(Body::empty()).unwrap())
                .await
                .unwrap()
                .status()
        }
    };

    let url = download_endpoint::signed_url(
        "/attachments",
        &file,
        &signer,
        Some(Duration::from_secs(60)),
    );
    assert_eq!(get(url.clone()).await, 200);
    assert_eq!(
        get(download_endpoint::url("/attachments", &file)).await,
        403,
        "unsigned"
    );
    // signature made for another file / with another secret / tampered expiry
    let other = shrine
        .upload(text("b.txt", "b"), "store", UploadOpts::default())
        .await
        .unwrap();
    let query = url.split_once('?').unwrap().1;
    assert_eq!(
        get(format!(
            "{}?{query}",
            download_endpoint::url("/attachments", &other)
        ))
        .await,
        403
    );
    let forged = download_endpoint::signed_url(
        "/attachments",
        &file,
        &UrlSigner::new("other"),
        Some(Duration::from_secs(60)),
    );
    assert_eq!(get(forged).await, 403);
    let extended = url.replacen("expires_at=", "expires_at=9", 1);
    assert_eq!(get(extended).await, 403);

    // expired
    let path = format!("store/{}", file.id());
    let expired = UrlSigner::new("secret-1");
    let mut params = std::collections::HashMap::new();
    params.insert("expires_at".to_owned(), "1".to_owned());
    params.insert("signature".to_owned(), "00".to_owned());
    assert_eq!(expired.verify(&path, &params), Err(SignedUrlError::Invalid));
    assert_eq!(
        signer.verify(&path, &Default::default()),
        Err(SignedUrlError::Missing)
    );
}

fn bearer_authorizer() -> Authorizer {
    Authorizer::new(|head| async move {
        match head
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
        {
            Some("Bearer alice") => Ok(Context::new().user("alice")),
            Some(_) => Err(upload_endpoint::HttpError::forbidden("nope")),
            None => Err(upload_endpoint::HttpError::unauthorized("login")),
        }
    })
}

fn with_auth(mut req: Request<Body>, token: Option<&str>) -> Request<Body> {
    if let Some(t) = token {
        req.headers_mut()
            .insert("authorization", format!("Bearer {t}").parse().unwrap());
    }
    req
}

#[tokio::test]
async fn authorizer_guards_endpoints_and_scopes_locations_per_user() {
    let (b, cache, _) = base();
    let shrine = b
        .plugin(PrettyLocation::new().per_user(true))
        .build()
        .unwrap();
    let app: Router = Router::new()
        .route(
            "/upload",
            upload_endpoint::handler(
                shrine.clone(),
                upload_endpoint::UploadEndpoint::default().authorize(bearer_authorizer()),
            ),
        )
        .route(
            "/presign",
            presign_endpoint::handler_with(shrine.clone(), None, Some(bearer_authorizer())),
        );

    for (token, status) in [(None, 401), (Some("mallory"), 403)] {
        let res = app
            .clone()
            .oneshot(with_auth(multipart("file", "a.txt", "x"), token))
            .await
            .unwrap();
        assert_eq!(res.status(), status);
    }
    assert_eq!(cache.len().await, 0, "rejected uploads store nothing");

    let res = app
        .clone()
        .oneshot(with_auth(multipart("file", "a.txt", "x"), Some("alice")))
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: serde_json::Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(body["id"].as_str().unwrap().starts_with("users/alice/"));

    // presign: guarded too (memory storage can't presign -> 501 once authorized)
    let get = |token| {
        with_auth(
            Request::builder()
                .uri("/presign?filename=a.txt")
                .body(Body::empty())
                .unwrap(),
            token,
        )
    };
    assert_eq!(app.clone().oneshot(get(None)).await.unwrap().status(), 401);
    assert_eq!(
        app.clone()
            .oneshot(get(Some("alice")))
            .await
            .unwrap()
            .status(),
        501
    );
}

#[test]
fn shrine_routes_builds() {
    let (b, _, _) = base();
    let shrine = b.build().unwrap();
    let routes = loco_shrine::plugins::ShrineRoutes::new(shrine)
        .prefix("/files")
        .upload(Default::default())
        .presign()
        .download(["cache", "store"])
        .authorize(bearer_authorizer())
        .routes();
    let paths: Vec<_> = routes.handlers.iter().map(|h| h.uri.clone()).collect();
    assert_eq!(routes.prefix.as_deref(), Some("/files"));
    assert_eq!(paths, ["/upload", "/presign", "/{storage}/{*id}"]);
}

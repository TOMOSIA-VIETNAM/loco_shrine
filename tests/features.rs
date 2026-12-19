#![cfg(any(feature = "object_store", feature = "image"))]

use loco_shrine::{storage::Memory, Shrine, Upload, UploadOpts};

#[cfg(feature = "object_store")]
#[tokio::test]
async fn object_store_storage_round_trip() {
    use loco_shrine::storage::{ObjectStoreStorage, Storage, UploadOptions, UrlOptions};

    let s = ObjectStoreStorage::new(object_store::memory::InMemory::new())
        .prefix("bucket-prefix")
        .public_base_url("https://cdn.example.com/");
    s.upload("hi".into(), "a/b.txt", &UploadOptions::default())
        .await
        .unwrap();
    assert!(s.exists("a/b.txt").await.unwrap());
    assert_eq!(&s.open("a/b.txt").await.unwrap()[..], b"hi");
    assert_eq!(
        s.url("a/b.txt", &UrlOptions::default()).await.unwrap(),
        "https://cdn.example.com/bucket-prefix/a/b.txt"
    );
    s.upload("x".into(), "a/c.txt", &UploadOptions::default())
        .await
        .unwrap();
    s.delete_prefixed("a").await.unwrap();
    assert!(!s.exists("a/b.txt").await.unwrap() && !s.exists("a/c.txt").await.unwrap());
    assert!(matches!(
        s.open("nope").await,
        Err(loco_shrine::Error::FileNotFound(_))
    ));
    s.delete("nope").await.unwrap();

    let shrine = Shrine::builder()
        .storage("cache", Memory::new())
        .storage("store", s)
        .build()
        .unwrap();
    let f = shrine
        .upload(
            Upload::new(&b"z"[..]).filename("z.txt"),
            "store",
            UploadOpts::default(),
        )
        .await
        .unwrap();
    assert!(f.exists().await.unwrap());
}

#[cfg(feature = "image")]
#[tokio::test]
async fn image_resize_keeps_aspect_ratio_and_never_upscales() {
    use loco_shrine::plugins::image::{resize_to_fill, resize_to_limit};
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(200, 100)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let data = bytes::Bytes::from(png.into_inner());

    let small = resize_to_limit(data.clone(), 50, 50).await.unwrap();
    assert_eq!(small.content_type.as_deref(), Some("image/png"));
    let size = imagesize::blob_size(&small.data).unwrap();
    assert_eq!((size.width, size.height), (50, 25));

    let same = resize_to_limit(data.clone(), 400, 400).await.unwrap();
    assert_eq!(imagesize::blob_size(&same.data).unwrap().width, 200);

    let fill = resize_to_fill(data, 40, 40).await.unwrap();
    let size = imagesize::blob_size(&fill.data).unwrap();
    assert_eq!((size.width, size.height), (40, 40));
    assert!(resize_to_limit(bytes::Bytes::from_static(b"nope"), 5, 5)
        .await
        .is_err());
}

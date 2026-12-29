use axum_test::multipart::{MultipartForm, Part};
use loco_rs::testing::prelude::*;
use loco_shrine::{Shrine, ShrineExt, Upload};
use serde_json::Value;
use serial_test::serial;
use todo_app::app::App;

use super::prepare_data::{auth_header, init_user_login};

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn png_part(name: &str) -> Part {
    let png = Upload::from_data_uri(PNG).unwrap();
    Part::bytes(png.data.to_vec())
        .file_name(name)
        .mime_type("image/png")
}

fn form(title: &str, image: Part) -> MultipartForm {
    MultipartForm::new()
        .add_text("title", title)
        .add_part("image", image)
}

async fn exists(shrine: &Shrine, storage: &str, id: &str) -> bool {
    shrine.storage(storage).unwrap().exists(id).await.unwrap()
}

#[tokio::test]
#[serial]
async fn create_todo_with_image_promotes_and_makes_thumbnails() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request
            .post("/api/todos")
            .multipart(form("with image", png_part("My Photo.PNG")))
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let todo: Value = res.json();
        let image = &todo["image"];
        assert_eq!(image["filename"], "My Photo.PNG");
        assert_eq!(image["mime_type"], "image/png");
        assert_eq!(
            (image["width"].as_u64(), image["height"].as_u64()),
            (Some(1), Some(1))
        );
        let url = image["url"].as_str().unwrap();
        assert!(
            url.starts_with("/attachments/store/todos/"),
            "stored under the record: {url}"
        );
        assert!(url.split('?').next().unwrap().ends_with(".png"));
        // thumbnails are made by a job that runs after the response is built
        // (in the foreground under test), so fetch the todo again
        let todo: Value = request
            .get(&format!("/api/todos/{}", todo["id"]))
            .await
            .json();
        let thumbs = &todo["image"]["thumbnails"];
        assert!(
            thumbs["small"]["url"].as_str().unwrap().contains("-small"),
            "{todo}"
        );
        assert!(thumbs["medium"].is_object());

        // the stored file is downloadable
        let download = request.get(url).await;
        assert_eq!(download.status_code(), 200);
        assert_eq!(download.header("content-type"), "image/png");
        assert_eq!(
            download.as_bytes().as_ref(),
            Upload::from_data_uri(PNG).unwrap().data.as_ref()
        );

        // list uses the thumbnail as image_url
        let list: Value = request.get("/api/todos").await.json();
        assert!(list[0]["image_url"].as_str().unwrap().contains("-small"));
        assert_eq!(
            request
                .get("/attachments/store/nope.png")
                .await
                .status_code(),
            403, // unsigned: refused before looking for the file
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn invalid_files_are_rejected_and_not_kept() {
    request::<App, _, _>(|request, _ctx| async move {
        let txt = Part::bytes(b"hello".to_vec())
            .file_name("notes.txt")
            .mime_type("text/plain");
        let res = request.post("/api/todos").multipart(form("bad", txt)).await;
        assert_eq!(res.status_code(), 400);
        assert!(
            res.text().contains("must be of allowed type"),
            "{}",
            res.text()
        );

        // disguised executable: extension says png, content isn't an image
        let fake = Part::bytes(b"MZ not an image".to_vec())
            .file_name("x.png")
            .mime_type("image/png");
        let res = request
            .post("/api/todos")
            .multipart(form("fake", fake))
            .await;
        assert_eq!(res.status_code(), 400, "{}", res.text());

        let blank = request
            .post("/api/todos")
            .multipart(MultipartForm::new().add_text("title", " "))
            .await;
        assert_eq!(blank.status_code(), 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn direct_upload_then_create_with_cached_data() {
    request::<App, _, _>(|request, ctx| async move {
        let shrine = ctx.shrine().unwrap();
        let auth = auth_header(&init_user_login(&request, &ctx).await.token);
        let up = request
            .post("/api/uploads")
            .add_header(auth.0.clone(), auth.1.clone())
            .multipart(MultipartForm::new().add_part("file", png_part("direct.png")))
            .await;
        assert_eq!(up.status_code(), 200, "{}", up.text());
        let cached: Value = up.json();
        assert_eq!(cached["storage"], "cache");
        let id = cached["id"].as_str().unwrap().to_owned();
        assert!(exists(&shrine, "cache", &id).await);

        let res = request
            .post("/api/todos")
            .multipart(
                MultipartForm::new()
                    .add_text("title", "direct")
                    .add_text("image_data", cached.to_string()),
            )
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let todo: Value = res.json();
        assert!(todo["image"]["url"]
            .as_str()
            .unwrap()
            .contains("/attachments/store/"));
        assert!(
            exists(&shrine, "cache", &id).await,
            "promotion keeps the cached file, like Shrine"
        );

        // only cached files may be assigned
        let stored = todo["image"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("/attachments/store/")
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        let forged = serde_json::json!({"id": stored, "storage": "store", "metadata": {}});
        let res = request
            .post("/api/todos")
            .multipart(
                MultipartForm::new()
                    .add_text("title", "forged")
                    .add_text("image_data", forged.to_string()),
            )
            .await;
        assert_eq!(res.status_code(), 400);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn replace_remove_and_delete_clean_up_files() {
    request::<App, _, _>(|request, ctx| async move {
        let shrine = ctx.shrine().unwrap();
        let todo: Value = request
            .post("/api/todos")
            .multipart(form("t", png_part("a.png")))
            .await
            .json();
        let todo: Value = request
            .get(&format!("/api/todos/{}", todo["id"]))
            .await
            .json();
        let first = todo["image"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("/attachments/store/")
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        let first_thumb = todo["image"]["thumbnails"]["small"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("/attachments/store/")
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        let id = todo["id"].as_i64().unwrap();
        assert!(
            exists(&shrine, "store", &first).await && exists(&shrine, "store", &first_thumb).await
        );

        // replace
        let res = request
            .patch(&format!("/api/todos/{id}"))
            .multipart(MultipartForm::new().add_part("image", png_part("b.png")))
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let todo: Value = request.get(&format!("/api/todos/{id}")).await.json();
        let second = todo["image"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("/attachments/store/")
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        assert_ne!(first, second);
        assert!(
            !exists(&shrine, "store", &first).await,
            "replaced file deleted"
        );
        assert!(
            !exists(&shrine, "store", &first_thumb).await,
            "replaced thumbnails deleted"
        );
        assert!(exists(&shrine, "store", &second).await);
        assert_eq!(todo["title"], "t", "other attributes untouched");

        // remove
        let res = request
            .patch(&format!("/api/todos/{id}"))
            .multipart(MultipartForm::new().add_text("remove_image", "true"))
            .await;
        let todo: Value = res.json();
        assert!(todo["image"].is_null());
        assert_eq!(todo["image_url"], "/assets/no-image.svg");
        assert!(!exists(&shrine, "store", &second).await);

        // delete the todo: files go away through the background job
        let todo: Value = request
            .patch(&format!("/api/todos/{id}"))
            .multipart(MultipartForm::new().add_part("image", png_part("c.png")))
            .await
            .json();
        let third = todo["image"]["url"]
            .as_str()
            .unwrap()
            .trim_start_matches("/attachments/store/")
            .split('?')
            .next()
            .unwrap()
            .to_owned();
        assert!(exists(&shrine, "store", &third).await);
        assert_eq!(
            request
                .delete(&format!("/api/todos/{id}"))
                .await
                .status_code(),
            200
        );
        assert!(!exists(&shrine, "store", &third).await);
        assert_eq!(
            request.get(&format!("/api/todos/{id}")).await.status_code(),
            404
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn demo_page_and_placeholder_are_served() {
    request::<App, _, _>(|request, _ctx| async move {
        let page = request.get("/").await;
        assert_eq!(page.status_code(), 200);
        assert!(page.text().contains("loco_shrine"));
        assert_eq!(
            request
                .get("/assets/no-image.svg")
                .await
                .header("content-type"),
            "image/svg+xml"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn client_supplied_metadata_of_cached_files_is_not_trusted() {
    request::<App, _, _>(|request, ctx| async move {
        let auth = auth_header(&init_user_login(&request, &ctx).await.token);
        // a text file, uploaded straight to the cache under a .png name
        let fake = Part::bytes(b"just text".to_vec())
            .file_name("fake.png")
            .mime_type("image/png");
        let up: Value = request
            .post("/api/uploads")
            .add_header(auth.0.clone(), auth.1.clone())
            .multipart(MultipartForm::new().add_part("file", fake))
            .await
            .json();
        // the browser claims it is a PNG (as it would after a presigned upload)
        let forged = serde_json::json!({
            "id": up["id"], "storage": "cache",
            "metadata": {"filename": "fake.png", "size": 9, "mime_type": "image/png"}
        });
        let res = request
            .post("/api/todos")
            .multipart(
                MultipartForm::new()
                    .add_text("title", "forged")
                    .add_text("image_data", forged.to_string()),
            )
            .await;
        assert_eq!(res.status_code(), 400, "{}", res.text());
        assert!(res.text().contains("must be of allowed type"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn uploads_need_a_jwt_and_downloads_need_a_signed_url() {
    request::<App, _, _>(|request, ctx| async move {
        let form = || MultipartForm::new().add_part("file", png_part("a.png"));

        // no token / bad token
        let res = request.post("/api/uploads").multipart(form()).await;
        assert_eq!(res.status_code(), 401);
        let res = request
            .post("/api/uploads")
            .add_header("authorization", "Bearer not-a-token")
            .multipart(form())
            .await;
        assert_eq!(res.status_code(), 401);
        assert_eq!(
            request
                .get("/api/presign?filename=a.png")
                .await
                .status_code(),
            401
        );

        // with a token: uploaded, and the response has a signed preview URL
        let auth = auth_header(&init_user_login(&request, &ctx).await.token);
        let res = request
            .post("/api/uploads")
            .add_header(auth.0.clone(), auth.1.clone())
            .multipart(form())
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        let up: Value = res.json();
        let url = up["url"].as_str().unwrap().to_owned();
        assert!(
            url.contains("signature=") && url.contains("expires_at="),
            "{url}"
        );
        assert_eq!(request.get(&url).await.status_code(), 200);

        // unsigned, tampered, or another file's signature => 403
        let bare = url.split('?').next().unwrap();
        assert_eq!(request.get(bare).await.status_code(), 403);
        let tampered = url.replacen("signature=", "signature=0", 1);
        assert_eq!(request.get(&tampered).await.status_code(), 403);
        let other = bare.replace(up["id"].as_str().unwrap(), "other.png");
        let query = url.split_once('?').unwrap().1;
        assert_eq!(
            request.get(&format!("{other}?{query}")).await.status_code(),
            403
        );
        assert_eq!(
            request.get("/api/todos").await.status_code(),
            200,
            "todos API itself is not gated"
        );
    })
    .await;
}

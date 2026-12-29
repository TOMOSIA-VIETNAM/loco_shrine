//! Todos with an image attachment, built on `loco_shrine`.

use axum::http::{HeaderMap, Method, StatusCode, Uri};
use loco_rs::prelude::*;
use loco_shrine::{
    plugins::{
        download_endpoint, presign_endpoint,
        upload_endpoint::{HttpError, UploadEndpoint},
        Authorizer, RequestHead,
    },
    Assign, Context, ShrineExt, Upload,
};

use crate::{
    initializers::shrine::Policy,
    models::{
        todos::{self, TodoParams},
        users,
    },
    views::todos::{file_url, TodoResponse},
};

fn policy(ctx: &AppContext) -> Result<Policy> {
    ctx.shared_store
        .get::<Policy>()
        .ok_or_else(|| Error::string("shrine policy isn't registered"))
}

/// Authorization hook for the upload / presign endpoints (the equivalent of
/// Shrine's `upload_context`). With `settings.shrine.require_auth` the request
/// must carry a valid JWT of an existing user, whose `pid` becomes the upload
/// context user (cache files live under `users/<pid>/`). Without it uploads
/// are anonymous.
fn authorizer(ctx: &AppContext, require_auth: bool) -> Authorizer {
    let ctx = ctx.clone();
    Authorizer::new(move |head: RequestHead| {
        let ctx = ctx.clone();
        async move {
            if !require_auth {
                return Ok(Context::new());
            }
            let token = head
                .headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .ok_or_else(|| HttpError::unauthorized("missing bearer token"))?;
            let secret = &ctx
                .config
                .get_jwt_config()
                .map_err(|_| {
                    HttpError::new(StatusCode::INTERNAL_SERVER_ERROR, "jwt not configured")
                })?
                .secret;
            let claims = loco_rs::auth::jwt::JWT::new(secret)
                .validate(token)
                .map_err(|_| HttpError::unauthorized("invalid token"))?;
            let user = users::Model::find_by_claims_key(&ctx.db, &claims.claims.pid)
                .await
                .map_err(|_| HttpError::unauthorized("unknown user"))?;
            Ok(Context::new().user(user.pid.to_string()))
        }
    })
}

/// Reads `title`, `completed`, `remove_image` and the image from a multipart
/// form. The image is either a file (`image`, uploaded now) or the JSON of a
/// file that was uploaded earlier through `/api/uploads` (`image_data` hidden
/// field, or a text `image` field).
async fn parse_form(mut multipart: Multipart) -> Result<TodoParams> {
    let mut params = TodoParams::default();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| Error::BadRequest(e.body_text()))?
    {
        let name = field.name().unwrap_or_default().to_owned();
        let filename = field.file_name().map(str::to_owned);
        let content_type = field.content_type().map(str::to_owned);
        match (name.as_str(), filename) {
            ("image", Some(filename)) => {
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| Error::BadRequest(e.body_text()))?;
                if !data.is_empty() {
                    params.image = Some(Assign::Upload(Upload {
                        data,
                        filename: Some(filename),
                        content_type,
                    }));
                }
            }
            ("image" | "image_data", None) => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| Error::BadRequest(e.body_text()))?;
                if !text.trim().is_empty() {
                    params.image = Some(Assign::Cached(text));
                }
            }
            ("title", _) => {
                params.title = Some(
                    field
                        .text()
                        .await
                        .map_err(|e| Error::BadRequest(e.body_text()))?,
                )
            }
            ("completed", _) => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| Error::BadRequest(e.body_text()))?;
                params.completed = Some(matches!(text.as_str(), "true" | "1" | "on"));
            }
            ("remove_image", _) => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| Error::BadRequest(e.body_text()))?;
                params.remove_image = matches!(text.as_str(), "true" | "1" | "on");
            }
            _ => {}
        }
    }
    Ok(params)
}

#[debug_handler]
async fn list(State(ctx): State<AppContext>) -> Result<Response> {
    let shrine = ctx.shrine()?;
    let signer = policy(&ctx)?.signer;
    let todos = todos::Model::recent(&ctx.db).await?;
    format::json(TodoResponse::build_all(&todos, &shrine, signer.as_ref()).await?)
}

#[debug_handler]
async fn show(Path(id): Path<i64>, State(ctx): State<AppContext>) -> Result<Response> {
    let todo = todos::Model::find_by_id(&ctx.db, id).await?;
    let signer = policy(&ctx)?.signer;
    format::json(TodoResponse::build(&todo, &ctx.shrine()?, signer.as_ref()).await?)
}

#[debug_handler]
async fn create(State(ctx): State<AppContext>, multipart: Multipart) -> Result<Response> {
    let shrine = ctx.shrine()?;
    let params = parse_form(multipart).await?;
    let todo = todos::Model::create_with(&ctx, &shrine, params).await?;
    let signer = policy(&ctx)?.signer;
    format::json(TodoResponse::build(&todo, &shrine, signer.as_ref()).await?)
}

#[debug_handler]
async fn update(
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    multipart: Multipart,
) -> Result<Response> {
    let shrine = ctx.shrine()?;
    let params = parse_form(multipart).await?;
    let todo = todos::Model::find_by_id(&ctx.db, id).await?;
    let todo = todo.update_with(&ctx, &shrine, params).await?;
    let signer = policy(&ctx)?.signer;
    format::json(TodoResponse::build(&todo, &shrine, signer.as_ref()).await?)
}

#[debug_handler]
async fn remove(Path(id): Path<i64>, State(ctx): State<AppContext>) -> Result<Response> {
    todos::Model::find_by_id(&ctx.db, id)
        .await?
        .destroy_with(&ctx)
        .await?;
    format::empty()
}

/// Direct upload to the cache. A custom handler around
/// `UploadEndpoint::handle` so the response also carries a `url` to preview
/// the file (signed when URL signing is on).
#[debug_handler]
async fn upload(
    State(ctx): State<AppContext>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    multipart: Multipart,
) -> Result<Response> {
    let shrine = ctx.shrine()?;
    let policy = policy(&ctx)?;
    let context = authorizer(&ctx, policy.require_auth)
        .authorize(RequestHead {
            method,
            uri,
            headers,
        })
        .await
        .map_err(|e| match e.status {
            StatusCode::UNAUTHORIZED => Error::Unauthorized(e.message),
            StatusCode::FORBIDDEN => Error::Unauthorized(e.message),
            _ => Error::BadRequest(e.message),
        })?;
    let endpoint = UploadEndpoint {
        max_size: Some(5 * 1024 * 1024),
        ..UploadEndpoint::default()
    };
    let mut data = endpoint
        .handle_with(&shrine, multipart, context)
        .await
        .map_err(|e| Error::BadRequest(e.message))?;
    let file = shrine.uploaded_file(&data)?;
    data["url"] = file_url(&file, policy.signer.as_ref()).into();
    format::json(data)
}

#[debug_handler]
async fn index() -> Result<Response> {
    format::html(include_str!("../../assets/index.html"))
}

#[debug_handler]
async fn uppy() -> Result<Response> {
    format::html(include_str!("../../assets/uppy.html"))
}

#[debug_handler]
async fn placeholder() -> Result<Response> {
    axum::http::Response::builder()
        .header("content-type", "image/svg+xml")
        .body(axum::body::Body::from(include_str!(
            "../../assets/no-image.svg"
        )))
        .map_err(|e| Error::Message(e.to_string()))
}

/// `/` demo page, `/api/todos` CRUD, `/api/uploads` + `/api/presign` direct
/// uploads (JWT protected when `require_auth`), `/attachments/...` downloads
/// (signed URLs when `url_secret` is set).
pub fn routes(ctx: &AppContext) -> Routes {
    let shrine = ctx
        .shrine()
        .expect("Shrine is registered in App::after_context");
    let policy = policy(ctx).expect("Shrine policy is registered in App::after_context");

    let direct_uploads = Routes::new()
        .add("/api/uploads", post(upload))
        // S3 only: `{method, url, headers, fields, id, storage}` for Uppy's AwsS3 plugin
        .add(
            "/api/presign",
            presign_endpoint::handler_with(
                shrine.clone(),
                None,
                Some(authorizer(ctx, policy.require_auth)),
            ),
        );

    let storages = vec!["cache".to_owned(), "store".to_owned()];
    let downloads = match policy.signer {
        Some(signer) => download_endpoint::handler_signed(shrine, storages, signer),
        None => download_endpoint::handler(shrine, storages),
    };

    Routes::new()
        .add("/", get(index))
        .add("/uppy", get(uppy))
        .add("/assets/no-image.svg", get(placeholder))
        .add("/attachments/{storage}/{*id}", downloads)
        .add("/api/todos", get(list))
        .add("/api/todos", post(create))
        .add("/api/todos/{id}", get(show))
        .add("/api/todos/{id}", patch(update))
        .add("/api/todos/{id}", delete(remove))
        .merge(direct_uploads)
}

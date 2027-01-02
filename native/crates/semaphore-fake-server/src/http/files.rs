//! Files: downloads, thumbnails, uploads, attachments and the stand-in link-preview images.

use super::{invalid, json_response};
use crate::messages;
use crate::{Inner, lock, png};
use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use futures_util::StreamExt as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route(
            "/api/file-upload",
            // axum's 2 MB default would refuse any real attachment.
            post(upload_file).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/messages/{id}/attachments", post(add_attachment))
        .route("/__fixtures/{name}", get(fixture_image))
        .route("/api/file/{id}", get(get_file))
        .route("/api/file/{id}/metadata", get(get_file_metadata))
        .route("/api/file/{id}/thumbnail", get(get_file_thumbnail))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("POST", "/api/file-upload") => "FileUploadController_uploadFile",
        ("POST", "/api/messages/{id}/attachments") => "MessagesController_addAttachment",
        // Not the backend's: a stand-in third-party site, recorded so a test can see it was asked.
        ("GET", "/__fixtures/{name}") => "Fixture_image",
        ("GET", "/api/file/{id}") => "FileController_getFile",
        ("GET", "/api/file/{id}/metadata") => "FileController_getFileMetadata",
        ("GET", "/api/file/{id}/thumbnail") => "FileController_getFileThumbnail",
        _ => return None,
    })
}

fn image_response(second: bool, id: &str, variant: &str, large: Option<u32>) -> Response {
    let server = if second { ":second" } else { "" };
    let key = format!("{variant}:{id}{server}");
    let bytes = match large {
        Some(side) => png::large_png_for(&key, side),
        None => png::png_for(&key),
    };
    let mut response = Response::new(axum::body::Body::from(bytes));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    response
}

/// An uploaded file as it was sent, or the generated image every other id gets.
fn stored_or_image(inner: &Inner, id: &str, variant: &str) -> Response {
    let stored = lock(&inner.data).files.get(id).cloned();
    match stored {
        Some(file) => {
            let mut response = Response::new(axum::body::Body::from(file.bytes));
            if let Ok(value) = HeaderValue::from_str(&file.mime_type) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response
        }
        None => {
            let large = lock(&inner.faults)
                .large_images
                .filter(|_| variant == "file");
            image_response(inner.scenario.second, id, variant, large)
        }
    }
}

/// Where a message lives: the conversation the backend reads off its row.
enum Conversation {
    Channel(String),
    DmGroup(String),
}

/// The conversation of a stored message, as the backend's `message.channelId` /
/// `message.directMessageGroupId` say.
fn message_context(inner: &Inner, message_id: &str) -> Option<Conversation> {
    let data = lock(&inner.data);
    let message = messages::find_message(&data, message_id)?;
    if let Some(channel) = message.channel_id {
        return Some(Conversation::Channel(channel));
    }
    data.dm_messages
        .iter()
        .find(|(_, rows)| rows.iter().any(|row| row.id == message_id))
        .map(|(group, _)| Conversation::DmGroup(group.clone()))
}

/// Whether the user is in a DM group, as `DirectMessageGroupMember` answers.
fn dm_member(inner: &Inner, group_id: &str, user_id: &str) -> bool {
    crate::social::dm_member_ids(&lock(&inner.data), group_id)
        .is_some_and(|members| members.iter().any(|member| member == user_id))
}

/// The ids of the messages that carry this file as an attachment.
fn messages_carrying(inner: &Inner, file_id: &str) -> Vec<String> {
    let data = lock(&inner.data);
    data.channel_messages
        .values()
        .chain(data.dm_messages.values())
        .chain(data.threads.values())
        .flatten()
        .filter(|message| {
            message
                .attachments
                .iter()
                .any(|attachment| attachment.id == file_id)
        })
        .map(|message| message.id.clone())
        .collect()
}

/// Whether the user may read a message, which is what a clip shared into one needs.
fn reads_message(inner: &Inner, message_id: &str, user_id: &str) -> bool {
    match message_context(inner, message_id) {
        Some(Conversation::Channel(channel)) => crate::admin::can_view(inner, &channel, user_id),
        Some(Conversation::DmGroup(group)) => dm_member(inner, &group, user_id),
        None => false,
    }
}

/// `FileAccessGuard`'s answer for one file, with the backend's status and message when it says no.
///
/// Profile images are public to anyone signed in; a community's assets need its membership; a
/// message's attachment needs the channel viewable or the DM group joined; a replay clip is for
/// its owner, everyone once it is public, or whoever can read a message it was shared into.
/// An id the fake never stored is one of the scenario's pictures, served as the stand-in image
/// to anyone signed in, as it always was.
fn authorize(inner: &Inner, id: &str, headers: &axum::http::HeaderMap) -> Result<(), Response> {
    let file = lock(&inner.data).files.get(id).cloned();
    let Some(file) = file else {
        return Ok(());
    };
    let user = inner.user_of(super::bearer_token(headers));
    let forbidden = |message: &str| inner.error(403, "FORBIDDEN", message, false);
    match file.resource_type.as_str() {
        // `PublicAccessStrategy`: no session needed beyond the route's own bearer.
        "USER_AVATAR" | "USER_BANNER" => Ok(()),
        "COMMUNITY_AVATAR" | "COMMUNITY_BANNER" | "CUSTOM_EMOJI" | "SOUNDBOARD_SOUND" => {
            let Some(community) = file.community_id.as_deref() else {
                // Only the public resource types may go without a resource FK.
                return Err(forbidden("Access denied"));
            };
            if crate::admin::is_member(inner, community, &user) {
                Ok(())
            } else {
                Err(forbidden(
                    "You must be a member of this community to access this file",
                ))
            }
        }
        "MESSAGE_ATTACHMENT" => {
            // The backend reads `File.fileMessageId` and nothing else: a file not attached yet
            // has none, and only the public resource types may go without a resource.
            let Some(message) = file.message_id.clone() else {
                return Err(forbidden("Access denied"));
            };
            match message_context(inner, &message) {
                None => Err(inner.error(404, "NOT_FOUND", "Message not found", false)),
                Some(Conversation::Channel(channel)) => {
                    if crate::admin::can_view(inner, &channel, &user) {
                        Ok(())
                    } else {
                        Err(forbidden(
                            "You must be able to view this channel to access this file",
                        ))
                    }
                }
                Some(Conversation::DmGroup(group)) => {
                    if dm_member(inner, &group, &user) {
                        Ok(())
                    } else {
                        Err(forbidden(
                            "You must be a member of this conversation to access this file",
                        ))
                    }
                }
            }
        }
        "REPLAY_CLIP" => {
            let clip = lock(&inner.calls)
                .clips
                .iter()
                .find(|clip| clip.file_id == id)
                .cloned();
            if clip
                .as_ref()
                .is_some_and(|clip| clip.user_id == user || clip.is_public)
            {
                return Ok(());
            }
            // `ReplayClipAccessStrategy`'s third check: a message the clip was shared into.
            if messages_carrying(inner, id)
                .iter()
                .any(|message| reads_message(inner, message, &user))
            {
                Ok(())
            } else {
                Err(forbidden("Access denied"))
            }
        }
        _ => Err(forbidden("Access denied")),
    }
}

/// `GET /api/file/{id}`, with `Range` as the backend's `FileController.getFile` serves it:
/// `bytes=start-end` or `bytes=start-` answers 206 with `Content-Range` (the end clamped to the
/// file), a start past the end or after the end answers 416 with `Content-Range: bytes */size`,
/// and anything else in `Range` is ignored (the whole file, 200). Every answer says
/// `Accept-Ranges: bytes`.
async fn get_file(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    if let Err(refusal) = authorize(&inner, &id, &headers) {
        return refusal;
    }
    let mut response = stored_or_image(&inner, &id, "file");
    response
        .headers_mut()
        .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Some(etag) = file_etag(&inner, &id)
        && let Ok(value) = HeaderValue::from_str(&etag)
    {
        response.headers_mut().insert(header::ETAG, value);
    }
    let range = if inner.ignores_file_range() {
        None
    } else {
        headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_range)
    };
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return Response::from_parts(parts, axum::body::Body::empty());
    };
    let size = bytes.len() as u64;
    let mut response = Response::from_parts(parts, axum::body::Body::empty());
    let body = match range {
        None => bytes,
        Some((start, end)) => {
            if start >= size || end.is_some_and(|end| start > end) {
                *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
                if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
                    response.headers_mut().insert(header::CONTENT_RANGE, value);
                }
                return response;
            }
            let end = end.unwrap_or(size - 1).min(size - 1);
            let slice = bytes.slice(start as usize..=end as usize);
            *response.status_mut() = StatusCode::PARTIAL_CONTENT;
            if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
                response.headers_mut().insert(header::CONTENT_RANGE, value);
            }
            slice
        }
    };
    let length = body.len() as u64;
    if let Ok(value) = HeaderValue::from_str(&length.to_string()) {
        response.headers_mut().insert(header::CONTENT_LENGTH, value);
    }
    if let Some(after) = inner.take_file_cut().filter(|after| *after < length) {
        let head = body.slice(..after as usize);
        let stream = futures_util::stream::once(async move { Ok::<Bytes, std::io::Error>(head) })
            .chain(futures_util::stream::once(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionReset,
                    "cut",
                ))
            }));
        *response.body_mut() = axum::body::Body::from_stream(stream);
    } else {
        *response.body_mut() = axum::body::Body::from(body);
    }
    response
}

/// The file's ETag, changed whenever `replace_file` changes its bytes.
fn file_etag(inner: &Inner, id: &str) -> Option<String> {
    let stored = lock(&inner.data).files.contains_key(id);
    if !stored {
        return None;
    }
    let version = lock(&inner.file_versions).get(id).copied().unwrap_or(0);
    Some(format!("\"file-{id}-{version}\""))
}

/// `bytes` answered as Express's `sendFile` answers `Range` (the snapshot route): no or an
/// unreadable `Range` is the whole file (200); `bytes=start-end` or `bytes=start-` is 206 with
/// `Content-Range`, the end clamped; a start past the end is 416. `Accept-Ranges: bytes` always.
pub(super) fn ranged(bytes: &'static [u8], range: Option<&str>) -> Response {
    let size = bytes.len() as u64;
    let mut response = Response::new(axum::body::Body::empty());
    response
        .headers_mut()
        .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    let Some((start, end)) = range.and_then(parse_range) else {
        *response.body_mut() = axum::body::Body::from(bytes);
        return response;
    };
    if start >= size || end.is_some_and(|end| start > end) {
        *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        return response;
    }
    let end = end.unwrap_or(size - 1).min(size - 1);
    *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
        response.headers_mut().insert(header::CONTENT_RANGE, value);
    }
    *response.body_mut() = axum::body::Body::from(&bytes[start as usize..=end as usize]);
    response
}

/// `bytes=start-end` or `bytes=start-`, as the backend's regex `bytes=(\d+)-(\d*)` reads it.
fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start = start.parse().ok()?;
    let end = if end.is_empty() {
        None
    } else {
        Some(end.parse().ok()?)
    };
    Some((start, end))
}

async fn get_file_thumbnail(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    if let Err(refusal) = authorize(&inner, &id, &headers) {
        return refusal;
    }
    let (stored, thumbnail) = {
        let data = lock(&inner.data);
        match data.files.get(&id) {
            Some(file) => (true, file.thumbnail.clone()),
            None => (false, None),
        }
    };
    if !stored {
        // Every id the fake never stored gets the generated image the file route stands in with.
        return image_response(inner.scenario.second, &id, "thumbnail", None);
    }
    let Some(thumbnail) = thumbnail else {
        return inner.error(
            404,
            "NOT_FOUND",
            "No thumbnail available for this file",
            false,
        );
    };
    let mut response = Response::new(axum::body::Body::from(thumbnail));
    // The backend's thumbnail is a JPEG. This build has only the PNG codec, so the fake
    // produces PNGs and says so.
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    response.headers_mut().insert(
        header::HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("cross-origin"),
    );
    response
}

/// `GET /api/file/{id}/metadata`: the `FileMetadataResponseDto` the backend builds.
async fn get_file_metadata(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    if let Err(refusal) = authorize(&inner, &id, &headers) {
        return refusal;
    }
    let stored = {
        let data = lock(&inner.data);
        data.files.get(&id).map(|file| {
            (
                file.filename.clone(),
                file.mime_type.clone(),
                file.bytes.len(),
                file.width,
                file.height,
                file.has_thumbnail(),
            )
        })
    };
    let Some((filename, mime_type, size, width, height, has_thumbnail)) = stored else {
        return inner.error(404, "NOT_FOUND", "File not found", false);
    };
    json_response(
        StatusCode::OK,
        json!({
            "id": id,
            "filename": filename,
            "mimeType": mime_type,
            "fileType": messages::file_type_for(&mime_type).as_str(),
            "size": size,
            "hasThumbnail": has_thumbnail,
            "width": width,
            "height": height,
        }),
    )
}

/// A real animated GIF (200x150, four frames of 100 ms, looping, 5 KB) for every `*.gif` fixture
/// name: the GIF service's media and previews (`gifs.rs`) and any GIF a script posts. The app then
/// decodes, budgets and animates a GIF as it would one from the real service. Made once with
/// Pillow; any small animated GIF of the same size does.
const ANIMATED_GIF: &[u8] = include_bytes!("../../fixtures/animated.gif");

/// `GET /__fixtures/{name}`: unauthenticated images at a plain URL, standing in for a third-party
/// site: the animated GIF for a `.gif` name, else a generated PNG (a link preview's picture).
async fn fixture_image(Path(name): Path<String>) -> Response {
    if name.to_ascii_lowercase().ends_with(".gif") {
        let mut response = Response::new(axum::body::Body::from(ANIMATED_GIF));
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/gif"));
        return response;
    }
    image_response(false, &name, "fixture", None)
}

async fn digest(
    mut field: axum::extract::multipart::Field<'_>,
    filename: &str,
) -> Result<crate::UploadDigest, axum::extract::multipart::MultipartError> {
    let (mut hash, mut size) = (Sha256::new(), 0u64);
    while let Some(chunk) = field.chunk().await? {
        size += chunk.len() as u64;
        hash.update(&chunk);
    }
    Ok(crate::UploadDigest {
        filename: filename.to_owned(),
        size,
        sha256: hash.finalize().into(),
    })
}

/// `POST /api/file-upload`: keeps the file and answers with its record. The id is a UUID, as the
/// attach call's DTO requires.
async fn upload_file(
    State(inner): State<Arc<Inner>>,
    headers: axum::http::HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> Response {
    let (mut file, mut resource_type, mut resource_id) = (None, None, None);
    let counting = inner.count_uploads.load(Ordering::Relaxed);
    let mut counted = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        match field.name().unwrap_or_default() {
            "file" => {
                let filename = field.file_name().unwrap_or("file").to_owned();
                let mime_type = field
                    .content_type()
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                let received = if counting {
                    digest(field, &filename).await.map(|digest| {
                        counted = Some(digest);
                        Default::default()
                    })
                } else {
                    field.bytes().await
                };
                match received {
                    Ok(bytes) => {
                        file = Some(crate::StoredFile {
                            uploaded_by: String::new(),
                            resource_type: String::new(),
                            community_id: None,
                            message_id: None,
                            filename,
                            mime_type,
                            bytes: bytes.to_vec(),
                            width: None,
                            height: None,
                            thumbnail: None,
                        });
                    }
                    Err(_) => return invalid("the file didn't arrive whole"),
                }
            }
            "resourceType" => resource_type = field.text().await.ok(),
            "resourceId" => resource_id = field.text().await.ok(),
            _ => {}
        }
    }
    let (Some(mut file), Some(resource_type)) = (file, resource_type) else {
        return invalid("file and resourceType are required");
    };
    let size = counted
        .as_ref()
        .map_or(file.bytes.len() as u64, |digest| digest.size);
    if let Some(digest) = counted {
        lock(&inner.upload_digests).push(digest);
    }
    // `ReplayClipValidationStrategy` and the server's "Max file size".
    if resource_type == "REPLAY_CLIP" {
        if file.mime_type != "video/mp4" {
            return inner.error(422, "VALIDATION_FAILED", "A clip is an MP4 video.", false);
        }
        let limit = lock(&inner.accounts)
            .public_settings
            .get("maxFileSizeBytes")
            .and_then(Value::as_u64)
            .unwrap_or(10 * 1024 * 1024);
        if size > limit {
            return inner.error(413, "PAYLOAD_TOO_LARGE", "File too large", false);
        }
    }
    let uploader = inner.user_of(super::bearer_token(&headers));
    file.uploaded_by = uploader.clone();
    file.resource_type = resource_type.clone();
    // `FileUploadService.mapResourceIdToTypedColumn`: the typed FK a resource id lands in.
    let resource_id = resource_id.filter(|id| !id.is_empty());
    let (file_user_id, file_community_id, file_message_id) = match resource_type.as_str() {
        "USER_AVATAR" | "USER_BANNER" | "REPLAY_CLIP" => (resource_id.clone(), None, None),
        "COMMUNITY_AVATAR" | "COMMUNITY_BANNER" | "CUSTOM_EMOJI" | "SOUNDBOARD_SOUND" => {
            (None, resource_id.clone(), None)
        }
        "MESSAGE_ATTACHMENT" => (None, None, resource_id.clone()),
        _ => (None, None, None),
    };
    file.community_id = file_community_id.clone();
    file.message_id = file_message_id.clone();
    // `MediaDimensionsService.read` then `ThumbnailService.generateImageThumbnail`: best-effort,
    // and only raster images are measured (videos keep the nulls the fake always gave them).
    let dimensions = crate::media::dimensions(&file.mime_type, &file.bytes);
    file.width = dimensions.map(|(width, _)| i64::from(width));
    file.height = dimensions.map(|(_, height)| i64::from(height));
    file.thumbnail = dimensions
        .filter(|dimensions| crate::media::wants_thumbnail(&file.mime_type, Some(*dimensions)))
        .and_then(|dimensions| crate::media::thumbnail(&file.bytes, dimensions));
    // Deterministic, so a run's screenshots and logs repeat: the nth upload's id is always the same.
    let next = lock(&inner.data).files.len() as u128 + 1;
    let id = uuid::Uuid::from_u128(0x0000_f11e_0000_4000_8000_0000_0000_0000 | next).to_string();
    let file_type = messages::file_type_for(&file.mime_type)
        .as_str()
        .into_owned();
    let record = json!({
        "id": id, "checksum": "fake", "deletedAt": null, "fileCommunityId": file_community_id,
        "fileMessageId": file_message_id, "fileType": file_type, "fileUserId": file_user_id,
        "filename": file.filename, "mimeType": file.mime_type, "resourceType": resource_type,
        "size": size, "storageType": "LOCAL",
        "hasThumbnail": file.has_thumbnail(), "height": file.height, "width": file.width,
        "uploadedAt": inner.now(), "uploadedById": uploader,
    });
    lock(&inner.data).files.insert(id, file);
    json_response(StatusCode::CREATED, record)
}

/// `POST /api/messages/{id}/attachments`: attaches an uploaded file, or with none releases a
/// pending slot, then tells the room, as the real controller does.
async fn add_attachment(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let file_id = request
        .get("fileId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // Only releasing a pending slot brings nothing readable.
    if file_id.is_some()
        && let Err(refusal) = crate::e2ee::chat::takes_content(&inner, &id)
    {
        return super::e2ee::refusal_response(&inner, refusal);
    }
    match messages::add_attachment(&inner, &id, file_id.as_deref()) {
        Some(message) => json_response(
            StatusCode::CREATED,
            serde_json::to_value(message).expect("a message serializes"),
        ),
        None => inner.error(404, "NOT_FOUND", "No such message or file", false),
    }
}

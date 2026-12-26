//! The replay buffer and the clip library (W4), as `LivekitController`'s replay and clip routes
//! answer. The state and the rules are in `calls.rs`.

use super::{invalid, json_response, parse};
use crate::calls::{self, Refusal};
use crate::{Inner, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/livekit/replay/start", post(start))
        .route("/api/livekit/replay/stop", post(stop))
        .route("/api/livekit/replay/session-info", get(session_info))
        .route(
            "/api/livekit/replay/preview/snapshot",
            post(create_snapshot),
        )
        .route(
            "/api/livekit/replay/preview/snapshot/{snapshotId}",
            get(snapshot),
        )
        .route("/api/livekit/replay/capture-async", post(capture_async))
        .route("/api/livekit/replay/capture", post(capture))
        .route("/api/livekit/replay/stream", get(stream))
        .route("/api/livekit/clips", get(my_clips).post(register_clip))
        .route("/api/livekit/clips/user/{userId}", get(user_clips))
        .route(
            "/api/livekit/clips/{clipId}",
            put(update_clip).delete(delete_clip),
        )
        .route("/api/livekit/clips/{clipId}/share", post(share_clip))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("POST", "/api/livekit/replay/start") => "LivekitController_startReplayBuffer",
        ("POST", "/api/livekit/replay/stop") => "LivekitController_stopReplayBuffer",
        ("GET", "/api/livekit/replay/session-info") => "LivekitController_getSessionInfo",
        ("POST", "/api/livekit/replay/preview/snapshot") => {
            "LivekitController_createPreviewSnapshot"
        }
        ("GET", "/api/livekit/replay/preview/snapshot/{snapshotId}") => {
            "LivekitController_getPreviewSnapshot"
        }
        ("POST", "/api/livekit/replay/capture-async") => "LivekitController_captureReplayAsync",
        ("POST", "/api/livekit/replay/capture") => "LivekitController_captureReplay",
        ("GET", "/api/livekit/replay/stream") => "LivekitController_streamReplay",
        ("GET", "/api/livekit/clips") => "LivekitController_getMyClips",
        ("POST", "/api/livekit/clips") => "LivekitController_registerClip",
        ("GET", "/api/livekit/clips/user/{userId}") => "LivekitController_getUserPublicClips",
        ("PUT", "/api/livekit/clips/{clipId}") => "LivekitController_updateClip",
        ("DELETE", "/api/livekit/clips/{clipId}") => "LivekitController_deleteClip",
        ("POST", "/api/livekit/clips/{clipId}/share") => "LivekitController_shareClip",
        _ => return None,
    })
}

fn refused(inner: &Inner, (status, code, message): Refusal) -> Response {
    inner.error(status, code, message, false)
}

fn answer(inner: &Inner, status: StatusCode, result: Result<Value, Refusal>) -> Response {
    match result {
        Ok(body) => json_response(status, body),
        Err(refusal) => refused(inner, refusal),
    }
}

/// `StartReplayBufferDto`: `channelId` a UUID (a scenario's own readable ids pass), and
/// `videoTrackId` a string.
async fn start(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let body = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(channel_id) = body.get("channelId").and_then(Value::as_str) else {
        return invalid("channelId must be a UUID");
    };
    let known = inner.scenario.channel(channel_id).is_some();
    if !crate::social::valid_id(channel_id, known) {
        return invalid("channelId must be a UUID");
    }
    if !body.get("videoTrackId").is_some_and(Value::is_string) {
        return invalid("videoTrackId must be a string");
    }
    let result = calls::start_replay(&inner, channel_id);
    answer(&inner, StatusCode::CREATED, result)
}

async fn stop(State(inner): State<Arc<Inner>>) -> Response {
    let result = calls::stop_replay(&inner);
    answer(&inner, StatusCode::CREATED, result)
}

async fn session_info(State(inner): State<Arc<Inner>>) -> Response {
    json_response(StatusCode::OK, calls::session_info(&inner))
}

async fn create_snapshot(State(inner): State<Arc<Inner>>) -> Response {
    let result = calls::create_snapshot(&inner);
    answer(&inner, StatusCode::CREATED, result)
}

/// `GET replay/preview/snapshot/{snapshotId}`: `ParseUUIDPipe` (400), the caller's snapshot
/// (404), then the MP4 as Express's `sendFile` serves it, `Range` included.
async fn snapshot(
    State(inner): State<Arc<Inner>>,
    Path(snapshot_id): Path<String>,
    headers: axum::http::HeaderMap,
) -> Response {
    if uuid::Uuid::parse_str(&snapshot_id).is_err() {
        return invalid("Validation failed (uuid is expected)");
    }
    let bytes = match calls::snapshot_bytes(&inner, &snapshot_id) {
        Ok(bytes) => bytes,
        Err(refusal) => return refused(&inner, refusal),
    };
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let mut response = super::files::ranged(bytes, range);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    response
}

/// `POST replay/capture-async`: `CaptureReplayDto` as `capture` checks it, then 202 and the job.
async fn capture_async(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let body = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let capture = match calls::parse_capture(&body) {
        Ok(capture) => capture,
        Err(message) => return invalid(&message),
    };
    let result = calls::capture_async(&inner, capture);
    answer(&inner, StatusCode::ACCEPTED, result)
}

async fn capture(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let body = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let capture = match calls::parse_capture(&body) {
        Ok(capture) => capture,
        Err(message) => return invalid(&message),
    };
    let result = calls::capture(&inner, capture);
    answer(&inner, StatusCode::CREATED, result)
}

/// `GET replay/stream` ("Download only"): `StreamReplayDto` takes a range (`startSeconds` and
/// `endSeconds`) or else requires `durationMinutes`, one of 1, 2, 5 or 10 (a query string,
/// converted to a number); then that part as an MP4 attachment, kept nowhere.
async fn stream(
    State(inner): State<Arc<Inner>>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let value = |name: &str| {
        query
            .as_deref()
            .unwrap_or("")
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    let range = value("startSeconds").is_some() && value("endSeconds").is_some();
    let minutes = value("durationMinutes").map(|value| value.parse::<i64>().ok());
    let preset = minutes.is_some_and(|m| m.is_some_and(|m| [1, 2, 5, 10].contains(&m)));
    if !preset && (minutes.is_some() || !range) {
        return invalid("Duration must be 1, 2, 5, or 10 minutes");
    }
    match calls::stream_replay(&inner) {
        Ok(bytes) => {
            let disposition = format!(
                "attachment; filename=\"replay-{}.mp4\"",
                inner.now().as_millisecond()
            );
            (
                [
                    (header::CONTENT_TYPE, HeaderValue::from_static("video/mp4")),
                    (
                        header::CONTENT_DISPOSITION,
                        HeaderValue::from_str(&disposition)
                            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
                    ),
                ],
                bytes,
            )
                .into_response()
        }
        Err(refusal) => refused(&inner, refusal),
    }
}

async fn my_clips(State(inner): State<Arc<Inner>>) -> Response {
    let me = inner.scenario.me.id.clone();
    json_response(StatusCode::OK, calls::clips_of(&inner, &me, false))
}

async fn register_clip(
    State(inner): State<Arc<Inner>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Ok(body) = serde_json::from_slice::<calls::Register>(&body) else {
        return super::invalid("not a RegisterClipDto");
    };
    // A server from before clips the app made has no such route.
    if lock(&inner.accounts).old_server {
        return inner.error(404, "NOT_FOUND", "Cannot POST /api/livekit/clips", false);
    }
    let user = inner.user_of(super::bearer_token(&headers));
    match calls::register_clip(&inner, &user, &body) {
        Ok(_) if calls::loses_clip_answer(&inner) => {
            inner.error(502, "INTERNAL", "Bad gateway", true)
        }
        Ok((clip, message_id, not_posted)) => {
            let mut answer = calls::clip_json(&clip);
            if let Some(object) = answer.as_object_mut() {
                for (key, value) in [("messageId", message_id), ("notPosted", not_posted)] {
                    if let Some(value) = value {
                        object.insert(key.to_owned(), value.into());
                    }
                }
            }
            json_response(StatusCode::CREATED, answer)
        }
        Err((status, code, message)) => inner.error(status, code, message, false),
    }
}

async fn user_clips(State(inner): State<Arc<Inner>>, Path(user_id): Path<String>) -> Response {
    json_response(StatusCode::OK, calls::clips_of(&inner, &user_id, true))
}

/// `UpdateClipDto`: `isPublic`, optional, a boolean; `name`, optional, 1 to 100 characters.
async fn update_clip(
    State(inner): State<Arc<Inner>>,
    Path(clip_id): Path<String>,
    body: Bytes,
) -> Response {
    let body = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let is_public = match body.get("isPublic") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return invalid("isPublic must be a boolean value"),
    };
    let name = match body.get("name") {
        None => None,
        Some(Value::String(name)) if (1..=100).contains(&name.trim().chars().count()) => {
            Some(name.trim().to_owned())
        }
        Some(_) => return invalid("name must not be empty"),
    };
    let result = calls::update_clip(&inner, &clip_id, is_public, name);
    answer(&inner, StatusCode::OK, result)
}

async fn delete_clip(State(inner): State<Arc<Inner>>, Path(clip_id): Path<String>) -> Response {
    let result = calls::delete_clip(&inner, &clip_id).map(|()| json!({ "success": true }));
    answer(&inner, StatusCode::OK, result)
}

/// `ShareClipDto`: `destination` `channel` or `dm`, and that destination's target a UUID.
async fn share_clip(
    State(inner): State<Arc<Inner>>,
    Path(clip_id): Path<String>,
    body: Bytes,
) -> Response {
    let body = match parse(&body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(destination) = body
        .get("destination")
        .and_then(Value::as_str)
        .filter(|destination| ["channel", "dm"].contains(destination))
    else {
        return invalid("Destination must be channel or dm");
    };
    let field = if destination == "channel" {
        "targetChannelId"
    } else {
        "targetDirectMessageGroupId"
    };
    let target = body.get(field).and_then(Value::as_str);
    if !target.is_some_and(|id| id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()) {
        return invalid(&format!("{field} must be a UUID"));
    }
    let (channel, dm) = if destination == "channel" {
        (target, None)
    } else {
        (None, target)
    };
    let result = calls::share_clip(&inner, &clip_id, destination, channel, dm);
    answer(&inner, StatusCode::CREATED, result)
}

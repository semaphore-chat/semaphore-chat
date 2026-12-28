//! The REST surface: axum routes, the bearer gate, fault injection and recording.
//!
//! Each area has its own file with its routes and their `operationId`s; they are merged here.

// Axum error responses are themselves `Response`s; boxing them for every small
// parse helper would only make the handlers harder to read.
#![allow(clippy::result_large_err)]

mod account;
mod admin_content;
mod admin_storage;
mod admin_users;
mod communities;
mod community_admin;
mod control_ids;
mod device_link;
mod dms;
mod e2ee;
mod files;
mod gifs;
mod instance_admin;
mod instance_roles;
mod messages;
mod moderation;
mod notify;
mod onboarding;
mod push;
mod receipts;
mod replay;
mod roles;
mod search;
mod session;
mod social;
mod soundboard;
mod threads;
mod voice;

use crate::messages::SendFailure;
use crate::{Inner, error_body, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{MatchedPath, Path, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use futures_util::StreamExt;
use semaphore_wire::enums::PresenceStatus;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

pub(crate) use control_ids::ControlIds;
pub(crate) use device_link::DeviceLinks;
pub(crate) use soundboard::{seed_files as seed_sound_files, sound_ids};

pub(crate) fn router(inner: Arc<Inner>) -> Router {
    Router::new()
        .merge(session::routes())
        .merge(device_link::routes())
        .merge(e2ee::routes())
        .merge(communities::routes())
        .merge(messages::routes())
        .merge(voice::routes())
        .merge(files::routes())
        .merge(moderation::routes())
        .merge(threads::routes())
        .merge(search::routes())
        .merge(dms::routes())
        .merge(social::routes())
        .merge(notify::routes())
        .merge(push::routes())
        .merge(account::routes())
        .merge(onboarding::routes())
        .merge(receipts::routes())
        .merge(replay::routes())
        .merge(soundboard::routes())
        .merge(community_admin::routes())
        .merge(roles::routes())
        // W6 and W7.
        .merge(instance_admin::routes())
        .merge(admin_users::routes())
        .merge(admin_storage::routes())
        .merge(admin_content::routes())
        .merge(instance_roles::routes())
        .merge(gifs::routes())
        .route("/socket.io/", any(crate::socket::socket_io))
        .route("/__control/{name}", post(control))
        .fallback(not_implemented)
        .layer(middleware::from_fn_with_state(inner.clone(), gate))
        .with_state(inner)
}

fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    session::operation_id(method, route)
        .or_else(|| device_link::operation_id(method, route))
        .or_else(|| e2ee::operation_id(method, route))
        .or_else(|| communities::operation_id(method, route))
        .or_else(|| messages::operation_id(method, route))
        .or_else(|| voice::operation_id(method, route))
        .or_else(|| files::operation_id(method, route))
        .or_else(|| moderation::operation_id(method, route))
        .or_else(|| threads::operation_id(method, route))
        .or_else(|| search::operation_id(method, route))
        .or_else(|| dms::operation_id(method, route))
        .or_else(|| social::operation_id(method, route))
        .or_else(|| notify::operation_id(method, route))
        .or_else(|| push::operation_id(method, route))
        .or_else(|| account::operation_id(method, route))
        .or_else(|| onboarding::operation_id(method, route))
        .or_else(|| receipts::operation_id(method, route))
        .or_else(|| replay::operation_id(method, route))
        .or_else(|| soundboard::operation_id(method, route))
        .or_else(|| community_admin::operation_id(method, route))
        .or_else(|| roles::operation_id(method, route))
        .or_else(|| instance_admin::operation_id(method, route))
        .or_else(|| admin_users::operation_id(method, route))
        .or_else(|| admin_storage::operation_id(method, route))
        .or_else(|| admin_content::operation_id(method, route))
        .or_else(|| instance_roles::operation_id(method, route))
        .or_else(|| gifs::operation_id(method, route))
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
}

fn has_bearer(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|token| !token.trim().is_empty())
        .unwrap_or(false)
}

/// Routes that answer without a session.
fn is_public(operation: Option<&str>) -> bool {
    matches!(
        operation,
        Some(
            "AuthController_login"
                | "AuthController_refresh"
                | "AuthController_redeemDesktopLogin"
                | "DeviceLinkController_claim"
                | "DeviceLinkController_poll"
                | "AuthController_forgotPassword"
                | "AuthController_resetPassword"
                | "UserController_register"
                | "InviteController_getPublicInvite"
                | "OnboardingController_getStatus"
                | "InstanceController_getPublicSettings"
                | "Fixture_image"
                | "VoicePresencePushController_declineDmCall"
        )
    )
}

async fn gate(State(inner): State<Arc<Inner>>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let matched = request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_owned());
    let operation = matched
        .as_deref()
        .and_then(|route| operation_id(&method, route));

    if let Some(fault) = inner.take_route_fault(operation) {
        let response = inner.error_after(
            fault.status,
            &fault.code,
            format!(
                "Injected {} for {}",
                fault.code,
                operation.unwrap_or(path.as_str())
            ),
            false,
            fault.retry_after_ms,
        );
        inner.record_http(
            method.as_str(),
            &path,
            operation,
            response.status().as_u16(),
        );
        return response;
    }

    // A server older than 0.16.0 has no role styles route: not found, token or not.
    if operation == Some("RolesController_getRoleStyles") && lock(&inner.accounts).old_server {
        let response = inner.error(404, "NOT_FOUND", format!("Cannot GET {path}"), false);
        inner.record_http(
            method.as_str(),
            &path,
            operation,
            response.status().as_u16(),
        );
        return response;
    }

    if operation.is_some() && !is_public(operation) && !has_bearer(request.headers()) {
        let response = inner.error(401, "UNAUTHENTICATED", "Missing bearer token", false);
        inner.record_http(
            method.as_str(),
            &path,
            operation,
            response.status().as_u16(),
        );
        return response;
    }

    if operation.is_some()
        && !is_public(operation)
        && let Some(required) = inner.required_access_token()
        && bearer_token(request.headers()) != Some(required.as_str())
    {
        // Read what is being sent first, as the real server and its proxy do: an answer over an
        // unread upload closes the connection, and the client never hears the 401.
        let mut body = request.into_body().into_data_stream();
        if inner.refuse_before_reading.load(Relaxed) {
            // As a server that answers first and reads on: what still arrives is counted.
            let inner = inner.clone();
            tokio::spawn(async move {
                while let Some(Ok(piece)) = body.next().await {
                    inner.refused_bytes.fetch_add(piece.len() as u64, Relaxed);
                }
                inner.refused_ended.store(true, Relaxed);
            });
        } else {
            while let Some(Ok(_)) = body.next().await {}
        }
        let response = inner.error(401, "UNAUTHENTICATED", "Access token expired", false);
        inner.record_http(
            method.as_str(),
            &path,
            operation,
            response.status().as_u16(),
        );
        return response;
    }

    // A session that was revoked: its tokens fail, as the backend's blacklist makes them.
    if operation.is_some()
        && !is_public(operation)
        && let Some(token) = bearer_token(request.headers())
        && inner.token_revoked(token)
    {
        let response = inner.error(401, "UNAUTHENTICATED", "Session revoked", false);
        inner.record_http(
            method.as_str(),
            &path,
            operation,
            response.status().as_u16(),
        );
        return response;
    }

    // A route held to make a loading state observable, before the handler runs and so before the
    // request is recorded as answered.
    if let Some(delay) = inner.route_delay(operation) {
        tokio::time::sleep(delay).await;
    }
    inner.wait_for_release(operation).await;

    // The idle control waits for every request to finish; the control request
    // itself must not count, or it would wait for itself.
    // A guard, so a request dropped mid-way (the client gone) isn't counted for ever.
    let tracked = (!path.starts_with("/__control/")).then(|| inner.track());
    let response = next.run(request).await;
    let response = match operation {
        Some(operation) if inner.lose_answer(operation) => {
            inner.error(502, "INTERNAL", "Bad gateway", true)
        }
        _ => response,
    };
    if let Some(hold) = inner.response_hold(operation) {
        inner.hold_response(hold).await;
    }
    drop(tracked);
    inner.record_http(
        method.as_str(),
        &path,
        operation,
        response.status().as_u16(),
    );
    response
}

async fn not_implemented(method: Method, uri: Uri) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        axum::Json(error_body(
            501,
            "UNKNOWN",
            format!("No fake route for {} {}", method, uri.path()),
            false,
            None,
        )),
    )
        .into_response()
}

fn invalid(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(error_body(
            400,
            "VALIDATION_FAILED",
            message.to_owned(),
            false,
            None,
        )),
    )
        .into_response()
}

fn parse(bytes: &Bytes) -> Result<Value, Response> {
    serde_json::from_slice(bytes).map_err(|_| invalid("The request body is not valid JSON"))
}

fn typed<T: DeserializeOwned>(bytes: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(bytes)
        .map_err(|_| invalid("The request body does not match the contract"))
}

fn json_response(status: StatusCode, body: Value) -> Response {
    (status, axum::Json(body)).into_response()
}

fn page_query(
    query: &HashMap<String, String>,
) -> Result<(usize, Option<String>, String), Response> {
    crate::messages::page_params(query).map_err(|failure| failure_response(&failure))
}

fn limit_query(query: &HashMap<String, String>) -> Result<usize, Response> {
    let limit = match query.get("limit") {
        Some(raw) => raw
            .parse::<usize>()
            .map_err(|_| invalid("limit must be an integer"))?,
        None => 50,
    };
    Ok(limit.min(100))
}

fn failure_response(failure: &SendFailure) -> Response {
    (
        StatusCode::from_u16(failure.status).unwrap_or(StatusCode::BAD_REQUEST),
        axum::Json(error_body(
            failure.status,
            &failure.code,
            failure.message.clone(),
            failure.retryable,
            failure.retry_after_ms,
        )),
    )
        .into_response()
}

async fn control(
    State(inner): State<Arc<Inner>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let run = run_control(inner.clone(), name.clone(), body);
    match headers
        .get(control_ids::CONTROL_ID)
        .and_then(|id| id.to_str().ok())
    {
        Some(id) => inner.control_ids.once(id, &name, run).await,
        None => run.await,
    }
}

async fn run_control(inner: Arc<Inner>, name: String, body: Bytes) -> Response {
    let request: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => return invalid("The control body is not valid JSON"),
        }
    };
    match name.as_str() {
        "emit" => {
            let Some(event) = request.get("event").and_then(Value::as_str) else {
                return invalid("event is required");
            };
            let payload = request.get("payload").cloned().unwrap_or(Value::Null);
            // With a `userId`, only that user's sockets hear it; otherwise every socket.
            match request.get("userId").and_then(Value::as_str) {
                Some(user) => inner.emit_to_user(user, event, payload),
                None => inner.broadcast(event, payload),
            }
        }
        "post_as" | "post_dm_as" => {
            let field = |name: &str| request.get(name).and_then(Value::as_str);
            let target_field = if name == "post_as" {
                "channelId"
            } else {
                "dmGroupId"
            };
            let Some(target) = field(target_field) else {
                return invalid(&format!("{target_field} is required"));
            };
            let author = field("authorId");
            let webhook = match request.get("webhook") {
                Some(value) => match serde_json::from_value(value.clone()) {
                    Ok(webhook) => Some(webhook),
                    Err(_) => return invalid("webhook does not match the contract"),
                },
                None => None,
            };
            if author.is_none() && webhook.is_none() {
                return invalid(&format!(
                    "{target_field}, authorId and text or spans are required"
                ));
            }
            let spans = match request.get("spans") {
                Some(value) => {
                    match serde_json::from_value::<Vec<crate::messages::SendSpan>>(value.clone()) {
                        Ok(spans) if !spans.is_empty() => Some(spans),
                        Ok(_) => return invalid("spans must not be empty"),
                        Err(_) => return invalid("spans does not match the contract"),
                    }
                }
                None => None,
            };
            let Some(text) = field("text").or_else(|| spans.is_some().then_some("")) else {
                return invalid(&format!(
                    "{target_field}, authorId and text or spans are required"
                ));
            };
            if let Some(author) = author
                && inner.scenario.user(author).is_none()
            {
                return invalid("authorId is not a user of the scenario");
            }
            let target = if name == "post_as" {
                crate::messages::PostTarget::Channel(target)
            } else {
                if crate::social::dm_member_ids(&lock(&inner.data), target).is_none() {
                    return invalid("dmGroupId is not a DM of the scenario");
                }
                crate::messages::PostTarget::DirectMessage(target)
            };
            let broadcast = request
                .get("broadcast")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let mention = match field("mentionUserId") {
                Some(user_id) => match inner.scenario.user(user_id) {
                    Some(user) => Some((user.id.clone(), user.username.clone())),
                    None => return invalid("mentionUserId is not a user of the scenario"),
                },
                None => None,
            };
            let extras = crate::messages::PostExtras {
                spans: spans.unwrap_or_default(),
                emoji: request
                    .get("emoji")
                    .and_then(|emoji| {
                        Some((emoji.get("id")?.as_str()?, emoji.get("name")?.as_str()?))
                    })
                    .map(|(id, name)| (id.to_owned(), name.to_owned())),
                link_preview: request.get("linkPreview").cloned(),
                mention,
                webhook,
                ..Default::default()
            };
            let message =
                match crate::messages::post_as(&inner, target, author, text, broadcast, extras) {
                    Ok(message) => message,
                    Err(failure) => return failure_response(&failure),
                };
            return json_response(StatusCode::OK, json!({ "id": message.id }));
        }
        // A reply in a parent's thread from another user, as their socket send would make it.
        "post_thread_reply_as" => {
            let field = |name: &str| request.get(name).and_then(Value::as_str);
            let (Some(parent), Some(author), Some(text)) =
                (field("parentMessageId"), field("authorId"), field("text"))
            else {
                return invalid("parentMessageId, authorId and text are required");
            };
            if inner.scenario.user(author).is_none() {
                return invalid("authorId is not a user of the scenario");
            }
            let broadcast = request
                .get("broadcast")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let message = match crate::messages::post_as(
                &inner,
                crate::messages::PostTarget::Thread(parent),
                Some(author),
                text,
                broadcast,
                Default::default(),
            ) {
                Ok(message) => message,
                Err(failure) => return failure_response(&failure),
            };
            return json_response(StatusCode::OK, json!({ "id": message.id }));
        }
        // W9: another user joins or leaves a voice channel's presence, as their own client's
        // join and leave would (the same presence row, event and audience).
        "voice_join_as" | "voice_leave_as" => {
            let field = |key: &str| request.get(key).and_then(Value::as_str);
            let (Some(channel), Some(user_id)) = (field("channelId"), field("userId")) else {
                return invalid("channelId and userId are required");
            };
            let Some(user) = inner.user_entity(user_id) else {
                return invalid("userId is not a user");
            };
            let result = if name == "voice_join_as" {
                crate::messages::voice_join_as(&inner, channel, &user)
            } else {
                crate::messages::voice_leave_as(&inner, channel, &user.id)
            };
            return json_response(StatusCode::OK, result);
        }
        "friend_request_as" => {
            let Some(from) = request.get("fromId").and_then(Value::as_str) else {
                return invalid("fromId is required");
            };
            let id = request.get("id").and_then(Value::as_str);
            return match crate::social::friend_request_as(&inner, from, id) {
                Ok(id) => json_response(StatusCode::OK, json!({ "id": id })),
                Err(message) => invalid(message),
            };
        }
        // W3's account hooks, as `Server::approve_desktop` and the rest do them for tests.
        "approve_desktop" => {
            let Some(challenge) = request.get("challenge").and_then(Value::as_str) else {
                return invalid("challenge is required");
            };
            let me = inner.scenario.me.id.clone();
            let code = lock(&inner.accounts).approve(challenge, &me, inner.now(), false);
            return json_response(StatusCode::OK, json!({ "code": code }));
        }
        "emit_desktop_sign_in" => {
            let me = inner.scenario.me.id.clone();
            let ip = request.get("ipAddress").and_then(Value::as_str);
            inner.emit_to_user(
                &me,
                "desktopSignIn",
                json!({ "ipAddress": ip, "signedInAt": inner.now() }),
            );
        }
        "seed_invite" => {
            let Some(code) = request.get("code").and_then(Value::as_str) else {
                return invalid("code is required");
            };
            let mut invite = crate::InviteSeed::new(code);
            if let Some(max) = request.get("maxUses").and_then(Value::as_i64) {
                invite.max_uses = Some(max);
            }
            invite.community_ids = request
                .get("communityIds")
                .and_then(Value::as_array)
                .map(|ids| {
                    ids.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            lock(&inner.accounts).invites.push(crate::accounts::Invite {
                code: invite.code,
                uses: invite.uses,
                max_uses: invite.max_uses,
                valid_until: invite.valid_until,
                disabled: invite.disabled,
                created_by: invite.created_by,
                community_ids: invite.community_ids,
            });
        }
        // W3: a reset token for an account, as the mailer's link would carry. `email` picks a
        // registered account; without one, the scenario's own user. `expiresInSeconds` (negative
        // for an expired one) defaults to the backend's hour.
        "reset_token" => {
            use crate::accounts::PasswordReset;
            let token = request
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or("fixture-reset-token");
            let email = request.get("email").and_then(Value::as_str);
            let seconds = request
                .get("expiresInSeconds")
                .and_then(Value::as_i64)
                .unwrap_or(3600);
            let user_id = {
                let accounts = lock(&inner.accounts);
                email
                    .and_then(|email| {
                        accounts
                            .credentials
                            .values()
                            .find(|credential| credential.email.as_deref() == Some(email))
                    })
                    .map(|credential| credential.user_id.clone())
                    .unwrap_or_else(|| inner.scenario.me.id.clone())
            };
            let expires_at = inner.now() + jiff::SignedDuration::from_secs(seconds);
            let mut accounts = lock(&inner.accounts);
            accounts
                .password_resets
                .retain(|reset| reset.token != token);
            accounts.password_resets.push(PasswordReset {
                token: token.to_owned(),
                user_id,
                expires_at,
                used: false,
            });
        }
        "add_session" => {
            let device = request
                .get("deviceName")
                .and_then(Value::as_str)
                .unwrap_or("Another device");
            let ip = request.get("ipAddress").and_then(Value::as_str);
            let me = inner.scenario.me.id.clone();
            let now = inner.now();
            let mut accounts = lock(&inner.accounts);
            let index = accounts.start_session(&me, Some(device), ip, now, None, false);
            // A script names the session it'll click on.
            if let Some(id) = request.get("id").and_then(Value::as_str) {
                accounts.sessions[index].id = id.to_owned();
            }
            let id = accounts.sessions[index].id.clone();
            return json_response(StatusCode::OK, json!({ "id": id }));
        }
        // W9: a read receipt a test plants for another user (or for me on another device). A DM's
        // is announced to the group, as `markReadAndAnnounce` does; a channel's stays private.
        "set_unread" => {
            // How many of a channel's or DM's newest messages the signed-in user hasn't read (and
            // how many mention them), as the next `unread-counts` read says.
            let Some(context) = request.get("contextId").and_then(Value::as_str) else {
                return invalid("contextId is required");
            };
            let count = |name: &str| request.get(name).and_then(Value::as_i64).unwrap_or(0);
            lock(&inner.data).unread.insert(
                context.to_owned(),
                (count("unreadCount"), count("mentionCount")),
            );
        }
        "read_receipt" => {
            let field = |name: &str| request.get(name).and_then(Value::as_str);
            let Some(user) = field("userId") else {
                return invalid("userId is required");
            };
            let Some(context) = field("dmGroupId").or_else(|| field("channelId")) else {
                return invalid("dmGroupId or channelId is required");
            };
            let at = field("at")
                .and_then(|text| text.parse::<jiff::Timestamp>().ok())
                .unwrap_or_else(|| inner.now());
            lock(&inner.data)
                .receipts
                .insert((context.to_owned(), user.to_owned()), at);
            if let Some(dm) = field("dmGroupId") {
                let members =
                    crate::social::dm_member_ids(&lock(&inner.data), dm).unwrap_or_default();
                inner.emit_to_users(
                    &members,
                    "readReceiptUpdated",
                    json!({
                        "channelId": null,
                        "directMessageGroupId": dm,
                        "userId": user,
                        "lastReadMessageId": field("messageId").unwrap_or_default(),
                        "lastReadAt": at,
                    }),
                );
            }
        }
        "onboarding" => {
            lock(&inner.accounts).needs_setup = request
                .get("needsSetup")
                .and_then(Value::as_bool)
                .unwrap_or(true);
        }
        // Uploads are hashed as they arrive and not kept, and read back: a large file's test.
        "count_uploads" => inner.count_uploads.store(
            request
                .get("count")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            std::sync::atomic::Ordering::Relaxed,
        ),
        "upload_digests" => {
            let digests: Vec<Value> = lock(&inner.upload_digests)
                .iter()
                .map(|digest| {
                    let hex: String = digest.sha256.iter().map(|b| format!("{b:02x}")).collect();
                    json!({ "filename": digest.filename, "size": digest.size, "sha256": hex })
                })
                .collect();
            return json_response(StatusCode::OK, json!({ "uploads": digests }));
        }
        // `{ "size": u64 }`: stores a public file of that many bytes (byte `i` is `i % 251`)
        // and answers its `id`, for a large download's test.
        "add_file" => {
            let Some(size) = request.get("size").and_then(Value::as_u64) else {
                return invalid("size is required");
            };
            let id = format!("0000f11e-0000-4000-8000-{size:012x}");
            lock(&inner.data).files.insert(
                id.clone(),
                crate::StoredFile {
                    uploaded_by: String::new(),
                    resource_type: "USER_AVATAR".into(),
                    community_id: None,
                    message_id: None,
                    filename: "large.bin".into(),
                    mime_type: "application/octet-stream".into(),
                    bytes: (0..size).map(|i| (i % 251) as u8).collect(),
                    width: None,
                    height: None,
                    thumbnail: None,
                },
            );
            return json_response(StatusCode::OK, json!({ "id": id }));
        }
        // Signing in with a code, the new device's half (`http::device_link`): a phone reads the
        // newest code, `{ "name"?, "clientType"? }`; then redeems it once it was approved.
        "phone_scans" => {
            let field = |name: &str, or: &str| {
                request
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or(or)
                    .to_owned()
            };
            let (name, kind) = (
                field("name", "Pixel 8"),
                field("clientType", "mobile-native"),
            );
            let now = inner.now();
            if !lock(&inner.accounts)
                .device_links
                .phone_scans(now, &name, &kind)
            {
                return invalid("no code is waiting");
            }
        }
        "phone_signs_in" => {
            if !lock(&inner.accounts).device_links.phone_signs_in() {
                return invalid("no code was approved");
            }
        }
        "public_url" => {
            lock(&inner.accounts).public_url = request
                .get("url")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        "set_encrypted_dms" => {
            let on = request
                .get("on")
                .or_else(|| request.get("encryptedDms"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            lock(&inner.accounts).set_encrypted_dms(on);
        }
        "old_server" => {
            lock(&inner.accounts).old_server =
                request.get("old").and_then(Value::as_bool).unwrap_or(true);
        }
        "public_settings" => {
            let Some(fields) = request.as_object() else {
                return invalid("an object of public settings is required");
            };
            lock(&inner.accounts).public_settings.extend(
                fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        // W4: another user in a DM call, the replay buffer's egress, the clip library and
        // server mutes, as `FakeServer::dm_call_join` and the rest do them for tests.
        "dm_call_join" | "dm_call_leave" => {
            let field = |name: &str| request.get(name).and_then(Value::as_str);
            let (Some(group), Some(user)) = (field("dmGroupId"), field("userId")) else {
                return invalid("dmGroupId and userId are required");
            };
            let members = match crate::calls::dm_members_for(&inner, group, user) {
                Ok(members) => members,
                Err(_) => return invalid("userId is not a member of dmGroupId"),
            };
            if name == "dm_call_join" {
                crate::calls::dm_join(&inner, group, user, &members);
            } else {
                crate::calls::dm_leave(&inner, group, user, &members);
            }
        }
        "server_mute" => {
            let field = |name: &str| request.get(name).and_then(Value::as_str);
            let (Some(channel), Some(user)) = (field("channelId"), field("userId")) else {
                return invalid("channelId and userId are required");
            };
            let mute = request.get("mute").and_then(Value::as_bool).unwrap_or(true);
            crate::calls::set_server_muted(&inner, channel, user, mute);
        }
        "emit_segments_ready" => {
            let segments = request.get("segments").and_then(Value::as_u64).unwrap_or(6) as usize;
            if !crate::calls::segments_ready(&inner, segments) {
                return invalid("no replay buffer is running");
            }
        }
        "emit_replay_failed" | "emit_replay_stopped" => {
            let error = (name == "emit_replay_failed").then(|| {
                request
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("Egress failed")
                    .to_owned()
            });
            if !crate::calls::end_replay(&inner, error) {
                return invalid("no replay buffer is running");
            }
        }
        "seed_clip" => {
            let clip = match crate::calls::seed_clip_from(&inner, &request) {
                Ok(clip) => clip,
                Err(message) => return invalid(message),
            };
            return json_response(StatusCode::OK, crate::calls::clip_json(&clip));
        }
        "join_failures" => {
            let reports = lock(&inner.calls).join_failures.clone();
            return json_response(StatusCode::OK, json!({ "reports": reports }));
        }
        "drop_connections" => {
            inner.close_connections();
        }
        // `{ "on": bool }`: a preview snapshot is being made, so another answers 429.
        "snapshot_busy" => {
            lock(&inner.calls).snapshot_busy =
                request.get("on").and_then(Value::as_bool).unwrap_or(true);
        }
        // `{ "on": bool }`: queued clips wait for `finish_clip_jobs` instead of ending at once.
        "hold_clip_jobs" => {
            lock(&inner.calls).hold_clip_jobs =
                request.get("on").and_then(Value::as_bool).unwrap_or(true);
        }
        // `{ "error"?: string }`: every held clip ends, made (`replayClipReady`) or failed with
        // `error` (`replayClipFailed`). Answers how many.
        "finish_clip_jobs" => {
            let error = request
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let finished = crate::calls::finish_clip_jobs(&inner, error);
            return json_response(StatusCode::OK, json!({ "finished": finished }));
        }
        "refuse_connections" => {
            lock(&inner.faults).refuse_connections = request
                .get("refuse")
                .and_then(Value::as_bool)
                .unwrap_or(true);
        }
        "delay_acks" => {
            let delay = request
                .get("ms")
                .and_then(Value::as_u64)
                .map(std::time::Duration::from_millis);
            lock(&inner.faults).delay_acks = delay;
        }
        // Full files as large originals: `{"side": 2000}`, or `{"side": 0}` for the usual sizes.
        "large_images" => {
            let side = request.get("side").and_then(Value::as_u64).unwrap_or(2000);
            lock(&inner.faults).large_images = (side > 0).then(|| side.min(4096) as u32);
        }
        "drop_acks" => {
            lock(&inner.faults).drop_acks =
                request.get("drop").and_then(Value::as_bool).unwrap_or(true);
        }
        "time_out" => {
            // A moderator's timeout of `userId` in `communityId` for `seconds`, as the timeout
            // route makes it (stored, and `userTimedOut` to the user and the community).
            let (Some(community_id), Some(user_id)) = (
                request.get("communityId").and_then(Value::as_str),
                request.get("userId").and_then(Value::as_str),
            ) else {
                return invalid("communityId and userId are required");
            };
            let seconds = request
                .get("seconds")
                .and_then(Value::as_i64)
                .unwrap_or(600);
            moderation::time_out_for_control(&inner, community_id, user_id, seconds);
        }
        "fail_next_send" => {
            let code = request
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("RATE_LIMITED");
            lock(&inner.faults).fail_next_send = Some(crate::SendFault {
                code: code.to_owned(),
                retryable: request
                    .get("retryable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                retry_after_ms: request.get("retryAfterMs").and_then(Value::as_u64),
            });
        }
        // `{ "reason"?: string }`: registered clips aren't posted, for this reason.
        "clip_not_posted" => {
            lock(&inner.calls).clip_not_posted = request
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        // `{ "count": n }`: that many registrations are done, and their answer is lost (502).
        "lose_clip_answers" => {
            lock(&inner.calls).lose_clip_answers =
                request.get("count").and_then(Value::as_u64).unwrap_or(1) as u32;
        }
        "fail_route" => {
            let Some(operation) = request.get("operationId").and_then(Value::as_str) else {
                return invalid("operationId is required");
            };
            let status = request
                .get("status")
                .and_then(Value::as_u64)
                .unwrap_or(500)
                .min(599) as u16;
            let code = request
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("INTERNAL");
            let retry_after_ms = request.get("retryAfterMs").and_then(Value::as_u64);
            inner.fail_route_with_retry_after(operation, status, code, retry_after_ms);
        }
        "lose_route_answers" => {
            let Some(operation) = request.get("operationId").and_then(Value::as_str) else {
                return invalid("operationId is required");
            };
            let count = request.get("count").and_then(Value::as_u64).unwrap_or(1) as u32;
            inner.lose_route_answers(operation, count);
        }
        "hold_responses" => {
            let Some(operation) = request.get("operationId").and_then(Value::as_str) else {
                return invalid("operationId is required");
            };
            let millis = request.get("ms").and_then(Value::as_u64).unwrap_or(60_000);
            lock(&inner.faults).hold_responses.insert(
                operation.to_owned(),
                std::time::Duration::from_millis(millis),
            );
        }
        "release_responses" => inner.release.notify_waiters(),
        "cut_file_download" => {
            let after = request.get("after").and_then(Value::as_u64).unwrap_or(0);
            inner.cut_file_download(after);
        }
        "ignore_file_range" => {
            let on = request.get("on").and_then(Value::as_bool).unwrap_or(true);
            inner.ignore_file_range(on);
        }
        "advance_clock" => {
            let millis = request.get("ms").and_then(Value::as_u64).unwrap_or(0);
            inner.advance_clock(std::time::Duration::from_millis(millis));
        }
        "delay_route" => {
            let Some(operation) = request.get("operationId").and_then(Value::as_str) else {
                return invalid("operationId is required");
            };
            let millis = request.get("ms").and_then(Value::as_u64).unwrap_or(0);
            if millis == 0 {
                lock(&inner.faults).delay_routes.remove(operation);
            } else {
                inner.delay_route(operation, std::time::Duration::from_millis(millis));
            }
        }
        // `{ "operationId": string, "on"?: bool, "limitMs"?: number }`: the operation's requests
        // wait, before their handler, until `"on": false` (or `reset`) releases them all. The
        // hold ends by itself after `limitMs` (a minute), so a forgotten one can't hang a run.
        "hold_route" => {
            let Some(operation) = request.get("operationId").and_then(Value::as_str) else {
                return invalid("operationId is required");
            };
            if request.get("on").and_then(Value::as_bool).unwrap_or(true) {
                let limit = request
                    .get("limitMs")
                    .and_then(Value::as_u64)
                    .unwrap_or(60_000);
                inner.hold_route(operation, std::time::Duration::from_millis(limit));
            } else {
                inner.release_route(operation);
            }
        }
        // D8: a real Web Push message for a stored subscription, for a client or device test.
        "push_message" => return push::message_control(&inner, &request),
        "push_dm_call" => return push::dm_call_control(&inner, &request),
        "push_friend_request" => return push::friend_request_control(&inner, &request),
        "friend_request" => return social::request_control(&inner, &request),
        // The newest push message kept (a control's, or `POST /api/push/test`'s), to deliver.
        "push_last" => return push::last_control(&inner, &request),
        // The DM call declines the server has seen, for a device test: by the member's own route
        // or by a push decline token, as `[{ "dmGroupId", "userId" }]` each.
        "dm_call_declines" => {
            let pairs = |list: Vec<(String, String)>| {
                list.into_iter()
                    .map(|(group, user)| json!({ "dmGroupId": group, "userId": user }))
                    .collect::<Vec<_>>()
            };
            let mut all: Vec<(String, String)> =
                lock(&inner.calls).declines.iter().cloned().collect();
            all.sort();
            let by_token = lock(&inner.push).token_declines.clone();
            return json_response(
                StatusCode::OK,
                json!({ "declines": pairs(all), "byToken": pairs(by_token) }),
            );
        }
        // D8: the server forgetting subscriptions (its cleanup, a sign-out elsewhere, a revoke).
        "push_clear" => {
            lock(&inner.push).subscriptions.clear();
            return json_response(StatusCode::OK, json!({ "cleared": true }));
        }
        // Soundboard presses answer this carrier from now on (`event` at start): `track` is what
        // the backend answers with an old client in the call, for a device test of the mic mix.
        "sound_carrier" => {
            let track = match request.get("carrier").and_then(Value::as_str) {
                Some("track") => true,
                Some("event") => false,
                _ => return invalid("carrier must be event or track"),
            };
            lock(&inner.calls).track_sounds = track;
        }
        "idle" => inner.idle().await,
        "reset" => inner.reset(),
        // Presence: move a user online, idle or offline, sending the matching event with its
        // `status` and changing what `GET /api/presence/users/bulk` answers.
        "set_presence" => {
            let Some(user_id) = request.get("userId").and_then(Value::as_str) else {
                return invalid("userId is required");
            };
            let status = match request.get("status").and_then(Value::as_str) {
                Some("online") => PresenceStatus::Online,
                Some("idle") => PresenceStatus::Idle,
                Some("offline") => PresenceStatus::Offline,
                _ => return invalid("status must be online, idle or offline"),
            };
            crate::presence::set_status(&inner, user_id, status);
        }
        "set_idle" => {
            let Some(user_id) = request.get("userId").and_then(Value::as_str) else {
                return invalid("userId is required");
            };
            let idle = request.get("idle").and_then(Value::as_bool).unwrap_or(true);
            crate::presence::set_status(
                &inner,
                user_id,
                if idle {
                    PresenceStatus::Idle
                } else {
                    PresenceStatus::Online
                },
            );
        }
        "requests" => {
            return json_response(StatusCode::OK, json!({ "requests": inner.requests() }));
        }
        // W5: each lane's own controls (W5-B's `act_as`, which changes the signed-in user's roles
        // for a test).
        other => {
            if let Some(response) = crate::admin::control(&inner, other, &request)
                .or_else(|| crate::rbac::control(&inner, other, &request))
                .or_else(|| moderation::control(&inner, other, &request))
                // W6 and W7: each lane's own controls.
                .or_else(|| crate::w6::instance::control(&inner, other, &request))
                .or_else(|| crate::w6::users::control(&inner, other, &request))
                .or_else(|| crate::w6::storage::control(&inner, other, &request))
                .or_else(|| crate::w6::content::control(&inner, other, &request))
                .or_else(|| crate::w6::roles::control(&inner, other, &request))
                .or_else(|| crate::gifs::control(&inner, other, &request))
            {
                return response;
            }
            return invalid(&format!("Unknown control {name}"));
        }
    }
    json_response(StatusCode::OK, json!({ "ok": true }))
}

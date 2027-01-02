//! Encrypted DMs: devices, device lists, handover notes and the seals of sending keys (backend
//! `e2ee.controller.ts` and `e2ee-keys.controller.ts`).

use super::{bearer_token, json_response};
use crate::e2ee::{self, Refusal, chat, keys};
use crate::{Inner, error_body};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header::HeaderName;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/e2ee/me", get(me))
        .route("/api/e2ee/devices", post(register_device))
        .route("/api/e2ee/lists", get(get_lists).post(create_list))
        .route("/api/e2ee/lists/{userId}/entries", post(add_entries))
        .route(
            "/api/e2ee/handover/{deviceId}",
            get(get_handover).put(put_handover),
        )
        .route("/api/e2ee/keys", get(get_keys).post(post_key))
        .route("/api/e2ee/keys/seals/{keyRef}", delete(delete_seal))
        .route(
            "/api/direct-messages/{id}/encryption",
            get(get_records).post(post_records),
        )
        .route("/api/e2ee/keys/missing", get(get_missing_keys))
        .route("/api/e2ee/keys/seals", post(post_seals))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("GET", "/api/e2ee/me") => "E2eeController_getMe",
        ("POST", "/api/e2ee/devices") => "E2eeController_registerDevice",
        ("GET", "/api/e2ee/lists") => "E2eeController_getLists",
        ("POST", "/api/e2ee/lists") => "E2eeController_createList",
        ("POST", "/api/e2ee/lists/{userId}/entries") => "E2eeController_addEntries",
        ("PUT", "/api/e2ee/handover/{deviceId}") => "E2eeKeysController_putHandover",
        ("GET", "/api/e2ee/handover/{deviceId}") => "E2eeKeysController_getHandover",
        ("GET", "/api/e2ee/keys") => "E2eeKeysController_getKeys",
        ("GET", "/api/e2ee/keys/missing") => "E2eeKeysController_getMissingKeys",
        ("POST", "/api/e2ee/keys/seals") => "E2eeKeysController_postSeals",
        ("POST", "/api/e2ee/keys") => "E2eeKeysController_postKeys",
        ("DELETE", "/api/e2ee/keys/seals/{keyRef}") => "E2eeKeysController_deleteSeal",
        ("GET", "/api/direct-messages/{id}/encryption") => "E2eeRecordsController_getRecords",
        ("POST", "/api/direct-messages/{id}/encryption") => "E2eeRecordsController_postRecords",
        _ => return None,
    })
}

fn validation(message: &str) -> Refusal {
    Refusal::new(400, "VALIDATION_FAILED", message)
}

pub(super) fn refusal_response(_inner: &Inner, refusal: Refusal) -> Response {
    let mut body = error_body(refusal.status, refusal.code, refusal.message, false, None);
    if let Some(Value::Object(extra)) = refusal.extra
        && let Some(object) = body.as_object_mut()
    {
        for (key, value) in extra {
            object.insert(key, value);
        }
    }
    let status = StatusCode::from_u16(refusal.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, axum::Json(body)).into_response()
}

fn respond(inner: &Inner, result: Result<Value, Refusal>) -> Response {
    answer(inner, StatusCode::OK, result)
}

pub(super) fn answer(
    inner: &Inner,
    status: StatusCode,
    result: Result<Value, Refusal>,
) -> Response {
    match result {
        Ok(value) => json_response(status, value),
        Err(refusal) => refusal_response(inner, refusal),
    }
}

fn parse_body(body: &Bytes) -> Result<Value, Refusal> {
    serde_json::from_slice(body).map_err(|_| validation("The request body is not valid JSON"))
}

fn object(value: &Value) -> Result<&serde_json::Map<String, Value>, Refusal> {
    value
        .as_object()
        .ok_or_else(|| validation("The request body does not match the contract"))
}

fn required_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    name: &str,
) -> Result<&'a str, Refusal> {
    object
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| validation("The request body does not match the contract"))
}

fn optional_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    name: &str,
) -> Result<Option<&'a str>, Refusal> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(validation("The request body does not match the contract")),
    }
}

fn check_key_field(value: &str) -> Result<(), Refusal> {
    if value.len() != 43 || !e2ee::is_base64url(value) {
        return Err(validation("The request body does not match the contract"));
    }
    Ok(())
}

fn check_signature_field(value: &str) -> Result<(), Refusal> {
    if value.len() != 86 || !e2ee::is_base64url(value) {
        return Err(validation("The request body does not match the contract"));
    }
    Ok(())
}

fn current_user(inner: &Inner, headers: &HeaderMap) -> String {
    inner.user_of(bearer_token(headers))
}

fn current_session(_inner: &Inner, headers: &HeaderMap) -> Result<String, Refusal> {
    let token = bearer_token(headers).unwrap_or_default();
    e2ee::jwt_sid(token).ok_or_else(|| {
        Refusal::new(
            400,
            "CURRENT_SESSION_UNKNOWN",
            "Could not determine current session",
        )
    })
}

/// `bearerSession`: the JWT's `sub` and `sid`, or the same 401s the controller answers.
fn bearer_session(inner: &Inner, headers: &HeaderMap) -> Result<(String, String), Refusal> {
    let token = bearer_token(headers).ok_or_else(|| {
        Refusal::new(
            401,
            "UNAUTHENTICATED",
            "Changing a device list needs the Authorization header",
        )
    })?;
    let claims = e2ee::jwt_payload(token);
    let user = inner.user_of(Some(token));
    let sub = claims
        .as_ref()
        .and_then(|claims| claims.get("sub"))
        .and_then(Value::as_str);
    let sid = claims
        .as_ref()
        .and_then(|claims| claims.get("sid"))
        .and_then(Value::as_str);
    match (sub, sid) {
        (Some(sub), Some(sid)) if sub == user => Ok((user, sid.to_owned())),
        _ => Err(Refusal::new(
            401,
            "UNAUTHENTICATED",
            "Sign in again to approve this",
        )),
    }
}

async fn me(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let token = bearer_token(&headers).unwrap_or_default();
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let session = e2ee::jwt_sid(token);
    let value = e2ee::get_me(&inner, &user_id, session.as_deref());
    json_response(StatusCode::OK, value)
}

async fn register_device(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let session_id = match current_session(&inner, &headers) {
        Ok(session_id) => session_id,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let value = match parse_body(&body).and_then(|value| {
        let object = object(&value)?;
        let sign_key = required_string(object, "signKey")?;
        let seal_key = required_string(object, "sealKey")?;
        let proof = required_string(object, "proof")?;
        check_key_field(sign_key)?;
        check_key_field(seal_key)?;
        check_signature_field(proof)?;
        let consent = optional_string(object, "consent")?;
        if let Some(consent) = consent {
            check_signature_field(consent)?;
        }
        Ok((
            sign_key.to_owned(),
            seal_key.to_owned(),
            proof.to_owned(),
            consent.map(str::to_owned),
        ))
    }) {
        Ok(value) => value,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let (sign_key, seal_key, proof, consent) = value;
    let result = e2ee::register_device(
        &inner,
        &user_id,
        &session_id,
        e2ee::RegisterInput {
            sign_key: &sign_key,
            seal_key: &seal_key,
            proof: &proof,
            consent: consent.as_deref(),
        },
    );
    respond(&inner, result)
}

async fn get_lists(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let mut user_ids: Vec<String> = Vec::new();
    if let Some(raw) = query.get("userIds") {
        for id in raw.split(',').map(str::trim).filter(|id| !id.is_empty()) {
            if e2ee::uuid_bytes(id).is_none() {
                return refusal_response(
                    &inner,
                    validation("Validation failed (uuid is expected)"),
                );
            }
            user_ids.push(id.to_owned());
        }
    }
    if user_ids.len() > 100 {
        return refusal_response(
            &inner,
            validation("Validation failed (array size must not exceed 100)"),
        );
    }
    let rows = e2ee::get_lists(&inner, &user_id, &user_ids);
    json_response(StatusCode::OK, Value::Array(rows))
}

async fn create_list(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let (user_id, session_id) = match bearer_session(&inner, &headers) {
        Ok(claims) => claims,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let value = match parse_body(&body).and_then(|value| {
        let object = object(&value)?;
        let entries = required_string(object, "entries")?;
        if entries.len() > 512 * 1024 || !e2ee::is_base64url(entries) {
            return Err(validation("The request body does not match the contract"));
        }
        let password = match object.get("password") {
            None => None,
            Some(Value::String(password)) if !password.is_empty() && password.len() <= 128 => {
                Some(password.clone())
            }
            Some(_) => return Err(validation("The request body does not match the contract")),
        };
        let oidc_flow = match object.get("oidcFlow") {
            None | Some(Value::Null) => None,
            Some(Value::String(flow)) if flow.len() == 43 && e2ee::is_base64url(flow) => {
                Some(flow.clone())
            }
            Some(_) => return Err(validation("The request body does not match the contract")),
        };
        let proof_nonce = if oidc_flow.is_some() {
            let nonce = required_string(object, "proofNonce")?;
            if nonce.len() != 43 || !e2ee::is_base64url(nonce) {
                return Err(validation("The request body does not match the contract"));
            }
            Some(nonce.to_owned())
        } else {
            None
        };
        Ok((entries.to_owned(), password, oidc_flow, proof_nonce))
    }) {
        Ok(value) => value,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let (entries, password, oidc_flow, proof_nonce) = value;
    let result = e2ee::create_list(
        &inner,
        &user_id,
        &session_id,
        e2ee::CreateListInput {
            entries: &entries,
            password: password.as_deref(),
            oidc_flow: oidc_flow.as_deref(),
            proof_nonce: proof_nonce.as_deref(),
        },
    );
    respond(&inner, result)
}

async fn add_entries(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    body: Bytes,
) -> Response {
    let caller_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &caller_id) {
        return refusal_response(&inner, refusal);
    }
    if e2ee::uuid_bytes(&user_id).is_none() {
        return inner.error(
            400,
            "BAD_REQUEST",
            "Validation failed (uuid is expected)",
            false,
        );
    }
    let value = match parse_body(&body).and_then(|value| {
        let object = object(&value)?;
        let generation = object
            .get("generation")
            .and_then(Value::as_u64)
            .filter(|value| (1..=u64::from(u32::MAX)).contains(value))
            .ok_or_else(|| validation("The request body does not match the contract"))?;
        let from = object
            .get("from")
            .and_then(Value::as_u64)
            .filter(|value| (1..=u64::from(u32::MAX)).contains(value))
            .ok_or_else(|| validation("The request body does not match the contract"))?;
        let raw_entries = object
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| validation("The request body does not match the contract"))?;
        if raw_entries.is_empty() || raw_entries.len() > 200 {
            return Err(validation("The request body does not match the contract"));
        }
        let mut entries = Vec::with_capacity(raw_entries.len());
        for entry in raw_entries {
            let entry = entry
                .as_str()
                .filter(|entry| entry.len() <= 3094 && e2ee::is_base64url(entry))
                .ok_or_else(|| validation("The request body does not match the contract"))?;
            entries.push(entry.to_owned());
        }
        Ok((generation as u32, from as u32, entries))
    }) {
        Ok(value) => value,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let (generation, from, entries) = value;
    let result = e2ee::add_entries(&inner, &caller_id, &user_id, generation, from, &entries);
    respond(&inner, result)
}

async fn put_handover(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
    body: Bytes,
) -> Response {
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let session_id = match current_session(&inner, &headers) {
        Ok(session_id) => session_id,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let note = match parse_body(&body).and_then(|value| {
        let object = object(&value)?;
        let note = required_string(object, "note")?;
        if note.len() > 80_259 || !e2ee::is_base64url(note) {
            return Err(validation("The request body does not match the contract"));
        }
        Ok(note.to_owned())
    }) {
        Ok(note) => note,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let result = e2ee::put_handover(&inner, &user_id, &session_id, &device_id, &note);
    respond(&inner, result)
}

async fn get_handover(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    let user_id = current_user(&inner, &headers);
    if let Err(refusal) = e2ee::assert_available(&inner, &user_id) {
        return refusal_response(&inner, refusal);
    }
    let session_id = match current_session(&inner, &headers) {
        Ok(session_id) => session_id,
        Err(refusal) => return refusal_response(&inner, refusal),
    };
    let result = e2ee::get_handover(&inner, &user_id, &session_id, &device_id);
    respond(&inner, result)
}

/// The caller of a sending key route, past its throttle and the setting's guard, in that order.
fn key_caller(
    inner: &Inner,
    headers: &HeaderMap,
    route: keys::Route,
) -> Result<String, Box<Response>> {
    let user_id = current_user(inner, headers);
    if let Err((name, seconds)) = keys::throttle(inner, &user_id, route) {
        // `@nestjs/throttler` says the wait in a header of the throttler's name only.
        let mut response = refusal_response(
            inner,
            Refusal::new(429, "RATE_LIMITED", "ThrottlerException: Too Many Requests"),
        );
        if let Ok(header) = HeaderName::try_from(format!("retry-after-{name}")) {
            response.headers_mut().insert(header, seconds.into());
        }
        return Err(Box::new(response));
    }
    if let Err(refusal) = e2ee::assert_available(inner, &user_id) {
        return Err(Box::new(refusal_response(inner, refusal)));
    }
    Ok(user_id)
}

async fn get_keys(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    match key_caller(&inner, &headers, keys::Route::Keys) {
        Ok(user_id) => respond(&inner, keys::get(&inner, &user_id, &query)),
        Err(response) => *response,
    }
}

async fn get_missing_keys(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    match key_caller(&inner, &headers, keys::Route::Missing) {
        Ok(user_id) => respond(&inner, keys::missing(&inner, &user_id, &query)),
        Err(response) => *response,
    }
}

async fn post_seals(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let user_id = match key_caller(&inner, &headers, keys::Route::Seals) {
        Ok(user_id) => user_id,
        Err(response) => return *response,
    };
    let result = current_session(&inner, &headers).and_then(|session_id| {
        let body = parse_body(&body)?;
        keys::post_seals(&inner, &user_id, &session_id, &body)
    });
    respond(&inner, result)
}

async fn post_key(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let user_id = match key_caller(&inner, &headers, keys::Route::Post) {
        Ok(user_id) => user_id,
        Err(response) => return *response,
    };
    let result = current_session(&inner, &headers).and_then(|session_id| {
        let body = parse_body(&body)?;
        chat::post_key(&inner, &user_id, &session_id, &body)
    });
    respond(&inner, result)
}

async fn delete_seal(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(key_ref): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let user_id = match key_caller(&inner, &headers, keys::Route::Delete) {
        Ok(user_id) => user_id,
        Err(response) => return *response,
    };
    let result = current_session(&inner, &headers).and_then(|session_id| {
        let device = query.get("device").map(String::as_str);
        chat::delete_seal(&inner, &user_id, &session_id, &key_ref, device)
    });
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal_response(&inner, refusal),
    }
}

async fn get_records(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    match key_caller(&inner, &headers, keys::Route::Records) {
        Ok(user_id) => respond(&inner, chat::get_records(&inner, &user_id, &id)),
        Err(response) => *response,
    }
}

async fn post_records(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let user_id = match key_caller(&inner, &headers, keys::Route::PostRecords) {
        Ok(user_id) => user_id,
        Err(response) => return *response,
    };
    let result = current_session(&inner, &headers).and_then(|session_id| {
        let body = parse_body(&body)?;
        chat::post_records(&inner, &user_id, &session_id, &id, &body)
    });
    respond(&inner, result)
}

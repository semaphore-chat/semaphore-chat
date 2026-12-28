//! Sign-in, refresh, sign-out, users and the public instance settings.

use super::{bearer_token, invalid, json_response, typed};
use crate::accounts::pkce_matches;
use crate::{Inner, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use semaphore_wire::types::{
    DesktopLoginTokenRequestDto, LoginRequestDto, LogoutRequestDto, RefreshRequestDto,
};
use serde_json::json;
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/auth/login", post(login))
        .route("/api/auth/methods", get(sign_in_methods))
        .route("/api/instance/oidc", get(sign_in_settings))
        .route("/api/auth/refresh", post(refresh))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/desktop/token", post(redeem_desktop_login))
        .route("/api/users/profile", get(profile))
        .route("/api/users/{id}", get(user_by_id))
        .route("/api/instance/settings/public", get(public_settings))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("POST", "/api/auth/login") => "AuthController_login",
        ("GET", "/api/auth/methods") => "AuthMethodsController_methods",
        ("GET", "/api/instance/oidc") => "OidcSettingsController_get",
        ("GET", "/api/instance/settings/public") => "InstanceController_getPublicSettings",
        ("POST", "/api/auth/refresh") => "AuthController_refresh",
        ("POST", "/api/auth/logout") => "AuthController_logout",
        ("POST", "/api/auth/desktop/token") => "AuthController_redeemDesktopLogin",
        ("GET", "/api/users/profile") => "UserController_getProfile",
        ("GET", "/api/users/{id}") => "UserController_getUserById",
        _ => return None,
    })
}

/// The device a sign-in came from, as it introduced itself.
fn device_name(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-device-name")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn tokens_body(access: &str, refresh: &str) -> serde_json::Value {
    json!({ "accessToken": access, "refreshToken": refresh })
}

/// A registered account signs in with its own password; anyone else is the scenario's `me`, who is
/// refused only by the password "wrong". Each sign-in starts a session of its own.
async fn login(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let Ok(dto) = typed::<LoginRequestDto>(&body) else {
        return invalid("username and password are required");
    };
    let denied = || {
        inner.error(
            401,
            "UNAUTHENTICATED",
            "Invalid username or password",
            false,
        )
    };
    let now = inner.now();
    let required = inner.required_access_token();
    let mut accounts = lock(&inner.accounts);
    if accounts.public_settings.get("passwordSignIn") == Some(&json!(false)) {
        drop(accounts);
        return inner.error(
            403,
            "PASSWORD_SIGN_IN_OFF",
            "Password sign-in is turned off",
            false,
        );
    }
    let user_id = match accounts.credentials.get(&dto.username.to_lowercase()) {
        Some(credential) if credential.password == dto.password => credential.user_id.clone(),
        Some(_) => return denied(),
        None if dto.password == "wrong" => return denied(),
        // W5: a test's second session can sign in as another scenario user (`sign_in_as`).
        None => crate::rbac::login_as(&inner, &dto.username)
            .unwrap_or_else(|| inner.scenario.me.id.clone()),
    };
    let index = accounts.start_session(
        &user_id,
        device_name(&headers).as_deref(),
        Some("127.0.0.1"),
        now,
        required,
        true,
    );
    let session = &accounts.sessions[index];
    json_response(
        StatusCode::OK,
        tokens_body(&session.access, &session.refresh),
    )
}

/// A refresh token of a session gets that session's tokens (a revoked one gets 401); anything else
/// gets the placeholder tokens, as it always has.
async fn refresh(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let presented = if body.is_empty() {
        None
    } else {
        match typed::<RefreshRequestDto>(&body) {
            Ok(dto) => dto.refresh_token,
            Err(_) => return invalid("The request body does not match the contract"),
        }
    };
    let required = inner.required_access_token();
    let rotates = inner.refresh_rotates();
    let now = inner.now();
    let mut accounts = lock(&inner.accounts);
    let rotated = rotates.then(|| accounts.new_id("rotated-refresh"));
    if let Some(token) = presented.as_deref()
        && let Some(index) = accounts
            .sessions
            .iter()
            .position(|session| session.refresh == token)
    {
        if accounts.sessions[index].revoked {
            drop(accounts);
            return inner.error(401, "UNAUTHENTICATED", "Invalid refresh token", false);
        }
        let encrypted = accounts.encrypted_dms();
        let user_id = accounts.sessions[index].user_id.clone();
        let session_id = accounts.sessions[index].id.clone();
        let fresh = (encrypted && required.is_none())
            .then(|| accounts.new_access_token(&user_id, &session_id, now));
        let session = &mut accounts.sessions[index];
        // After `expire_access_token`, the one token the server still accepts.
        if let Some(required) = required
            && session.access != required
        {
            session.access = required.clone();
            session.tokens.push(required);
        } else if let Some(fresh) = fresh {
            session.access = fresh.clone();
            session.tokens.push(fresh);
        }
        session.last_used_at = now;
        if let Some(rotated) = rotated {
            session.refresh = rotated;
        }
        let body = tokens_body(&session.access, &session.refresh);
        drop(accounts);
        if rotates {
            lock(&inner.faults).rotations += 1;
        }
        return json_response(StatusCode::OK, body);
    }
    let encrypted = accounts.encrypted_dms();
    drop(accounts);
    if rotates {
        // Never issued, or rotated away already: the real backend's reuse detection refuses it.
        return inner.error(401, "UNAUTHENTICATED", "Invalid refresh token", false);
    }
    if encrypted && required.is_none() {
        let mut accounts = lock(&inner.accounts);
        let me = inner.scenario.me.id.clone();
        let index = accounts.start_session(&me, None, None, now, None, false);
        let body = tokens_body(
            &accounts.sessions[index].access,
            &accounts.sessions[index].refresh,
        );
        return json_response(StatusCode::OK, body);
    }
    json_response(
        StatusCode::OK,
        tokens_body(&inner.current_access_token(), "fake-refresh-token"),
    )
}

/// `POST /auth/desktop/token`: the app redeems the code it got from the browser's approval.
/// Single use (the grant is gone after any attempt), good for 60 s of the server's clock, and only
/// for the PKCE verifier its challenge came from. Every failure is the same 401. A code or verifier
/// that is not even the right shape never reaches the check: 400, as the validation pipe answers,
/// and the grant stays.
async fn redeem_desktop_login(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(dto) = typed::<DesktopLoginTokenRequestDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    let now = inner.now();
    let required = inner.required_access_token();
    let mut accounts = lock(&inner.accounts);
    let approved = accounts
        .grants
        .remove(dto.code.as_str())
        .filter(|grant| {
            now <= grant.approved_at + crate::accounts::GRANT_TTL
                && !grant.approver_revoked
                && pkce_matches(dto.code_verifier.as_str(), &grant.challenge)
        })
        .map(|grant| grant.user_id);
    // A code sign-in's grant finishes its link, unless the approving session has ended.
    let approved = approved.and_then(|user_id| {
        let ended: Vec<String> = accounts
            .sessions
            .iter()
            .filter(|session| session.revoked)
            .map(|session| session.id.clone())
            .collect();
        let approver = accounts
            .device_links
            .redeemed(&dto.code, |id| ended.iter().any(|ended| ended == id))
            .ok()?;
        Some((user_id, approver))
    });
    let Some((user_id, approver)) = approved else {
        drop(accounts);
        return inner.error(
            401,
            "UNAUTHENTICATED",
            "Invalid or expired sign-in code",
            false,
        );
    };
    let index = accounts.start_session(
        &user_id,
        device_name(&headers).as_deref(),
        Some("127.0.0.1"),
        now,
        required,
        true,
    );
    let session = &accounts.sessions[index];
    let response = tokens_body(&session.access, &session.refresh);
    let mut own_tokens = session.tokens.clone();
    // The device that approved knows already.
    if let Some(approver) = approver {
        own_tokens.extend(
            accounts
                .sessions
                .iter()
                .filter(|session| session.id == approver)
                .flat_map(|session| session.tokens.clone()),
        );
    }
    drop(accounts);
    // The user's other sessions hear about the new device.
    inner.emit_to_user_except(
        &user_id,
        &own_tokens,
        "desktopSignIn",
        json!({ "ipAddress": "127.0.0.1", "signedInAt": now }),
    );
    json_response(StatusCode::OK, response)
}

/// `POST /auth/logout`: the backend deletes the session's refresh token family and blacklists the
/// access token (`AuthController.logout`), so both are refused from here on. The session is the
/// body's refresh token's, the bearer's, or both (they are the same session in a real client).
async fn logout(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let presented_refresh = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<LogoutRequestDto>(&body)
            .ok()
            .and_then(|dto| dto.refresh_token)
    };
    let now = inner.now();
    let me = inner.scenario.me.id.clone();
    let mut accounts = lock(&inner.accounts);
    if let Some(refresh) = presented_refresh.as_deref()
        && let Some(index) = accounts
            .sessions
            .iter()
            .position(|session| session.refresh == refresh)
    {
        accounts.revoke(index);
    }
    if let Some(access) = bearer_token(&headers) {
        let index = accounts.resolve_or_adopt(access, &me, now);
        accounts.revoke(index);
    }
    drop(accounts);
    json_response(StatusCode::CREATED, json!({ "message": "Logged out" }))
}

async fn profile(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let user_id = inner.user_of(bearer_token(&headers));
    match inner.user_entity(&user_id) {
        Some(user) => json_response(
            StatusCode::OK,
            serde_json::to_value(user).expect("a user serializes"),
        ),
        None => inner.error(404, "NOT_FOUND", "User not found", false),
    }
}

async fn user_by_id(State(inner): State<Arc<Inner>>, Path(id): Path<String>) -> Response {
    match inner.user_entity(&id) {
        Some(user) => json_response(
            StatusCode::OK,
            serde_json::to_value(user).expect("a user serializes"),
        ),
        None => inner.error(404, "NOT_FOUND", "User not found", false),
    }
}

/// What the sign-in screen asks before anyone signs in. The name says which scenario this is.
async fn public_settings(State(inner): State<Arc<Inner>>) -> Response {
    let mut settings = json!({
        "name": "Semaphore fake server",
        "registrationMode": "INVITE_ONLY",
        "maxFileSizeBytes": 10 * 1024 * 1024,
        "maxMessageLength": 4000,
        "gifSearchEnabled": false,
        "passwordResetEnabled": false,
        "desktopBrowserLogin": true,
        "appBrowserLogin": true,
        // Off by default; set by the admin setting or `set_encrypted_dms`.
        "encryptedDms": false,
        // Signing in with a code: a control of `false` is switched off, `null` an older server.
        "deviceLinkSignIn": true,
        // A code passes on the note about a new device's keys.
        "deviceLinkNotes": true,
        // A server with the sign-in settings and no provider on. `oidc` (with `buttonText`,
        // `autoLaunch`, `startUrl`) and `passwordSignIn` come from the `public_settings` control;
        // a control of `passwordSignIn: null` is an older server.
        "passwordSignIn": true,
        "oidc": null,
        // Sent from 0.18.0; a control of `apiLevel: null` is 0.16.x or 0.17.x. 2: the server
        // takes a clip the app made.
        "apiLevel": 3,
    });
    if let Some(object) = settings.as_object_mut() {
        let accounts = crate::lock(&inner.accounts);
        for (key, value) in &accounts.public_settings {
            object.insert(key.clone(), value.clone());
        }
        // As the backend sends them: each is the one limit, unless a control sets its own.
        if !object.contains_key("attachmentTypeCaps") {
            let limit = object["maxFileSizeBytes"].clone();
            let caps = json!({
                "imageBytes": limit, "videoBytes": limit, "audioBytes": limit, "documentBytes": limit,
            });
            object.insert("attachmentTypeCaps".into(), caps);
        }
        if accounts.old_server {
            object.insert("apiLevel".into(), serde_json::Value::Null);
            object.insert("deviceLinkSignIn".into(), serde_json::Value::Null);
            object.insert("deviceLinkNotes".into(), serde_json::Value::Null);
        }
        // Fields a server may be too old to send at all.
        for key in [
            "apiLevel",
            "attachmentTypeCaps",
            "deviceLinkSignIn",
            "deviceLinkNotes",
        ] {
            if object.get(key).is_some_and(|value| value.is_null()) {
                object.remove(key);
            }
        }
        // An older server sends neither field.
        if object
            .get("passwordSignIn")
            .is_some_and(|value| value.is_null())
        {
            object.remove("passwordSignIn");
            object.remove("oidc");
        }
    }
    json_response(StatusCode::OK, settings)
}

/// `GET /auth/methods`: the provider is the `public_settings` control's `oidc`.
async fn sign_in_methods(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let user_id = inner.user_of(bearer_token(&headers));
    let accounts = lock(&inner.accounts);
    let linked = accounts.provider_linked.contains(&user_id);
    let provider = accounts
        .public_settings
        .get("oidc")
        .filter(|oidc| !oidc.is_null())
        .map(|oidc| {
            json!({
                "buttonText": oidc["buttonText"],
                "linked": linked,
                "label": linked.then(|| format!("{user_id}@example.invalid")),
            })
        });
    json_response(
        StatusCode::OK,
        json!({
            "hasPassword": !accounts.no_password.contains(&user_id),
            "passwordSignIn": accounts.public_settings.get("passwordSignIn") != Some(&json!(false)),
            "provider": provider,
        }),
    )
}

/// `GET /instance/oidc`, the owner's alone; 404 on an older server (`passwordSignIn: null`).
async fn sign_in_settings(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let user_id = inner.user_of(bearer_token(&headers));
    if !crate::rbac::is_owner(&inner, &user_id) {
        return inner.error(403, "FORBIDDEN", "Forbidden resource", false);
    }
    let accounts = lock(&inner.accounts);
    if accounts.public_settings.get("passwordSignIn") == Some(&serde_json::Value::Null) {
        return inner.error(404, "NOT_FOUND", "Cannot GET /api/instance/oidc", false);
    }
    let oidc = accounts
        .public_settings
        .get("oidc")
        .filter(|oidc| !oidc.is_null());
    let on = oidc.is_some();
    json_response(
        StatusCode::OK,
        json!({
            "enabled": on,
            "issuerUrl": if on { "https://auth.example.invalid" } else { "" },
            "issuer": on.then_some("https://auth.example.invalid"),
            "clientId": if on { "semaphore-chat" } else { "" },
            "hasClientSecret": on,
            "clientSecretUnreadable": false,
            "scopes": "openid email profile",
            "buttonText": oidc.map_or(json!("Sign in with SSO"), |oidc| oidc["buttonText"].clone()),
            "autoRegister": true,
            "autoLaunch": oidc.is_some_and(|oidc| oidc["autoLaunch"] == json!(true)),
            "adminClaim": null,
            "passwordSignIn": accounts.public_settings.get("passwordSignIn") != Some(&json!(false)),
            "publicUrl": "https://chat.example.invalid",
            "publicUrlFromEnvironment": false,
            "redirectUri": "https://chat.example.invalid/api/auth/oidc/callback",
            "youAreLinked": accounts.provider_linked.contains(&user_id),
            "accountsWithoutPassword": accounts.no_password.len(),
        }),
    )
}

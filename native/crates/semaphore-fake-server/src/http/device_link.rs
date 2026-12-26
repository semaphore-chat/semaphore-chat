//! Signing in with a code (`backend/src/auth/device-link.*`): both sides over real HTTP, so a
//! test can be the signed-in device while the app is the new one, or the other way round. The
//! lifetimes run on the server's clock (`advance_clock`). `deviceLinkSignIn` is the
//! `public_settings` control's: `false` is switched off, `null` a server without the feature.

use super::{bearer_token, invalid, json_response, typed};
use crate::accounts::{Accounts, pkce_matches};
use crate::{Inner, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::{SignedDuration, Timestamp};
use semaphore_wire::types::{
    ClaimDeviceLinkRequestDto, PollDeviceLinkRequestDto, StartDeviceLinkRequestDto,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const CODE_TTL: SignedDuration = SignedDuration::from_secs(300);
const CLAIMED_TTL: SignedDuration = SignedDuration::from_secs(120);
const AFTER_APPROVAL_TTL: SignedDuration = SignedDuration::from_secs(60);
/// Wrong typed codes before typed codes are refused.
const CLAIM_FAILURE_LIMIT: u32 = 10;
const ALPHABET: &[u8] = b"BCDFGHJKLMNPQRSTVWXZ";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Waiting,
    Scanned,
    Approved,
    Refused,
    Done,
}

pub(crate) struct Link {
    id: String,
    user_id: String,
    session_id: String,
    secret: String,
    user_code: String,
    status: Status,
    /// How long a used secret or letters still answer "used".
    used_until: Timestamp,
    expires_at: Timestamp,
    /// The claim's: what the new device redeems, its challenge, what it calls itself.
    code: Option<String>,
    challenge: String,
    device: Value,
    digits: String,
}

/// The store, under [`Accounts`].
#[derive(Default)]
pub(crate) struct DeviceLinks {
    links: Vec<Link>,
    failed_claims: u32,
    next: u64,
}

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/auth/device-link", post(start))
        .route("/api/auth/device-link/claim", post(claim))
        .route("/api/auth/device-link/poll", post(poll))
        .route("/api/auth/device-link/{id}", get(status).delete(refuse))
        .route("/api/auth/device-link/{id}/approve", post(approve))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("POST", "/api/auth/device-link") => "DeviceLinkController_start",
        ("GET", "/api/auth/device-link/{id}") => "DeviceLinkController_status",
        ("DELETE", "/api/auth/device-link/{id}") => "DeviceLinkController_refuse",
        ("POST", "/api/auth/device-link/{id}/approve") => "DeviceLinkController_approve",
        ("POST", "/api/auth/device-link/claim") => "DeviceLinkController_claim",
        ("POST", "/api/auth/device-link/poll") => "DeviceLinkController_poll",
        _ => return None,
    })
}

fn digest(kind: &str, number: u64) -> [u8; 32] {
    Sha256::digest(format!("device-link-{kind}-{number:06}").as_bytes()).into()
}

fn gone(inner: &Inner) -> Response {
    inner.error(404, "DEVICE_LINK_EXPIRED", "This code has expired", false)
}

/// The refusal of a server that has the feature off, or doesn't have it.
fn refused_by_settings(inner: &Inner, accounts: &Accounts, needs_on: bool) -> Option<Response> {
    match accounts.public_settings.get("deviceLinkSignIn") {
        Some(Value::Null) => Some(inner.error(404, "NOT_FOUND", "Cannot find the route", false)),
        Some(Value::Bool(false)) if needs_on => Some(inner.error(
            403,
            "DEVICE_LINK_OFF",
            "Signing in with a code is off",
            false,
        )),
        _ => None,
    }
}

/// The user and session of the request's token, adopted as `me` like any session route.
fn owner(inner: &Inner, headers: &HeaderMap) -> (String, String) {
    let me = inner.scenario.me.id.clone();
    let now = inner.now();
    let mut accounts = lock(&inner.accounts);
    let index = accounts.resolve_or_adopt(bearer_token(headers).unwrap_or_default(), &me, now);
    let session = &accounts.sessions[index];
    (session.user_id.clone(), session.id.clone())
}

/// A registered account's password is its own; anyone else is refused only by "wrong".
async fn start(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let Ok(dto) = typed::<StartDeviceLinkRequestDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    let (user_id, session_id) = owner(&inner, &headers);
    let now = inner.now();
    let mut accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, true) {
        return refusal;
    }
    let Some(password) = dto.password else {
        return inner.error(403, "FORBIDDEN", "Sign in again at the provider", false);
    };
    if accounts.public_settings.get("passwordSignIn") == Some(&json!(false)) {
        return inner.error(
            403,
            "PASSWORD_SIGN_IN_OFF",
            "Password sign-in is turned off",
            false,
        );
    }
    if accounts.no_password.contains(&user_id) {
        return inner.error(403, "NO_PASSWORD", "This account has no password", false);
    }
    let own = accounts
        .credentials
        .values()
        .find(|credential| credential.user_id == user_id);
    let right = match own {
        Some(credential) => credential.password == password.as_str(),
        None => password.as_str() != "wrong",
    };
    if !right {
        return inner.error(403, "FORBIDDEN", "Wrong password", false);
    }
    let links = &mut accounts.device_links;
    links.next += 1;
    let number = links.next;
    let id = crate::scenario::entity_uuid(&format!("device-link-{number:06}"));
    let secret = URL_SAFE_NO_PAD.encode(digest("secret", number));
    let user_code: String = digest("letters", number)[..8]
        .iter()
        .map(|byte| ALPHABET[usize::from(*byte) % ALPHABET.len()] as char)
        .collect();
    // A new code replaces the session's open one.
    links
        .links
        .retain(|link| link.session_id != session_id || link.status == Status::Done);
    links.links.push(Link {
        id: id.clone(),
        user_id,
        session_id,
        secret: secret.clone(),
        user_code: user_code.clone(),
        status: Status::Waiting,
        used_until: now + CODE_TTL,
        expires_at: now + CODE_TTL,
        code: None,
        challenge: String::new(),
        device: Value::Null,
        digits: String::new(),
    });
    let server_url = accounts.public_url.clone();
    json_response(
        StatusCode::OK,
        json!({
            "id": id,
            "secret": secret,
            "userCode": user_code,
            "serverUrl": server_url,
            "expiresInSeconds": CODE_TTL.as_secs(),
        }),
    )
}

/// The index of the caller's own live link: anyone else's reads as gone.
fn own_link(inner: &Inner, accounts: &Accounts, id: &str, session_id: &str) -> Option<usize> {
    let now = inner.now();
    accounts.device_links.links.iter().position(|link| {
        link.id == id
            && link.session_id == session_id
            && link.status != Status::Refused
            && now < link.expires_at
    })
}

async fn status(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (_, session_id) = owner(&inner, &headers);
    let now = inner.now();
    let accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, false) {
        return refusal;
    }
    let Some(index) = own_link(&inner, &accounts, &id, &session_id) else {
        return gone(&inner);
    };
    let link = &accounts.device_links.links[index];
    let status = match link.status {
        Status::Waiting => "waiting",
        Status::Scanned => "scanned",
        Status::Approved => "approved",
        Status::Done | Status::Refused => "done",
    };
    let claimed = link.code.is_some();
    json_response(
        StatusCode::OK,
        json!({
            "status": status,
            "device": claimed.then(|| link.device.clone()),
            "digits": claimed.then(|| link.digits.clone()),
            "expiresInSeconds": now.duration_until(link.expires_at).as_secs(),
        }),
    )
}

async fn approve(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (_, session_id) = owner(&inner, &headers);
    let now = inner.now();
    let mut accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, true) {
        return refusal;
    }
    let Some(index) = own_link(&inner, &accounts, &id, &session_id) else {
        return gone(&inner);
    };
    let link = &mut accounts.device_links.links[index];
    if link.status != Status::Scanned {
        return inner.error(409, "CONFLICT", "No device is waiting for this code", false);
    }
    link.status = Status::Approved;
    link.expires_at = now + AFTER_APPROVAL_TTL;
    let code = link.code.clone().expect("a scanned link has a code");
    let grant = crate::accounts::Grant {
        challenge: link.challenge.clone(),
        user_id: link.user_id.clone(),
        approved_at: now,
        approver_revoked: false,
    };
    accounts.grants.insert(code, grant);
    StatusCode::NO_CONTENT.into_response()
}

async fn refuse(
    State(inner): State<Arc<Inner>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let (_, session_id) = owner(&inner, &headers);
    let mut accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, false) {
        return refusal;
    }
    let Some(index) = own_link(&inner, &accounts, &id, &session_id) else {
        return gone(&inner);
    };
    let link = &mut accounts.device_links.links[index];
    if link.status == Status::Done {
        return inner.error(
            409,
            "CONFLICT",
            "The new device has signed in already",
            false,
        );
    }
    link.status = Status::Refused;
    if let Some(code) = link.code.clone() {
        accounts.grants.remove(&code);
    }
    StatusCode::NO_CONTENT.into_response()
}

/// The letters as typed: any case, spaces and dashes.
fn letters(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_ascii_uppercase()
}

async fn claim(State(inner): State<Arc<Inner>>, headers: HeaderMap, body: Bytes) -> Response {
    let Ok(dto) = typed::<ClaimDeviceLinkRequestDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    if dto.secret.is_some() == dto.user_code.is_some() {
        return invalid("Send a secret or a userCode");
    }
    let now = inner.now();
    let mut accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, true) {
        return refusal;
    }
    let links = &mut accounts.device_links;
    let typed_code = dto.user_code.as_ref().map(|code| letters(code.as_str()));
    if typed_code.is_some() && links.failed_claims >= CLAIM_FAILURE_LIMIT {
        return inner.error(
            429,
            "RATE_LIMITED",
            "Too many wrong codes. Try again later.",
            false,
        );
    }
    let secret = dto.secret.as_ref().map(|secret| secret.as_str());
    let found = links.links.iter_mut().find(|link| {
        now < link.used_until
            && (secret == Some(link.secret.as_str())
                || typed_code.as_deref() == Some(link.user_code.as_str()))
    });
    let link = match found {
        Some(link) if link.status == Status::Waiting && now < link.expires_at => link,
        Some(link) if link.code.is_some() => {
            return inner.error(409, "DEVICE_LINK_USED", "This code was already used", false);
        }
        _ => {
            if typed_code.is_some() {
                links.failed_claims += 1;
            }
            return gone(&inner);
        }
    };
    links.next += 1;
    let number = links.next;
    let code = URL_SAFE_NO_PAD.encode(digest("code", number));
    let [a, b, c, d, ..] = digest("digits", number);
    let digits = format!("{:06}", u32::from_le_bytes([a, b, c, d]) % 1_000_000);
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    link.status = Status::Scanned;
    link.expires_at = now + CLAIMED_TTL;
    link.code = Some(code.clone());
    link.challenge = dto.code_challenge;
    link.digits = digits.clone();
    link.device = json!({
        "name": header("x-device-name").unwrap_or_else(|| "Unknown device".to_owned()),
        "clientType": header("x-client-type").unwrap_or_else(|| "web".to_owned()),
    });
    json_response(
        StatusCode::OK,
        json!({ "code": code, "digits": digits, "expiresInSeconds": CLAIMED_TTL.as_secs() }),
    )
}

async fn poll(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let Ok(dto) = typed::<PollDeviceLinkRequestDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    let now = inner.now();
    let accounts = lock(&inner.accounts);
    if let Some(refusal) = refused_by_settings(&inner, &accounts, false) {
        return refusal;
    }
    let status = accounts
        .device_links
        .links
        .iter()
        .find(|link| {
            link.code.as_deref() == Some(dto.code.as_str())
                && now < link.expires_at
                && pkce_matches(&dto.code_verifier, &link.challenge)
        })
        .map_or("expired", |link| match link.status {
            Status::Waiting | Status::Scanned => "waiting",
            Status::Approved => "approved",
            Status::Refused => "refused",
            Status::Done => "expired",
        });
    json_response(StatusCode::OK, json!({ "status": status }))
}

impl DeviceLinks {
    /// `code` was redeemed: its link is done. The approving session, for the banner to leave out,
    /// or `Err` when that session has ended since and nothing may be issued.
    pub(crate) fn redeemed(
        &mut self,
        code: &str,
        revoked: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, ()> {
        let Some(link) = self
            .links
            .iter_mut()
            .find(|link| link.code.as_deref() == Some(code))
        else {
            return Ok(None);
        };
        if revoked(&link.session_id) {
            return Err(());
        }
        link.status = Status::Done;
        Ok(Some(link.session_id.clone()))
    }
}

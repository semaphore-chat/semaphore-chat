//! Joining an instance: registration, the public invite lookup, password-reset requests and
//! creating a community.

use super::{bearer_token, invalid, json_response, typed};
use crate::accounts::{new_user, plausible_email};
use crate::{Inner, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use semaphore_wire::enums::RegistrationMode;
use semaphore_wire::types::{
    CommunityResponseDto, CreateCommunityDto, CreateUserDto, ForgotPasswordRequestDto,
    PublicInviteCreatorDto, PublicInviteDto,
};
use serde_json::json;
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/users", post(register))
        .route("/api/auth/forgot-password", post(forgot_password))
        .route("/api/auth/reset-password", post(reset_password))
        .route("/api/invite/public/{code}", get(public_invite))
        .route("/api/onboarding/status", get(instance_status))
        .route("/api/invite/{code}/accept", post(accept_invite))
        .route("/api/community", post(create_community))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("POST", "/api/users") => "UserController_register",
        ("POST", "/api/auth/forgot-password") => "AuthController_forgotPassword",
        ("POST", "/api/auth/reset-password") => "AuthController_resetPassword",
        ("GET", "/api/invite/public/{code}") => "InviteController_getPublicInvite",
        ("GET", "/api/onboarding/status") => "OnboardingController_getStatus",
        ("POST", "/api/invite/{code}/accept") => "inviteControllerAcceptInvite",
        ("POST", "/api/community") => "CommunityController_create",
        _ => return None,
    })
}

/// The instance's registration mode: a `public_settings` control wins, else the instance settings
/// the admin page edits. Read before the accounts lock, which it never holds with another.
pub(super) fn registration_mode(inner: &Inner) -> RegistrationMode {
    if let Some(mode) = lock(&inner.accounts)
        .public_settings
        .get("registrationMode")
        .cloned()
    {
        return serde_json::from_value(mode).unwrap_or(RegistrationMode::InviteOnly);
    }
    lock(&inner.w6_instance).settings.registration_mode.clone()
}

/// `UserService.createUser`, which honours the instance's registration mode: `CLOSED` refuses
/// before anything else, `INVITE_ONLY` needs a usable code, and `OPEN` takes a code when one is
/// given. An unknown, expired, used-up or disabled code is a 404, checked before any name; a taken
/// username or email is a 409. The username is stored lowercase, and is the display name.
async fn register(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let Ok(dto) = typed::<CreateUserDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    if dto
        .email
        .as_deref()
        .is_some_and(|email| !plausible_email(email))
    {
        return invalid("email must be an email");
    }
    let mode = registration_mode(&inner);
    if mode == RegistrationMode::Closed {
        return inner.error(
            403,
            "FORBIDDEN",
            "Registration is closed on this server",
            false,
        );
    }
    let now = inner.now();
    let username = dto.username.to_lowercase();
    // `UserService.createUser`: a code, when given, must be usable; `OPEN` registers without one,
    // and an empty code counts as none, as the backend's falsy check does.
    let code = dto
        .code
        .as_deref()
        .map(String::as_str)
        .filter(|code| !code.is_empty());
    let wanted = {
        let accounts = lock(&inner.accounts);
        code.and_then(|code| {
            accounts
                .invites
                .iter()
                .position(|invite| invite.code == code && invite.usable(now))
        })
    };
    let mut custom_link = None;
    let invite = match (mode == RegistrationMode::Open, wanted) {
        // Open with no code: no invite, and the account joins no community.
        (true, None) if code.is_none() => None,
        (_, Some(index)) => Some(index),
        _ => {
            let Some((community_id, link)) =
                code.and_then(|code| crate::admin::find_custom_link(&inner, code))
            else {
                return inner.error(
                    404,
                    "NOT_FOUND",
                    "No invite found for the provided code.",
                    false,
                );
            };
            if mode != RegistrationMode::Open {
                return inner.error(
                    403,
                    "CUSTOM_LINK_NO_SIGN_UP",
                    "This link is for people who already have an account here. Ask someone on this server for an invite link.",
                    false,
                );
            }
            custom_link = Some((community_id, link.name));
            None
        }
    };
    if let Some((community_id, name)) = &custom_link
        && !lock(&inner.admin)
            .custom_links
            .get(community_id)
            .is_some_and(|link| link.name == *name)
    {
        return inner.error(
            404,
            "NOT_FOUND",
            "No invite found for the provided code.",
            false,
        );
    }
    let mut accounts = lock(&inner.accounts);

    let username_taken = accounts.credentials.contains_key(&username)
        || std::iter::once(&inner.scenario.me)
            .chain(inner.scenario.users.iter())
            .any(|user| user.username.to_lowercase() == username);
    let email_taken = dto.email.as_ref().is_some_and(|email| {
        accounts
            .credentials
            .values()
            .any(|credential| credential.email.as_ref() == Some(email))
    });
    if username_taken || email_taken {
        drop(accounts);
        let field = if username_taken { "username" } else { "email" };
        return inner.error(
            409,
            "CONFLICT",
            format!("A user with this {field} already exists."),
            false,
        );
    }

    let id = accounts.new_id("user");
    let user = new_user(id.clone(), &username);
    accounts.users.insert(id.clone(), user.clone());
    accounts.create_appearance(&id, now);
    accounts.credentials.insert(
        username,
        crate::accounts::Credential {
            user_id: id.clone(),
            password: dto.password.to_string(),
            email: dto.email.clone(),
        },
    );
    if let Some(invite) = invite {
        accounts.invites[invite].uses += 1;
    }
    drop(accounts);
    if let Some((community_id, name)) = custom_link {
        if let Some(link) = lock(&inner.admin).custom_links.get_mut(&community_id)
            && link.name == name
        {
            link.uses += 1;
        }
        crate::rbac::add_member(&inner, &community_id, &id);
    }
    json_response(
        StatusCode::CREATED,
        serde_json::to_value(user).expect("a user serializes"),
    )
}

/// Always the same answer, whether or not the email has an account.
async fn forgot_password(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let Ok(dto) = typed::<ForgotPasswordRequestDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    if !plausible_email(&dto.email) {
        return invalid("email must be an email");
    }
    let _ = inner;
    json_response(
        StatusCode::OK,
        json!({ "message": "If an account with that email exists, a reset link has been sent." }),
    )
}

/// The body as the endpoint takes it, checked here rather than by the generated type so the
/// password rules answer in the backend DTO's own words.
#[derive(serde::Deserialize)]
struct ResetBody {
    token: String,
    #[serde(rename = "newPassword")]
    new_password: String,
}

/// `PasswordResetService.resetPassword`: one generic 400 for a token that is unknown, already
/// used or expired; the DTO's 8 to 128 characters for the password; single use; the account's
/// sessions end, as the backend revokes them.
async fn reset_password(State(inner): State<Arc<Inner>>, body: Bytes) -> Response {
    let Ok(dto) = typed::<ResetBody>(&body) else {
        return invalid("The request body does not match the contract");
    };
    if dto.token.chars().count() > 128 {
        return invalid("token must be shorter than or equal to 128 characters");
    }
    let length = dto.new_password.chars().count();
    if length < 8 {
        return invalid("Password must be at least 8 characters");
    }
    if length > 128 {
        return invalid("Password must be at most 128 characters");
    }
    let now = inner.now();
    let index = lock(&inner.accounts)
        .password_resets
        .iter()
        .position(|reset| reset.token == dto.token && !reset.used && reset.expires_at > now);
    let Some(index) = index else {
        return inner.error(400, "BAD_REQUEST", "Invalid or expired reset token", false);
    };
    let user_id = {
        let mut accounts = lock(&inner.accounts);
        accounts.password_resets[index].used = true;
        accounts.password_resets[index].user_id.clone()
    };
    {
        let mut accounts = lock(&inner.accounts);
        for credential in accounts.credentials.values_mut() {
            if credential.user_id == user_id {
                credential.password = dto.new_password.clone();
            }
        }
        for session in &mut accounts.sessions {
            if session.user_id == user_id {
                session.revoked = true;
            }
        }
    }
    json_response(
        StatusCode::OK,
        json!({ "message": "Password has been reset." }),
    )
}

/// `OnboardingService.getStatus`: an instance with no users yet must be set up in a browser. The
/// fake always has its scenario's users, so this answers "set up" unless a control says a fresh
/// instance. A fresh one gets a setup token, as the backend makes one on every such read.
async fn instance_status(State(inner): State<Arc<Inner>>) -> Response {
    let needs_setup = lock(&inner.accounts).needs_setup;
    // The fake runs as a `REQUIRE_SETUP_TOKEN=false` instance: a fresh one hands the wizard its
    // token, which a default instance never sends.
    let mut body = json!({
        "needsSetup": needs_setup,
        "hasUsers": !needs_setup,
        "setupTokenRequired": false,
    });
    if needs_setup {
        body["setupToken"] = json!("fixture-setup-token");
    }
    json_response(StatusCode::OK, body)
}

/// `InviteService.getPublicInvite`: what the join screen shows. Every unusable code answers 404
/// with its own reason (expiry and exhaustion before `disabled`, as the backend orders them), so
/// the join screen can say why and a generated client never decodes an empty body.
async fn public_invite(State(inner): State<Arc<Inner>>, Path(code): Path<String>) -> Response {
    let now = inner.now();
    let invite = lock(&inner.accounts)
        .invites
        .iter()
        .find(|invite| invite.code == code)
        .cloned();
    let Some(invite) = invite else {
        let Some((_, link)) = crate::admin::find_custom_link(&inner, &code) else {
            return inner.error(
                404,
                "INVITE_NOT_FOUND",
                "This invite link is invalid.",
                false,
            );
        };
        return json_response(
            StatusCode::OK,
            json!({
                "allowsSignUp": registration_mode(&inner) == RegistrationMode::Open,
                "code": link.name,
                "createdBy": null,
                "disabled": false,
                "maxUses": null,
                "uses": link.uses,
                "validUntil": null,
            }),
        );
    };
    if invite.valid_until.is_some_and(|until| now > until) {
        return inner.error(404, "INVITE_EXPIRED", "This invite has expired.", false);
    }
    if invite.max_uses.is_some_and(|max| invite.uses >= max) {
        return inner.error(
            404,
            "INVITE_EXHAUSTED",
            "This invite has reached its maximum number of uses.",
            false,
        );
    }
    if invite.disabled {
        return inner.error(
            404,
            "INVITE_DISABLED",
            "This invite has been disabled.",
            false,
        );
    }
    let dto = PublicInviteDto {
        allows_sign_up: Some(true),
        code: invite.code.clone(),
        created_by: invite
            .created_by
            .clone()
            .map(|username| PublicInviteCreatorDto { username }),
        disabled: invite.disabled,
        max_uses: invite.max_uses,
        uses: invite.uses,
        valid_until: invite.valid_until,
    };
    json_response(
        StatusCode::OK,
        serde_json::to_value(dto).expect("an invite serializes"),
    )
}

/// `CommunityService.create`: the creator is the first member, with a "general" channel. A taken
/// name is a 409; an avatar or banner must be the creator's own upload of that kind.
async fn create_community(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(dto) = typed::<CreateCommunityDto>(&body) else {
        return invalid("The request body does not match the contract");
    };
    let creator = inner.user_of(bearer_token(&headers));

    for (wanted, resource_type) in [
        (&dto.avatar, "COMMUNITY_AVATAR"),
        (&dto.banner, "COMMUNITY_BANNER"),
    ] {
        let Some(file_id) = wanted
            .as_ref()
            .and_then(Option::as_ref)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let own = lock(&inner.data)
            .files
            .get(file_id)
            .is_some_and(|file| file.uploaded_by == creator && file.resource_type == resource_type);
        if !own {
            return inner.error(
                403,
                "FILE_NOT_OWNED",
                "You can only use images you uploaded",
                false,
            );
        }
    }

    let name = dto.name.to_string();
    let duplicate = inner
        .scenario
        .communities
        .iter()
        .any(|community| community.name == name)
        || lock(&inner.accounts)
            .communities
            .iter()
            .any(|created| created.community.name == name);
    if duplicate {
        return inner.error(409, "CONFLICT", "Duplicate community name", false);
    }

    let community = inner.create_community(
        &creator,
        &name,
        dto.description.flatten().map(|text| text.to_string()),
        dto.avatar.flatten().filter(|id| !id.is_empty()),
        dto.banner.flatten().filter(|id| !id.is_empty()),
    );
    inner.emit_to_user(
        &creator,
        "memberAddedToCommunity",
        json!({ "communityId": community.id, "userId": creator }),
    );
    json_response(
        StatusCode::CREATED,
        serde_json::to_value(CommunityResponseDto {
            avatar: community.avatar,
            banner: community.banner,
            created_at: community.created_at,
            description: community.description,
            id: community.id,
            name: community.name,
        })
        .expect("a community serializes"),
    )
}

/// `MembershipService.acceptInvite`: an existing account joins the communities an invite names.
/// A usable code is required (404 with its message otherwise); each community is joined, or
/// skipped as `already_member` (the invite spends no use on it) or `banned`. The use is redeemed
/// once, only when at least one community is actually joined, as the backend does under its row
/// lock.
async fn accept_invite(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(code): Path<String>,
) -> Response {
    let user = inner.user_of(bearer_token(&headers));
    let now = inner.now();
    let invite = lock(&inner.accounts)
        .invites
        .iter()
        .find(|invite| invite.code == code && invite.usable(now))
        .cloned();
    let Some(invite) = invite else {
        return accept_custom_link(&inner, &user, &code);
    };

    let mut joined: Vec<serde_json::Value> = Vec::new();
    let mut skipped: Vec<serde_json::Value> = Vec::new();
    let mut pending: Vec<(String, String)> = Vec::new();
    for community_id in &invite.community_ids {
        let name = inner
            .scenario
            .community(community_id)
            .map(|community| community.name.clone())
            .unwrap_or_else(|| community_id.clone());
        if crate::rbac::is_member(&inner, community_id, &user) {
            skipped.push(json!({
                "id": community_id, "name": name, "reason": "already_member",
            }));
        } else {
            pending.push((community_id.clone(), name));
        }
    }
    if pending.is_empty() {
        return json_response(
            StatusCode::OK,
            json!({ "joined": joined, "skipped": skipped }),
        );
    }

    // Redeem first: one use, however many communities follow.
    let redeemed = {
        let mut accounts = lock(&inner.accounts);
        match accounts
            .invites
            .iter_mut()
            .find(|invite| invite.code == code && invite.usable(now))
        {
            Some(invite) => {
                invite.uses += 1;
                true
            }
            None => false,
        }
    };
    if !redeemed {
        return inner.error(
            404,
            "NOT_FOUND",
            "No invite found for the provided code.",
            false,
        );
    }

    for (community_id, name) in pending {
        if crate::rbac::is_banned(&inner, &community_id, &user) {
            skipped.push(json!({ "id": community_id, "name": name, "reason": "banned" }));
            continue;
        }
        crate::rbac::add_member(&inner, &community_id, &user);
        inner.emit_to_user(
            &user,
            "memberAddedToCommunity",
            json!({ "communityId": community_id, "userId": user }),
        );
        joined.push(json!({ "id": community_id, "name": name }));
    }

    json_response(
        StatusCode::OK,
        json!({ "joined": joined, "skipped": skipped }),
    )
}

/// `MembershipService.acceptInvite`'s custom-link branch: join its one community and count one
/// use only when somebody actually joined.
fn accept_custom_link(inner: &Inner, user: &str, code: &str) -> Response {
    let Some((community_id, link)) = crate::admin::find_custom_link(inner, code) else {
        return inner.error(
            404,
            "NOT_FOUND",
            "No invite found for the provided code.",
            false,
        );
    };
    let Some(community) = crate::admin::community(inner, &community_id) else {
        return inner.error(
            404,
            "NOT_FOUND",
            "No invite found for the provided code.",
            false,
        );
    };
    if crate::rbac::is_member(inner, &community_id, user) {
        return json_response(
            StatusCode::OK,
            json!({
                "joined": [],
                "skipped": [{
                    "id": community_id, "name": community.name, "reason": "already_member",
                }],
            }),
        );
    }
    if crate::rbac::is_banned(inner, &community_id, user) {
        return json_response(
            StatusCode::OK,
            json!({
                "joined": [],
                "skipped": [{
                    "id": community_id, "name": community.name, "reason": "banned",
                }],
            }),
        );
    }
    crate::rbac::add_member(inner, &community_id, user);
    inner.emit_to_user(
        user,
        "memberAddedToCommunity",
        json!({ "communityId": community_id, "userId": user }),
    );
    if let Some(current) = lock(&inner.admin).custom_links.get_mut(&community_id)
        && current.name == link.name
    {
        current.uses += 1;
    }
    json_response(
        StatusCode::OK,
        json!({ "joined": [{ "id": community_id, "name": community.name }], "skipped": [] }),
    )
}

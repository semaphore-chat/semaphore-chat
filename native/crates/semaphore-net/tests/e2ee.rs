//! Encrypted-chat device calls over the real transport: the session read from the token's claims,
//! generation checks before and after a call, errors mapped to status and code, and every call's
//! path and method.

mod common;

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine;
use common::*;
use semaphore_core::backend::{E2eeBackend, E2eeCallError, E2eeSession, SessionBackend};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_wire::types as wire;
use serde_json::{Value, json};

const ME: &str = "get /api/e2ee/me";
const ME_JSON: &str = r#"{"devices":[],"lists":[],"now":0,"sealed":false}"#;
const NOT_FOUND: &str =
    r#"{"statusCode":404,"message":"none","errorCode":"NOT_FOUND","retryable":false}"#;
const UNAUTHENTICATED_JSON: &str =
    r#"{"statusCode":401,"message":"no","errorCode":"UNAUTHENTICATED","retryable":false}"#;

fn jwt_claims(claims: Value) -> String {
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = engine.encode(r#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = engine.encode(serde_json::to_vec(&claims).unwrap());
    format!("{header}.{payload}.sig")
}

fn jwt(sub: &str, sid: Option<&str>, tag: &str) -> String {
    let mut claims = json!({ "sub": sub, "tag": tag });
    if let Some(sid) = sid {
        claims["sid"] = json!(sid);
    }
    jwt_claims(claims)
}

fn backend(secrets: Arc<Secrets>) -> HttpBackend {
    HttpBackend::new(secrets, ClientInfo::desktop())
}

/// A stub that signs in with `access` (and answers refreshes with `refreshed`), then asks `routes`.
async fn backend_with(
    access: &str,
    refreshed: &str,
    routes: impl Fn(&Request) -> Option<(u16, String)> + Send + Sync + 'static,
) -> (Stub, HttpBackend, E2eeSession) {
    let (access, refreshed) = (access.to_owned(), refreshed.to_owned());
    let stub = Stub::start(move |request| {
        if request.is(LOGIN) {
            let body = json!({ "accessToken": access, "refreshToken": "refresh-1" });
            return (200, body.to_string());
        }
        if request.is(REFRESH) {
            let body = json!({ "accessToken": refreshed });
            return (200, body.to_string());
        }
        routes(request).unwrap_or_else(|| (404, NOT_FOUND.to_owned()))
    })
    .await;
    let secrets = Arc::new(Secrets::default());
    let backend = backend(secrets);
    signed_in(&backend, &stub).await;
    let session = backend.e2ee_session().expect("a signed-in session");
    (stub, backend, session)
}

fn first_line(request: &Request) -> &str {
    request.head.lines().next().unwrap_or("")
}

#[tokio::test]
async fn session_reads_sub_and_sid_from_the_token_under_one_lock() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, _backend, session) = backend_with(&access, &access, |_| None).await;
    assert_eq!(session.address, stub.url);
    assert_eq!(session.user, "user-1");
    assert_eq!(session.session, "sid-1");
    assert!(session.generation > 0);

    for token in [
        jwt("user-1", None, "missing-sid"),
        jwt_claims(json!({ "sub": "user-1" })),
        jwt_claims(json!({ "sid": "sid-1" })),
        jwt_claims(json!({ "sub": "user-1", "sid": 7 })),
        "not-a-jwt".to_owned(),
        "a.b.c".to_owned(),
    ] {
        let token_for_stub = token.clone();
        let stub = Stub::start(move |request| {
            if request.is(LOGIN) {
                let body = json!({ "accessToken": token_for_stub, "refreshToken": "refresh-1" });
                (200, body.to_string())
            } else {
                (404, NOT_FOUND.to_owned())
            }
        })
        .await;
        let backend = backend(Arc::new(Secrets::default()));
        signed_in(&backend, &stub).await;
        assert!(backend.e2ee_session().is_none(), "{token}");
    }

    let stub = Stub::start(|_| (404, NOT_FOUND.to_owned())).await;
    let backend = backend(Arc::new(Secrets::default()));
    backend.set_server_url(stub.url.clone());
    assert!(backend.e2ee_session().is_none(), "no token");
}

#[tokio::test]
async fn a_generation_moved_before_sending_sends_nothing() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, backend, session) = backend_with(&access, &access, |request| {
        if request.is(ME) {
            Some((200, ME_JSON.to_owned()))
        } else {
            None
        }
    })
    .await;

    // A new sign-in moves the generation on.
    backend.auth_controller_login(credentials()).await.unwrap();

    let error = backend.e2ee_controller_get_me(&session).await.unwrap_err();
    assert_eq!(error, E2eeCallError::NotSent);
    assert_eq!(stub.count(ME), 0, "nothing was sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_is_dropped_when_the_generation_moves_while_waiting() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, backend, session) = backend_with(&access, &access, |request| {
        if request.is(ME) {
            Some((200, ME_JSON.to_owned()))
        } else {
            None
        }
    })
    .await;

    stub.hold(ME);
    let call = tokio::spawn({
        let backend = backend.clone();
        let session = session.clone();
        async move { backend.e2ee_controller_get_me(&session).await }
    });
    until("the device call to reach the server", || {
        stub.count(ME) == 1
    })
    .await;

    backend.auth_controller_login(credentials()).await.unwrap();
    stub.release(ME);

    let error = call.await.unwrap().unwrap_err();
    assert_eq!(error, E2eeCallError::SessionChanged);
}

#[tokio::test]
async fn a_refused_call_reports_the_status_and_the_servers_code() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (_stub, backend, session) = backend_with(&access, &access, |request| {
        if request.is(ME) {
            Some((
                409,
                r#"{"statusCode":409,"message":"conflict","errorCode":"CONFLICT","retryable":false}"#
                    .to_owned(),
            ))
        } else {
            None
        }
    })
    .await;
    let error = backend.e2ee_controller_get_me(&session).await.unwrap_err();
    assert_eq!(
        error,
        E2eeCallError::Failed {
            status: Some(409),
            code: Some("CONFLICT".into()),
            retry_after_ms: None,
        }
    );

    let (_stub, backend, session) = backend_with(&access, &access, |request| {
        if request.is(ME) {
            Some((403, "<html>forbidden</html>".to_owned()))
        } else {
            None
        }
    })
    .await;
    let error = backend.e2ee_controller_get_me(&session).await.unwrap_err();
    assert_eq!(
        error,
        E2eeCallError::Failed {
            status: Some(403),
            code: None,
            retry_after_ms: None,
        }
    );
}

#[tokio::test]
async fn no_answer_is_reported_as_no_answer() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, backend, session) = backend_with(&access, &access, |request| {
        if request.is(ME) {
            Some((200, ME_JSON.to_owned()))
        } else {
            None
        }
    })
    .await;
    stub.drop_next(ME);

    let error = backend.e2ee_controller_get_me(&session).await.unwrap_err();
    assert_eq!(
        error,
        E2eeCallError::Failed {
            status: None,
            code: None,
            retry_after_ms: None,
        }
    );
}

#[tokio::test]
async fn the_sending_key_calls_report_no_answer_too() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, backend, session) = backend_with(&access, &access, |_| None).await;
    let no_answer = E2eeCallError::Failed {
        status: None,
        code: None,
        retry_after_ms: None,
    };

    stub.drop_next("get /api/e2ee/keys/missing");
    let error = backend
        .e2ee_missing_keys(&session, "dev".into(), None, None)
        .await
        .unwrap_err();
    assert_eq!(error, no_answer);

    stub.drop_next("get /api/e2ee/keys?");
    let error = backend
        .e2ee_keys(&session, vec!["ref".into()])
        .await
        .unwrap_err();
    assert_eq!(error, no_answer);

    stub.drop_next("post /api/e2ee/keys/seals");
    let error = backend
        .e2ee_post_seals(&session, "dev".into(), Vec::new())
        .await
        .unwrap_err();
    assert_eq!(error, no_answer);
}

#[tokio::test]
async fn a_401_refreshes_and_retries_for_the_same_account() {
    let access = jwt("user-1", Some("sid-1"), "old");
    let refreshed = jwt("user-1", Some("sid-1"), "new");
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let (stub, backend, session) = backend_with(&access, &refreshed, move |request| {
        if request.is(ME) {
            let n = seen.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Some((401, UNAUTHENTICATED_JSON.to_owned()))
            } else {
                Some((200, ME_JSON.to_owned()))
            }
        } else {
            None
        }
    })
    .await;

    backend.e2ee_controller_get_me(&session).await.unwrap();

    assert_eq!(stub.count(REFRESH), 1);
    let sent = stub.to(ME);
    assert_eq!(sent.len(), 2);
    assert!(
        sent[1].head.contains(&format!(
            "authorization: bearer {}",
            refreshed.to_lowercase()
        )),
        "{}",
        sent[1].head
    );
}

#[tokio::test]
async fn a_401_never_retries_into_another_account() {
    let access = jwt("user-1", Some("sid-1"), "old");
    let other = jwt("user-2", Some("sid-1"), "new");
    let (stub, backend, session) = backend_with(&access, &other, |request| {
        if request.is(ME) {
            Some((401, UNAUTHENTICATED_JSON.to_owned()))
        } else {
            None
        }
    })
    .await;

    let error = backend.e2ee_controller_get_me(&session).await.unwrap_err();
    assert_eq!(error, E2eeCallError::SessionChanged);
    assert_eq!(stub.count(REFRESH), 1);
    assert_eq!(stub.count(ME), 1, "nothing was sent as the other account");
}

#[tokio::test]
async fn every_call_uses_its_route_and_method() {
    let access = jwt("user-1", Some("sid-1"), "one");
    let (stub, backend, session) = backend_with(&access, &access, |request| {
        let reply = if request.is("get /api/e2ee/me") {
            ME_JSON
        } else if request.is("post /api/e2ee/devices") {
            r#"{"id":"dev","role":1,"sealKey":"s","signKey":"k","status":"listed","userId":"u"}"#
        } else if request.is("post /api/e2ee/lists") {
            r#"{"generation":1,"head":"h","number":1,"userId":"u"}"#
        } else if request.is("get /api/e2ee/lists") {
            "[]"
        } else if request.is("put /api/e2ee/handover/") || request.is("get /api/e2ee/handover/") {
            r#"{"createdAt":"2026-12-01T00:00:00Z","deviceId":"dev","note":"n"}"#
        } else if request.is("get /api/auth/sessions") {
            "[]"
        } else if request.is("delete /api/auth/sessions/") {
            r#"{"message":"ok"}"#
        } else {
            return None;
        };
        Some((200, reply.to_owned()))
    })
    .await;

    let me = backend.e2ee_controller_get_me(&session).await.unwrap();
    assert!(me.devices.is_empty());
    let device = backend
        .e2ee_controller_register_device(
            &session,
            wire::RegisterEeDeviceDto {
                consent: None,
                proof: "p".into(),
                seal_key: "s".into(),
                sign_key: "k".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(device.id, "dev");
    let user_id = "11111111-1111-1111-1111-111111111111";
    let lists = backend
        .e2ee_controller_get_lists(&session, Some(vec![user_id.parse().unwrap()]))
        .await
        .unwrap();
    assert!(lists.is_empty());
    let head = backend
        .e2ee_controller_create_list(
            &session,
            wire::CreateEeListDto {
                entries: "e".parse().unwrap(),
                oidc_flow: None,
                password: None,
                proof_nonce: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(head.head, "h");
    let head = backend
        .e2ee_controller_add_entries(
            &session,
            user_id.into(),
            wire::AddEeListEntriesDto {
                entries: vec!["e".parse().unwrap()],
                from: NonZeroU64::new(1).unwrap(),
                generation: NonZeroU64::new(1).unwrap(),
            },
        )
        .await
        .unwrap();
    assert_eq!(head.head, "h");
    let note = backend
        .e2ee_keys_controller_get_handover(&session, "dev".into())
        .await
        .unwrap();
    assert_eq!(note.note, "n");
    let note = backend
        .e2ee_keys_controller_put_handover(
            &session,
            "dev".into(),
            wire::PutEeHandoverDto {
                note: "n".parse().unwrap(),
            },
        )
        .await
        .unwrap();
    assert_eq!(note.note, "n");
    let sessions = backend.e2ee_sessions(&session).await.unwrap();
    assert!(sessions.is_empty());
    let ended = backend
        .e2ee_end_session(&session, "session-1".into())
        .await
        .unwrap();
    assert_eq!(ended.message, "ok");

    let requests = stub.requests();
    let lines: Vec<&str> = requests.iter().map(first_line).collect();
    for expected in [
        "get /api/e2ee/me ",
        "post /api/e2ee/devices ",
        "get /api/e2ee/lists?userids=",
        "post /api/e2ee/lists ",
        "post /api/e2ee/lists/11111111-1111-1111-1111-111111111111/entries ",
        "put /api/e2ee/handover/dev ",
        "get /api/e2ee/handover/dev ",
        "get /api/auth/sessions ",
        "delete /api/auth/sessions/session-1 ",
    ] {
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.starts_with(expected))
                .count(),
            1,
            "{expected}: {lines:?}"
        );
    }
}

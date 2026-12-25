use super::*;

fn answer(status: u16, code: &str) -> BackendResult<()> {
    Err(BackendError {
        status,
        code: ErrorCode::Unknown(code.into()),
        message: "why".into(),
        retryable: false,
        retry_after_ms: None,
    })
}

async fn unasked() -> BackendResult<()> {
    panic!("a server that says its level is asked nothing more")
}

#[tokio::test]
async fn a_level_decides_without_asking() {
    assert!(!server_is_too_old(Some(MIN_API_LEVEL), unasked()).await);
    assert!(!server_is_too_old(Some(MIN_API_LEVEL + 5), unasked()).await);
    assert!(server_is_too_old(Some(MIN_API_LEVEL - 1), unasked()).await);
}

#[tokio::test]
async fn without_a_level_only_the_servers_own_no_such_route_is_too_old() {
    assert!(server_is_too_old(None, async { answer(404, "NOT_FOUND") }).await);
    assert!(!server_is_too_old(None, async { Ok(()) }).await);
    for (status, code) in [
        (401, "UNAUTHORIZED"),
        (403, "FORBIDDEN"),
        (404, "UNKNOWN"),
        (429, "RATE_LIMITED"),
        (500, "UNKNOWN"),
        (502, "UNKNOWN"),
        (0, client_codes::CLIENT_UNREACHABLE),
        (0, client_codes::CLIENT_TLS),
        (0, client_codes::CLIENT_INVALID_RESPONSE),
    ] {
        assert!(
            !server_is_too_old(None, async { answer(status, code) }).await,
            "{status} {code}"
        );
    }
}

#[test]
fn only_an_older_semaphore_servers_settings_are_recognised() {
    let older = br#"{"name":"Home","registrationMode":"OPEN","maxFileSizeBytes":1}"#;
    assert_eq!(older_server_name(older).as_deref(), Some("Home"));
    for other in [
        &b"<html>Welcome</html>"[..],
        br#"{"name":"Some API"}"#,
        br#"{"registrationMode":"OPEN"}"#,
        br#"{"name":7,"registrationMode":"OPEN"}"#,
        br#"["name","registrationMode"]"#,
        br#"{"name":"New","registrationMode":"OPEN","apiLevel":3}"#,
        br#"{"name":"New","registrationMode":"OPEN","attachmentTypeCaps":{}}"#,
    ] {
        assert_eq!(older_server_name(other), None, "{other:?}");
    }
}

#[test]
fn the_server_is_named_by_name_or_address() {
    assert!(server_too_old_text("https://chat.example", Some("Home")).starts_with("Home runs "));
    for name in [None, Some(""), Some("  ")] {
        assert!(
            server_too_old_text("https://chat.example:8443", name)
                .starts_with("chat.example:8443 runs "),
            "{name:?}"
        );
    }
}

#[test]
fn the_error_is_told_from_others() {
    let error = server_too_old_error("Home".into());
    assert_eq!(too_old_name(&error), Some("Home"));
    assert_eq!(
        too_old_name(&BackendError {
            status: 500,
            ..error
        }),
        None
    );
}

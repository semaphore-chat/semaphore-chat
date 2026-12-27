//! The connect step's attempts and the name typed on it, and the sign-in screen's notices.

use super::super::inbox::tests::{AppRig, app_rig};
use super::*;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::backend::SessionBackend;
use semaphore_core::model::{ErrorView, SessionState};
use semaphore_core::platform::{Clock, CoreError, SecretStore};
use semaphore_core::realtime::RealtimeEvent;
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::auth::AuthStep;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn info(url: &str) -> ServerInfo {
    ServerInfo {
        url: url.into(),
        name: Some("Ladle".into()),
        ..ServerInfo::default()
    }
}

#[test]
fn the_connect_steps_cancel_leaves_the_old_server_and_drops_a_late_answer() {
    let mut connect = Switch::default();
    let attempt = connect.begin().unwrap();
    // Cancel: the owner returns to the server in use, and the test's answer is stale.
    connect.cancel();
    assert!(!connect.end(attempt), "a late success adopts nothing");
    // The step opened again and answered in time.
    let attempt = connect.begin().unwrap();
    assert!(connect.end(attempt));
    assert!(!connect.end(attempt), "an answer counts once");
    // A press on Connect while testing starts no second test.
    let _ = connect.begin().unwrap();
    assert!(connect.begin().is_none());
}

#[gpui_kit::test]
fn the_name_is_saved_after_sign_in_for_its_own_server_only(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    rig.root.update(cx, |root, cx| {
        // Typed on the connect step, for a server not signed in to yet: nothing is saved.
        root.server_change.named = Some("  My server  ".into());
        assert_eq!(
            root.saved_server_label("https://chat.example.com"),
            "chat.example.com"
        );
        // Signed in: saved with the address, trimmed.
        root.remember_server_name("https://chat.example.com", cx);
        assert_eq!(
            root.settings.get().name_for("https://chat.example.com"),
            Some("My server")
        );
        assert_eq!(
            root.saved_server_label("https://chat.example.com"),
            "My server"
        );
        assert_eq!(
            root.saved_server_label("https://other.example.org"),
            "other.example.org",
            "another address has its own label"
        );
        // A later sign-in with no new name keeps the one saved.
        root.remember_server_name("https://chat.example.com", cx);
        assert_eq!(
            root.settings.get().name_for("https://chat.example.com"),
            Some("My server")
        );
        // A name that cleans to nothing is none.
        root.server_change.named = Some("   ".into());
        root.remember_server_name("https://other.example.org", cx);
        assert_eq!(
            root.settings.get().name_for("https://other.example.org"),
            None
        );
    });
}

pub(crate) struct TestSecrets;
impl SecretStore for TestSecrets {
    fn load(&self, _: String) -> Result<Option<String>, CoreError> {
        Ok(None)
    }
    fn save(&self, _: String, _: String) -> Result<(), CoreError> {
        Ok(())
    }
    fn delete(&self, _: String) -> Result<(), CoreError> {
        Ok(())
    }
}

pub(crate) struct TestClock;
impl Clock for TestClock {
    fn now_ms(&self) -> u64 {
        1_000_000
    }
}

struct AppStub {
    url: String,
    logins: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    listener: Option<std::thread::JoinHandle<()>>,
}

impl AppStub {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
        let url = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let logins = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_logins = logins.clone();
        let thread_stop = stop.clone();
        let listener_thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let logins = thread_logins.clone();
                        let stop = thread_stop.clone();
                        std::thread::spawn(move || {
                            handle_stub_request(&mut stream, &logins, &stop)
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            url,
            logins,
            stop,
            listener: Some(listener_thread),
        }
    }
}

impl Drop for AppStub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<String> {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    let (head_end, length) = loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&buffer).to_lowercase();
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (end + 4, length);
        }
    };
    while buffer.len() < head_end + length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_lowercase();
    head.lines().next().map(str::to_owned)
}

fn respond(stream: &mut TcpStream, status: u16, body: &str) {
    let reply = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

fn handle_stub_request(stream: &mut TcpStream, logins: &AtomicUsize, stop: &AtomicBool) {
    let Some(line) = read_request(stream) else {
        return;
    };
    if line.starts_with("post /api/auth/login") {
        logins.fetch_add(1, Ordering::SeqCst);
        while !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
    } else if line.starts_with("get /api/instance/settings/public") {
        respond(
            stream,
            200,
            r#"{"name":"Old","apiLevel":1,"maxFileSizeBytes":2048,"appBrowserLogin":false,"attachmentTypeCaps":{"imageBytes":1000,"videoBytes":1000,"audioBytes":1000,"documentBytes":1000},"maxMessageLength":4000,"passwordResetEnabled":false,"registrationMode":"CLOSED","desktopBrowserLogin":false,"gifSearchEnabled":false}"#,
        );
    } else if line.starts_with("get /api/onboarding/status") {
        respond(
            stream,
            200,
            r#"{"needsSetup":false,"hasUsers":true,"setupTokenRequired":true}"#,
        );
    } else {
        respond(
            stream,
            404,
            r#"{"statusCode":404,"message":"none","errorCode":"NOT_FOUND","retryable":false}"#,
        );
    }
}

fn render(cx: &mut TestAppContext, rig: &AppRig) {
    cx.update_window(rig.window, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn wait_for(cx: &mut TestAppContext, what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_stale_notice_does_not_leave_the_connect_step_and_the_form_sends_again(
    cx: &mut TestAppContext,
) {
    let stub = AppStub::start();
    let backend = HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop());
    backend.set_server_url(stub.url.clone());
    let (services, core) = crate::services::test_services(
        backend,
        Arc::new(TestClock),
        Arc::new(crate::runtime::Activity::default()),
    );
    let rig = app_rig(cx, false);
    rig.root.update(cx, |root, cx| {
        root.server_root.update(cx, |server, _| {
            server.services = Some(std::rc::Rc::new(services))
        });
        root.server = Some((stub.url.clone(), "Old".into()));
    });
    core.ingest(RealtimeEvent::AuthLost {
        reason: Some("ACCOUNT_BANNED".into()),
    });
    render(cx, &rig);

    // The screen says why the session ended, and the fields take a sign-in.
    cx.update_window(rig.window, |_, window, cx| {
        window.click("auth-username", cx);
        window.input("ava", cx);
        window.click("auth-password", cx);
        window.input("hunter2hunter2", cx);
        window.click("auth-login", cx);
    })
    .expect("window");
    wait_for(cx, "the sign-in to reach the server", || {
        stub.logins.load(Ordering::SeqCst) == 1
    });
    assert_eq!(core.session(), SessionState::SigningIn);
    render(cx, &rig);

    // "Change server" while the sign-in runs: the connect step stays, with no stale notice.
    cx.update_window(rig.window, |_, window, cx| {
        window.click("auth-change-server", cx);
    })
    .expect("window");
    render(cx, &rig);
    let step = rig
        .root
        .read_with(cx, |root, cx| {
            root.auth.as_ref().map(|auth| auth.read(cx).step().clone())
        })
        .expect("auth screen");
    assert!(
        matches!(step, AuthStep::ServerUrl { .. }),
        "the connect step stays: {step:?}"
    );

    // Cancel returns to sign-in with the spinner gone, and another sign-in goes out at once.
    cx.update_window(rig.window, |_, window, cx| {
        window.click("auth-server-cancel", cx);
    })
    .expect("window");
    render(cx, &rig);
    let busy = rig.root.read_with(cx, |root, cx| {
        root.auth
            .as_ref()
            .map(|auth| auth.read(cx).is_busy())
            .unwrap_or(false)
    });
    assert!(!busy, "Change server stopped waiting for the old sign-in");
    cx.update_window(rig.window, |_, window, cx| {
        window.click("auth-login", cx);
    })
    .expect("window");
    wait_for(cx, "the second sign-in to reach the server", || {
        stub.logins.load(Ordering::SeqCst) == 2
    });
}

/// The address and name the Electron app handed over only fill the fields: nothing is tested or
/// connected until the person presses Connect.
#[gpui_kit::test]
fn a_brought_over_server_fills_the_fields_and_waits(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            std::rc::Rc::get_mut(&mut root.config)
                .expect("the only owner")
                .imported_server = Some(crate::electron_import::ImportedServer {
                url: "http://chat.example.org:3000".into(),
                name: Some("Home".into()),
            });
            let auth = root.build_auth(window, cx);
            let auth = auth.read(cx);
            assert_eq!(
                auth.server_fields(cx),
                ("chat.example.org:3000".into(), "Home".into())
            );
            assert!(matches!(
                auth.step(),
                AuthStep::ServerUrl {
                    testing: false,
                    error: None
                }
            ));
            // An address from `--server` wins, name and all.
            std::rc::Rc::get_mut(&mut root.config)
                .expect("the only owner")
                .server_url = Some("https://other.example".into());
            let auth = root.build_auth(window, cx);
            assert_eq!(
                auth.read(cx).server_fields(cx),
                ("other.example".into(), String::new())
            );
        });
    })
    .expect("window");
}

//! Whether a server is new enough for this app, and what the apps say when it isn't.
//!
//! A server says so with `apiLevel` in its public settings. 0.16.x and 0.17.x don't send it, so
//! those are asked for a route that first existed in 0.16.0. Only an answer that shows the server
//! is older counts against it: whatever can't be told never blocks.

use crate::backend::{BackendError, BackendResult, client_codes};
use semaphore_wire::enums::ErrorCode;
use std::future::Future;
use std::time::Duration;

/// The lowest `apiLevel` this app works with: never above the server's own `API_LEVEL`
/// (`native/scripts/check-api-level.sh`).
pub const MIN_API_LEVEL: i64 = 1;
/// The first server release with that level, as the screens name it: move it with the level.
pub const MIN_SERVER_VERSION: &str = "0.16";
/// A server that sends no level is 0.16.x or 0.17.x when it has the route, else older.
const LEVEL_WITH_STYLES: i64 = 1;
const LEVEL_WITHOUT_STYLES: i64 = 0;
/// How long the route's answer is waited for before it counts as not known.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(5);

/// The screen's title.
pub const SERVER_TOO_OLD_TITLE: &str = "This server needs an update";

/// The line under it, naming the server by `name`, or by the address when it has none.
pub fn server_too_old_text(url: &str, name: Option<&str>) -> String {
    let host = url.split("://").nth(1).unwrap_or(url);
    let server = name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| host.split('/').next().unwrap_or(host));
    format!(
        "{server} runs an older version than this app works with. \
         Whoever runs it needs to update it to {MIN_SERVER_VERSION} or newer."
    )
}

/// Whether the server whose settings said `api_level` is too old. `ask` is the request for the
/// 0.16.0 route with no token ([`SessionBackend::role_styles_anonymously`]), made only when there
/// is no level, and given [`ASK_TIMEOUT`].
///
/// [`SessionBackend::role_styles_anonymously`]: crate::backend::SessionBackend::role_styles_anonymously
pub async fn server_is_too_old(
    api_level: Option<i64>,
    ask: impl Future<Output = BackendResult<()>>,
) -> bool {
    is_below(MIN_API_LEVEL, api_level, ask).await
}

async fn is_below(
    min: i64,
    api_level: Option<i64>,
    ask: impl Future<Output = BackendResult<()>>,
) -> bool {
    let level = match api_level {
        Some(level) => level,
        None => match tokio::time::timeout(ASK_TIMEOUT, ask).await {
            Ok(Ok(())) => LEVEL_WITH_STYLES,
            // The server's own refusals only: a proxy's page has no code of the server's.
            Ok(Err(error)) if error.code.as_str() != "UNKNOWN" => match error.status {
                401 | 403 => LEVEL_WITH_STYLES,
                404 if error.code.as_str() == "NOT_FOUND" => LEVEL_WITHOUT_STYLES,
                _ => return false,
            },
            _ => return false,
        },
    };
    level < min
}

/// The server's name, when `body` is the public settings of a server too old for them to decode
/// (before 0.15.0): it has the name and the registration mode, and neither `apiLevel` nor
/// `attachmentTypeCaps`. `None` for anything else.
pub fn older_server_name(body: &[u8]) -> Option<String> {
    let settings: serde_json::Value = serde_json::from_slice(body).ok()?;
    let settings = settings.as_object()?;
    if settings.contains_key("apiLevel") || settings.contains_key("attachmentTypeCaps") {
        return None;
    }
    settings.get("registrationMode")?.as_str()?;
    Some(settings.get("name")?.as_str()?.to_owned())
}

/// How a backend answers for a server that is too old: the code
/// [`client_codes::CLIENT_SERVER_TOO_OLD`], with the server's name (maybe empty) as the message.
pub fn server_too_old_error(name: String) -> BackendError {
    BackendError {
        status: 0,
        code: ErrorCode::Unknown(client_codes::CLIENT_SERVER_TOO_OLD.into()),
        message: name,
        retryable: false,
        retry_after_ms: None,
    }
}

/// The server's name (maybe empty), when `error` is [`server_too_old_error`].
pub fn too_old_name(error: &BackendError) -> Option<&str> {
    (error.status == 0 && error.code.as_str() == client_codes::CLIENT_SERVER_TOO_OLD)
        .then_some(error.message.as_str())
}

#[cfg(test)]
#[path = "compat_tests.rs"]
mod tests;

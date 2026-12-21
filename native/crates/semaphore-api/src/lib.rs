//! Generated REST client over `semaphore-wire`, plus the hand-written multipart upload and
//! file range read.
//!
//! `generated.rs` comes from `native/contract/openapi.json` through `tools/gen-api`; run
//! `native/scripts/gen-api.sh` to regenerate. Everything else here is hand-written.

pub mod error;
mod generated;
pub mod range;
pub mod upload;

pub use error::{ApiError, from_progenitor};
pub use generated::*;
pub use range::FileRange;

/// The reqwest this client is built on, so callers share one version and one connection
/// pool. `semaphore-net` configures the TLS backend.
pub use reqwest;

/// One debug line for a completed REST request: method, the operation id for generated calls or
/// a fixed path with ids only for hand-written ones (never a query string), status and duration.
pub fn log_request(method: &str, path: &str, status: u16, duration_ms: u128) {
    log::debug!("http request method={method} op={path} status={status} duration_ms={duration_ms}");
}

impl progenitor_client::ClientHooks<()> for Client {
    async fn exec(
        &self,
        request: reqwest::Request,
        info: &progenitor_client::OperationInfo,
    ) -> reqwest::Result<reqwest::Response> {
        let method = request.method().as_str().to_owned();
        // The operation, not the path: a path can carry a username, an invite code or a token,
        // and an operation id can't.
        let path = info.operation_id;
        let started = std::time::Instant::now();
        let result = self.client.execute(request).await;
        let status = result
            .as_ref()
            .map_or(0, |response| response.status().as_u16());
        log_request(&method, path, status, started.elapsed().as_millis());
        result
    }
}

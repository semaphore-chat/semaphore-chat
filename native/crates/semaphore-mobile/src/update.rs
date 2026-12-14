//! The Android client's update check: read the signed release feed and pick the APK for this
//! device ABI, when the release is newer.
//!
//! The parser, the version order and the signature policy are `semaphore-update`'s, the same
//! ones the desktop updater uses. This module only fetches (`semaphore-net`'s client, over
//! Android's own trust store) and hands the answer to Kotlin, which downloads and installs the
//! APK through Android's PackageInstaller.
//!
//! Nothing here installs anything, and no failure is fatal: a missing network, a bad signature
//! or a feed with no APK is a `Result::Err` (or `Ok(None)`), which the app shows and retries on
//! its next schedule.

use semaphore_net::http_client;
use semaphore_update::{
    Arch, DEFAULT_FEED_URL, FeedSource, MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES, SignatureCheck,
    SignatureError, check_signed_feed, feed_url_is_trusted, parse_version, signature_policy,
    signature_url, trusted_update_keys,
};

/// A newer release the device can install.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AvailableUpdate {
    /// The feed's version, e.g. `0.12.0`.
    pub version: String,
    /// The APK's URL, already checked to be https (or loopback http in a test).
    pub url: String,
    /// 64 lowercase hex digits: check the download against it before installing.
    pub sha256: String,
    /// The exact byte length to check the download against.
    pub size: u64,
    /// The release page, when the feed names one.
    pub notes_url: Option<String>,
}

/// Why the check couldn't answer. The reason is for a log or a settings line, never a crash.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum UpdateError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl UpdateError {
    fn new(reason: impl Into<String>) -> Self {
        Self::Failed {
            reason: reason.into(),
        }
    }
}

/// Checks the feed at `feed_url` for a newer APK for `arch` (`arm64` for arm64-v8a, `x86_64` for
/// an x86_64 emulator).
///
/// `override_key` is an Ed25519 public key (PEM, or base64 of the raw 32 bytes) to trust for a
/// test feed; the release feed needs none and is checked against the build's trusted keys.
/// A loopback feed with no key is not signed-checked, which is how the rigs serve one.
///
/// `running_version` is the app's own version (`versionName`). `user_agent` must be visible
/// ASCII, as the server and the feed host both see it.
///
/// Blocks on a thread and runtime of its own, as [`decline_pushed_call`] does, so it is safe from
/// any coroutine and needs no core to be running. Call it off the UI thread.
#[uniffi::export]
pub fn check_for_update(
    feed_url: String,
    override_key: Option<String>,
    running_version: String,
    arch: String,
    user_agent: String,
) -> Result<Option<AvailableUpdate>, UpdateError> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("semaphore-update".into())
        .spawn(move || {
            semaphore_net::install_crypto_provider();
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| UpdateError::new(format!("cannot start the runtime: {error}")))
                .and_then(|runtime| {
                    runtime.block_on(check_inner(
                        feed_url,
                        override_key,
                        running_version,
                        arch,
                        user_agent,
                    ))
                });
            let _ = sender.send(result);
        })
        .map_err(|error| UpdateError::new(format!("cannot start a thread: {error}")))?;
    receiver
        .recv()
        .unwrap_or_else(|_| Err(UpdateError::new("the update check panicked")))
}

async fn check_inner(
    feed_url: String,
    override_key: Option<String>,
    running_version: String,
    arch: String,
    user_agent: String,
) -> Result<Option<AvailableUpdate>, UpdateError> {
    let feed_url = feed_url.trim().to_owned();
    if !feed_url_is_trusted(&feed_url) {
        return Err(UpdateError::new("the update feed isn't an https address"));
    }
    let arch = Arch::parse(arch.trim())
        .ok_or_else(|| UpdateError::new(format!("unknown Android ABI {:?}", arch.trim())))?;
    let running = parse_version(running_version.trim())
        .map_err(|error| UpdateError::new(format!("this build's version isn't one: {error}")))?;
    // The build's own feed is compiled in on desktop; Android's is the fixed feed URL passed by
    // the app. A test feed is an override, with the same policy as `SEMAPHORE_UPDATE_URL`.
    let source = if feed_url == DEFAULT_FEED_URL {
        FeedSource::BuiltIn
    } else {
        FeedSource::Override
    };
    let check = signature_policy(
        source,
        &feed_url,
        override_key.as_deref(),
        &trusted_update_keys(),
        semaphore_net::ed25519::verify,
    )
    .map_err(|error| UpdateError::new(error.to_string()))?;

    let client = http_client().map_err(|error| UpdateError::new(error.to_string()))?;
    let body = fetch(&client, &feed_url, MAX_MANIFEST_BYTES, &user_agent, None).await?;
    let signature = match &check {
        SignatureCheck::Off => Vec::new(),
        SignatureCheck::Required(_) => {
            let url = signature_url(&feed_url)
                .ok_or_else(|| UpdateError::new("the update feed's URL has no file name"))?;
            fetch(
                &client,
                &url,
                MAX_SIGNATURE_BYTES,
                &user_agent,
                Some(SignatureError::Missing),
            )
            .await?
        }
    };
    let update = check_signed_feed(&check, &body, &signature, &running, arch)
        .map_err(|error| UpdateError::new(error.to_string()))?;
    Ok(update.map(|update| AvailableUpdate {
        version: update.version.to_string(),
        url: update.url,
        sha256: update.sha256.to_string(),
        size: update.size,
        notes_url: update.notes_url,
    }))
}

/// Fetches at most `cap` bytes. A 404/410 is `missing` when one is given (the signature file);
/// anything else that isn't a success is a plain failure.
async fn fetch(
    client: &reqwest::Client,
    url: &str,
    cap: usize,
    user_agent: &str,
    missing: Option<SignatureError>,
) -> Result<Vec<u8>, UpdateError> {
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent)
        .send()
        .await
        .map_err(|error| {
            UpdateError::new(format!("the update feed couldn't be reached: {error}"))
        })?;
    let status = response.status();
    if !status.is_success() {
        if matches!(status.as_u16(), 404 | 410)
            && let Some(missing) = missing
        {
            return Err(UpdateError::new(missing.to_string()));
        }
        return Err(UpdateError::new(format!(
            "the update feed answered {status}"
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length > cap as u64)
    {
        return Err(UpdateError::new("the update feed is larger than expected"));
    }
    let mut body = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = body
        .chunk()
        .await
        .map_err(|error| UpdateError::new(format!("the update feed was cut off: {error}")))?
    {
        if bytes.len() + chunk.len() > cap {
            return Err(UpdateError::new("the update feed is larger than expected"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

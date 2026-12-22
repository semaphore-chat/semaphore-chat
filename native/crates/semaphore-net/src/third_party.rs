//! Pictures from other sites (link-preview pictures, GIFs): the one fetcher that may ask for them,
//! where it may connect ([`destinations`]) and what it may take.
//!
//! With "Load pictures and previews from other sites" on, a message's link preview or GIF makes
//! every viewer's client fetch a URL someone else chose. [`PreviewFetcher`] makes no request while
//! the setting is off, carries nothing of the session, connects to public addresses only, and caps
//! the bytes, the redirects and the time. Desktop keeps what it fetched in its own store
//! (`semaphore-app`'s `files::third_party`); a mobile host asks through [`fetch_third_party`].

pub mod destinations;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// A picture from another site: which cap it fetches under and where the store keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThirdPartyKind {
    /// A link preview's picture.
    LinkImage,
    /// A GIF from the GIF service: a GIF message's picture or a picker preview.
    Gif,
}

impl ThirdPartyKind {
    /// Where a store keeps it, and what its log line calls it.
    pub fn folder(self) -> &'static str {
        match self {
            Self::LinkImage => "link",
            Self::Gif => "gif",
        }
    }

    /// The most a fetch of this kind may take.
    pub fn max_bytes(self) -> usize {
        match self {
            Self::LinkImage => PREVIEW_MAX_BYTES,
            Self::Gif => GIF_MAX_BYTES,
        }
    }
}

/// Top-level names that can never resolve (RFC 2606 / 6761): asking for one would only send a
/// DNS query out for nothing (the showcase scenario's GIFs live on `media.gifs.example`).
const NEVER_RESOLVES: [&str; 3] = ["example", "invalid", "test"];

/// Whether `url` is one a third-party fetch may ask for at all: http or https, to a host that
/// can exist.
pub fn fetchable_url(url: &reqwest::Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    // `domain` is `None` for an IP address, which is fine as it is.
    match url.domain() {
        Some(domain) => {
            let last = domain
                .trim_end_matches('.')
                .rsplit('.')
                .next()
                .unwrap_or("");
            !NEVER_RESOLVES
                .iter()
                .any(|reserved| last.eq_ignore_ascii_case(reserved))
        }
        None => url.host_str().is_some(),
    }
}

/// [`fetchable_url`] for a URL not parsed yet.
pub fn fetchable(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| fetchable_url(&url))
}

/// Third-party images for link previews: fetched only when allowed, and then only images, over
/// http or https, a few redirects deep, with a byte cap and a deadline, and with nothing of the
/// session (no cookies, no auth, a generic user agent).
pub struct PreviewFetcher {
    /// The settings' link preview images switch, as it is now. Shared with the client's redirect
    /// policy, so a redirect that comes back after the switch went off is not followed.
    allowed: Arc<std::sync::atomic::AtomicBool>,
    pub requests: AtomicUsize,
    client: OnceLock<Option<reqwest::Client>>,
    /// Where it may connect: public addresses only, but in the rig ([`destinations`]).
    destinations: destinations::Destinations,
}

/// What a preview fetch may take.
pub const PREVIEW_MAX_BYTES: usize = 5 * 1024 * 1024;
/// What a GIF fetch may take: 16 MiB, the most desktop's store decodes at all (`MAX_IMAGE_BYTES`).
/// GIF files are far bigger than link-preview pictures for what they show, and the GIF service's
/// full-size renditions often pass 5 MiB; past 16 MiB the frame budget would show only the first
/// frame of almost any of them anyway.
pub const GIF_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const PREVIEW_TIMEOUT: Duration = Duration::from_secs(10);
pub const PREVIEW_MAX_REDIRECTS: usize = 3;

impl PreviewFetcher {
    /// A fetcher that reaches public addresses only.
    pub fn new(allowed: bool) -> Self {
        Self::with_destinations(allowed, destinations::Destinations::PublicOnly)
    }

    /// A fetcher with its own destination rule: `AlsoPrivate` only for the rig
    /// (`AppConfig::media_allow_private`).
    pub fn with_destinations(allowed: bool, destinations: destinations::Destinations) -> Self {
        Self {
            allowed: Arc::new(std::sync::atomic::AtomicBool::new(allowed)),
            requests: AtomicUsize::new(0),
            client: OnceLock::new(),
            destinations,
        }
    }

    pub fn allowed(&self) -> bool {
        self.allowed.load(Ordering::Relaxed)
    }

    /// The switch changed: images load (or stop loading) from the next preview drawn.
    pub fn set_allowed(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    fn client(&self) -> Option<reqwest::Client> {
        self.client
            .get_or_init(|| {
                let tls = crate::tls_client_config().ok()?;
                let destinations = self.destinations.clone();
                let allowed = self.allowed.clone();
                reqwest::Client::builder()
                    .tls_backend_preconfigured(rustls::ClientConfig::clone(&tls))
                    .user_agent("Mozilla/5.0 (compatible; link preview)")
                    // Names resolve to allowed addresses only, and reqwest connects to exactly
                    // those. The environment's proxy is kept: through one, the proxy resolves
                    // names, so only IP literals are filtered (by the checks on each URL).
                    .dns_resolver(destinations::resolver(self.destinations.clone()))
                    .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                        if !allowed.load(Ordering::Relaxed) {
                            attempt.error("pictures from other sites went off")
                        } else if !fetchable_url(attempt.url()) {
                            attempt.error("a redirect left http(s) or went nowhere")
                        } else if !destinations.allows_url(attempt.url()) {
                            attempt.error("a redirect went to a private address")
                        } else if attempt.previous().len() > PREVIEW_MAX_REDIRECTS {
                            attempt.error("too many redirects")
                        } else {
                            attempt.follow()
                        }
                    }))
                    .connect_timeout(PREVIEW_TIMEOUT)
                    .timeout(PREVIEW_TIMEOUT)
                    .build()
                    .ok()
            })
            .clone()
    }

    /// A link preview's image at `url`, under [`PREVIEW_MAX_BYTES`].
    pub async fn fetch(&self, url: &str) -> Result<Vec<u8>, String> {
        self.fetch_limited(url, PREVIEW_MAX_BYTES).await
    }

    /// The image at `url`, at most `max_bytes` (from Content-Length and while it streams), or why
    /// not. Makes no request unless allowed and the URL is http(s).
    pub async fn fetch_limited(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.fetch_report(url, max_bytes).await.result
    }

    /// [`Self::fetch_limited`], with what a log line may say about it: the host, the status, the
    /// content type and the byte count, never the URL's path or query.
    pub async fn fetch_report(&self, url: &str, max_bytes: usize) -> FetchReport {
        let mut report = FetchReport {
            host: semaphore_core::text::gif::url_host(url),
            ..FetchReport::default()
        };
        report.result = self.fetch_into(url, max_bytes, &mut report).await;
        report
    }

    async fn fetch_into(
        &self,
        url: &str,
        max_bytes: usize,
        report: &mut FetchReport,
    ) -> Result<Vec<u8>, String> {
        if !self.allowed() {
            return Err("link preview images are off".into());
        }
        let parsed = reqwest::Url::parse(url).map_err(|error| error.to_string())?;
        if !fetchable_url(&parsed) || !self.destinations.allows_url(&parsed) {
            report.refused = true;
            return Err("not a URL this fetcher may ask for".into());
        }
        let client = self.client().ok_or("no HTTP client")?;
        self.requests.fetch_add(1, Ordering::SeqCst);
        // `without_url`: reqwest's errors name the whole URL, query string included.
        let response = client
            .get(parsed)
            .send()
            .await
            .map_err(|error| error.without_url().to_string())?;
        report.status = Some(response.status().as_u16());
        let final_host = response.url().host_str().map(str::to_owned);
        if final_host != report.host {
            report.final_host = final_host;
        }
        report.content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.trim().chars().take(64).collect());
        if !response.status().is_success() {
            let status = response.status();
            // The other 4xx say the request is wrong, and it would be the same next time.
            report.refused = status.is_client_error() && !matches!(status.as_u16(), 408 | 429);
            // Seconds only: a date is left to the caller's own wait.
            report.retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse().ok())
                .map(Duration::from_secs);
            return Err(format!("status {}", response.status()));
        }
        let is_image = report
            .content_type
            .as_deref()
            .is_some_and(|value| value.to_ascii_lowercase().starts_with("image/"));
        if !is_image {
            report.refused = true;
            return Err("not an image".into());
        }
        if let Some(length) = response.content_length()
            && length > max_bytes as u64
        {
            report.bytes = Some(length);
            report.refused = true;
            return Err("too big".into());
        }
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        use futures_util::StreamExt as _;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| error.without_url().to_string())?;
            if body.len() + chunk.len() > max_bytes {
                report.bytes = Some((body.len() + chunk.len()) as u64);
                report.refused = true;
                return Err("too big".into());
            }
            body.extend_from_slice(&chunk);
        }
        report.bytes = Some(body.len() as u64);
        Ok(body)
    }
}

/// One third-party fetch, as far as it got: what its log line says, and its answer.
#[derive(Debug)]
pub struct FetchReport {
    /// The asked URL's host, lower-case and without a port; never its path or query.
    pub host: Option<String>,
    /// Where redirects ended, when that's another host.
    pub final_host: Option<String>,
    pub status: Option<u16>,
    /// At most 64 characters of it.
    pub content_type: Option<String>,
    /// The body's length, or as much of it as was seen before it went over the cap.
    pub bytes: Option<u64>,
    pub result: Result<Vec<u8>, String>,
    /// The failure is an answer that won't change (a 4xx but 408 and 429, not an image, over the
    /// cap, a URL that isn't allowed), rather than one of the network's or a busy server's.
    pub refused: bool,
    /// How long a failed answer's `Retry-After` asked to be left alone.
    pub retry_after: Option<Duration>,
}

impl Default for FetchReport {
    fn default() -> Self {
        Self {
            host: None,
            final_host: None,
            status: None,
            content_type: None,
            bytes: None,
            result: Err("not fetched".into()),
            refused: false,
            retry_after: None,
        }
    }
}

impl FetchReport {
    /// The fetch's one log line: the host (never the URL), what came back and what the store did
    /// with it (`outcome`: desktop's store label, which carries a failed fetch's reason).
    pub fn log_line(&self, kind: ThirdPartyKind, outcome: &str) -> String {
        let mut line = format!(
            "third-party {} from {}",
            kind.folder(),
            self.host.as_deref().unwrap_or("?")
        );
        if let Some(final_host) = &self.final_host {
            line.push_str(&format!(" (redirected to {final_host})"));
        }
        match self.status {
            Some(status) => line.push_str(&format!(": status {status}")),
            None => line.push_str(": no response"),
        }
        line.push_str(&format!(
            ", {}",
            self.content_type.as_deref().unwrap_or("no content type")
        ));
        if let Some(bytes) = self.bytes {
            line.push_str(&format!(", {bytes} bytes"));
        }
        line.push_str(&format!(", {outcome}"));
        line
    }
}

/// THE entry point for a host that keeps no store of its own (the mobile hosts): the picture at
/// `url`, or why not. While the setting is off it refuses before anything else, with no request;
/// an answer that lands after the setting went off is dropped, not returned. Logs one line per
/// fetch (the host, never the URL).
pub async fn fetch_third_party(
    fetcher: &PreviewFetcher,
    kind: ThirdPartyKind,
    url: &str,
) -> Result<Vec<u8>, String> {
    if !fetcher.allowed() {
        return Err("pictures from other sites are off".into());
    }
    if !fetchable(url) {
        return Err("not a URL this fetcher may ask for".into());
    }
    let mut report = fetcher.fetch_report(url, kind.max_bytes()).await;
    let result = std::mem::replace(&mut report.result, Ok(Vec::new()));
    let (result, outcome) = match result {
        Ok(_) if !fetcher.allowed() => (
            Err("pictures from other sites were turned off meanwhile".to_owned()),
            "dropped: images from other sites were turned off meanwhile".to_owned(),
        ),
        Ok(bytes) => {
            let outcome = format!("handed over ({} bytes)", bytes.len());
            (Ok(bytes), outcome)
        }
        Err(why) => {
            let outcome = format!("not drawn: {why}");
            (Err(why), outcome)
        }
    };
    log::info!("{}", report.log_line(kind, &outcome));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    /// One server on 127.0.0.1 that answers a PNG once `release` fires; how many it was asked.
    async fn held_server(
        release: tokio::sync::oneshot::Receiver<()>,
    ) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            counted.fetch_add(1, Ordering::SeqCst);
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer).await;
            let _ = release.await;
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                PNG.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(PNG).await;
        });
        (format!("http://{address}/a.png"), hits)
    }

    fn local_fetcher(allowed: bool) -> PreviewFetcher {
        PreviewFetcher::with_destinations(
            allowed,
            destinations::Destinations::PublicAnd(vec!["127.0.0.1".parse().unwrap()]),
        )
    }

    #[tokio::test]
    async fn the_mobile_entry_point_asks_nothing_while_off() {
        crate::install_crypto_provider();
        let (release, held) = tokio::sync::oneshot::channel();
        let (url, hits) = held_server(held).await;
        let fetcher = local_fetcher(false);
        for kind in [ThirdPartyKind::LinkImage, ThirdPartyKind::Gif] {
            assert!(fetch_third_party(&fetcher, kind, &url).await.is_err());
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(fetcher.requests.load(Ordering::SeqCst), 0);
        let _ = release.send(());
    }

    #[tokio::test]
    async fn the_mobile_entry_point_hands_over_a_picture_while_on() {
        crate::install_crypto_provider();
        let (release, held) = tokio::sync::oneshot::channel();
        let (url, hits) = held_server(held).await;
        let fetcher = local_fetcher(true);
        let _ = release.send(());
        let bytes = fetch_third_party(&fetcher, ThirdPartyKind::LinkImage, &url)
            .await
            .expect("fetched");
        assert_eq!(bytes, PNG);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    /// The answer lands after the setting went off: refused, though the server sent it.
    #[tokio::test]
    async fn an_answer_that_lands_after_off_is_refused() {
        crate::install_crypto_provider();
        let (release, held) = tokio::sync::oneshot::channel();
        let (url, hits) = held_server(held).await;
        let fetcher = Arc::new(local_fetcher(true));
        let fetching = {
            let fetcher = fetcher.clone();
            tokio::spawn(
                async move { fetch_third_party(&fetcher, ThirdPartyKind::Gif, &url).await },
            )
        };
        while hits.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        fetcher.set_allowed(false);
        let _ = release.send(());
        let landed = fetching.await.unwrap();
        assert!(landed.is_err(), "{landed:?}");
    }

    /// A server that answers its first request, once released, with a redirect to itself, and
    /// counts every request it gets.
    async fn held_redirect(
        release: tokio::sync::oneshot::Receiver<()>,
    ) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        tokio::spawn(async move {
            let mut release = Some(release);
            while let Ok((mut stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                if let Some(release) = release.take() {
                    let _ = release.await;
                }
                let head = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{address}/b.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes()).await;
            }
        });
        (format!("http://{address}/a.png"), hits)
    }

    /// A redirect that comes back after the setting went off is not followed: no second request.
    #[tokio::test]
    async fn a_redirect_after_off_is_not_followed() {
        crate::install_crypto_provider();
        let (release, held) = tokio::sync::oneshot::channel();
        let (url, hits) = held_redirect(held).await;
        let fetcher = Arc::new(local_fetcher(true));
        let fetching = {
            let fetcher = fetcher.clone();
            tokio::spawn(
                async move { fetch_third_party(&fetcher, ThirdPartyKind::Gif, &url).await },
            )
        };
        while hits.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        fetcher.set_allowed(false);
        let _ = release.send(());
        let landed = fetching.await.unwrap();
        assert!(landed.is_err(), "{landed:?}");
        assert_eq!(hits.load(Ordering::SeqCst), 1, "the redirect was followed");
    }

    #[test]
    fn urls_that_are_not_http_or_can_never_resolve_are_not_fetchable() {
        for url in [
            "file:///etc/hosts",
            "data:image/png;base64,AA",
            "https://x.example/a.png",
        ] {
            assert!(!fetchable(url), "{url}");
        }
        assert!(fetchable("https://media.giphy.com/a.gif"));
    }
}

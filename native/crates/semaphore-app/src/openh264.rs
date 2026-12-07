//! Cisco's OpenH264, fetched in the background where this build has no H.264 encoder of its own.
//!
//! Nobody is asked: the voice settings' switch is on by default, and while it is, the app checks
//! at start whether this computer needs the library at all ([`semaphore_media_livekit::openh264::needed`]:
//! cheap checks only, no GPU is opened). Where it does, the pinned library is loaded from the
//! app's own folder, or downloaded there first. Peer connections made after it loads offer
//! H.264, so a download that finishes mid-session counts from the next share. Where files said
//! VA-API would encode and the probe at a share's start finds it doesn't, the library becomes
//! needed then, and the job starts (`root/openh264.rs`).
//!
//! The download (`semaphore-platform-desktop`'s updater code):
//! 1. `<data>/codecs/openh264/` is created this user's only and checked to be ([`prepare_private_dir`]).
//! 2. The `.bz2` streams into a new temporary file there (`O_EXCL`, 0600, no symlink followed),
//!    is cut off past its pinned size, and is read back through that descriptor and checked
//!    against its pinned SHA-256.
//! 3. It is decompressed from that same descriptor into a second new temporary file, which is
//!    read back through its descriptor and checked against the library's pinned SHA-256.
//! 4. Only then is it renamed into place, and [`semaphore_media_livekit::openh264::load`] loads
//!    it: that hashes the file again through the handle it loads from, so what runs is what was
//!    checked.
//!
//! Failures are said on the switch's status line. A download that fails for a reason that may
//! pass (the network, a server error) is tried again twice, after 10 s and a minute; after that,
//! at the next start or when the switch is turned off and on. Turning the switch off cancels a
//! download (its temporary files go); a library already loaded stays until the app restarts.

use semaphore_media_livekit::openh264::{self as oh264, LoadError, Pin};
use semaphore_platform_desktop::update::{
    DownloadError, Expected, PartFile, Sha256Digest, Stall, configure_client, fetch_verified,
    prepare_private_dir,
};
use semaphore_ui::settings::Openh264Status;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The library, decompressed, is never larger than this (2.7.0 is about 1.5 MB on every target).
const MAX_LIBRARY_BYTES: u64 = 32 << 20;
/// The waits before the second and third tries of a download that may succeed later.
const RETRY_AFTER: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(60)];

/// The switch as a job sees it. Stopping a job can't stop a load already running on a blocking
/// thread, so every load first checks the switch is still on, and holds a [`Switch`] until it is
/// done: when the last one goes, [`Switch::new`]'s receiver closes, and the app knows nothing more
/// can load and what the off status should say.
#[derive(Clone)]
pub struct Switch {
    on: Arc<AtomicBool>,
    _alive: async_channel::Sender<()>,
}

impl Switch {
    /// A switch that is on, the flag that turns it off, and a receiver that closes once this
    /// switch and every clone of it are gone.
    pub fn new() -> (Self, Arc<AtomicBool>, async_channel::Receiver<()>) {
        let on = Arc::new(AtomicBool::new(true));
        let (alive, gone) = async_channel::bounded(1);
        (
            Self {
                on: on.clone(),
                _alive: alive,
            },
            on,
            gone,
        )
    }

    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }
}

/// Where the library is kept: a folder of the app's own, under its data directory.
pub fn library_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("codecs").join("openh264")
}

/// What turning the setting on comes to before any file is touched: the pin to fetch, or the
/// status that ends it there (already loaded, not needed, nothing published for this target).
pub fn plan() -> Result<Pin, Openh264Status> {
    if let Some(version) = oh264::loaded_version() {
        return Err(Openh264Status::Ready {
            version: version.into(),
        });
    }
    if let Some(encoder) = oh264::own_encoder() {
        return Err(Openh264Status::NotNeeded(encoder.into()));
    }
    oh264::pin().ok_or(Openh264Status::Unavailable)
}

/// The HTTP client a download uses: the app's TLS trust, and the updater's redirect rule and
/// timeouts.
pub fn client() -> Result<reqwest::Client, String> {
    let tls = semaphore_net::tls_client_config().map_err(|error| error.to_string())?;
    let builder =
        reqwest::Client::builder().tls_backend_preconfigured(rustls::ClientConfig::clone(&tls));
    configure_client(builder)
        .build()
        .map_err(|error| error.to_string())
}

/// Makes the library ready: loads the copy in `dir`, or downloads it there and loads it. Every
/// status on the way goes to `report`; the last is also returned. Runs until it is ready or has
/// failed for good; dropping the future cancels it and removes its temporary files.
pub async fn run(
    client: &reqwest::Client,
    dir: &Path,
    user_agent: &str,
    switch: &Switch,
    report: &mut (dyn FnMut(Openh264Status) + Send),
) -> Openh264Status {
    let status = match plan() {
        Err(status) => status,
        Ok(pin) => {
            report(Openh264Status::Checking);
            prepare(client, dir, &pin, user_agent, switch, report).await
        }
    };
    report(status.clone());
    status
}

async fn prepare(
    client: &reqwest::Client,
    dir: &Path,
    pin: &Pin,
    user_agent: &str,
    switch: &Switch,
    report: &mut (dyn FnMut(Openh264Status) + Send),
) -> Openh264Status {
    if let Err(error) = prepare_private_dir(dir) {
        return failed(format!("its folder can't be used: {error}"));
    }
    sweep(dir, pin.file);
    let path = dir.join(pin.file);
    match load_existing(&path, switch).await {
        Existing::Loaded(version) => return Openh264Status::Ready { version },
        Existing::Missing => {}
        Existing::Damaged(why) => {
            log::warn!("the downloaded OpenH264 is damaged ({why}); downloading it again");
            let _ = std::fs::remove_file(&path);
        }
        Existing::WontLoad(why) => return failed(why),
        Existing::Off => return Openh264Status::Off,
    }
    let mut attempt = 0;
    loop {
        match download(client, dir, pin, user_agent, report).await {
            Ok(()) => break,
            Err(error) if error.retryable() && attempt < RETRY_AFTER.len() => {
                log::warn!("downloading OpenH264: {error:?}; trying again");
                report(Openh264Status::Downloading { percent: 0 });
                tokio::time::sleep(RETRY_AFTER[attempt]).await;
                attempt += 1;
            }
            Err(error) => {
                log::warn!("downloading OpenH264: {error:?}");
                return failed(download_reason(&error));
            }
        }
    }
    match load_existing(&path, switch).await {
        Existing::Loaded(version) => {
            log::info!("OpenH264 {version} downloaded and loaded");
            Openh264Status::Ready { version }
        }
        Existing::Missing => failed("the downloaded file is gone".into()),
        Existing::Damaged(why) | Existing::WontLoad(why) => failed(why),
        Existing::Off => Openh264Status::Off,
    }
}

fn failed(reason: String) -> Openh264Status {
    Openh264Status::Failed {
        reason: reason.into(),
    }
}

/// The copy already in the folder, if any, and whether it loaded.
#[derive(Debug, PartialEq, Eq)]
enum Existing {
    Loaded(gpui_kit::SharedString),
    Missing,
    /// Not the pinned file (or unreadable): download it again.
    Damaged(String),
    /// The pinned file, but it won't load here: downloading it again won't help.
    WontLoad(String),
    /// The switch was turned off first.
    Off,
}

async fn load_existing(path: &Path, switch: &Switch) -> Existing {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Existing::Missing,
        Err(error) => return Existing::Damaged(error.to_string()),
        Ok(_) => {}
    }
    let path = path.to_owned();
    let switch = switch.clone();
    // Hashing and loading a library is file I/O: off the async threads. It runs to the end even
    // if the job is stopped, so it checks the switch itself, and holds `switch` until it is done.
    let loaded = tokio::task::spawn_blocking(move || {
        if !switch.is_on() {
            return None;
        }
        Some(oh264::load(&path))
    })
    .await;
    match loaded {
        Ok(None) => Existing::Off,
        Ok(Some(Ok(version))) => Existing::Loaded(version.into()),
        Ok(Some(Err(error @ (LoadError::Read(_) | LoadError::WrongHash { .. })))) => {
            Existing::Damaged(error.to_string())
        }
        Ok(Some(Err(error))) => Existing::WontLoad(error.to_string()),
        Err(error) => Existing::WontLoad(format!("loading it stopped: {error}")),
    }
}

/// Fetches the pinned `.bz2`, unpacks it and puts the checked library in place in `dir`.
async fn download(
    client: &reqwest::Client,
    dir: &Path,
    pin: &Pin,
    user_agent: &str,
    report: &mut (dyn FnMut(Openh264Status) + Send),
) -> Result<(), DownloadError> {
    let bz2_sha256 = Sha256Digest::parse(pin.bz2_sha256)
        .ok_or_else(|| DownloadError::Target("the pinned hash is malformed".into()))?;
    let url = pin.url();
    let mut bz2 = PartFile::create(dir.join(format!("{}.bz2.part", pin.file)))?;
    let mut last_percent = None;
    fetch_verified(
        client,
        Expected {
            url: &url,
            size: pin.bz2_size,
            sha256: bz2_sha256,
        },
        Stall::default(),
        user_agent,
        bz2.file(),
        &mut |received, total| {
            let percent = (received * 100).checked_div(total).unwrap_or(0).min(100) as u8;
            if last_percent != Some(percent) {
                last_percent = Some(percent);
                report(Openh264Status::Downloading { percent });
            }
        },
    )
    .await?;
    let library_part = dir.join(format!("{}.part", pin.file));
    let target = dir.join(pin.file);
    let sha256 = pin.sha256;
    // Decompressing, hashing and three fsyncs: off the async threads. Stopped midway, the
    // temporary files still go when the closure ends.
    tokio::task::spawn_blocking(move || {
        let mut library = PartFile::create(library_part)?;
        unpack(bz2.file(), library.file(), sha256).map_err(DownloadError::Target)?;
        library.place_at(&target)
    })
    .await
    .map_err(|error| DownloadError::Target(format!("unpacking it stopped: {error}")))?
}

/// Decompresses `bz2` (from its start) into `library` (new and empty), then reads `library` back
/// through its descriptor and checks it against `sha256`.
fn unpack(bz2: &mut File, library: &mut File, sha256: &str) -> Result<(), String> {
    bz2.seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut decoder = bzip2_rs::DecoderReader::new(std::io::BufReader::new(&mut *bz2))
        .take(MAX_LIBRARY_BYTES + 1);
    let written = std::io::copy(&mut decoder, library)
        .map_err(|error| format!("it couldn't be unpacked: {error}"))?;
    if written > MAX_LIBRARY_BYTES {
        return Err("it unpacked to more than any OpenH264 library".into());
    }
    library.flush().map_err(|error| error.to_string())?;
    library.sync_all().map_err(|error| error.to_string())?;
    library
        .seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let actual = oh264::reader_sha256(library).map_err(|error| error.to_string())?;
    if actual != sha256 {
        return Err("the unpacked library isn't the pinned one".into());
    }
    Ok(())
}

/// Removes what else is in the folder: an older version's library, temporary files a killed run
/// left. Only regular files; nothing is followed.
fn sweep(dir: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && entry.file_name() != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A download's failure, as the status line says it.
fn download_reason(error: &DownloadError) -> String {
    match error {
        DownloadError::Network(message) => format!("the download failed: {message}"),
        DownloadError::Status(status) => format!("Cisco's server answered {status}"),
        DownloadError::Insecure(message) => format!("the download was refused: {message}"),
        DownloadError::TooLarge { .. }
        | DownloadError::ShortBody { .. }
        | DownloadError::HashMismatch { .. } => {
            "the download didn't match the pinned file, so it was discarded".into()
        }
        DownloadError::Target(message) => format!("it couldn't be saved: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// `printf 'hello openh264\n' | bzip2 -9`.
    const HELLO_BZ2: &[u8] = &[
        0x42, 0x5a, 0x68, 0x39, 0x31, 0x41, 0x59, 0x26, 0x53, 0x59, 0x61, 0xa8, 0x18, 0xe8, 0x00,
        0x00, 0x04, 0x59, 0x80, 0x00, 0x10, 0x40, 0x00, 0x15, 0x00, 0x02, 0x45, 0xc0, 0x00, 0x20,
        0x00, 0x22, 0x00, 0x69, 0x90, 0x80, 0x69, 0xa6, 0x8a, 0x23, 0x76, 0x52, 0x05, 0x44, 0x23,
        0xe2, 0xee, 0x48, 0xa7, 0x0a, 0x12, 0x0c, 0x35, 0x03, 0x1d, 0x00,
    ];
    const HELLO: &[u8] = b"hello openh264\n";

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "semaphore-openh264-test-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sha256(bytes: &[u8]) -> String {
        oh264::reader_sha256(&mut &bytes[..]).unwrap()
    }

    fn bz2_file(dir: &Path, bytes: &[u8]) -> File {
        let mut file = PartFile::create(dir.join("in.bz2.part")).unwrap();
        file.file().write_all(bytes).unwrap();
        // The test keeps a handle of its own; the part file goes when this returns.
        file.file().try_clone().unwrap()
    }

    #[test]
    fn a_pinned_archive_unpacks_and_is_checked_through_its_descriptor() {
        let dir = TempDir::new("unpack");
        let mut bz2 = bz2_file(&dir.0, HELLO_BZ2);
        let mut out = PartFile::create(dir.0.join("lib.part")).unwrap();
        unpack(&mut bz2, out.file(), &sha256(HELLO)).unwrap();
        out.place_at(&dir.0.join("lib")).unwrap();
        assert_eq!(std::fs::read(dir.0.join("lib")).unwrap(), HELLO);
    }

    #[test]
    fn an_archive_of_anything_else_is_refused() {
        let dir = TempDir::new("unpack-wrong");
        let mut bz2 = bz2_file(&dir.0, HELLO_BZ2);
        let mut out = PartFile::create(dir.0.join("lib.part")).unwrap();
        let error = unpack(&mut bz2, out.file(), &sha256(b"another library")).unwrap_err();
        assert!(error.contains("isn't the pinned one"), "{error}");
        drop(out);
        assert!(!dir.0.join("lib.part").exists(), "the part file goes");

        let mut garbage = bz2_file(&dir.0, b"BZh9 not really bzip2 at all");
        let mut out = PartFile::create(dir.0.join("lib.part")).unwrap();
        let error = unpack(&mut garbage, out.file(), &sha256(HELLO)).unwrap_err();
        assert!(error.contains("couldn't be unpacked"), "{error}");
    }

    #[test]
    fn the_sweep_keeps_only_the_current_library() {
        let dir = TempDir::new("sweep");
        for name in ["libopenh264-2.6.0.so", "lib.so.part", "current.so"] {
            std::fs::write(dir.0.join(name), b"x").unwrap();
        }
        std::fs::create_dir(dir.0.join("a-folder")).unwrap();
        sweep(&dir.0, "current.so");
        let mut left: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["a-folder", "current.so"]);
    }

    #[tokio::test]
    async fn a_missing_or_damaged_copy_is_downloaded_again() {
        let dir = TempDir::new("existing");
        let path = dir.0.join("lib.so");
        let (switch, on, gone) = Switch::new();
        assert_eq!(load_existing(&path, &switch).await, Existing::Missing);
        if oh264::pin().is_none() {
            return;
        }
        std::fs::write(&path, b"not the library").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let existing = load_existing(&path, &switch).await;
        assert!(
            matches!(&existing, Existing::Damaged(why) if why.contains("SHA-256")),
            "{existing:?}"
        );
        // Turned off before the load started: nothing is read or loaded.
        on.store(false, Ordering::SeqCst);
        assert_eq!(load_existing(&path, &switch).await, Existing::Off);
        // The receiver closes once the job's switch (and any load holding one) is gone.
        assert!(!gone.is_closed());
        drop(switch);
        assert!(gone.recv().await.is_err());
    }

    #[test]
    fn the_plan_follows_the_build() {
        match plan() {
            Err(Openh264Status::NotNeeded(encoder)) => {
                assert!(!oh264::needed());
                assert_eq!(oh264::own_encoder().as_deref(), Some(encoder.as_ref()));
                if cfg!(target_os = "macos") {
                    assert_eq!(encoder.as_ref(), "VideoToolbox");
                }
            }
            Ok(pin) => {
                assert!(oh264::needed());
                assert_eq!(pin.target, oh264::current_target());
            }
            Err(Openh264Status::Unavailable) => assert!(oh264::pin().is_none()),
            Err(Openh264Status::Ready { .. }) => assert!(oh264::loaded_version().is_some()),
            Err(other) => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn download_failures_read_as_reasons() {
        assert_eq!(
            download_reason(&DownloadError::Status(503)),
            "Cisco's server answered 503"
        );
        assert!(
            download_reason(&DownloadError::HashMismatch {
                expected: Sha256Digest::from_bytes([0; 32]),
                actual: Sha256Digest::from_bytes([1; 32]),
            })
            .contains("discarded")
        );
    }

    /// The real thing: Cisco's server, the pinned file, loaded into this process. Needs the
    /// network, so it runs only when asked:
    /// `cargo test -p semaphore-app --lib openh264::tests::downloads_and_loads -- --ignored`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "downloads from Cisco"]
    async fn downloads_and_loads_the_pinned_library_from_cisco() {
        semaphore_net::install_crypto_provider();
        let dir = TempDir::new("cisco");
        let library = library_dir(&dir.0);
        let client = client().unwrap();
        let mut seen = Vec::new();
        let (switch, _on, _gone) = Switch::new();
        let status = run(
            &client,
            &library,
            "Semaphore-Chat-Native/test",
            &switch,
            &mut |status| seen.push(status),
        )
        .await;
        eprintln!("statuses: {seen:?}");
        let Some(pin) = oh264::pin() else {
            assert_eq!(status, Openh264Status::Unavailable);
            return;
        };
        assert_eq!(
            status,
            Openh264Status::Ready {
                version: pin.version.into()
            }
        );
        assert!(seen.contains(&Openh264Status::Downloading { percent: 100 }));
        let left: Vec<_> = std::fs::read_dir(&library)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from(pin.file)], "no part files");
        assert_eq!(oh264::loaded_version().as_deref(), Some(pin.version));
        // Already loaded: a second run is ready at once, with no download.
        let mut again = Vec::new();
        let status = run(&client, &library, "test", &switch, &mut |status| {
            again.push(status)
        })
        .await;
        assert!(matches!(status, Openh264Status::Ready { .. }));
        assert_eq!(again, [status]);
    }
}

//! Cisco's OpenH264, loaded at runtime from a file the app is given.
//!
//! H.264 needs an encoder on every desktop: hardware where there is one, and Cisco's OpenH264
//! binary otherwise. Cisco's patent licence only covers its own binary, downloaded separately from
//! the app, so it is never bundled and the copy compiled into the prebuilt libwebrtc is never
//! linked (the release build checks that: `scripts/check-no-static-openh264.sh`). The pinned
//! version and hashes are in `openh264.pin`. A library is loaded only if its SHA-256 is the
//! pinned one.
//!
//! The app downloads it into a folder of its own where [`needed`] says this build has no other
//! H.264 encoder (`semaphore-app`'s `openh264` module); `SEMAPHORE_OPENH264_PATH` names one for
//! tests, CI and manual runs (`scripts/fetch-openh264.sh`). Both go through [`load`], which
//! never hashes one file and loads another: what is loaded is the very file that was hashed, held
//! open from the hash to the load (see [`load`] for how, per OS).

use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use livekit::webrtc::native::openh264 as lk_openh264;
use sha2::{Digest as _, Sha256};

/// The environment variable that names the library to load.
pub const PATH_ENV: &str = "SEMAPHORE_OPENH264_PATH";

const PIN_FILE: &str = include_str!("../openh264.pin");

/// Cisco's binary for one target, as `openh264.pin` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub version: &'static str,
    pub target: &'static str,
    /// The library's file name, as Cisco publishes it.
    pub file: &'static str,
    /// The SHA-256 of `<file>.bz2`, as downloaded.
    pub bz2_sha256: &'static str,
    /// The SHA-256 of the library itself.
    pub sha256: &'static str,
    /// The size of `<file>.bz2` in bytes: a download is cut off past it.
    pub bz2_size: u64,
}

impl Pin {
    pub fn url(&self) -> String {
        format!("https://ciscobinary.openh264.org/{}.bz2", self.file)
    }
}

/// Every pinned target.
pub fn pins() -> Vec<Pin> {
    let mut version = "";
    let mut pins = Vec::new();
    for line in PIN_FILE.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&'static str> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["version", v] => version = v,
            [target, file, bz2_sha256, sha256, bz2_size] => pins.push(Pin {
                version,
                target,
                file,
                bz2_sha256,
                sha256,
                bz2_size: bz2_size
                    .parse()
                    .unwrap_or_else(|_| panic!("openh264.pin: bad size in {line:?}")),
            }),
            _ => panic!("openh264.pin: malformed line {line:?}"),
        }
    }
    pins
}

/// This build's target, as `openh264.pin` names them ("linux-x86_64").
pub fn current_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The pin for this build's target, if Cisco publishes a binary for it.
pub fn pin() -> Option<Pin> {
    let target = current_target();
    pins().into_iter().find(|pin| pin.target == target)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// No Cisco binary for this target.
    NoPin(String),
    Read(String),
    /// The file isn't the pinned library.
    WrongHash {
        expected: &'static str,
        actual: String,
    },
    /// The library wouldn't load, or isn't the expected version.
    Load(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPin(target) => write!(f, "no OpenH264 binary is pinned for {target}"),
            Self::Read(error) => write!(f, "cannot read the OpenH264 library: {error}"),
            Self::WrongHash { expected, actual } => write!(
                f,
                "the OpenH264 library's SHA-256 is {actual}, not the pinned {expected}"
            ),
            Self::Load(error) => write!(f, "cannot load the OpenH264 library: {error}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// The H.264 encoder this computer has besides Cisco's library, if it can count on one; then the
/// library isn't needed. Cheap: no library is loaded, no device opened, no GPU context made.
/// - macOS: VideoToolbox, always.
/// - Linux x86: NVENC, then VA-API, once the probe a screen share's start runs ([`probe_hardware`])
///   found one, and before that if files alone say it likely will (NVIDIA's driver and an
///   encode-capable GPU: [`livekit::webrtc::native::nvenc::likely`]; a render node on an Intel or
///   AMD kernel driver with its VA driver installed:
///   [`livekit::webrtc::native::vaapi::likely`]). NVENC comes first: it is the better encoder on a
///   machine with an Intel or AMD iGPU next to an NVIDIA card, where VA-API would otherwise win.
/// - Windows: Media Foundation, which wraps the GPU's H.264 encoder (NVENC, AMF, Quick Sync) or
///   falls back to Microsoft's software one. Existence is checked without activating anything;
///   the probe a screen share's start runs ([`probe_hardware`]) confirms it works. N editions
///   without the Media Feature Pack have no H.264 MFT, so the download is needed there.
pub fn own_encoder() -> Option<String> {
    if cfg!(target_os = "macos") {
        return Some("VideoToolbox".into());
    }
    if let Some(encoder) = mediafoundation_encoder() {
        return Some(encoder);
    }
    hardware_encoder()
}

#[cfg(target_os = "linux")]
fn hardware_encoder() -> Option<String> {
    prefer_nvenc(nvenc_encoder(), vaapi_encoder())
}

/// Linux's automatic H.264 order: NVENC, then VA-API. Kept separate so the order is testable
/// without a GPU.
#[cfg(target_os = "linux")]
fn prefer_nvenc(nvenc: Option<String>, vaapi: Option<String>) -> Option<String> {
    nvenc.or(vaapi)
}

#[cfg(not(target_os = "linux"))]
fn hardware_encoder() -> Option<String> {
    None
}

/// Media Foundation's H.264 encoder on Windows, named for the status line.
#[cfg(target_os = "windows")]
fn mediafoundation_encoder() -> Option<String> {
    use livekit::webrtc::native::mediafoundation;
    if !mediafoundation::compiled_in() || !mediafoundation::available() {
        return None;
    }
    let name = mediafoundation::encoder();
    Some(if name.is_empty() {
        "Media Foundation".to_owned()
    } else {
        format!("Media Foundation ({name})")
    })
}

#[cfg(not(target_os = "windows"))]
fn mediafoundation_encoder() -> Option<String> {
    None
}

/// Whether this build needs Cisco's library to encode H.264: no hardware or OS encoder it can
/// count on ([`own_encoder`]). Cheap; can turn true once a share's probe finds less than files
/// promised, which [`set_needed_listener`]'s listener hears.
pub fn needed() -> bool {
    own_encoder().is_none()
}

#[cfg(target_os = "linux")]
fn vaapi_encoder() -> Option<String> {
    use livekit::webrtc::native::vaapi;
    if !vaapi::compiled_in() {
        return None;
    }
    let probe = vaapi::state();
    let available = if probe.probed {
        probe.available
    } else {
        vaapi::likely().likely
    };
    available.then(|| "VA-API".to_owned())
}

#[cfg(target_os = "linux")]
fn nvenc_encoder() -> Option<String> {
    use livekit::webrtc::native::nvenc;
    if !nvenc::compiled_in() {
        return None;
    }
    let probe = nvenc::state();
    let available = if probe.probed {
        probe.available
    } else {
        nvenc::likely().likely
    };
    available.then(|| "NVENC".to_owned())
}

type NeededListener = Box<dyn Fn() + Send + Sync>;
static NEEDED_LISTENER: OnceLock<NeededListener> = OnceLock::new();

/// Called (from a blocking thread) when [`needed`] turns true: a probe found no hardware encoder
/// where files said there would be one. Set once, by the app.
pub fn set_needed_listener(listener: impl Fn() + Send + Sync + 'static) {
    let _ = NEEDED_LISTENER.set(Box::new(listener));
}

/// Probes the hardware H.264 encoders that are probed only when needed (VA-API and NVENC on
/// Linux, Media Foundation on Windows), once per process. Blocking: it opens VA displays,
/// initialises CUDA, or activates an encoder MFT and creates a D3D11 device, so it runs off the
/// async threads, when a screen share starts. On Linux, render nodes driven by `nvidia-drm` are
/// skipped before anything initialises them. Free once done, and where nothing is compiled in.
pub fn probe_hardware() {
    #[cfg(target_os = "linux")]
    {
        if !hardware_probe_pending() {
            return;
        }
        let needed_before = needed();
        // The automatic order is NVENC, then VA-API: probe in that order, so the better encoder's
        // GPU work happens first.
        {
            use livekit::webrtc::native::nvenc;
            if nvenc::compiled_in() && !nvenc::state().probed {
                let probe = nvenc::probe();
                if probe.available {
                    log::info!(target: "voice", "NVENC encodes H.264 on {}", probe.device);
                } else {
                    log::info!(
                        target: "voice",
                        "NVENC: no H.264 encoder\n{}",
                        probe.report.trim_end()
                    );
                }
            }
        }
        {
            use livekit::webrtc::native::vaapi;
            if vaapi::compiled_in() && !vaapi::state().probed {
                let probe = vaapi::probe();
                if probe.available {
                    log::info!(
                        target: "voice",
                        "VA-API encodes H.264 on {} ({})",
                        probe.device,
                        probe.vendor
                    );
                } else {
                    log::info!(
                        target: "voice",
                        "VA-API: no H.264 encoder\n{}",
                        probe.report.trim_end()
                    );
                }
            }
        }
        if !needed_before
            && needed()
            && let Some(listener) = NEEDED_LISTENER.get()
        {
            listener();
        }
    }
    #[cfg(target_os = "windows")]
    {
        use livekit::webrtc::native::mediafoundation;
        if !mediafoundation::compiled_in() || !mediafoundation::probe_pending() {
            return;
        }
        let needed_before = needed();
        let probe = mediafoundation::probe();
        if probe.available {
            log::info!(
                target: "voice",
                "Media Foundation encodes H.264 with {} ({})",
                probe.encoder,
                if probe.hardware {
                    "hardware"
                } else {
                    "software"
                }
            );
        } else {
            log::info!(
                target: "voice",
                "Media Foundation: no H.264 encoder\n{}",
                probe.report.trim_end()
            );
        }
        if !needed_before
            && needed()
            && let Some(listener) = NEEDED_LISTENER.get()
        {
            listener();
        }
    }
}

/// Whether [`probe_hardware`] has anything left to do: it blocks only then.
pub fn hardware_probe_pending() -> bool {
    #[cfg(target_os = "linux")]
    {
        use livekit::webrtc::native::{nvenc, vaapi};
        (vaapi::compiled_in() && !vaapi::state().probed)
            || (nvenc::compiled_in() && !nvenc::state().probed)
    }
    #[cfg(target_os = "windows")]
    {
        use livekit::webrtc::native::mediafoundation;
        mediafoundation::compiled_in() && mediafoundation::probe_pending()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        false
    }
}

/// The SHA-256 of the file at `path`, in lowercase hex.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    reader_sha256(&mut std::fs::File::open(path)?)
}

/// The SHA-256 of everything `reader` has left, in lowercase hex.
pub fn reader_sha256(reader: &mut impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Loads, once per process, the library at `path` if it is this target's pinned binary. Returns
/// its version. Peer connections created afterwards can encode H.264 in software. Once a library
/// is loaded, a later call checks its file the same way and returns the loaded version.
///
/// The file is opened once and hashed through that handle, and what is loaded is that same open
/// file, so nothing can be swapped in between the check and the load:
/// - **Linux**: `dlopen("/proc/self/fd/<fd>")` of the descriptor that was hashed. The file must
///   be a regular file that nobody but its owner (this user, or root) can write, so its bytes
///   can't change under the open descriptor either.
/// - **Windows**: the handle that was hashed denies other writers and deletion (it shares read
///   only) and stays open until `LoadLibraryExW` has returned, so the path still names the same,
///   unchanged file.
/// - **macOS** (never downloads: VideoToolbox; a development `SEMAPHORE_OPENH264_PATH` only):
///   loaded by path, so the file's folder must be one only this user (or root) can change, which
///   leaves nobody else a way to swap the file between the check and the load. It is opened
///   without following a link and hashed; if the path names another file after the load anyway,
///   the process aborts: the other file's code has run by then and can't be unloaded.
pub fn load(path: &Path) -> Result<String, LoadError> {
    let pin = pin().ok_or_else(|| LoadError::NoPin(current_target()))?;
    // dlopen and LoadLibrary need a full path, or they search.
    let path = std::path::absolute(path).map_err(|error| LoadError::Read(error.to_string()))?;
    #[cfg(target_os = "macos")]
    private_folder(&path).map_err(|error| LoadError::Read(error.to_string()))?;
    let mut file = open_for_load(&path).map_err(|error| LoadError::Read(error.to_string()))?;
    let actual = reader_sha256(&mut file).map_err(|error| LoadError::Read(error.to_string()))?;
    if actual != pin.sha256 {
        return Err(LoadError::WrongHash {
            expected: pin.sha256,
            actual,
        });
    }
    // One load at a time: the library behind it loads once per process, and refuses a second
    // path (`/proc/self/fd/<n>` is a new name every time).
    static LOADING: Mutex<()> = Mutex::new(());
    let _loading = LOADING.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(version) = loaded_version() {
        return Ok(version);
    }
    load_open_file(&path, &file)
}

/// Opens the library for [`load`]: a regular file only this user (or root) can change.
fn open_for_load(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A FIFO planted at the path doesn't block the open (the type check below refuses it).
        let mut flags = libc::O_NONBLOCK;
        // Loaded by path on macOS: no link is followed to get there.
        if cfg!(target_os = "macos") {
            flags |= libc::O_NOFOLLOW;
        }
        options.custom_flags(flags);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        /// `FILE_SHARE_READ`: others may read it (LoadLibrary does), never write, rename or
        /// delete it while it is open.
        const FILE_SHARE_READ: u32 = 0x1;
        options.share_mode(FILE_SHARE_READ);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        // SAFETY: `geteuid` has no preconditions.
        let user = unsafe { libc::geteuid() };
        if metadata.uid() != user && metadata.uid() != 0 {
            return Err(std::io::Error::other(format!(
                "{} belongs to another user",
                path.display()
            )));
        }
        if metadata.mode() & 0o022 != 0 {
            return Err(std::io::Error::other(format!(
                "other users can write {}",
                path.display()
            )));
        }
    }
    Ok(file)
}

/// Whether `path`'s folder is a real folder that only this user (or root) can change: nobody else
/// can then rename or replace what is in it. For macOS, which loads by path.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn private_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let folder = path
        .parent()
        .ok_or_else(|| std::io::Error::other(format!("{} has no folder", path.display())))?;
    let metadata = std::fs::symlink_metadata(folder)?;
    // SAFETY: `geteuid` has no preconditions.
    let user = unsafe { libc::geteuid() };
    if !metadata.is_dir() {
        return Err(std::io::Error::other(format!(
            "{} is not a folder",
            folder.display()
        )));
    }
    if metadata.uid() != user && metadata.uid() != 0 {
        return Err(std::io::Error::other(format!(
            "{} belongs to another user",
            folder.display()
        )));
    }
    if metadata.mode() & 0o022 != 0 {
        return Err(std::io::Error::other(format!(
            "other users can write in {}",
            folder.display()
        )));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn load_open_file(_path: &Path, file: &std::fs::File) -> Result<String, LoadError> {
    use std::os::fd::AsRawFd as _;
    let by_descriptor = format!("/proc/self/fd/{}", file.as_raw_fd());
    lk_openh264::load(Path::new(&by_descriptor)).map_err(LoadError::Load)
}

#[cfg(target_os = "macos")]
fn load_open_file(path: &Path, file: &std::fs::File) -> Result<String, LoadError> {
    use std::os::unix::fs::MetadataExt as _;
    let opened = file
        .metadata()
        .map_err(|error| LoadError::Read(error.to_string()))?;
    let version = lk_openh264::load(path).map_err(LoadError::Load)?;
    let named =
        std::fs::symlink_metadata(path).map_err(|error| LoadError::Read(error.to_string()))?;
    if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
        // What loaded isn't what was checked, and its code has already run: nothing can undo
        // that, so the process doesn't go on with it.
        log::error!("{} changed while it was loaded; stopping", path.display());
        std::process::abort();
    }
    Ok(version)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn load_open_file(path: &Path, _held: &std::fs::File) -> Result<String, LoadError> {
    // Windows: the caller's handle shares read only and stays open until this has returned, so
    // the path can't be written, renamed or deleted in the meantime.
    lk_openh264::load(path).map_err(LoadError::Load)
}

/// The loaded library's version, if one is loaded.
pub fn loaded_version() -> Option<String> {
    lk_openh264::version()
}

/// Loads the library `SEMAPHORE_OPENH264_PATH` names, once per process. None when it isn't set.
pub fn load_from_env() -> Option<Result<String, LoadError>> {
    static RESULT: OnceLock<Option<Result<String, LoadError>>> = OnceLock::new();
    RESULT
        .get_or_init(|| {
            let path = std::env::var_os(PATH_ENV).filter(|path| !path.is_empty())?;
            let result = load(Path::new(&path));
            match &result {
                Ok(version) => log::info!("OpenH264 {version} loaded from {PATH_ENV}"),
                Err(error) => log::warn!("{PATH_ENV}: {error}"),
            }
            Some(result)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_well_formed() {
        let pins = pins();
        assert_eq!(pins.len(), 5, "{pins:?}");
        for pin in &pins {
            assert_eq!(pin.version, "2.7.0");
            assert!(pin.file.contains(pin.version), "{pin:?}");
            for hash in [pin.bz2_sha256, pin.sha256] {
                assert_eq!(hash.len(), 64, "{pin:?}");
                assert!(
                    hash.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
            }
            assert!(pin.url().starts_with("https://ciscobinary.openh264.org/"));
            assert!((100_000..16 << 20).contains(&pin.bz2_size), "{pin:?}");
        }
    }

    #[test]
    fn the_desktop_targets_are_pinned() {
        let targets: Vec<_> = pins().into_iter().map(|pin| pin.target).collect();
        for target in [
            "linux-x86_64",
            "windows-x86_64",
            "macos-aarch64",
            "macos-x86_64",
        ] {
            assert!(
                targets.contains(&target),
                "{target} missing from {targets:?}"
            );
        }
    }

    #[test]
    fn a_file_with_another_hash_is_refused_before_loading() {
        let dir = std::env::temp_dir().join(format!("openh264-pin-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not-openh264.so");
        std::fs::write(&path, b"not a library").unwrap();
        // Whatever the umask: only the owner may write it, so the hash is what refuses it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let result = load(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        if pin().is_none() {
            assert!(matches!(result, Err(LoadError::NoPin(_))), "{result:?}");
            return;
        }
        match result {
            Err(LoadError::WrongHash { actual, .. }) => assert_eq!(
                actual,
                // sha256("not a library")
                file_sha256_of(b"not a library")
            ),
            other => panic!("expected WrongHash, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_is_a_read_error() {
        if pin().is_none() {
            return;
        }
        let result = load(Path::new("/nonexistent/libopenh264.so"));
        assert!(matches!(result, Err(LoadError::Read(_))), "{result:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_others_can_write_is_refused_before_hashing() {
        use std::os::unix::fs::PermissionsExt as _;
        if pin().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("openh264-mode-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("group-writable.so");
        std::fs::write(&path, b"not a library").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).unwrap();
        let result = load(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        match result {
            Err(LoadError::Read(message)) => {
                assert!(message.contains("other users can write"), "{message}")
            }
            other => panic!("expected Read, got {other:?}"),
        }
    }

    /// macOS loads by path, so only from a folder nobody else can change.
    #[cfg(unix)]
    #[test]
    fn a_shared_folder_is_not_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("openh264-folder-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let private = private_folder(&dir.join("lib.so"));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
        let group_writable = private_folder(&dir.join("lib.so"));
        let link = dir.join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let through_link = private_folder(&link.join("lib.so"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(private.is_ok(), "{private:?}");
        assert!(group_writable.is_err());
        assert!(through_link.is_err(), "a link is not a folder");
        // /tmp: sticky, but anyone can write in it.
        assert!(private_folder(Path::new("/tmp/lib.so")).is_err());
    }

    #[test]
    fn a_folder_is_not_a_library() {
        if pin().is_none() {
            return;
        }
        let result = load(&std::env::temp_dir());
        assert!(matches!(result, Err(LoadError::Read(_))), "{result:?}");
    }

    /// The automatic Linux order: NVENC first, VA-API second. A machine with an Intel or AMD iGPU
    /// next to an NVIDIA card used to encode on the iGPU.
    #[cfg(target_os = "linux")]
    #[test]
    fn nvenc_wins_over_vaapi_on_linux() {
        assert_eq!(
            prefer_nvenc(Some("NVENC".into()), Some("VA-API".into())).as_deref(),
            Some("NVENC")
        );
        assert_eq!(
            prefer_nvenc(None, Some("VA-API".into())).as_deref(),
            Some("VA-API")
        );
        assert_eq!(prefer_nvenc(None, None), None);
    }

    #[test]
    fn macos_always_has_its_own_encoder() {
        if cfg!(target_os = "macos") {
            assert_eq!(own_encoder().as_deref(), Some("VideoToolbox"));
            assert!(!needed());
        }
        assert_eq!(needed(), own_encoder().is_none());
    }

    fn file_sha256_of(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }
}

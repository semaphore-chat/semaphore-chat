//! Cisco's OpenH264, loaded at runtime from a file the app is given.
//!
//! H.264 needs an encoder on every desktop: hardware where there is one, and Cisco's OpenH264
//! binary otherwise. Cisco's patent licence only covers its own binary, downloaded separately from
//! the app, so it is never bundled and the copy compiled into the prebuilt libwebrtc is never
//! linked (the release build checks that: `scripts/check-no-static-openh264.sh`). The pinned
//! version and hashes are in `openh264.pin`. A library is loaded only if its SHA-256 is the
//! pinned one.
//!
//! For now the library comes from `SEMAPHORE_OPENH264_PATH` (tests, CI and manual runs, with
//! `scripts/fetch-openh264.sh`); the download and its setting come later.

use std::fmt;
use std::io::Read as _;
use std::path::Path;
use std::sync::OnceLock;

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
            [target, file, bz2_sha256, sha256] => pins.push(Pin {
                version,
                target,
                file,
                bz2_sha256,
                sha256,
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

/// The SHA-256 of the file at `path`, in lowercase hex.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Loads the library at `path` if it is this target's pinned binary, for the rest of the process.
/// Returns its version. Peer connections created afterwards can encode H.264 in software.
pub fn load(path: &Path) -> Result<String, LoadError> {
    let pin = pin().ok_or_else(|| LoadError::NoPin(current_target()))?;
    let actual = file_sha256(path).map_err(|error| LoadError::Read(error.to_string()))?;
    if actual != pin.sha256 {
        return Err(LoadError::WrongHash {
            expected: pin.sha256,
            actual,
        });
    }
    // dlopen and LoadLibrary need a full path, or they search.
    let path = std::path::absolute(path).map_err(|error| LoadError::Read(error.to_string()))?;
    lk_openh264::load(&path).map_err(LoadError::Load)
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

    fn file_sha256_of(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

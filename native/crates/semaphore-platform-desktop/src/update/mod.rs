//! Auto-update: the release manifest, which install can update itself, the download and install,
//! and the state machine the UI mirrors.
//!
//! What Electron does with electron-updater is the reference: it trusts the release host over
//! HTTPS plus the SHA-512 in its manifest, checks three seconds after start and then hourly,
//! downloads without asking, and installs the AppImage over the running file while a `.deb` or
//! `.rpm` is installed by the package manager under `pkexec` (`AppImageUpdater.doInstall` and
//! `LinuxUpdater.runCommandWithSudoIfNeeded` in electron-updater 6.8.3; see `patches/README.md`).
//! Native keeps the same trust model and schedule, and the same states, but never elevates:
//! an AppImage is replaced in place and the app restarts; a package is downloaded and the app
//! says how to install it; a copy the Windows installer installed downloads the (per-user)
//! installer and runs it silently on restart; a Windows portable zip is only announced. See
//! [`docs/packaging.md`](../../../../../docs/packaging.md), "Auto-update".
//!
//! - [`version`]: what a release calls itself, and which of two is newer.
//! - [`manifest`]: the JSON release document, validated strictly.
//! - [`signature`]: the feed's Ed25519 signature, the keys it is checked against, and when.
//! - [`install`]: what kind of install this is, from an injectable environment.
//! - [`acl`]: Windows' "is this folder the user's own" (owner and access list).
//! - [`installer`]: checking and starting the downloaded Windows installer.
//! - [`download`]: streaming to a temporary file, the SHA-256 check, and the AppImage swap. Also
//!   used for the OpenH264 library the app downloads (`semaphore-app`'s `openh264`).
//! - [`state`]: [`state::UpdateState`], [`state::Updater`] and the check schedule.
//!
//! Nothing here reads the environment or touches a file at construction: the [`state::Updater`]
//! is given its [`install::InstallKind`], its cache directory, its HTTP client and its running
//! version, so tests and rigs never see this machine's environment. No UI types either: the app
//! maps [`state::UpdateState`] to the view its banner and settings row draw.

pub mod acl;
pub mod download;
pub mod install;
pub mod installer;
pub mod state;

// The manifest, version order and signature check are shared with the Android updater
// (`semaphore-update`). Kept at these paths: the rest of this module, and the app, name them.
pub use semaphore_update::{manifest, signature, version};

#[cfg(test)]
mod testserver;

pub use download::{
    DownloadError, Expected, PartFile, Stall, check_private_dir, clear_partial, clear_previous,
    configure_client, fetch_verified, prepare_private_dir,
};
pub use install::{InstallEnv, InstallKind, PackageFamily, ReadyAction, RpmManager};
pub use manifest::{
    Arch, Artifact, ArtifactKind, MAX_ARTIFACT_SIZE, MAX_MANIFEST_BYTES, ManifestError,
    ReleaseManifest, Sha256Digest, feed_url_is_trusted, is_trusted_url,
};
pub use signature::{
    BadOverrideKey, Ed25519Verify, FeedSource, MAX_SIGNATURE_BYTES, PublicKey, SignatureCheck,
    SignatureError, TrustedKeys, signature_policy, signature_url, verify_signature,
};
pub use state::{
    INSTALL_FAILED_MARKER, Schedule, UpdateConfig, UpdateSink, UpdateState, Updater, drive,
};
pub use version::{VersionError, is_newer, parse_version};

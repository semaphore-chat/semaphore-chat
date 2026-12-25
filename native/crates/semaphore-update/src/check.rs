//! What a running build should install from a signed feed.
//!
//! The desktop updater does the same selection with [`ReleaseManifest::artifact_for`] and
//! [`is_newer`]; Android has no desktop artifact, and its update check needs one answer: the APK
//! for this device's ABI, if that APK's version is newer (its own, else the feed's).
//! Fetching stays with the caller (the desktop updater's own download machinery;
//! `semaphore-mobile` for Android), so this module is
//! pure and tested without a server.

use crate::manifest::{Arch, ArtifactKind, ManifestError, ReleaseManifest, Sha256Digest};
use crate::signature::{SignatureCheck, SignatureError, verify_signature};
use crate::version::{VersionError, is_newer};
use semver::Version;
use std::fmt;

/// The artifact a running build would install: its version, and where and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: Version,
    pub url: String,
    pub sha256: Sha256Digest,
    pub size: u64,
    pub notes_url: Option<String>,
}

/// Why a feed couldn't be turned into an answer. A feed that simply has nothing for this build
/// is not an error: [`check_signed_feed`] returns `Ok(None)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckError {
    BadSignature(SignatureError),
    Manifest(ManifestError),
    BadRunningVersion(VersionError),
}

impl fmt::Display for UpdateCheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadSignature(error) => write!(formatter, "{error}"),
            Self::Manifest(error) => write!(formatter, "{error}"),
            Self::BadRunningVersion(error) => {
                write!(formatter, "this build's version isn't one: {error}")
            }
        }
    }
}

impl std::error::Error for UpdateCheckError {}

impl From<SignatureError> for UpdateCheckError {
    fn from(error: SignatureError) -> Self {
        Self::BadSignature(error)
    }
}

impl From<ManifestError> for UpdateCheckError {
    fn from(error: ManifestError) -> Self {
        Self::Manifest(error)
    }
}

/// Verifies `signature_file` against the feed's exact bytes, parses it, and picks the APK for
/// `arch` when its version is newer than `running`.
///
/// The signature is checked before a single field is parsed, as on desktop.
pub fn check_signed_feed(
    check: &SignatureCheck,
    body: &[u8],
    signature_file: &[u8],
    running: &Version,
    arch: Arch,
) -> Result<Option<AvailableUpdate>, UpdateCheckError> {
    log::debug!("update check started");
    verify_signature(check, body, signature_file).map_err(|error| {
        log::debug!("update check result=failed kind=signature");
        UpdateCheckError::BadSignature(error)
    })?;
    let manifest = ReleaseManifest::parse(body).map_err(|error| {
        log::debug!("update check result=failed kind=manifest");
        UpdateCheckError::Manifest(error)
    })?;
    let result = select_update(&manifest, running, arch);
    match &result {
        Some(update) => {
            log::debug!("update check result=available version={}", update.version);
        }
        None => log::debug!("update check result=up_to_date"),
    }
    Ok(result)
}

/// The APK for `arch` in `manifest`, when its version is newer than `running`. The version is the
/// entry's own, with the entry's notes link; an entry without one has the feed's of both.
pub fn select_update(
    manifest: &ReleaseManifest,
    running: &Version,
    arch: Arch,
) -> Option<AvailableUpdate> {
    let artifact = manifest.artifact_for(ArtifactKind::Apk, arch)?;
    // The top-level link belongs to the top-level version: never show it for another one.
    let (version, notes_url) = match &artifact.version {
        Some(version) => (version, &artifact.notes_url),
        None => (&manifest.version, &manifest.notes_url),
    };
    // A stable build ignores a pre-release in the feed; a pre-release build takes one, as the
    // desktop updater does (`semaphore-platform-desktop`'s state).
    if running.pre.is_empty() && !version.pre.is_empty() {
        return None;
    }
    if !is_newer(version, running) {
        return None;
    }
    Some(AvailableUpdate {
        version: version.clone(),
        url: artifact.url.clone(),
        sha256: artifact.sha256,
        size: artifact.size,
        notes_url: notes_url.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signature::PublicKey;
    use crate::signature::{TrustedKeys, fake};
    use crate::version::parse_version;

    const DIGEST: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    const APK: &str = "https://github.com/semaphore-chat/semaphore-chat/releases/download/v0.12.0/semaphore-chat-native-0.12.0-android-arm64.apk";

    fn artifact(kind: &str, arch: &str) -> String {
        format!(
            r#"{{"kind": "{kind}", "arch": "{arch}", "url": "{APK}", "sha256": "{DIGEST}", "size": 30345720}}"#
        )
    }

    fn manifest(version: &str, artifacts: &str) -> String {
        format!(
            r#"{{"version": "{version}", "notes_url": "https://example.org/notes", "artifacts": [{artifacts}]}}"#
        )
    }

    fn running(text: &str) -> Version {
        parse_version(text).unwrap()
    }

    #[test]
    fn picks_the_apk_for_arm64() {
        let body = manifest("0.12.0", &artifact("apk", "arm64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        let update = select_update(&manifest, &running("0.11.0"), Arch::Arm64).unwrap();
        assert_eq!(update.version, running("0.12.0"));
        assert_eq!(update.url, APK);
        assert_eq!(update.size, 30_345_720);
        assert_eq!(update.sha256.to_string(), DIGEST);
        assert_eq!(
            update.notes_url.as_deref(),
            Some("https://example.org/notes")
        );
    }

    #[test]
    fn an_apk_for_another_architecture_is_not_an_update() {
        let body = manifest("0.12.0", &artifact("apk", "x86_64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        assert_eq!(
            select_update(&manifest, &running("0.11.0"), Arch::Arm64),
            None
        );
    }

    /// A feed with only desktop files has nothing for Android; it is not a failure.
    #[test]
    fn a_feed_without_an_apk_is_no_update() {
        let body = manifest("0.12.0", &artifact("appimage", "x86_64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        assert_eq!(
            select_update(&manifest, &running("0.11.0"), Arch::Arm64),
            None
        );
    }

    #[test]
    fn the_same_or_an_older_version_is_no_update() {
        let body = manifest("0.12.0", &artifact("apk", "arm64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        assert_eq!(
            select_update(&manifest, &running("0.12.0"), Arch::Arm64),
            None
        );
        assert_eq!(
            select_update(&manifest, &running("0.13.0"), Arch::Arm64),
            None
        );
    }

    #[test]
    fn a_stable_build_ignores_a_pre_release() {
        let body = manifest("0.13.0-rc.1", &artifact("apk", "arm64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        assert_eq!(
            select_update(&manifest, &running("0.12.0"), Arch::Arm64),
            None
        );
        // A pre-release build takes the next pre-release.
        assert!(select_update(&manifest, &running("0.13.0-rc.0"), Arch::Arm64).is_some());
    }

    #[test]
    fn a_newer_desktop_release_without_an_apk_is_no_update() {
        // The same version rule as desktop: the version is the feed's, the artifact must exist.
        let body = manifest("0.13.0", &artifact("deb", "x86_64"));
        let manifest = ReleaseManifest::parse(body.as_bytes()).unwrap();
        assert_eq!(
            select_update(&manifest, &running("0.12.0"), Arch::Arm64),
            None
        );
    }

    /// A feed at `top` whose APK entry says it is `apk`.
    fn split_manifest(top: &str, apk: &str, notes: bool) -> ReleaseManifest {
        let notes = if notes {
            r#", "notes_url": "https://example.org/apk-notes""#
        } else {
            ""
        };
        let entry =
            artifact("apk", "arm64").replacen('{', &format!(r#"{{"version": "{apk}"{notes}, "#), 1);
        ReleaseManifest::parse(manifest(top, &entry).as_bytes()).unwrap()
    }

    #[test]
    fn the_apk_entrys_version_decides_whatever_the_feeds_is() {
        let running = running("0.17.1");
        // Top levels older than, equal to and newer than the running build.
        for top in ["0.17.0", "0.17.1", "0.19.0"] {
            let newer = split_manifest(top, "0.17.2", true);
            let update = select_update(&newer, &running, Arch::Arm64).unwrap();
            assert_eq!(update.version.to_string(), "0.17.2", "top {top}");
            assert_eq!(
                update.notes_url.as_deref(),
                Some("https://example.org/apk-notes")
            );
            for apk in ["0.17.1", "0.17.0"] {
                assert_eq!(
                    select_update(&split_manifest(top, apk, true), &running, Arch::Arm64),
                    None,
                    "top {top}, apk {apk}"
                );
            }
        }
    }

    #[test]
    fn an_apk_with_its_own_version_never_borrows_the_feeds_notes() {
        let feed = split_manifest("0.17.0", "0.17.1", false);
        let update = select_update(&feed, &running("0.17.0"), Arch::Arm64).unwrap();
        assert_eq!(update.notes_url, None);
    }

    #[test]
    fn a_stable_build_ignores_a_pre_release_apk() {
        let feed = split_manifest("0.19.0", "0.18.0-rc.1", true);
        assert_eq!(select_update(&feed, &running("0.17.0"), Arch::Arm64), None);
    }

    #[test]
    fn a_bad_apk_version_is_an_error_not_the_feeds_version() {
        let entry = artifact("apk", "arm64").replacen('{', r#"{"version": "latest", "#, 1);
        let body = manifest("0.12.0", &entry);
        assert!(matches!(
            check_signed_feed(
                &SignatureCheck::Off,
                body.as_bytes(),
                b"",
                &running("0.11.0"),
                Arch::Arm64
            ),
            Err(UpdateCheckError::Manifest(_))
        ));
    }

    #[test]
    fn a_bad_signature_is_rejected_before_parsing() {
        let body = manifest("0.12.0", &artifact("apk", "arm64"));
        let key = [7u8; 32];
        let check = SignatureCheck::Required(TrustedKeys::new(
            vec![PublicKey::from_bytes(key)],
            fake::verify,
        ));
        let good = fake::signature_file(&key, body.as_bytes());
        assert!(
            check_signed_feed(
                &check,
                body.as_bytes(),
                good.as_bytes(),
                &running("0.11.0"),
                Arch::Arm64
            )
            .unwrap()
            .is_some()
        );
        let other = fake::signature_file(&[9u8; 32], body.as_bytes());
        assert_eq!(
            check_signed_feed(
                &check,
                body.as_bytes(),
                other.as_bytes(),
                &running("0.11.0"),
                Arch::Arm64
            ),
            Err(UpdateCheckError::BadSignature(SignatureError::Mismatch))
        );
        // Signed bytes, then changed: nothing is parsed and nothing offered.
        let mut tampered = body.into_bytes();
        tampered[0] = b'[';
        assert_eq!(
            check_signed_feed(
                &check,
                &tampered,
                good.as_bytes(),
                &running("0.11.0"),
                Arch::Arm64
            ),
            Err(UpdateCheckError::BadSignature(SignatureError::Mismatch))
        );
    }

    #[test]
    fn a_missing_apk_artifact_is_no_update_not_an_error() {
        let body = manifest("0.12.0", "");
        let key = [7u8; 32];
        let check = SignatureCheck::Required(TrustedKeys::new(
            vec![PublicKey::from_bytes(key)],
            fake::verify,
        ));
        let good = fake::signature_file(&key, body.as_bytes());
        assert_eq!(
            check_signed_feed(
                &check,
                body.as_bytes(),
                good.as_bytes(),
                &running("0.11.0"),
                Arch::Arm64
            ),
            Ok(None)
        );
    }
}

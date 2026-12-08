//! The native clients' release feed: the JSON release manifest, the Ed25519 signature over it,
//! and release version order.
//!
//! Both updaters read the same feed with the same rules. The desktop updater
//! (`semaphore-platform-desktop::update`) adds what only a desktop install can do: download,
//! verify an artifact's SHA-256, replace an AppImage or hand a package to the system. The mobile
//! updater (`semaphore-mobile::check_for_update`) fetches the feed over Android's TLS and then
//! hands the chosen artifact to Kotlin, which downloads and installs it through Android's
//! PackageInstaller. Neither copies the parser or the signature check.
//!
//! - [`manifest`]: the JSON release document, validated strictly.
//! - [`signature`]: the feed's Ed25519 signature, the keys it is checked against, and when.
//! - [`version`]: what a release calls itself, and which of two is newer.
//! - [`check`]: the artifact a running build should install, if any.
//!
//! See `docs/packaging.md`, "Auto-update".

pub mod check;
pub mod manifest;
pub mod signature;
pub mod version;

pub use check::{AvailableUpdate, UpdateCheckError, check_signed_feed, select_update};
pub use manifest::{
    Arch, Artifact, ArtifactKind, MAX_ARTIFACT_SIZE, MAX_MANIFEST_BYTES, ManifestError,
    ReleaseManifest, Sha256Digest, feed_url_is_trusted, is_trusted_url,
};
pub use signature::{
    BadOverrideKey, Ed25519Verify, FeedSource, MAX_SIGNATURE_BYTES, PublicKey, SignatureCheck,
    SignatureError, TrustedKeys, signature_policy, signature_url, verify_signature,
};
pub use version::{VersionError, is_newer, parse_version};

/// The release feed every copy reads. The tag keeps its name so every installed copy can keep
/// this URL compiled in (`docs/packaging.md`, "The update feed").
pub const DEFAULT_FEED_URL: &str = "https://github.com/semaphore-chat/semaphore-chat/releases/download/native-preview-feed/latest.json";

/// The Ed25519 public keys the release feed may be signed with, as base64 of the raw 32 bytes
/// (the last 32 bytes of the PEM's DER). Any one of them verifying is enough.
///
/// **Rotating the key**: add the new key here, ship a release signed with the OLD key (every
/// installed build trusts only the old one), then sign releases with the new key and, once
/// builds without it are no longer expected to update, remove the old one. A key that may have
/// leaked is removed in that same release, which is still signed with it. The committed PEM of
/// the current key is `packaging/update-signing-key.pub.pem`; a test checks it is listed here.
/// See `docs/packaging.md`, "Key rotation".
pub const TRUSTED_UPDATE_KEYS: &[&str] = &[
    // 2026-11: the first release key (repository secret NATIVE_UPDATE_SIGNING_KEY).
    "npKGI6KciDhyJ24dpEeOaehvJuJv8TeZCnzch3tEbKk=",
];

/// [`TRUSTED_UPDATE_KEYS`], parsed. An entry that doesn't parse is a build error caught by the
/// tests, and is skipped here rather than trusted.
pub fn trusted_update_keys() -> Vec<PublicKey> {
    TRUSTED_UPDATE_KEYS
        .iter()
        .filter_map(|text| PublicKey::parse(text))
        .collect()
}

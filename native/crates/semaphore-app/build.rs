//! The version the binary reports and the packages are named after, and on Windows the exe's
//! icon and version resources.
//!
//! The version is the crate's `Cargo.toml` version, unless `SEMAPHORE_VERSION` is set: CI sets it
//! from the release version and `scripts/package-linux.sh` from its argument. `main.rs` prints it
//! for `--version`, which is the package tests' start-up check.
//!
//! A Windows build also embeds `semaphore-app.rc` (generated here): icon 1, the multi-size icon
//! scripts/brand-assets.sh renders from branding/ (the window class, taskbar, Alt-Tab, Explorer,
//! shortcuts and the uninstall entry all take it from the exe; gpui loads resource 1 for its
//! windows), and VERSIONINFO (Task Manager's name, the file's Details tab).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The display name everywhere the OS shows one: Electron's productName, the installer, Android.
const PRODUCT_NAME: &str = "Semaphore Chat";
const COMPANY_NAME: &str = "Semaphore Chat Team";

fn main() {
    println!("cargo:rerun-if-env-changed=SEMAPHORE_VERSION");
    let version = std::env::var("SEMAPHORE_VERSION")
        .ok()
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    println!("cargo:rustc-env=SEMAPHORE_VERSION={version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources(&version);
    }
}

fn windows_resources(version: &str) {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    // native/crates/semaphore-app -> native/packaging/windows. Not canonicalize(): on Windows that
    // gives a \\?\ path, which rc.exe does not take.
    let native_dir = Path::new(&manifest_dir)
        .parent()
        .and_then(Path::parent)
        .expect("crates/semaphore-app sits two levels under native/");
    let icon = native_dir
        .join("packaging")
        .join("windows")
        .join("semaphore-chat.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");

    // rc.exe comes with the Windows SDK, which only a Windows host has. A Linux host checking the
    // Windows target (scripts/check-webrtc-windows.sh) links nothing, so it needs no resource.
    if !cfg!(windows) {
        println!(
            "cargo:warning=not embedding the Windows icon and version resources: no rc.exe on this host"
        );
        return;
    }

    let quad = version_quad(version);
    let commas = quad.replace('.', ",");
    let year = build_year();
    assert!(
        icon.is_file(),
        "{} is missing (scripts/brand-assets.sh renders it)",
        icon.display()
    );
    let icon_path = icon.display().to_string();
    let rc = format!(
        r#"#include <winver.h>

1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
FILESUBTYPE VFT2_UNKNOWN
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "{company}"
            VALUE "FileDescription", "{product}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "semaphore-app"
            VALUE "LegalCopyright", "Copyright (c) {year} {company}"
            VALUE "OriginalFilename", "semaphore-app.exe"
            VALUE "ProductName", "{product}"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
        // An .rc string doubles its backslashes.
        icon = icon_path.replace('\\', "\\\\"),
        company = COMPANY_NAME,
        product = PRODUCT_NAME,
    );
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let rc_file = Path::new(&out_dir).join("semaphore-app.rc");
    std::fs::write(&rc_file, rc).expect("write semaphore-app.rc");
    embed_resource::compile(&rc_file, embed_resource::NONE)
        .manifest_optional()
        .expect("compile semaphore-app.rc with the Windows SDK's rc.exe");
}

/// The four numbers a version resource needs: the release part of a semver, zero-padded
/// (1.2.3-rc.1 -> 1.2.3.0), as scripts/package-windows.sh computes it for the installer.
fn version_quad(version: &str) -> String {
    let base = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts: Vec<u16> = base
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .take(4)
        .collect();
    parts.resize(4, 0);
    parts
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(".")
}

/// The build's year (UTC), for the copyright line: SOURCE_DATE_EPOCH when set, else now.
fn build_year() -> i64 {
    let seconds = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs() as i64)
                .unwrap_or(0)
        });
    // Days since 1970-01-01 to a civil year (Howard Hinnant's days_from_civil, inverted).
    let days = seconds.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let year = year_of_era + era * 400;
    if month_index >= 10 { year + 1 } else { year }
}

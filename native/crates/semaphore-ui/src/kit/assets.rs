//! The design system's icons from `semaphore-design`, served next to gpui-kit's own assets.

use gpui_kit::assets::Assets;
use gpui_kit::{AssetSource, Result, SharedString};
use semaphore_design::LoungeIcon;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Under a prefix of their own: gpui-kit has `icons/check.svg` too, and its components expect theirs.
/// The design system's Lucide set (`design/icons/icons.json`).
const PREFIX: &str = "lounge/";

static ICONS: LazyLock<HashMap<String, &'static [u8]>> = LazyLock::new(|| {
    LoungeIcon::ALL
        .iter()
        .map(|icon| (format!("{PREFIX}{}", icon.asset_path()), icon.svg()))
        .collect()
});

/// Where GPUI's `svg().path(..)` finds one of the design system's icons.
pub fn icon_path(icon: LoungeIcon) -> SharedString {
    format!("{PREFIX}{}", icon.asset_path()).into()
}

/// Our [`AssetSource`]: give it to the application, or a window's icons draw nothing.
pub struct UiAssets;

impl AssetSource for UiAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ICONS.get(path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_design_icon_resolves_and_kit_assets_still_do() {
        for icon in LoungeIcon::ALL {
            let bytes = UiAssets.load(&icon_path(icon)).unwrap().unwrap();
            assert_eq!(bytes, icon.svg(), "{icon:?}");
            assert!(
                String::from_utf8_lossy(&bytes).contains("<svg "),
                "{icon:?}"
            );
        }
        assert!(UiAssets.load("icons/chevron-down.svg").unwrap().is_some());
    }

    /// The MUI icon set is gone (#848 B19): every icon the desktop draws comes from
    /// `design/icons/icons.json`. Nothing serves the old `mui/` paths, the old assets are not in
    /// the design crate, and no source imports or names the old enum (`Icon` in `semaphore_design`).
    #[test]
    fn no_material_icon_remains() {
        let old_prefix = concat!("mu", "i/");
        assert!(!matches!(
            UiAssets.load(&format!("{old_prefix}icons/add.svg")),
            Ok(Some(_))
        ));
        assert!(ICONS.keys().all(|path| path.starts_with(PREFIX)));

        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        assert!(
            !crates.join("semaphore-design/assets/icons").exists(),
            "semaphore-design/assets/icons (the MUI set) is back"
        );
        let mut offenders = Vec::new();
        let mut stack = vec![crates];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|name| name != "target") {
                        stack.push(path);
                    }
                    continue;
                }
                if !path.extension().is_some_and(|ext| ext == "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (number, line) in text.lines().enumerate() {
                    let names_old_enum = line.find("semaphore_design::").is_some_and(|at| {
                        line[at + "semaphore_design::".len()..]
                            .split(|c: char| !c.is_alphanumeric() && c != '_')
                            .any(|word| word == "Icon")
                    });
                    if names_old_enum || line.contains(&format!("\"{old_prefix}")) {
                        offenders.push(format!("{}:{}: {line}", path.display(), number + 1));
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "MUI icon references: {offenders:#?}");
    }
}

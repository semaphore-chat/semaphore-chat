//! Named themes and custom looks for the apps: what core's rules (`semaphore_core::model::themes`)
//! say each mode draws and each grid shows. Pure functions of their arguments, so free exports,
//! as `design`'s are.

use crate::design::DerivedPalette;
use semaphore_core::model::themes::{self, CUSTOM, CUSTOM_LINE};
use semaphore_core::model::{
    Appearance, AppearancePatch, CustomLook, CustomPick, ThemeMode, ThemePick, ThemeStrength,
};

/// The Custom tile's key; the other tiles' are theme ids.
const CUSTOM_KEY: &str = "custom";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThemeTileView {
    pub key: String,
    pub name: String,
    /// Read after the name.
    pub line: String,
    pub palette: DerivedPalette,
}

/// Under a grid whose Custom tile is marked.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CustomControlsView {
    /// What the controls show; a change sends this with one field replaced.
    pub look: CustomLook,
    /// A look is stored, so there is something to reset.
    pub stored: bool,
    pub accent_note: Option<String>,
}

/// One mode's grid and what goes under it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThemeGridView {
    /// Custom first, then the mode's named themes.
    pub tiles: Vec<ThemeTileView>,
    /// The marked tile's key.
    pub selected: Option<String>,
    /// "Start from this theme" copies this; there while a named theme is marked.
    pub start: Option<CustomLook>,
    pub copy_note: Option<String>,
    pub custom: Option<CustomControlsView>,
}

/// One choice of a short list: a shade, or a strength (its `value` the tint in hundredths).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThemeChoice {
    pub value: String,
    pub label: String,
}

/// The mode shown, with `system` the operating system's.
#[uniffi::export]
pub fn shown_mode(appearance: Appearance, system: ThemeMode) -> ThemeMode {
    appearance.shown_mode(system)
}

/// The colors `mode` draws with this appearance.
#[uniffi::export]
pub fn look_palette(appearance: Appearance, mode: ThemeMode) -> DerivedPalette {
    appearance.look(mode).palette(mode).into()
}

#[uniffi::export]
pub fn theme_grid(appearance: Appearance, mode: ThemeMode) -> ThemeGridView {
    let mut tiles = vec![ThemeTileView {
        key: CUSTOM_KEY.to_owned(),
        name: CUSTOM.to_owned(),
        line: CUSTOM_LINE.to_owned(),
        palette: appearance.custom_tile(mode).palette(mode).into(),
    }];
    tiles.extend(themes::themes_of(mode).map(|theme| ThemeTileView {
        key: theme.id.to_owned(),
        name: theme.name.to_owned(),
        line: themes::tile_description(theme),
        palette: theme.palette.into(),
    }));
    let pick = appearance.shown_pick(mode);
    let theme = match &pick {
        Some(ThemePick::Named { id }) => themes::named_theme(id, mode),
        _ => None,
    };
    let custom = appearance
        .editable_look(mode)
        .filter(|_| pick == Some(ThemePick::Custom))
        .map(|look| CustomControlsView {
            look,
            stored: appearance
                .themes
                .as_ref()
                .is_some_and(|own| own.custom(mode).is_some()),
            accent_note: appearance.stored_accent_note(mode).map(str::to_owned),
        });
    ThemeGridView {
        selected: match pick {
            Some(ThemePick::Custom) => Some(CUSTOM_KEY.to_owned()),
            Some(ThemePick::Named { id }) => theme.map(|_| id),
            None => None,
        },
        start: theme.map(CustomLook::from_theme),
        copy_note: theme.and_then(themes::copy_note).map(str::to_owned),
        custom,
        tiles,
    }
}

/// What tapping the tile `key` of `mode`'s grid sends.
#[uniffi::export]
pub fn theme_pick_patch(appearance: Appearance, mode: ThemeMode, key: String) -> AppearancePatch {
    let pick = if key == CUSTOM_KEY {
        ThemePick::Custom
    } else {
        ThemePick::Named { id: key }
    };
    appearance.pick_patch(mode, pick)
}

/// What a change of `mode`'s custom look sends; `None` is Reset.
#[uniffi::export]
pub fn custom_look_patch(mode: ThemeMode, look: Option<CustomLook>) -> AppearancePatch {
    let pick = Some(look.map_or(CustomPick::Reset, |look| CustomPick::Look { look }));
    match mode {
        ThemeMode::Dark => AppearancePatch {
            custom_dark: pick,
            ..AppearancePatch::default()
        },
        ThemeMode::Light => AppearancePatch {
            custom_light: pick,
            ..AppearancePatch::default()
        },
    }
}

#[uniffi::export]
pub fn shade_choices(mode: ThemeMode) -> Vec<ThemeChoice> {
    themes::shades(mode)
        .into_iter()
        .map(|shade| ThemeChoice {
            value: shade.to_owned(),
            label: themes::shade_label(shade),
        })
        .collect()
}

#[uniffi::export]
pub fn strength_choices() -> Vec<ThemeChoice> {
    ThemeStrength::ALL
        .into_iter()
        .map(|strength| ThemeChoice {
            value: strength.tint_hundredths().to_string(),
            label: strength.name().to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::{Rgb, ThemeIntensity, ThemeSettings};

    fn appearance(dark: Option<&str>) -> Appearance {
        Appearance {
            themes: Some(ThemeSettings {
                dark: dark.map(str::to_owned),
                light: None,
                custom_base: Rgb { r: 9, g: 9, b: 9 },
                custom_intensity: ThemeIntensity::Minimal,
                custom_dark: None,
                custom_light: None,
                served_mode: None,
            }),
            ..Appearance::default()
        }
    }

    #[test]
    fn the_grid_marks_the_pick_and_offers_what_goes_with_it() {
        let custom = theme_grid(appearance(None), ThemeMode::Dark);
        assert_eq!(custom.tiles.len(), 19);
        assert_eq!(custom.selected.as_deref(), Some(CUSTOM_KEY));
        assert!(!custom.custom.unwrap().stored);
        assert_eq!(custom.start, None);

        let named = theme_grid(appearance(Some("northern-lights")), ThemeMode::Dark);
        assert_eq!(named.selected.as_deref(), Some("northern-lights"));
        assert_eq!(named.copy_note.as_deref(), Some(themes::WITHOUT_FRAME),);
        assert!(named.start.is_some() && named.custom.is_none());

        let unknown = theme_grid(appearance(Some("from-the-future")), ThemeMode::Dark);
        assert_eq!(unknown.selected, None);
        assert!(unknown.custom.is_none() && unknown.start.is_none());

        // The other mode marks nothing without Match system.
        assert_eq!(
            theme_grid(appearance(None), ThemeMode::Light).selected,
            None
        );
    }
}

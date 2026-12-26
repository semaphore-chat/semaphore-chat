//! Named themes and custom looks: the picks per mode, which look a mode draws, and the words the
//! picker shows. Both native apps take these from here; the colors themselves are
//! `semaphore-design`'s.

use semaphore_design::colour_params::{DARK_SHADES, LIGHT_SHADES};
use semaphore_design::{
    Intensity, Mode, Moved, NamedTheme, Palette, Rgba, Shade, THEMES, derive_custom, derive_palette,
};

use super::{Appearance, AppearancePatch, Rgb, ThemeIntensity, ThemeMode};

pub const DARK_THEMES: &str = "Dark themes";
pub const LIGHT_THEMES: &str = "Light themes";
pub const DESCRIPTION: &str = "Pick a theme for dark and one for light. Changes apply as you go.";
pub const CUSTOM: &str = "Custom";
pub const CUSTOM_LINE: &str = "Your own colors.";
pub const HIGH_CONTRAST: &str = "High contrast";
pub const USED_WHEN_DARK: &str = "Used when your device is dark.";
pub const USED_WHEN_LIGHT: &str = "Used when your device is light.";
pub const BACKGROUND: &str = "Background";
pub const ACCENT: &str = "Accent";
pub const ANY_COLOR: &str = "Any color works: the app keeps text readable on it.";
pub const STRENGTH: &str = "Strength";
pub const SHADE: &str = "Shade";
pub const START_FROM_THEME: &str = "Start from this theme";
pub const RESET: &str = "Reset";
pub const SAVE_FAILED: &str = "Your change wasn't saved.";
pub const LOAD_FAILED: &str = "Couldn't load your themes.";
/// Under "Start from this theme" when the copy can't be the whole theme.
pub const WITHOUT_FRAME: &str = "Your copy comes without the colored frame.";
pub const WITHOUT_CONTRAST: &str = "Your copy comes without the outlines and the stronger text.";
pub const WITHOUT_FRAME_AND_CONTRAST: &str =
    "Your copy comes without the colored frame, the outlines and the stronger text.";
pub const MADE_LIGHTER: &str = "Made lighter so it stands out.";
pub const MADE_DARKER: &str = "Made darker so it stands out.";

/// One person's custom background and accent for one mode (`customDark`, `customLight`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CustomLook {
    pub base: Rgb,
    pub accent: Rgb,
    /// How strongly the background color tints the backgrounds, in hundredths: 100 to 600.
    pub tint_hundredths: u16,
    /// One of the mode's [`shades`]; an unknown one draws as `normal`.
    pub shade: String,
}

/// What `Appearance` keeps once the server knows themes (`customBaseColor` is in its answer).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThemeSettings {
    /// The named theme of dark mode, by id, which may be one this app doesn't know; `None` is
    /// the custom look.
    pub dark: Option<String>,
    pub light: Option<String>,
    /// The person's own color and intensity, which a mode without a [`CustomLook`] draws.
    pub custom_base: Rgb,
    pub custom_intensity: ThemeIntensity,
    pub custom_dark: Option<CustomLook>,
    pub custom_light: Option<CustomLook>,
    /// The mode `Appearance::base` and `intensity` were served for, while a change on its way
    /// (or not saved) shows another one and its color isn't known. `None`: `Appearance::mode`.
    pub served_mode: Option<ThemeMode>,
}

impl ThemeSettings {
    pub fn pick(&self, mode: ThemeMode) -> Option<&str> {
        match mode {
            ThemeMode::Dark => self.dark.as_deref(),
            ThemeMode::Light => self.light.as_deref(),
        }
    }

    pub fn custom(&self, mode: ThemeMode) -> Option<&CustomLook> {
        match mode {
            ThemeMode::Dark => self.custom_dark.as_ref(),
            ThemeMode::Light => self.custom_light.as_ref(),
        }
    }

    /// The color and intensity an app without themes draws in `mode`, as the server answers
    /// them; `None` for a theme this app doesn't know.
    pub(crate) fn served(&self, mode: ThemeMode) -> Option<(Rgb, ThemeIntensity)> {
        if let Some(id) = self.pick(mode) {
            let theme = THEMES.iter().find(|theme| theme.id == id)?;
            let intensity = match theme.older_intensity {
                semaphore_design::Intensity::Minimal => ThemeIntensity::Minimal,
                semaphore_design::Intensity::Balanced => ThemeIntensity::Balanced,
                semaphore_design::Intensity::Vibrant => ThemeIntensity::Vibrant,
            };
            return Some((rgb_of(theme.older_base), intensity));
        }
        Some(match self.custom(mode) {
            // The nearest of the intensities' tints, 1, 2.5 and 5; a tie takes the lower.
            Some(look) => (
                look.base,
                match look.tint_hundredths {
                    ..=175 => ThemeIntensity::Minimal,
                    176..=375 => ThemeIntensity::Balanced,
                    _ => ThemeIntensity::Vibrant,
                },
            ),
            None => (self.custom_base, self.custom_intensity),
        })
    }
}

/// Which look a tile or a patch picks for a mode.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThemePick {
    Custom,
    Named { id: String },
}

/// What a patch does to a mode's custom look.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CustomPick {
    /// Back to the person's own color and intensity.
    Reset,
    Look {
        look: CustomLook,
    },
}

/// What one mode draws.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThemeLook {
    /// A named theme of this mode, known to this app.
    Theme {
        id: String,
    },
    Custom {
        look: CustomLook,
    },
    /// Today's palette of one color: accent = background, the narrow accent range.
    Color {
        base: Rgb,
        intensity: ThemeIntensity,
    },
}

/// The picker's strength: the tint of each of the three intensities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeStrength {
    Soft,
    Medium,
    Strong,
}

impl ThemeStrength {
    pub const ALL: [ThemeStrength; 3] = [Self::Soft, Self::Medium, Self::Strong];

    pub fn name(self) -> &'static str {
        match self {
            Self::Soft => "Soft",
            Self::Medium => "Medium",
            Self::Strong => "Strong",
        }
    }

    pub fn tint_hundredths(self) -> u16 {
        match self {
            Self::Soft => 100,
            Self::Medium => 250,
            Self::Strong => 500,
        }
    }

    /// The strength with exactly this tint; a copied in-between value has none.
    pub fn of(tint_hundredths: u16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|strength| strength.tint_hundredths() == tint_hundredths)
    }
}

/// The shades a mode has, `normal` first.
pub fn shades(mode: ThemeMode) -> Vec<&'static str> {
    let named: &[_] = match mode {
        ThemeMode::Dark => &DARK_SHADES,
        ThemeMode::Light => &LIGHT_SHADES,
    };
    std::iter::once(Shade::Normal.name())
        .chain(named.iter().map(|(name, _)| *name))
        .collect()
}

/// A shade's name as a person reads it.
pub fn shade_label(shade: &str) -> String {
    let mut letters = shade.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

pub fn design_mode(mode: ThemeMode) -> Mode {
    match mode {
        ThemeMode::Dark => Mode::Dark,
        ThemeMode::Light => Mode::Light,
    }
}

/// The named theme `id`, if this app knows it and it is of `mode`.
pub fn named_theme(id: &str, mode: ThemeMode) -> Option<&'static NamedTheme> {
    THEMES
        .iter()
        .find(|theme| theme.id == id && theme.mode == design_mode(mode))
}

/// A mode's named themes, in the grid's order.
pub fn themes_of(mode: ThemeMode) -> impl Iterator<Item = &'static NamedTheme> {
    THEMES
        .iter()
        .filter(move |theme| theme.mode == design_mode(mode))
}

fn rgb_of(colour: Rgba) -> Rgb {
    let [r, g, b, _] = colour.0.to_be_bytes();
    Rgb { r, g, b }
}

fn rgba_of(Rgb { r, g, b }: Rgb) -> Rgba {
    Rgba(u32::from_be_bytes([r, g, b, 0xff]))
}

impl CustomLook {
    /// "Start from this theme": its background, accent, strength and shade, without the frame
    /// colors and the high contrast.
    pub fn from_theme(theme: &NamedTheme) -> Self {
        Self {
            base: rgb_of(theme.base),
            accent: rgb_of(theme.accent),
            tint_hundredths: (theme.tint * 100.).round() as u16,
            shade: theme.shade.name().to_owned(),
        }
    }

    pub fn tint(&self) -> f64 {
        f64::from(self.tint_hundredths) / 100.
    }

    /// The line for a stored look whose accent is drawn visibly different from the one picked:
    /// never for an accent that is still a named theme's (a copy).
    pub fn accent_note(&self, mode: ThemeMode) -> Option<&'static str> {
        if themes_of(mode).any(|theme| rgb_of(theme.accent) == self.accent) {
            return None;
        }
        let drawn = derive_custom(
            rgba_of(self.base),
            rgba_of(self.accent),
            design_mode(mode),
            self.tint(),
            Shade::from_name(&self.shade),
        );
        drawn.accent_moved.map(|moved| match moved {
            Moved::Lighter => MADE_LIGHTER,
            Moved::Darker => MADE_DARKER,
        })
    }
}

impl ThemeLook {
    /// The colors of this look in `mode`.
    pub fn palette(&self, mode: ThemeMode) -> Palette {
        let drawn = design_mode(mode);
        let plain = |base: Rgb, intensity: ThemeIntensity| {
            let intensity = match intensity {
                ThemeIntensity::Minimal => Intensity::Minimal,
                ThemeIntensity::Balanced => Intensity::Balanced,
                ThemeIntensity::Vibrant => Intensity::Vibrant,
            };
            derive_palette(rgba_of(base), drawn, intensity)
        };
        match self {
            // `Appearance::look` only names a theme this app has.
            Self::Theme { id } => named_theme(id, mode).map_or_else(
                || plain(super::DEFAULT_BASE, ThemeIntensity::Minimal),
                |theme| theme.palette,
            ),
            Self::Custom { look } => {
                derive_custom(
                    rgba_of(look.base),
                    rgba_of(look.accent),
                    drawn,
                    look.tint(),
                    Shade::from_name(&look.shade),
                )
                .palette
            }
            Self::Color { base, intensity } => plain(*base, *intensity),
        }
    }
}

/// What is read after a theme's name: its line, then "High contrast." where it is one.
pub fn tile_description(theme: &NamedTheme) -> String {
    if theme.high_contrast {
        format!("{} {HIGH_CONTRAST}.", theme.line)
    } else {
        theme.line.to_owned()
    }
}

/// What "Start from this theme" leaves out, if anything.
pub fn copy_note(theme: &NamedTheme) -> Option<&'static str> {
    let palette = &theme.palette;
    let framed = palette.frame != palette.ground || palette.frame_end != palette.ground;
    match (framed, theme.high_contrast) {
        (true, true) => Some(WITHOUT_FRAME_AND_CONTRAST),
        (true, false) => Some(WITHOUT_FRAME),
        (false, true) => Some(WITHOUT_CONTRAST),
        (false, false) => None,
    }
}

impl Appearance {
    /// The mode shown, with `system` the operating system's.
    pub fn shown_mode(&self, system: ThemeMode) -> ThemeMode {
        if self.match_system { system } else { self.mode }
    }

    /// What `mode` draws. A theme this app doesn't know draws the server's nearest color when it
    /// is the server's current mode's, else the mode's custom look, else the person's own color.
    pub fn look(&self, mode: ThemeMode) -> ThemeLook {
        let served = ThemeLook::Color {
            base: self.base,
            intensity: self.intensity,
        };
        let Some(themes) = &self.themes else {
            return served;
        };
        let own = ThemeLook::Color {
            base: themes.custom_base,
            intensity: themes.custom_intensity,
        };
        if let Some(id) = themes.pick(mode) {
            if named_theme(id, mode).is_some() {
                return ThemeLook::Theme { id: id.to_owned() };
            }
            if mode == themes.served_mode.unwrap_or(self.mode) {
                return served;
            }
        }
        match themes.custom(mode) {
            Some(look) => ThemeLook::Custom { look: look.clone() },
            None => own,
        }
    }

    /// What the Custom tile of `mode`'s grid is drawn in: the stored look, else the person's own
    /// color.
    pub fn custom_tile(&self, mode: ThemeMode) -> ThemeLook {
        match &self.themes {
            Some(themes) => match themes.custom(mode) {
                Some(look) => ThemeLook::Custom { look: look.clone() },
                None => ThemeLook::Color {
                    base: themes.custom_base,
                    intensity: themes.custom_intensity,
                },
            },
            None => self.look(mode),
        }
    }

    /// The tile `mode`'s grid marks. Without "Match system" only the mode in use shows one. It
    /// may name a theme this app doesn't have, which then marks no tile.
    pub fn shown_pick(&self, mode: ThemeMode) -> Option<ThemePick> {
        let themes = self.themes.as_ref()?;
        if !self.match_system && self.mode != mode {
            return None;
        }
        Some(
            themes
                .pick(mode)
                .map_or(ThemePick::Custom, |id| ThemePick::Named {
                    id: id.to_owned(),
                }),
        )
    }

    /// What picking a tile of `mode`'s grid sends. Without "Match system" it also switches to
    /// that mode.
    pub fn pick_patch(&self, mode: ThemeMode, pick: ThemePick) -> AppearancePatch {
        let mut patch = AppearancePatch {
            mode: (!self.match_system).then_some(mode),
            ..AppearancePatch::default()
        };
        match mode {
            ThemeMode::Dark => patch.dark_theme = Some(pick),
            ThemeMode::Light => patch.light_theme = Some(pick),
        }
        patch
    }

    /// The accent line under `mode`'s Custom controls: only for a stored look.
    pub fn stored_accent_note(&self, mode: ThemeMode) -> Option<&'static str> {
        let themes = self.themes.as_ref()?;
        let look = themes.custom(mode)?;
        // Still the one color it started as: the person never chose it.
        if look.accent == themes.custom_base {
            return None;
        }
        look.accent_note(mode)
    }

    /// What the Custom controls of `mode` show: the stored look, else the person's own color as
    /// one. `None` on a server without themes.
    pub fn editable_look(&self, mode: ThemeMode) -> Option<CustomLook> {
        let themes = self.themes.as_ref()?;
        Some(themes.custom(mode).cloned().unwrap_or_else(|| {
            CustomLook {
                base: themes.custom_base,
                accent: themes.custom_base,
                tint_hundredths: match themes.custom_intensity {
                    ThemeIntensity::Minimal => ThemeStrength::Soft,
                    ThemeIntensity::Balanced => ThemeStrength::Medium,
                    ThemeIntensity::Vibrant => ThemeStrength::Strong,
                }
                .tint_hundredths(),
                shade: Shade::Normal.name().to_owned(),
            }
        }))
    }
}

#[cfg(test)]
#[path = "themes_tests.rs"]
mod tests;

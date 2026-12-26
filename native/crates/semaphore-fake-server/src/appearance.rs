//! The colour rules of `appearance-settings`, which the fake mirrors from the backend:
//! `ACCENT_PRIMARY` and `nearestAccent` in `shared/src/theme/accents.ts`, which
//! `backend/src/appearance-settings/appearance-settings.service.ts` uses to keep `accentColor` in
//! step with `baseColor`.
//!
//! The table, the `#rrggbb` form and the OKLab distance are core's
//! ([`AccentColor::primary`], [`AccentColor::nearest_to`]), whose `the_accent_table_is_the_webs`
//! test pins them to `accents.ts`: one definition, so the fake and the client cannot disagree.
//! [`primary`] and [`nearest_accent`] read a name or a colour out of the request body, which core's
//! types do not. The theme rules below mirror `appearance-look.ts` and `patchData` in the service.
//!
//! The stored row is an [`AppearanceSettingsResponseDto`] whose `base_color`, `intensity` and
//! `accent_color` are the columns; [`response`] makes what the API answers from it.

use semaphore_core::model::{AccentColor, Rgb};
use semaphore_design::{Intensity, THEMES};
use semaphore_wire::enums::{ThemeIntensity, ThemeMode};
use semaphore_wire::types::{
    AppearanceSettingsResponseDto, CustomLookDto, UpdateAppearanceSettingsDto,
};
use serde_json::Value;

/// `NEW_ACCOUNT_APPEARANCE`: the dark and light theme of an account made now.
pub(crate) const NEW_ACCOUNT_THEMES: [&str; 2] = ["blue-hour", "fresh-paint"];

/// `themeShades` and `customTintRange` in `shared/src/theme/generated/themes.ts`.
const DARK_SHADES: [&str; 5] = ["normal", "black", "soft", "deep", "rich"];
const LIGHT_SHADES: [&str; 6] = ["normal", "paper", "candy", "cloud", "sorbet", "white"];
const TINT: std::ops::RangeInclusive<f64> = 1.0..=6.0;

/// The primary colour of a named accent, as the backend derives `baseColor` from one.
pub(crate) fn primary(accent: &str) -> Option<String> {
    AccentColor::parse(accent).map(|accent| accent.primary().to_hex())
}

/// The accent whose primary is nearest `base` in OKLab, as `nearestAccent` picks it: `slate` for a
/// colour without a meaningful chroma, `None` when `base` isn't `#rrggbb`.
pub(crate) fn nearest_accent(base: &str) -> Option<String> {
    Rgb::parse(base).map(|base| AccentColor::nearest_to(base).name().to_owned())
}

/// `servedColors`: the base colour, accent and intensity an app without themes draws in a mode.
fn served(row: &AppearanceSettingsResponseDto, light: bool) -> (String, String, String) {
    let theme = if light {
        &row.light_theme
    } else {
        &row.dark_theme
    };
    let with_accent = |base: String, intensity: &str| {
        let accent = nearest_accent(&base).expect("a stored color is #rrggbb");
        (base, accent, intensity.to_owned())
    };
    if let Some(id) = theme {
        if let Some(theme) = THEMES.iter().find(|theme| theme.id == id) {
            let intensity = match theme.older_intensity {
                Intensity::Minimal => "minimal",
                Intensity::Balanced => "balanced",
                Intensity::Vibrant => "vibrant",
            };
            return with_accent(format!("#{:06x}", theme.older_base.0 >> 8), intensity);
        }
    } else if let Some(look) = if light {
        &row.custom_light
    } else {
        &row.custom_dark
    } {
        // The nearest of the intensities' tints, 1, 2.5 and 5; a tie takes the lower.
        let intensity = if look.tint <= 1.75 {
            "minimal"
        } else if look.tint <= 3.75 {
            "balanced"
        } else {
            "vibrant"
        };
        return with_accent(look.base.to_string(), intensity);
    }
    (
        row.base_color.clone(),
        row.accent_color.clone(),
        row.intensity.clone(),
    )
}

/// The row as `GET` and `PATCH` answer it.
pub(crate) fn response(row: &AppearanceSettingsResponseDto) -> AppearanceSettingsResponseDto {
    let (base_color, accent_color, intensity) = served(row, row.theme_mode == "light");
    AppearanceSettingsResponseDto {
        custom_base_color: Some(row.base_color.clone()),
        custom_intensity: Some(row.intensity.clone()),
        base_color,
        accent_color,
        intensity,
        ..row.clone()
    }
}

/// What the DTO's validators refuse beyond what its generated type does. `raw` is the body as
/// sent: the type drops unknown keys and reads `null` as absent.
pub(crate) fn valid(dto: &UpdateAppearanceSettingsDto, raw: &Value) -> bool {
    let look = |key: &str, shades: &[&str]| match raw.get(key) {
        None | Some(Value::Null) => true,
        Some(Value::Object(look)) => {
            look.len() == 4
                && look
                    .get("tint")
                    .and_then(Value::as_f64)
                    .is_some_and(|tint| TINT.contains(&tint))
                && look
                    .get("shade")
                    .and_then(Value::as_str)
                    .is_some_and(|shade| shades.contains(&shade))
        }
        Some(_) => false,
    };
    !matches!(dto.theme_mode, Some(ThemeMode::Unknown(_)))
        && !matches!(dto.intensity, Some(ThemeIntensity::Unknown(_)))
        && !matches!(dto.custom_intensity, Some(ThemeIntensity::Unknown(_)))
        && !matches!(
            dto.accent_color,
            Some(semaphore_wire::enums::AccentColor::Unknown(_))
        )
        && ["customBaseColor", "customIntensity"]
            .iter()
            .all(|key| raw.get(key) != Some(&Value::Null))
        && look("customDark", &DARK_SHADES)
        && look("customLight", &LIGHT_SHADES)
}

fn lowercased(look: &CustomLookDto) -> CustomLookDto {
    let color = |color: &str| color.to_lowercase();
    CustomLookDto {
        accent: color(&look.accent)
            .try_into()
            .expect("lowercase keeps the pattern"),
        base: color(&look.base)
            .try_into()
            .expect("lowercase keeps the pattern"),
        shade: look.shade.clone(),
        tint: look.tint,
    }
}

/// `patchData`, applied to the stored row. `stored` is false before the user has one, when an
/// accent in the request counts as changed.
pub(crate) fn patch(
    row: &mut AppearanceSettingsResponseDto,
    stored: bool,
    dto: UpdateAppearanceSettingsDto,
    raw: &Value,
) {
    // Before the mode changes: an older app echoes what it was served.
    let (served_base, served_accent, served_intensity) = served(row, row.theme_mode == "light");
    let looks = [served(row, false), served(row, true)];
    let themed = stored
        && (row.dark_theme.is_some()
            || row.light_theme.is_some()
            || row.custom_dark.is_some()
            || row.custom_light.is_some());
    let knows_themes = [
        "darkTheme",
        "lightTheme",
        "customDark",
        "customLight",
        "customBaseColor",
        "customIntensity",
    ]
    .iter()
    .any(|key| raw.get(key).is_some());

    if let Some(mode) = dto.theme_mode {
        row.theme_mode = mode.as_str().into_owned();
    }
    if let Some(match_system) = dto.match_system {
        row.match_system = match_system;
    }
    if let Some(load_remote_content) = dto.load_remote_content {
        row.load_remote_content = load_remote_content;
    }

    let mut base = dto.base_color.map(|base| base.to_lowercase());
    let mut accent = dto.accent_color.map(|accent| accent.as_str().into_owned());
    let mut intensity = dto
        .intensity
        .map(|intensity| intensity.as_str().into_owned());

    if knows_themes {
        if let Some(own) = dto.custom_base_color {
            base = Some(own.to_lowercase());
        }
        if let Some(own) = dto.custom_intensity {
            intensity = Some(own.as_str().into_owned());
        }
        accent = accent.filter(|accent| !stored || *accent != served_accent);
        if raw.get("darkTheme").is_some() {
            row.dark_theme = dto.dark_theme.flatten().map(|id| id.to_string());
        }
        if raw.get("lightTheme").is_some() {
            row.light_theme = dto.light_theme.flatten().map(|id| id.to_string());
        }
        if raw.get("customDark").is_some() {
            row.custom_dark = dto
                .custom_dark
                .as_ref()
                .and_then(Option::as_ref)
                .map(lowercased);
        }
        if raw.get("customLight").is_some() {
            row.custom_light = dto
                .custom_light
                .as_ref()
                .and_then(Option::as_ref)
                .map(lowercased);
        }
    } else if themed {
        // A color served for either mode is an echo: an older app may still hold the other
        // mode's. An accent alone is always a pick; a lone intensity is compared with the
        // current mode only.
        let accent_alone = base.is_none() && intensity.is_none();
        let intensity_alone = base.is_none() && accent.is_none();
        base = base.filter(|base| looks.iter().all(|look| look.0 != *base));
        accent = accent.filter(|accent| accent_alone || looks.iter().all(|look| look.1 != *accent));
        intensity = intensity.filter(|intensity| {
            if intensity_alone {
                *intensity != served_intensity
            } else {
                looks.iter().all(|look| look.2 != *intensity)
            }
        });
        if base.is_none() && accent.is_none() && intensity.is_none() {
            return;
        }
        // Picked in an older app: it ends every theme and custom look.
        let picked = base
            .take()
            .or_else(|| accent.take().and_then(|accent| primary(&accent)))
            .unwrap_or(served_base);
        base = Some(picked);
        intensity = intensity.or(Some(served_intensity));
        row.dark_theme = None;
        row.light_theme = None;
        row.custom_dark = None;
        row.custom_light = None;
    }

    if let Some(intensity) = intensity {
        row.intensity = intensity;
    }
    // A base wins and derives the accent; a *changed* accent derives its primary.
    if let Some(base) = base {
        row.accent_color = nearest_accent(&base).expect("the contract's pattern makes it #rrggbb");
        row.base_color = base;
    } else if let Some(accent) = accent
        && (!stored || row.accent_color != accent)
    {
        row.base_color = primary(&accent).expect("a known accent has a primary color");
        row.accent_color = accent;
    }
}

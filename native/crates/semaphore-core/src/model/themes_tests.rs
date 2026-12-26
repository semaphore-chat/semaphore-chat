use super::*;

fn rgb(hex: &str) -> Rgb {
    Rgb::parse(hex).unwrap()
}

#[test]
fn every_theme_is_in_exactly_one_modes_list() {
    let dark = themes_of(ThemeMode::Dark).count();
    let light = themes_of(ThemeMode::Light).count();
    assert_eq!(dark + light, THEMES.len());
    assert_eq!((dark, light), (18, 15));
    assert!(named_theme("taxi", ThemeMode::Light).is_some());
    assert!(named_theme("taxi", ThemeMode::Dark).is_none());
    assert!(named_theme("nope", ThemeMode::Dark).is_none());
}

/// A copy draws what the theme draws, frame, outline and (on a few) focus ring aside.
#[test]
fn a_copy_of_every_theme_draws_its_islands_text_and_accent() {
    for theme in &THEMES {
        let mode = match theme.mode {
            Mode::Dark => ThemeMode::Dark,
            Mode::Light => ThemeMode::Light,
        };
        let look = CustomLook::from_theme(theme);
        assert!(shades(mode).contains(&look.shade.as_str()), "{}", theme.id);
        let drawn = derive_custom(
            rgba_of(look.base),
            rgba_of(look.accent),
            theme.mode,
            look.tint(),
            Shade::from_name(&look.shade),
        )
        .palette;
        if !theme.high_contrast {
            assert_eq!(drawn.surface, theme.palette.surface, "{}", theme.id);
            assert_eq!(drawn.text, theme.palette.text, "{}", theme.id);
            assert_eq!(drawn.accent, theme.palette.accent, "{}", theme.id);
        }
        // "Start from this theme" never shows the line.
        assert_eq!(look.accent_note(mode), None, "{}", theme.id);
    }
}

#[test]
fn the_line_says_which_way_a_picked_accent_moved() {
    let look = |base: &str, accent: &str| CustomLook {
        base: rgb(base),
        accent: rgb(accent),
        tint_hundredths: 100,
        shade: "normal".into(),
    };
    assert_eq!(
        look("#000000", "#000001").accent_note(ThemeMode::Dark),
        Some(MADE_LIGHTER)
    );
    assert_eq!(
        look("#ffffff", "#fffffe").accent_note(ThemeMode::Light),
        Some(MADE_DARKER)
    );
    assert_eq!(
        look("#000000", "#2ee6a6").accent_note(ThemeMode::Dark),
        None
    );
}

#[test]
fn what_a_copy_leaves_out_is_said() {
    let note = |id: &str| copy_note(THEMES.iter().find(|t| t.id == id).unwrap());
    assert_eq!(note("chalkboard"), Some(WITHOUT_CONTRAST));
    assert_eq!(note("ember"), Some(WITHOUT_FRAME));
    assert_eq!(note("midnight"), None);
}

#[test]
fn the_shades_and_strengths_are_each_modes() {
    assert_eq!(
        shades(ThemeMode::Dark),
        ["normal", "black", "soft", "deep", "rich"]
    );
    assert_eq!(shades(ThemeMode::Light).len(), 6);
    assert_eq!(shade_label("sorbet"), "Sorbet");
    for strength in ThemeStrength::ALL {
        assert_eq!(
            ThemeStrength::of(strength.tint_hundredths()),
            Some(strength)
        );
    }
    assert_eq!(ThemeStrength::of(260), None);
}

#[test]
fn an_untouched_custom_look_is_the_persons_own_color() {
    let appearance = Appearance {
        themes: Some(ThemeSettings {
            dark: None,
            light: None,
            custom_base: rgb("#112233"),
            custom_intensity: ThemeIntensity::Vibrant,
            custom_dark: None,
            custom_light: None,
            served_mode: None,
        }),
        ..Appearance::default()
    };
    assert_eq!(
        appearance.editable_look(ThemeMode::Dark),
        Some(CustomLook {
            base: rgb("#112233"),
            accent: rgb("#112233"),
            tint_hundredths: 500,
            shade: "normal".into(),
        })
    );
    assert_eq!(Appearance::default().editable_look(ThemeMode::Dark), None);
}

fn themed(mode: ThemeMode, match_system: bool, dark: Option<&str>) -> Appearance {
    Appearance {
        mode,
        match_system,
        themes: Some(ThemeSettings {
            dark: dark.map(str::to_owned),
            light: None,
            custom_base: rgb("#0d9488"),
            custom_intensity: ThemeIntensity::Balanced,
            custom_dark: None,
            custom_light: None,
            served_mode: None,
        }),
        ..Appearance::default()
    }
}

#[test]
fn only_the_mode_in_use_marks_a_tile_without_match_system() {
    let fixed = themed(ThemeMode::Dark, false, Some("taxi-of-tomorrow"));
    assert_eq!(
        fixed.shown_pick(ThemeMode::Dark),
        Some(ThemePick::Named {
            id: "taxi-of-tomorrow".into()
        })
    );
    assert_eq!(fixed.shown_pick(ThemeMode::Light), None);
    let following = themed(ThemeMode::Dark, true, None);
    assert_eq!(
        following.shown_pick(ThemeMode::Light),
        Some(ThemePick::Custom)
    );
    assert_eq!(Appearance::default().shown_pick(ThemeMode::Dark), None);
}

#[test]
fn a_pick_switches_the_mode_only_without_match_system() {
    let pick = ThemePick::Named { id: "taxi".into() };
    let patch = themed(ThemeMode::Dark, false, None).pick_patch(ThemeMode::Light, pick.clone());
    assert_eq!(patch.mode, Some(ThemeMode::Light));
    assert_eq!(patch.light_theme, Some(pick.clone()));
    assert_eq!(patch.dark_theme, None);
    let patch = themed(ThemeMode::Dark, true, None).pick_patch(ThemeMode::Light, pick);
    assert_eq!(patch.mode, None);
}

#[test]
fn the_custom_tile_draws_the_persons_own_color_until_a_look_is_stored() {
    let mut appearance = themed(ThemeMode::Dark, false, Some("midnight"));
    assert_eq!(
        appearance.custom_tile(ThemeMode::Dark),
        ThemeLook::Color {
            base: rgb("#0d9488"),
            intensity: ThemeIntensity::Balanced
        }
    );
    let look = CustomLook::from_theme(named_theme("midnight", ThemeMode::Dark).unwrap());
    appearance.themes.as_mut().unwrap().custom_dark = Some(look.clone());
    assert_eq!(
        appearance.custom_tile(ThemeMode::Dark),
        ThemeLook::Custom { look }
    );
    assert_eq!(appearance.stored_accent_note(ThemeMode::Dark), None);
}

#[test]
fn a_looks_colors_are_the_themes_or_the_derived_ones() {
    let theme = named_theme("fire-truck", ThemeMode::Light).unwrap();
    let look = ThemeLook::Theme {
        id: "fire-truck".into(),
    };
    assert_eq!(look.palette(ThemeMode::Light), theme.palette);
    assert_eq!(tile_description(theme), theme.line);
    let contrast = named_theme("chalkboard", ThemeMode::Dark).unwrap();
    assert!(tile_description(contrast).ends_with(" High contrast."));
}

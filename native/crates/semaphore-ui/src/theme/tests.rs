use super::*;
use color::{contrast_ratio, token_of};
// `gpui_kit::*` brings GPUI's `test` attribute in too, and it would win.
use core::prelude::v1::test;

/// `hsv(hue, 1, 1)`, the edges of the hue circle, plus the grey axis and the two defaults.
fn bases() -> Vec<Token> {
    let mut bases: Vec<Token> = (0..360u32)
        .step_by(15)
        .map(|hue| {
            let step = hue % 60;
            let up = (step * 255 + 30) / 60;
            let down = ((60 - step) * 255 + 30) / 60;
            let (r, g, b) = match (hue / 60) % 6 {
                0 => (255, up, 0),
                1 => (down, 255, 0),
                2 => (0, 255, up),
                3 => (0, down, 255),
                4 => (up, 0, 255),
                _ => (255, 0, down),
            };
            Token(r << 24 | g << 16 | b << 8 | 0xff)
        })
        .collect();
    bases.extend([
        Token(0x000000ff),
        Token(0x808080ff),
        Token(0xffffffff),
        DEFAULT_BASE,
        Token(0x0d9488ff),
    ]);
    bases
}

fn every_input() -> Vec<ThemeInput> {
    let mut all = Vec::new();
    for base in bases() {
        for mode in Mode::ALL {
            for intensity in Intensity::ALL {
                all.push(ThemeInput::new(base, mode, intensity));
            }
        }
    }
    all
}

#[test]
fn the_default_is_the_design_default() {
    let input = ThemeInput::default();
    assert_eq!(input.base, Token(0x8e75ffff));
    assert_eq!(input.mode, Mode::Dark);
    assert_eq!(input.intensity, Intensity::Minimal);
    assert_eq!(input.name(), "dark-minimal-8e75ff");
}

#[test]
fn names_round_trip() {
    for input in every_input() {
        assert_eq!(
            ThemeInput::parse(&input.name()),
            Some(input),
            "{}",
            input.name()
        );
    }
}

#[test]
fn old_accent_names_read_as_the_accents_primary() {
    let teal = ThemeInput::parse("dark-teal-minimal").unwrap();
    assert_eq!(
        teal,
        ThemeInput::new(Token(0x0d9488ff), Mode::Dark, Intensity::Minimal)
    );
    let blue = ThemeInput::parse("light-blue-vibrant").unwrap();
    assert_eq!(
        blue,
        ThemeInput::new(Token(0x3b82f6ff), Mode::Light, Intensity::Vibrant)
    );
    for accent in AccentColor::ALL {
        let name = format!("dark-{}-balanced", accent.name());
        let input = ThemeInput::parse(&name).unwrap();
        assert_eq!(
            format!("#{:06x}", input.base.0 >> 8),
            accent.primary().to_hex()
        );
    }
}

#[test]
fn bad_names_are_refused() {
    for name in [
        "",
        "dark",
        "dark-minimal",
        "dark-mauve-minimal",
        "dusk-minimal-8e75ff",
        "dark-loud-8e75ff",
        "dark-minimal-8e75f",
        "dark-minimal-8e75fff",
        "dark-minimal-8E75FF",
        "dark-minimal-8e75fg",
        "dark-minimal-#8e75f",
        "dark-teal-minimal-extra",
    ] {
        assert_eq!(ThemeInput::parse(name), None, "{name:?}");
    }
}

#[test]
fn a_base_is_always_opaque() {
    let input = ThemeInput::new(Token(0x8e75ff00), Mode::Dark, Intensity::Minimal);
    assert_eq!(input.base, DEFAULT_BASE);
}

#[test]
fn sem_holds_the_derived_roles() {
    for input in every_input() {
        let sem = Sem::new(input);
        let derived = derive_palette(input.base, input.mode, input.intensity);
        assert_eq!(sem.roles, derived);
        let gpui = [
            sem.role.ground,
            sem.role.surface,
            sem.role.fill,
            sem.role.hairline,
            sem.role.text,
            sem.role.text_secondary,
            sem.role.text_dim,
            sem.role.accent,
            sem.role.on_accent,
            sem.role.accent_text,
            sem.role.focus,
            sem.role.positive,
            sem.role.warning,
            sem.role.danger,
            sem.role.on_danger,
            sem.role.on_positive,
            sem.role.scrim,
        ];
        for ((colour, role), name) in derived.roles().into_iter().zip(gpui).zip(ROLE_NAMES) {
            assert_eq!(token_of(role), colour, "{name} in {}", input.name());
        }
        assert_eq!(sem.is_dark, input.mode == Mode::Dark);
    }
}

/// `colour` composited over `under`, for a translucent tint.
fn over(colour: Hsla, under: Token) -> Token {
    let token = token_of(colour);
    let a = (token.0 & 0xff) as f32 / 255.;
    blend(Token(token.0 | 0xff), under, a)
}

#[test]
fn text_on_the_roles_stays_readable_for_every_base() {
    for input in every_input() {
        let sem = Sem::new(input);
        let r = sem.role;
        let check = |what: &str, text: Token, on: Token, target: f32| {
            let ratio = contrast_ratio(text, on);
            assert!(
                ratio >= target,
                "{}: {what} is {ratio:.2}:1, need {target}:1",
                input.name()
            );
        };
        let surface = sem.roles.surface;
        let ground = sem.roles.ground;
        let t = token_of;
        for under in [surface, ground] {
            check(
                "text on a selected row",
                t(sem.role.text),
                over(
                    sem.role
                        .accent
                        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL),
                    under,
                ),
                4.5,
            );
            check(
                "text on a hovered selected row",
                t(sem.role.text),
                over(
                    sem.role
                        .accent
                        .opacity(semaphore_design::lounge::STATE_PRESSED_ON_FILL),
                    under,
                ),
                4.5,
            );
            check(
                "text on a hovered row",
                t(sem.role.text),
                over(
                    sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER),
                    under,
                ),
                4.5,
            );
            check(
                "secondary text on a hovered row",
                t(sem.role.text_secondary),
                over(
                    sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER),
                    under,
                ),
                4.5,
            );
            check(
                "text on a hovered fill",
                t(sem.role.text),
                over(
                    sem.role
                        .text
                        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL),
                    under,
                ),
                4.5,
            );
        }
        check(
            "label on the accent button",
            t(r.on_accent),
            t(r.accent),
            4.5,
        );
        // The kit's hover (text mixed into the accent at `state.hoverOnFill`, as the web's
        // `buttonLook`) darkens a light-mode accent towards a dark label: 3.5:1 at worst (pure red).
        // The resting label is held to 4.5:1 above; the hover to large-text contrast.
        check(
            "label on the hovered accent button",
            t(r.on_accent),
            t(hsla_of(blend(
                sem.roles.text,
                sem.roles.accent,
                STATE_HOVER_ON_FILL,
            ))),
            3.0,
        );
        check("chip text", t(r.text), t(r.fill), 4.5);
        check(
            "chip text, hovered",
            t(r.text),
            t(hsla_of(blend(
                sem.roles.text,
                sem.roles.fill,
                STATE_HOVER_ON_FILL,
            ))),
            4.5,
        );
        check("toast text", t(r.text), t(r.fill), 4.5);
        // What `Tip`, the player's card tip and the reaction tooltip draw.
        check("tooltip text", t(r.ground), t(r.text), 4.5);
        check("on error", sem.roles.on_danger, sem.roles.danger, 4.5);
        let on_status = if sem.is_dark { r.ground } else { r.surface };
        check("on warning", t(on_status), t(r.warning), 4.5);
        check("on success", t(on_status), t(r.positive), 4.5);
        check("on secondary", t(r.on_accent), t(r.accent), 4.5);
        check("on info", t(r.on_accent), sem.roles.accent, 4.5);
        check("accent text on paper", t(r.accent_text), surface, 4.5);
    }
}

/// The Windows-platform (3) English (0x409) record `name_id` of a TrueType file's name table,
/// decoded from UTF-16BE.
fn font_name(bytes: &[u8], name_id: u16) -> Option<String> {
    let u16_at = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let u32_at =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let tables = usize::from(u16_at(4));
    let name = (0..tables)
        .map(|index| 12 + index * 16)
        .find(|record| &bytes[*record..*record + 4] == b"name")?;
    let table = u32_at(name + 8) as usize;
    let count = usize::from(u16_at(table + 2));
    let strings = table + usize::from(u16_at(table + 4));
    (0..count)
        .map(|index| table + 6 + index * 12)
        .find_map(|record| {
            let (platform, language, id) = (u16_at(record), u16_at(record + 4), u16_at(record + 6));
            if platform != 3 || language != 0x409 || id != name_id {
                return None;
            }
            let length = usize::from(u16_at(record + 8));
            let start = strings + usize::from(u16_at(record + 10));
            let units: Vec<u16> = bytes[start..start + length]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16(&units).ok()
        })
}

#[test]
fn the_bundled_fonts_are_truetype_named_as_the_tokens() {
    // The test platform's text system registers nothing, so this reads the files GPUI is handed:
    // TrueType, with the family GPUI looks up (`font.body`, `font.heading`) in name IDs 1 and 16,
    // exactly, and the style in 2 and 17.
    assert_eq!(FONT_FAMILY, "Figtree");
    assert_eq!(HEADING_FONT_FAMILY, "Bricolage Grotesque");
    let faces = [
        (FONT_FAMILY, "Regular", "Regular"),
        (FONT_FAMILY, "Italic", "Italic"),
        (FONT_FAMILY, "Regular", "Medium"),
        (FONT_FAMILY, "Regular", "SemiBold"),
        (HEADING_FONT_FAMILY, "Regular", "SemiBold"),
        (HEADING_FONT_FAMILY, "Bold", "Bold"),
    ];
    for (index, (bytes, (family, subfamily, style))) in FONTS.iter().zip(faces).enumerate() {
        assert_eq!(bytes[..4], [0, 1, 0, 0], "font {index} is not TrueType");
        assert_eq!(
            font_name(bytes, 1).as_deref(),
            Some(family),
            "font {index}: name ID 1"
        );
        assert_eq!(
            font_name(bytes, 16).as_deref(),
            Some(family),
            "font {index}: name ID 16"
        );
        assert_eq!(
            font_name(bytes, 2).as_deref(),
            Some(subfamily),
            "font {index}: name ID 2"
        );
        assert_eq!(
            font_name(bytes, 17).as_deref(),
            Some(style),
            "font {index}: name ID 17"
        );
    }
}

#[test]
fn a_window_appearance_maps_to_a_mode() {
    // GPUI's Linux platform (patched, `third_party/patches/gpui-pre-linux.patch`) reports Dark when
    // the Settings portal is missing or has no preference, so "Match system" gives dark there.
    assert_eq!(mode_of(WindowAppearance::Dark), Mode::Dark);
    assert_eq!(mode_of(WindowAppearance::VibrantDark), Mode::Dark);
    assert_eq!(mode_of(WindowAppearance::Light), Mode::Light);
    assert_eq!(mode_of(WindowAppearance::VibrantLight), Mode::Light);
}

#[test]
fn every_preset_draws_its_on_colours_readably() {
    // Each pairing a kit piece draws on a role, for every colour the Appearance
    // tab offers, in both modes and all intensities: 4.5:1 for text, 3:1 for icons.
    for (base, name) in crate::settings::base_presets() {
        let packed = Token(
            u32::from(base.r) << 24 | u32::from(base.g) << 16 | u32::from(base.b) << 8 | 0xff,
        );
        for mode in Mode::ALL {
            for intensity in Intensity::ALL {
                let sem = Sem::new(ThemeInput::new(packed, mode, intensity));
                let r = sem.role;
                let on_status = if sem.is_dark { r.ground } else { r.surface };
                let t = token_of;
                let check = |what: &str, ink: Token, on: Token, target: f32| {
                    let ratio = contrast_ratio(ink, on);
                    assert!(
                        ratio >= target,
                        "{name} {mode:?} {intensity:?}: {what} is {ratio:.2}:1, need {target}:1"
                    );
                };
                // Text.
                check(
                    "pinned-count digit on the accent",
                    t(sem.role.on_accent),
                    t(sem.role.accent),
                    4.5,
                );
                check("error count on danger", t(r.on_danger), t(r.danger), 4.5);
                check(
                    "avatar initials on fill",
                    t(sem.role.text),
                    t(sem.role.fill),
                    4.5,
                );
                check("tooltip text", t(sem.role.ground), t(sem.role.text), 4.5);
                for (surface, on) in [("surface", sem.roles.surface), ("ground", sem.roles.ground)]
                {
                    check(
                        &format!("accent text on {surface}"),
                        t(sem.role.accent_text),
                        on,
                        4.5,
                    );
                    check(
                        &format!("accent text on a selected row on {surface}"),
                        t(sem.role.accent_text),
                        over(
                            sem.role
                                .accent
                                .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL),
                            on,
                        ),
                        4.5,
                    );
                }
                // Icons.
                check("muted icon on danger", t(r.on_danger), t(r.danger), 3.0);
                check("voice icon on positive", t(on_status), t(r.positive), 3.0);
                check(
                    "unread kind icon on the accent",
                    t(sem.role.on_accent),
                    t(sem.role.accent),
                    3.0,
                );
                check(
                    "read kind icon on fill",
                    t(sem.role.text_secondary),
                    t(sem.role.fill),
                    3.0,
                );
            }
        }
    }
}

#[gpui_kit::test]
fn warning_and_success_text_sit_on_the_ground_in_dark_and_the_surface_in_light(
    cx: &mut gpui_kit::TestAppContext,
) {
    for input in every_input() {
        let sem = Sem::new(input);
        let mut theme = Theme::default();
        map_onto_kit(&sem, &mut theme);
        let want = if input.mode == Mode::Dark {
            sem.role.ground
        } else {
            sem.role.surface
        };
        assert_eq!(theme.colors.warning_foreground, want, "{}", input.name());
        assert_eq!(theme.colors.success_foreground, want, "{}", input.name());
    }
    let _ = cx;
}

/// `assets/fonts/SOURCES`: what `native/scripts/gen-fonts.sh` cut the bundled fonts from.
const FONT_SOURCES: &str = include_str!("../../assets/fonts/SOURCES");

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn the_bundled_fonts_are_cut_from_the_current_design_fonts() {
    // The desktop fonts are static cuts of design/fonts (shared with Android). When those files
    // change, this fails until `native/scripts/gen-fonts.sh` cuts the desktop fonts again.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut inputs = 0;
    let mut outputs = Vec::new();
    for line in FONT_SOURCES.lines().filter(|line| !line.starts_with('#')) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["input", sum, path] => {
                let bytes = std::fs::read(root.join(path))
                    .unwrap_or_else(|error| panic!("reading {path}: {error}"));
                assert_eq!(
                    sha256_hex(&bytes),
                    *sum,
                    "{path} changed since the desktop fonts were cut: run native/scripts/gen-fonts.sh"
                );
                inputs += 1;
            }
            ["output", sum, name, ..] => outputs.push((*sum, *name)),
            _ => panic!("assets/fonts/SOURCES: unexpected line {line:?}"),
        }
    }
    assert_eq!(inputs, 3, "SOURCES lists every design/fonts file");
    // Every font the app registers is one of the cuts, unedited, and every cut is registered.
    assert_eq!(outputs.len(), FONTS.len());
    for (index, bytes) in FONTS.iter().enumerate() {
        let sum = sha256_hex(bytes);
        assert!(
            outputs.iter().any(|(expected, _)| *expected == sum),
            "font {index} is not a file gen-fonts.sh cut (SOURCES has no SHA-256 {sum})"
        );
    }
}

#[test]
fn a_role_colour_follows_the_theme_it_is_drawn_on() {
    let dark = Sem::new(ThemeInput::default());
    let light = Sem::new(ThemeInput::new(
        DEFAULT_BASE,
        Mode::Light,
        Intensity::Minimal,
    ));
    let navy = dark.role_colour(Some("#000080"));
    assert!(navy.is_some());
    assert_ne!(navy, light.role_colour(Some("#000080")));
    assert_eq!(
        navy,
        dark.role_colour(Some("#000080")),
        "the cache follows the palette"
    );
    assert_eq!(dark.role_colour(Some("red")), None);
    assert_eq!(dark.role_colour(None), None);
}

#[test]
fn every_role_has_its_name() {
    // The roles story zips the two, so a short list would hide a role silently.
    let roles = Sem::default().roles.roles();
    assert_eq!(super::ROLE_NAMES.len(), roles.len());
    let reference = include_str!("../../../../../design/gen/colour_ref.py");
    let list = reference
        .split_once("ROLES = ")
        .expect("colour_ref.py lists ROLES")
        .1;
    let list = list.split(']').next().expect("the list closes");
    let names: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
    assert_eq!(names, super::ROLE_NAMES);
}

#[test]
fn every_named_theme_round_trips_and_draws_its_table_row() {
    for theme in &semaphore_design::THEMES {
        let input = ThemeInput::named(theme);
        assert_eq!(input.name(), format!("theme:{}", theme.id));
        assert_eq!(ThemeInput::parse(&input.name()), Some(input));
        let sem = Sem::new(input);
        assert_eq!(sem.roles, theme.palette, "{}", theme.id);
        assert_eq!(sem.is_dark, theme.mode == Mode::Dark, "{}", theme.id);
    }
    assert_eq!(ThemeInput::parse("theme:from-the-future"), None);
    assert_eq!(ThemeInput::parse("theme:"), None);
}

#[test]
fn custom_names_round_trip_in_every_mode_shade_and_tint() {
    use semaphore_design::Shade;
    let colors = [0x000000ff, 0xffffffff, 0x8e75ffff, 0x0d9488ff];
    for mode in Mode::ALL {
        for shade in Shade::ALL {
            for tint in [100, 250, 260, 600] {
                for base in colors {
                    for accent in colors {
                        let input =
                            ThemeInput::custom(Token(base), Token(accent), mode, tint, shade);
                        assert_eq!(ThemeInput::parse(&input.name()), Some(input), "{input:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn bad_named_and_custom_forms_are_refused() {
    for name in [
        "custom:",
        "custom:dark-000000-ffffff-250",
        "custom:dim-000000-ffffff-250-rich",
        "custom:dark-000000-FFFFFF-250-rich",
        "custom:dark-000000-ffffff-99-rich",
        "custom:dark-000000-ffffff-601-rich",
        "custom:dark-000000-ffffff-250-velvet",
        "custom:dark-00000-ffffff-250-rich",
    ] {
        assert_eq!(ThemeInput::parse(name), None, "{name}");
    }
}

#[test]
fn a_frame_color_is_mixed_between_its_ends() {
    let theme = semaphore_design::THEMES
        .iter()
        .find(|theme| theme.id == "northern-lights")
        .expect("a named theme");
    let sem = Sem::new(ThemeInput::named(theme));
    assert_ne!(sem.role.frame, sem.role.frame_end);
    assert_eq!(sem.frame_at(0.), sem.role.frame);
    assert_eq!(sem.frame_at(1.), sem.role.frame_end);
    assert_eq!(sem.frame_at(2.), sem.role.frame_end);
    assert_ne!(sem.frame_at(0.5), sem.role.frame);
}

#[gpui_kit::test]
fn the_other_modes_theme_is_the_pick_for_the_one_applied(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let dark = ThemeInput::named(
            semaphore_design::THEMES
                .iter()
                .find(|theme| theme.id == "midnight")
                .expect("a named theme"),
        );
        let light = ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Vibrant);
        super::apply(dark, cx);
        cx.set_global(super::PickedThemes { dark, light });
        assert_eq!(super::input_for(Mode::Light, cx), light);
        assert_eq!(super::input_for(Mode::Dark, cx), dark);
        // Picks that don't belong to what is shown (a story, the signed-out screens) are left.
        let shown = ThemeInput::new(DEFAULT_BASE, Mode::Dark, Intensity::Minimal);
        super::apply(shown, cx);
        assert_eq!(
            super::input_for(Mode::Light, cx),
            ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal)
        );
    });
}

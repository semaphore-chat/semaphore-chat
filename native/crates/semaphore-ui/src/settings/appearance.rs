//! The appearance tab: a mode (light, dark or the system's), a base colour the theme is derived
//! from, an intensity, and a live preview. Laid out as the web's appearance card
//! (`pages/SettingsPage.tsx`) until the settings screens are converted (epic #848, B16); the colour
//! row is the base colour's, as the design system has it. Core shows a pick at once, so each one
//! goes out as it's made. Under them, whatever the account's settings are doing, this device's zoom.

use super::shell::{caption, section, segmented, tab_page};
use super::{AppearanceEvent, AppearanceSettings};
use crate::kit::{
    Alert, Button, ButtonVariant, ColourField, ColourFieldEvent, ColourSwatch, Orientation,
    RadioGroup, RadioOption, SelectField, Severity, Skeleton, ThemeGrid, ThemeTile, Variant,
    spacing, text,
};
use crate::panel::common::{design_icon, error_block};
use crate::theme::{PickedThemes, Sem, SemTheme, ThemeInput, system_mode};
use crate::zoom::ZOOM_STEPS;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, CustomLook, CustomPick, DEFAULT_BASE, LoadState, Rgb,
    ThemeIntensity, ThemeLook, ThemeMode, ThemePick, ThemeStrength, themes,
};
use semaphore_design::lounge::{RADIUS_FULL, RADIUS_MD, RADIUS_SM};
use semaphore_design::{Intensity, LoungeIcon, Mode, Rgba, Shade};
use std::cell::Cell;

/// The base colours offered: the design default, then the old accents' primaries, so a colour
/// picked on an older client shows as picked here.
pub fn base_presets() -> Vec<(Rgb, &'static str)> {
    let mut presets = vec![(DEFAULT_BASE, "Lounge Violet")];
    presets.extend(
        AccentColor::ALL
            .into_iter()
            .map(|accent| (accent.primary(), accent_name(accent))),
    );
    presets
}

/// The three modes the tab offers: `matchSystem` is the third.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeChoice {
    Light,
    Dark,
    System,
}

fn token(Rgb { r, g, b }: Rgb) -> Rgba {
    Rgba(u32::from_be_bytes([r, g, b, 0xff]))
}

fn core_mode(mode: Mode) -> ThemeMode {
    match mode {
        Mode::Dark => ThemeMode::Dark,
        Mode::Light => ThemeMode::Light,
    }
}

fn plain(base: Rgb, mode: ThemeMode, intensity: ThemeIntensity) -> ThemeInput {
    let intensity = match intensity {
        ThemeIntensity::Minimal => Intensity::Minimal,
        ThemeIntensity::Balanced => Intensity::Balanced,
        ThemeIntensity::Vibrant => Intensity::Vibrant,
    };
    ThemeInput::new(token(base), themes::design_mode(mode), intensity)
}

fn custom(look: &CustomLook, mode: ThemeMode) -> ThemeInput {
    ThemeInput::custom(
        token(look.base),
        token(look.accent),
        themes::design_mode(mode),
        look.tint_hundredths,
        Shade::from_name(&look.shade),
    )
}

/// What `mode` is drawn in.
pub fn input_of(appearance: &Appearance, mode: ThemeMode) -> ThemeInput {
    match appearance.look(mode) {
        ThemeLook::Theme { id } => themes::named_theme(&id, mode).map_or_else(
            || plain(appearance.base, mode, appearance.intensity),
            ThemeInput::named,
        ),
        ThemeLook::Custom { look } => custom(&look, mode),
        ThemeLook::Color { base, intensity } => plain(base, mode, intensity),
    }
}

/// The theme the appearance settings stand for, with `system` the operating system's mode (used
/// when `matchSystem` is on).
pub fn theme_input(appearance: &Appearance, system: Mode) -> ThemeInput {
    input_of(appearance, appearance.shown_mode(core_mode(system)))
}

/// Each mode's theme, for what is shown in both.
pub fn picked_themes(appearance: &Appearance) -> PickedThemes {
    PickedThemes {
        dark: input_of(appearance, ThemeMode::Dark),
        light: input_of(appearance, ThemeMode::Light),
    }
}

/// The custom color fields of one mode.
pub(super) struct CustomFields {
    mode: ThemeMode,
    background: Entity<ColourField>,
    accent: Entity<ColourField>,
    pub(super) shade: Entity<SelectState<Vec<SharedString>>>,
    /// The row of the stored shade last given to `shade`. Its index is also the open list's
    /// cursor, so it's set only when the stored shade changes.
    shade_row: Cell<Option<usize>>,
}

impl CustomFields {
    pub(super) fn new(
        mode: ThemeMode,
        window: &mut Window,
        cx: &mut Context<AppearanceSettings>,
    ) -> (Self, [Subscription; 3]) {
        let prefix = match mode {
            ThemeMode::Dark => "appearance-dark",
            ThemeMode::Light => "appearance-light",
        };
        // The web's `ACCENT_SWATCHES`: the named accents.
        let swatches = || {
            AccentColor::ALL
                .into_iter()
                .map(|accent| ColourSwatch {
                    value: accent.primary().to_hex().into(),
                    label: capitalized(accent.name()).into(),
                })
                .collect::<Vec<_>>()
        };
        let mut field = |part: &str, label: &'static str| {
            let entity = cx.new(|cx| {
                let field =
                    ColourField::new(format!("{prefix}-{part}"), label, swatches(), window, cx);
                if part == "accent" {
                    field.helper(themes::ANY_COLOR)
                } else {
                    field
                }
            });
            let background = part == "background";
            let subscription = cx.subscribe(&entity, move |this, _, event, cx| {
                let ColourFieldEvent::Changed(Some(hex)) = event else {
                    return;
                };
                let (Some(colour), Some(mut look)) =
                    (Rgb::parse(hex), this.view.appearance.editable_look(mode))
                else {
                    return;
                };
                if background {
                    look.base = colour;
                } else {
                    look.accent = colour;
                }
                this.update(custom_patch(mode, CustomPick::Look { look }), cx);
            });
            (entity, subscription)
        };
        let (background, one) = field("background", themes::BACKGROUND);
        let (accent, two) = field("accent", themes::ACCENT);
        let shades = themes::shades(mode);
        let shade = crate::kit::select_state(
            shades
                .iter()
                .map(|shade| themes::shade_label(shade).into())
                .collect(),
            None,
            window,
            cx,
        );
        let three = cx.subscribe(
            &shade,
            move |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                let chosen = shades
                    .iter()
                    .find(|shade| themes::shade_label(shade) == label.as_ref());
                let (Some(chosen), Some(mut look)) =
                    (chosen, this.view.appearance.editable_look(mode))
                else {
                    return;
                };
                look.shade = (*chosen).to_owned();
                this.update(custom_patch(mode, CustomPick::Look { look }), cx);
            },
        );
        (
            Self {
                mode,
                background,
                accent,
                shade,
                shade_row: Cell::new(None),
            },
            [one, two, three],
        )
    }
}

fn capitalized(name: &str) -> String {
    themes::shade_label(name)
}

fn custom_patch(mode: ThemeMode, pick: CustomPick) -> AppearancePatch {
    match mode {
        ThemeMode::Dark => AppearancePatch {
            custom_dark: Some(pick),
            ..AppearancePatch::default()
        },
        ThemeMode::Light => AppearancePatch {
            custom_light: Some(pick),
            ..AppearancePatch::default()
        },
    }
}

/// A tile picked in `mode`'s grid. With the system's mode not followed, it also switches to the
/// tile's mode.
fn theme_patch(appearance: &Appearance, mode: ThemeMode, pick: ThemePick) -> AppearancePatch {
    let mut patch = AppearancePatch {
        mode: (!appearance.match_system).then_some(mode),
        ..AppearancePatch::default()
    };
    match mode {
        ThemeMode::Dark => patch.dark_theme = Some(pick),
        ThemeMode::Light => patch.light_theme = Some(pick),
    }
    patch
}

/// `mode`'s tiles: Custom first, then the named themes. With the place of the chosen one.
pub(super) fn tiles(appearance: &Appearance, mode: ThemeMode) -> (Vec<ThemeTile>, Option<usize>) {
    let own = appearance
        .themes
        .as_ref()
        .and_then(|own| own.custom(mode))
        .map(|look| custom(look, mode))
        .or_else(|| {
            let own = appearance.themes.as_ref()?;
            Some(plain(own.custom_base, mode, own.custom_intensity))
        })
        .unwrap_or_else(|| input_of(appearance, mode));
    let mut tiles = vec![ThemeTile {
        key: "custom".into(),
        name: themes::CUSTOM.into(),
        description: themes::CUSTOM_LINE.into(),
        input: own,
    }];
    tiles.extend(themes::themes_of(mode).map(|theme| {
        let description = if theme.high_contrast {
            format!("{} {}.", theme.line, themes::HIGH_CONTRAST)
        } else {
            theme.line.to_owned()
        };
        ThemeTile {
            key: theme.id.into(),
            name: theme.name.into(),
            description: description.into(),
            input: ThemeInput::named(theme),
        }
    }));
    let pick = appearance.themes.as_ref().and_then(|own| own.pick(mode));
    let selected = match pick {
        None => Some(0),
        Some(id) => tiles
            .iter()
            .skip(1)
            .position(|t| t.key == id)
            .map(|i| i + 1),
    };
    (tiles, selected)
}

/// `accentColors[].name` in `theme/constants.ts`.
pub fn accent_name(accent: AccentColor) -> &'static str {
    match accent {
        AccentColor::Teal => "Ocean Teal",
        AccentColor::Blue => "Sky Blue",
        AccentColor::Indigo => "Deep Indigo",
        AccentColor::Purple => "Soft Purple",
        AccentColor::Rose => "Rose Pink",
        AccentColor::Red => "Crimson Red",
        AccentColor::Orange => "Coral Orange",
        AccentColor::Amber => "Golden Amber",
        AccentColor::Lime => "Lime Green",
        AccentColor::Emerald => "Emerald Green",
        AccentColor::Cyan => "Electric Cyan",
        AccentColor::Slate => "Slate Gray",
    }
}

fn intensity_hint(intensity: ThemeIntensity) -> &'static str {
    match intensity {
        ThemeIntensity::Minimal => "Neutral backgrounds, with your color on accents",
        ThemeIntensity::Balanced => "A tint of your color in the backgrounds",
        ThemeIntensity::Vibrant => "Backgrounds full of your color",
    }
}

/// "150%".
pub(super) fn zoom_label(percent: u16) -> SharedString {
    format!("{percent}%").into()
}

/// The select's row for `percent`.
pub(super) fn zoom_row(percent: u16) -> Option<usize> {
    ZOOM_STEPS.iter().position(|step| *step == percent)
}

impl AppearanceSettings {
    pub(super) fn on_zoom(
        &mut self,
        _: &Entity<SelectState<Vec<SharedString>>>,
        event: &SelectEvent<Vec<SharedString>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        if let Some(percent) = ZOOM_STEPS
            .into_iter()
            .find(|step| zoom_label(*step) == *label)
        {
            cx.emit(AppearanceEvent::SetZoom(percent));
        }
    }

    fn zoom_section(&self, cx: &mut Context<Self>) -> Div {
        section("Zoom", cx)
            .child(SelectField::new("appearance-zoom", &self.zoom, "Zoom").label_hidden())
            .child(caption(
                "Makes everything in the app bigger or smaller, on this device. Ctrl + and Ctrl - \
                 do the same; Ctrl 0 goes back to 100%.",
                cx,
            ))
    }

    fn update(&mut self, patch: AppearancePatch, cx: &mut Context<Self>) {
        cx.emit(AppearanceEvent::Update(patch));
    }
}

impl Render for AppearanceSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.grid_top.is_none() && self.view.state == LoadState::Ready {
            let system = core_mode(system_mode(cx));
            self.grid_top = Some(self.view.appearance.shown_mode(system));
        }
        let failed = self.view.save_failed.then(|| {
            let view = cx.weak_entity();
            Alert::new(
                "appearance-save-failed",
                Severity::Danger,
                themes::SAVE_FAILED,
            )
            .action("Try again", move |_, cx| {
                view.update(cx, |_, cx| cx.emit(AppearanceEvent::RetrySave))
                    .ok();
            })
        });
        let body: AnyElement = match &self.view.state {
            LoadState::Loading => div()
                .id("appearance-loading")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label("Loading appearance settings")
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .children((0..4usize).map(|index| {
                    Skeleton::block(("appearance-skeleton", index), relative(1.), 48.)
                }))
                .into_any_element(),
            LoadState::Failed { .. } => error_block(
                "appearance-retry",
                themes::LOAD_FAILED,
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| cx.emit(AppearanceEvent::Retry)),
                cx,
            ),
            LoadState::Ready => self.form(window, cx).into_any_element(),
        };
        tab_page(
            "appearance-settings",
            "Appearance",
            Some(
                if self.view.appearance.themes.is_some() {
                    themes::DESCRIPTION
                } else {
                    "Pick a color and the app works out the rest. Changes apply as you go."
                }
                .into(),
            ),
            Vec::new(),
            div()
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .children(failed)
                .child(body)
                .child(self.zoom_section(cx)),
            cx,
        )
    }
}

impl AppearanceSettings {
    fn form(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let appearance = self.view.appearance.clone();
        let system = system_mode(cx);
        let view = cx.weak_entity();
        let send = move |patch: AppearancePatch, cx: &mut App| {
            view.update(cx, |this, cx| this.update(patch, cx)).ok();
        };

        let chosen_mode = if appearance.match_system {
            ModeChoice::System
        } else if appearance.mode == ThemeMode::Dark {
            ModeChoice::Dark
        } else {
            ModeChoice::Light
        };
        let mode_send = send.clone();
        let order = cx.weak_entity();
        let modes: &[(ModeChoice, &'static str)] = &[
            (ModeChoice::Light, "Light"),
            (ModeChoice::Dark, "Dark"),
            (ModeChoice::System, "Match system"),
        ];
        let mode = section("Mode", cx).child(segmented(
            "appearance-mode",
            modes,
            chosen_mode,
            move |choice, _, cx| {
                // Light or Dark puts that grid on top; following the system, its mode does.
                order
                    .update(cx, |this, _| {
                        this.grid_top = match choice {
                            ModeChoice::Light => Some(ThemeMode::Light),
                            ModeChoice::Dark => Some(ThemeMode::Dark),
                            ModeChoice::System => None,
                        }
                    })
                    .ok();
                let patch = match choice {
                    ModeChoice::System => AppearancePatch {
                        match_system: Some(true),
                        ..AppearancePatch::default()
                    },
                    ModeChoice::Dark | ModeChoice::Light => AppearancePatch {
                        mode: Some(if choice == ModeChoice::Dark {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        }),
                        match_system: Some(false),
                        ..AppearancePatch::default()
                    },
                };
                mode_send(patch, cx);
            },
        ));

        if appearance.themes.is_some() {
            let shown = appearance.shown_mode(core_mode(system));
            let top = if appearance.match_system {
                shown
            } else {
                self.grid_top.unwrap_or(shown)
            };
            let other = match top {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            return div()
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .child(mode)
                .child(self.theme_section(top, window, cx))
                .child(self.theme_section(other, window, cx));
        }

        let effective = theme_input(&appearance, system);
        let ring = sem.role.text;
        let swatches = base_presets().into_iter().map(|(base, name)| {
            let send = send.clone();
            // The accent the base gives in the current mode and intensity: what the user gets.
            let tile = Sem::new(theme_input(
                &Appearance {
                    base,
                    ..appearance.clone()
                },
                system,
            ));
            let selected = appearance.base == base;
            base::Button::new(SharedString::from(format!(
                "appearance-base-{}",
                &base.to_hex()[1..]
            )))
            .accessibility_label(name)
            .map(|swatch| crate::kit::with_tip(swatch, name))
            .selected(selected)
            .size(px(48.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_MD))
            .cursor_pointer()
            .bg(tile.role.accent)
            .border_3()
            .border_color(if selected { ring } else { transparent_black() })
            .when(selected, |swatch| {
                // A filled disc behind the stroked check, so the choice reads as solidly as the
                // old filled glyph did.
                swatch.child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_FULL))
                        .bg(tile.role.on_accent)
                        .child(design_icon(LoungeIcon::Check, 18., tile.role.accent)),
                )
            })
            .on_click(move |_, _, cx| {
                send(
                    AppearancePatch {
                        base: Some(base),
                        ..AppearancePatch::default()
                    },
                    cx,
                )
            })
        });
        let chosen_name = base_presets()
            .into_iter()
            .find(|(base, _)| *base == appearance.base)
            .map(|(_, name)| format!("{name} ({})", appearance.base.to_hex()))
            .unwrap_or_else(|| appearance.base.to_hex());
        let colour = section("Color", cx)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(spacing(1.5))
                    .children(swatches),
            )
            .child(caption(chosen_name, cx));

        let intensity_send = send.clone();
        let intensity = section("Intensity", cx)
            .child(segmented(
                "appearance-intensity",
                &[
                    (ThemeIntensity::Minimal, "Minimal"),
                    (ThemeIntensity::Balanced, "Balanced"),
                    (ThemeIntensity::Vibrant, "Vibrant"),
                ],
                appearance.intensity,
                move |intensity, _, cx| {
                    intensity_send(
                        AppearancePatch {
                            intensity: Some(intensity),
                            ..AppearancePatch::default()
                        },
                        cx,
                    )
                },
            ))
            .child(caption(intensity_hint(appearance.intensity), cx));
        div()
            .flex()
            .flex_col()
            .gap(spacing(3.))
            .child(mode)
            .child(colour)
            .child(intensity)
            .child(section("Preview", cx).child(preview(effective)))
    }
}

impl AppearanceSettings {
    /// One mode's grid, and under it what goes with the choice: the custom controls, or "Start
    /// from this theme".
    fn theme_section(&self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let appearance = &self.view.appearance;
        let (name, id, used) = match mode {
            ThemeMode::Dark => (
                themes::DARK_THEMES,
                "appearance-dark-themes",
                themes::USED_WHEN_DARK,
            ),
            ThemeMode::Light => (
                themes::LIGHT_THEMES,
                "appearance-light-themes",
                themes::USED_WHEN_LIGHT,
            ),
        };
        // Without "Match system" only the mode in use shows a pick: a tile in the other grid
        // picks it and switches the mode.
        let active = appearance.match_system || appearance.mode == mode;
        let (tiles, selected) = tiles(appearance, mode);
        let selected = selected.filter(|_| active);
        let keys: Vec<SharedString> = tiles.iter().map(|tile| tile.key.clone()).collect();
        let view = cx.weak_entity();
        let grid = ThemeGrid::new(id, name, tiles, selected, move |index, _, cx| {
            view.update(cx, |this, cx| {
                let pick = match index {
                    0 => ThemePick::Custom,
                    _ => ThemePick::Named {
                        id: keys[index].to_string(),
                    },
                };
                // The chosen tile again changes nothing.
                if selected != Some(index) {
                    this.update(theme_patch(&this.view.appearance, mode, pick), cx);
                }
            })
            .ok();
        });
        let theme = appearance
            .themes
            .as_ref()
            .and_then(|own| own.pick(mode))
            .filter(|_| active)
            .and_then(|id| themes::named_theme(id, mode));
        let start = theme.map(|theme| {
            let view = cx.weak_entity();
            let button = Button::new(
                SharedString::from(format!("{id}-start")),
                themes::START_FROM_THEME,
            )
            .on_click(move |_, _, cx| {
                let look = CustomLook::from_theme(theme);
                view.update(cx, |this, cx| {
                    this.update(custom_patch(mode, CustomPick::Look { look }), cx)
                })
                .ok();
            });
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(spacing(0.5))
                .child(button)
                .children(themes::copy_note(theme).map(|note| caption(note, cx)))
        });
        let controls = appearance
            .themes
            .as_ref()
            .filter(|own| active && own.pick(mode).is_none())
            .map(|_| self.custom_controls(mode, window, cx));
        section(name, cx)
            .when(appearance.match_system, |section| {
                section.child(caption(used, cx))
            })
            .child(grid)
            .children(start)
            .children(controls)
    }

    fn custom_controls(&self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let appearance = &self.view.appearance;
        let (Some(look), Some(own)) = (appearance.editable_look(mode), &appearance.themes) else {
            return div();
        };
        let stored = own.custom(mode).is_some();
        let fields = &self.custom[usize::from(mode == ThemeMode::Light)];
        debug_assert_eq!(fields.mode, mode);
        for (field, colour) in [
            (&fields.background, look.base),
            (&fields.accent, look.accent),
        ] {
            field.update(cx, |field, cx| {
                field.set_value(Some(&colour.to_hex()), window, cx)
            });
        }
        let prefix = match mode {
            ThemeMode::Dark => "appearance-dark",
            ThemeMode::Light => "appearance-light",
        };
        let strength = {
            let view = cx.weak_entity();
            let current = look.clone();
            RadioGroup::new(
                SharedString::from(format!("{prefix}-strength")),
                themes::STRENGTH,
                ThemeStrength::ALL
                    .into_iter()
                    .map(|strength| RadioOption::new(strength.name()))
                    .collect(),
                ThemeStrength::of(look.tint_hundredths)
                    .and_then(|chosen| ThemeStrength::ALL.iter().position(|s| *s == chosen)),
            )
            .orientation(Orientation::Horizontal)
            .on_change(move |index, _, cx| {
                let mut look = current.clone();
                look.tint_hundredths = ThemeStrength::ALL[index].tint_hundredths();
                view.update(cx, |this, cx| {
                    this.update(custom_patch(mode, CustomPick::Look { look }), cx)
                })
                .ok();
            })
        };
        let row = themes::shades(mode)
            .iter()
            .position(|shade| *shade == look.shade);
        if fields.shade_row.replace(row) != row {
            fields.shade.update(cx, |select, cx| {
                select.set_selected_index(row.map(|row| IndexPath::default().row(row)), window, cx)
            });
        }
        let shade = SelectField::new(
            SharedString::from(format!("{prefix}-shade")),
            &fields.shade,
            themes::SHADE,
        );
        let reset = stored.then(|| {
            let view = cx.weak_entity();
            div().flex().child(
                Button::new(SharedString::from(format!("{prefix}-reset")), themes::RESET)
                    .variant(ButtonVariant::Ghost)
                    .on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| {
                            this.update(custom_patch(mode, CustomPick::Reset), cx)
                        })
                        .ok();
                    }),
            )
        });
        let note = appearance.stored_accent_note(mode);
        div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .min_w_0()
            .child(fields.background.clone())
            .child(fields.accent.clone())
            .children(note.map(|note| {
                div()
                    .id(SharedString::from(format!("{prefix}-note")))
                    .test_support()
                    .role(Role::Status)
                    .aria_label(note)
                    .child(caption(note, cx))
            }))
            .child(strength)
            .child(shade)
            .child(preview(input_of(appearance, mode)))
            .children(reset)
    }
}

fn preview(input: ThemeInput) -> AnyElement {
    let tile = Sem::new(input);
    let line = |width: f32, color: Hsla| {
        div()
            .h(px(8.))
            .w(relative(width))
            .rounded(px(RADIUS_SM))
            .bg(color)
    };
    let message = |name: &'static str, width: f32| {
        div()
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .size(px(28.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(tile.role.accent),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(text(Variant::Caption, name).text_color(tile.role.text))
                    .child(line(width, tile.role.text_secondary.opacity(0.5))),
            )
    };
    div()
        .id("appearance-preview")
        .test_support()
        .role(Role::Image)
        .aria_label("Preview of the chosen theme")
        .w_full()
        .max_w(px(520.))
        .h(px(200.))
        .flex()
        .flex_col()
        .rounded(px(RADIUS_MD))
        .overflow_hidden()
        .border_1()
        .border_color(tile.role.hairline)
        .bg(tile.role.ground)
        .child(
            div()
                .h(px(32.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(12.))
                .bg(tile.role.surface)
                .text_color(tile.role.text)
                .child(text(Variant::Body2, "# general").font_weight(FontWeight(500.))),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    div()
                        .w(px(96.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(10.))
                        .bg(tile.role.surface)
                        .child(line(0.8, tile.role.text_secondary.opacity(0.6)))
                        .child(
                            div().h(px(18.)).rounded(px(RADIUS_SM)).bg(tile
                                .role
                                .accent
                                .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL)),
                        )
                        .child(line(0.6, tile.role.text_secondary.opacity(0.6)))
                        .child(line(0.7, tile.role.text_secondary.opacity(0.6))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(12.))
                        .bg(tile.role.surface)
                        .child(message("Ava", 0.7))
                        .child(message("Ben", 0.5))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .items_center()
                                .child(
                                    div()
                                        .h(px(24.))
                                        .px(px(10.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(RADIUS_SM))
                                        .bg(tile.role.accent)
                                        .text_color(tile.role.on_accent)
                                        .child(text(Variant::Caption, "Button")),
                                )
                                .child(
                                    div()
                                        .h(px(20.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(RADIUS_FULL))
                                        .bg(tile.role.fill)
                                        .text_color(tile.role.text)
                                        .child(text(Variant::Caption, "Chip")),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

//! The appearance tab: a mode (light, dark or the system's), a base colour the theme is derived
//! from, an intensity, and a live preview. Laid out as the web's appearance card
//! (`pages/SettingsPage.tsx`) until the settings screens are converted (epic #848, B16); the colour
//! row is the base colour's, as the design system has it. Core shows a pick at once, so each one
//! goes out as it's made. Under them, whatever the account's settings are doing, this device's zoom.

use super::shell::{caption, section, segmented, tab_page};
use super::{AppearanceEvent, AppearanceSettings};
use crate::kit::{SelectField, Skeleton, Variant, spacing, text};
use crate::panel::common::{design_icon, error_block};
use crate::theme::{Sem, SemTheme, ThemeInput, system_mode};
use crate::zoom::ZOOM_STEPS;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, DEFAULT_BASE, LoadState, Rgb, ThemeIntensity,
    ThemeMode,
};
use semaphore_design::lounge::{RADIUS_FULL, RADIUS_MD, RADIUS_SM};
use semaphore_design::{Intensity, LoungeIcon, Mode, Rgba};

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

/// The colours offered for `appearance`'s server: every preset, or, on a server without the base
/// colour (below v0.11.0), the accents' primaries only, as that server keeps only a named accent.
pub fn presets_for(appearance: Appearance) -> Vec<(Rgb, &'static str)> {
    let mut presets = base_presets();
    if !appearance.base_colour_settings {
        presets.retain(|(base, _)| AccentColor::ALL.iter().any(|a| a.primary() == *base));
    }
    presets
}

/// The three modes the tab offers: `matchSystem` is the third.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeChoice {
    Light,
    Dark,
    System,
}

/// The theme the appearance settings stand for, with `system` the operating system's mode (used
/// when `matchSystem` is on).
pub fn theme_input(appearance: Appearance, system: Mode) -> ThemeInput {
    let mode = if appearance.match_system {
        system
    } else {
        match appearance.mode {
            ThemeMode::Dark => Mode::Dark,
            ThemeMode::Light => Mode::Light,
        }
    };
    let intensity = match appearance.intensity {
        ThemeIntensity::Minimal => Intensity::Minimal,
        ThemeIntensity::Balanced => Intensity::Balanced,
        ThemeIntensity::Vibrant => Intensity::Vibrant,
    };
    let Rgb { r, g, b } = appearance.base;
    let base = Rgba(u32::from(r) << 24 | u32::from(g) << 16 | u32::from(b) << 8 | 0xff);
    ThemeInput::new(base, mode, intensity)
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
        ThemeIntensity::Minimal => "Neutral backgrounds, with your colour on accents",
        ThemeIntensity::Balanced => "A tint of your colour in the backgrounds",
        ThemeIntensity::Vibrant => "Backgrounds full of your colour",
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                "Couldn't load your appearance settings",
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| cx.emit(AppearanceEvent::Retry)),
                cx,
            ),
            LoadState::Ready => self.form(cx).into_any_element(),
        };
        tab_page(
            "appearance-settings",
            "Appearance",
            Some("Pick a colour and the app works out the rest. Changes apply as you go.".into()),
            Vec::new(),
            div()
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .child(body)
                .child(self.zoom_section(cx)),
            cx,
        )
    }
}

impl AppearanceSettings {
    fn form(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let appearance = self.view.appearance;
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
        // "Match system" only where the server stores it (v0.11.0 on).
        let modes: &[(ModeChoice, &'static str)] = if appearance.base_colour_settings {
            &[
                (ModeChoice::Light, "Light"),
                (ModeChoice::Dark, "Dark"),
                (ModeChoice::System, "Match system"),
            ]
        } else {
            &[(ModeChoice::Light, "Light"), (ModeChoice::Dark, "Dark")]
        };
        let mode = section("Mode", cx).child(segmented(
            "appearance-mode",
            modes,
            chosen_mode,
            move |choice, _, cx| {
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

        let effective = theme_input(appearance, system);
        let ring = sem.role.text;
        let swatches = presets_for(appearance).into_iter().map(|(base, name)| {
            let send = send.clone();
            // The accent the base gives in the current mode and intensity: what the user gets.
            let tile = Sem::new(theme_input(Appearance { base, ..appearance }, system));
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
        let colour = section("Colour", cx)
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

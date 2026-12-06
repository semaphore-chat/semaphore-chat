//! The connection's bars, in both call bars (the lounge call bar and the call view's bar), always
//! on screen. Hovering or focusing them shows the numbers: how the connection is, in words and its
//! colour, then round trip, packet loss, jitter and, while video goes out, what is sent.
//!
//! - The bars and their colour are the engine's quality (LiveKit's), as on a tile: green good,
//!   amber poor with one bar, red bad with one bar, nothing lit while unknown.
//! - The panel is information only: it takes no focus and has nothing to press. Escape hides it
//!   while the bars keep focus; a press on the bars pins it for touch screens, which never hover.

use super::model::QualityLevel;
use crate::kit::{PopoverPadding, PopoverPanel, focus_handle, outer_focus_ring, shows_focus};
use crate::theme::{Sem, SemTheme};
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{MediaDiagnostics, SendingVideo};
use semaphore_design::lounge::{self as t, RADIUS_SM, SPACE_2XS, SPACE_MD, SPACE_XS};

/// The engine's numbers, as the bars' panel shows them. Whole numbers so the stage's model stays
/// `Eq`: loss in tenths of a percent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallStats {
    pub rtt_ms: Option<u32>,
    pub loss_tenths: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub sending: Option<SendingVideo>,
}

impl CallStats {
    pub fn from_media(media: &MediaDiagnostics) -> Self {
        Self {
            rtt_ms: media.rtt_ms,
            loss_tenths: media
                .packet_loss_pct
                .filter(|pct| pct.is_finite())
                .map(|pct| (pct.clamp(0.0, 100.0) * 10.0).round() as u32),
            jitter_ms: media.jitter_ms,
            sending: media.sending,
        }
    }
}

/// How the connection reads, in words: the panel's title.
pub fn quality_title(quality: QualityLevel) -> &'static str {
    match quality {
        QualityLevel::Excellent | QualityLevel::Good => "Good connection",
        QualityLevel::Poor => "Poor connection",
        QualityLevel::Lost => "Bad connection",
        QualityLevel::Unknown => "Checking connection",
    }
}

/// The colour of the bars and the title.
pub fn quality_color(quality: QualityLevel, sem: &Sem) -> Hsla {
    match quality {
        QualityLevel::Excellent | QualityLevel::Good => sem.role.positive,
        QualityLevel::Poor => sem.role.warning,
        QualityLevel::Lost => sem.role.danger,
        QualityLevel::Unknown => sem.role.text_dim,
    }
}

/// The panel's rows, label and value. A number not measured yet is a dash; Sending is left out
/// while no video goes out.
pub fn stat_rows(stats: Option<&CallStats>) -> Vec<(&'static str, String)> {
    let dash = || "\u{2014}".to_owned();
    let stats = stats.copied().unwrap_or_default();
    let mut rows = vec![
        (
            "Round trip",
            stats.rtt_ms.map_or_else(dash, |ms| format!("{ms} ms")),
        ),
        (
            "Packet loss",
            stats
                .loss_tenths
                .map_or_else(dash, |tenths| format!("{}.{}%", tenths / 10, tenths % 10)),
        ),
        (
            "Jitter",
            stats.jitter_ms.map_or_else(dash, |ms| format!("{ms} ms")),
        ),
    ];
    if let Some(video) = stats.sending {
        rows.push(("Sending", sending_label(video)));
    }
    rows
}

/// "1080p · 30 fps".
pub fn sending_label(video: SendingVideo) -> String {
    format!("{}p \u{b7} {} fps", video.height, video.fps)
}

/// The bars' accessible name: the title, and the round trip once measured.
pub fn connection_label(quality: QualityLevel, stats: Option<&CallStats>) -> String {
    let title = quality_title(quality);
    match stats.and_then(|stats| stats.rtt_ms) {
        Some(ms) => format!("{title}, {ms} ms round trip"),
        None => title.to_owned(),
    }
}

/// The three bars, `quality.bars()` of them lit.
pub fn quality_bars(quality: QualityLevel, sem: &Sem) -> Div {
    let lit = quality_color(quality, sem);
    div()
        .flex()
        .items_end()
        .gap(px(2.))
        .h(px(14.))
        .children([6., 10., 14.].iter().enumerate().map(|(index, height)| {
            div()
                .w(px(4.))
                .h(px(*height))
                .rounded(px(1.))
                .bg(if index < quality.bars() {
                    lit
                } else {
                    sem.role.hairline
                })
        }))
}

/// The panel itself, for the bars and for a story.
pub fn connection_panel(
    quality: QualityLevel,
    stats: Option<&CallStats>,
    sem: &Sem,
) -> impl IntoElement + use<> {
    let rows = stat_rows(stats);
    PopoverPanel::new("Connection")
        .padding(PopoverPadding::Md)
        .child(
            div()
                .id("connection-panel")
                .test_support()
                .flex()
                .flex_col()
                .gap(px(SPACE_XS))
                .min_w(px(200.))
                .child(
                    div()
                        .id("connection-title")
                        .test_support()
                        .aria_label(quality_title(quality))
                        .flex()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .child(quality_bars(quality, sem))
                        .child(
                            crate::kit::type_text(t::TEXT_BODY_STRONG, quality_title(quality))
                                .text_color(quality_color(quality, sem)),
                        ),
                )
                .children(rows.into_iter().enumerate().map(|(index, (label, value))| {
                    div()
                        .id(("connection-row", index))
                        .test_support()
                        .aria_label(format!("{label}: {value}"))
                        .flex()
                        .justify_between()
                        .gap(px(SPACE_MD))
                        .child(
                            crate::kit::type_text(t::TEXT_META, label)
                                .text_color(sem.role.text_secondary),
                        )
                        .child(crate::kit::type_text(t::TEXT_META, value).text_color(sem.role.text))
                })),
        )
}

#[derive(Default)]
struct BarsState {
    hovered: bool,
    /// Pressed open (touch), until pressed again or Escape.
    pinned: bool,
    /// Escape hid it; showing again needs the pointer or focus to come back.
    dismissed: bool,
    /// Keyboard focus on the last frame: losing it ends a dismissal.
    was_focused: bool,
}

/// The bars, with their panel on hover, focus or a press. `id` must be unique in the window.
#[derive(IntoElement)]
pub struct ConnectionBars {
    id: ElementId,
    quality: QualityLevel,
    stats: Option<CallStats>,
    /// The panel shows without a pointer (a story).
    open: bool,
}

impl ConnectionBars {
    pub fn new(id: impl Into<ElementId>, quality: QualityLevel, stats: Option<CallStats>) -> Self {
        Self {
            id: id.into(),
            quality,
            stats,
            open: false,
        }
    }

    /// Shows the panel from the first frame, for review screenshots.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

impl RenderOnce for ConnectionBars {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let focus = focus_handle(&self.id, window, cx);
        let state = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "bars".into()),
            cx,
            |_, _| BarsState::default(),
        );
        // Keyboard focus only: a press focuses the bars too, and the pin decides that case.
        let focused = shows_focus(&focus, window);
        // Focus leaving ends an Escape's dismissal, so tabbing back shows the numbers again.
        let (hovered, pinned, dismissed) = state.update(cx, |state, _| {
            if state.was_focused && !focused {
                state.dismissed = false;
            }
            state.was_focused = focused;
            (state.hovered, state.pinned, state.dismissed)
        });
        let open = self.open || (!dismissed && (hovered || focused || pinned));
        let ring = focused;
        let label = connection_label(self.quality, self.stats.as_ref());

        let (hover, press, keys) = (state.clone(), state.clone(), state);
        let bars = base::Button::new(self.id.clone())
            .track_focus(&focus)
            .accessibility_label(label)
            .relative()
            .flex()
            .items_center()
            .px(px(SPACE_2XS))
            .py(px(SPACE_2XS))
            .rounded(px(RADIUS_SM))
            .cursor_pointer()
            .on_hover(move |hovered, _, cx| {
                hover.update(cx, |state, cx| {
                    if state.hovered != *hovered {
                        state.hovered = *hovered;
                        if !*hovered {
                            state.dismissed = false;
                        }
                        cx.notify();
                    }
                });
            })
            .on_click(move |_, _, cx| {
                press.update(cx, |state, cx| {
                    state.pinned = !state.pinned;
                    state.dismissed = false;
                    cx.notify();
                });
            })
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    keys.update(cx, |state, cx| {
                        if !state.dismissed {
                            state.dismissed = true;
                            state.pinned = false;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    });
                }
            })
            .when(ring, |bars| {
                bars.child(outer_focus_ring(&sem.roles, RADIUS_SM))
            })
            .child(quality_bars(self.quality, &sem));

        let panel = open.then(|| {
            deferred(
                anchored()
                    .anchor(Anchor::BottomRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(div().pb(px(SPACE_XS)).child(connection_panel(
                        self.quality,
                        self.stats.as_ref(),
                        &sem,
                    ))),
            )
            .with_priority(1)
        });
        div()
            .relative()
            .flex_shrink_0()
            .child(bars)
            .children(panel.map(|panel| {
                // Its bottom-right corner at the bars' top-right.
                div().absolute().top_0().right_0().child(panel)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn the_title_follows_the_quality() {
        assert_eq!(quality_title(QualityLevel::Excellent), "Good connection");
        assert_eq!(quality_title(QualityLevel::Good), "Good connection");
        assert_eq!(quality_title(QualityLevel::Poor), "Poor connection");
        assert_eq!(quality_title(QualityLevel::Lost), "Bad connection");
        assert_eq!(quality_title(QualityLevel::Unknown), "Checking connection");
    }

    #[test]
    fn rows_say_the_numbers_and_dash_the_unknown() {
        let stats = CallStats::from_media(&MediaDiagnostics {
            rtt_ms: Some(38),
            packet_loss_pct: Some(0.44),
            jitter_ms: Some(3),
            ..Default::default()
        });
        assert_eq!(
            stat_rows(Some(&stats)),
            vec![
                ("Round trip", "38 ms".to_owned()),
                ("Packet loss", "0.4%".to_owned()),
                ("Jitter", "3 ms".to_owned()),
            ]
        );
        let dash = "\u{2014}".to_owned();
        assert_eq!(
            stat_rows(None),
            vec![
                ("Round trip", dash.clone()),
                ("Packet loss", dash.clone()),
                ("Jitter", dash),
            ]
        );
    }

    #[test]
    fn sending_shows_only_while_video_goes_out() {
        let stats = CallStats {
            sending: Some(SendingVideo {
                width: 1920,
                height: 1080,
                fps: 30,
            }),
            ..Default::default()
        };
        let rows = stat_rows(Some(&stats));
        assert_eq!(
            rows.last(),
            Some(&("Sending", "1080p \u{b7} 30 fps".to_owned()))
        );
    }

    #[test]
    fn loss_is_clamped_and_nan_is_unknown() {
        let of = |pct: f32| {
            CallStats::from_media(&MediaDiagnostics {
                packet_loss_pct: Some(pct),
                ..Default::default()
            })
            .loss_tenths
        };
        assert_eq!(of(12.34), Some(123));
        assert_eq!(of(250.0), Some(1000));
        assert_eq!(of(f32::NAN), None);
    }

    #[test]
    fn the_label_has_the_round_trip_once_known() {
        let stats = CallStats {
            rtt_ms: Some(38),
            ..Default::default()
        };
        assert_eq!(
            connection_label(QualityLevel::Good, Some(&stats)),
            "Good connection, 38 ms round trip"
        );
        assert_eq!(
            connection_label(QualityLevel::Poor, None),
            "Poor connection"
        );
    }
}

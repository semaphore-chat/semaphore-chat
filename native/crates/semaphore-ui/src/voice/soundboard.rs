//! The soundboard: the web's `SoundboardButton.tsx`. A button on the call's bar (channel calls only)
//! opens a popover above it with the community's sounds; a press plays one to everyone in the call.
//!
//! The bar draws both from `VoiceStageModel::soundboard` and `soundboard_open`; the clicks go to
//! `VoiceController::{toggle_soundboard, play_sound, retry_soundboard}`.

use crate::kit::{Alert, Button, ButtonSize, Severity, Spinner, Surface, Variant, text};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LoadState, SoundboardBlocked, SoundboardSound, SoundboardView};
use std::rc::Rc;

pub const POPOVER_WIDTH: f32 = 320.;
const COLUMNS: usize = 3;
/// What a sound with no emoji shows, as on the web.
pub const DEFAULT_EMOJI: &str = "\u{1f50a}";

type Handler<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SoundboardActions {
    /// `Core::play_sound(sound_id)`.
    pub on_play: Handler<String>,
    /// Stop: `Core::stop_sound`.
    pub on_stop: Action,
    /// The list failed: `Core::retry_failed`.
    pub on_retry: Action,
    /// A press outside or Escape.
    pub on_close: Action,
    /// The "Entrance sound" button at the foot, whatever the board's state; none where the person
    /// has no entrance sound to pick (`Core::has_own_entrance`).
    pub on_entrance_sound: Option<Action>,
}

/// Why the board is off, as the web words it. `None` for no reason worth a line.
pub fn blocked_reason(blocked: SoundboardBlocked) -> &'static str {
    match blocked {
        SoundboardBlocked::NotInCall => "Join the call to play sounds.",
        SoundboardBlocked::Deafened => "Undeafen to play sounds.",
        SoundboardBlocked::ServerMuted => "A moderator muted you, so you can't play sounds.",
        SoundboardBlocked::CannotSpeak => "You can't speak here, so you can't play sounds.",
    }
}

fn sound_tile(
    sound: &SoundboardSound,
    playing: bool,
    disabled: bool,
    on_play: Handler<String>,
    cx: &App,
) -> impl IntoElement + use<> {
    let sem = cx.sem();
    let border = sem.role.hairline;
    let hover_border = sem.role.accent;
    let hover_bg = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    let id = sound.id.clone();
    let label = if playing {
        format!("{} (playing)", sound.name)
    } else {
        format!("Play {}", sound.name)
    };
    let label = if disabled {
        format!("{label}, unavailable")
    } else {
        label
    };
    let ring = sem.role.focus;
    div()
        .id(SharedString::from(format!("sound-{}", sound.id)))
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        // Enter and Space press a focused tile, as a click does.
        .tab_index(0)
        .focus_visible(move |style| style.border_2().border_color(ring))
        .min_w_0()
        .h(px(64.))
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(if playing { sem.role.accent } else { border })
        .when(playing, |tile| tile.bg(hover_bg))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .map(|tile| {
            if disabled {
                tile.opacity(semaphore_design::lounge::STATE_DISABLED)
            } else {
                tile.cursor_pointer()
                    .hover(move |style| style.border_color(hover_border).bg(hover_bg))
                    .on_click(move |_, window, cx| on_play(id.clone(), window, cx))
            }
        })
        .child(
            div()
                .h(px(30.))
                .text_size(px(24.))
                .line_height(px(30.))
                .child(
                    sound
                        .emoji
                        .clone()
                        .filter(|emoji| !emoji.is_empty())
                        .unwrap_or_else(|| DEFAULT_EMOJI.to_owned()),
                ),
        )
        .child(
            text(Variant::Caption, sound.name.clone())
                .w_full()
                .text_center()
                .text_color(sem.role.accent_text)
                .truncate(),
        )
}

/// The popover's panel. The bar anchors it above its button.
pub fn soundboard_popover(
    view: &SoundboardView,
    actions: SoundboardActions,
    cx: &App,
) -> impl IntoElement + use<> {
    let sem = cx.sem();
    let close = actions.on_close.clone();
    let body = match &view.state {
        LoadState::Loading => div()
            .flex()
            .justify_center()
            .py(px(16.))
            .child(Spinner::new("soundboard-loading").size(crate::kit::IconSize::Xl))
            .into_any_element(),
        LoadState::Failed { error } => {
            let retry = actions.on_retry.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(Alert::new(
                    "voice-soundboard-alert-1",
                    Severity::Danger,
                    format!("Couldn't load the sounds: {}", error.line()),
                ))
                .child(
                    div().flex().justify_end().child(
                        Button::new("soundboard-retry", "Retry")
                            .text()
                            .on_click(move |_, window, cx| retry(window, cx)),
                    ),
                )
                .into_any_element()
        }
        LoadState::Ready if view.sounds.is_empty() => text(
            Variant::Body2,
            "No sounds yet. An admin can add some in community settings.",
        )
        .text_color(sem.role.text_secondary)
        .into_any_element(),
        LoadState::Ready => {
            let disabled = view.blocked.is_some() || view.cooldown_until_ms.is_some();
            let mut grid = div().flex().flex_col().gap(px(8.));
            for row in view.sounds.chunks(COLUMNS) {
                let mut line = div().flex().gap(px(8.));
                for sound in row {
                    let playing = view.playing.as_deref() == Some(sound.id.as_str());
                    line = line.child(div().flex_1().min_w_0().child(sound_tile(
                        sound,
                        playing,
                        disabled,
                        actions.on_play.clone(),
                        cx,
                    )));
                }
                // Keep the last row's tiles the width of the others.
                for _ in row.len()..COLUMNS {
                    line = line.child(div().flex_1());
                }
                grid = grid.child(line);
            }
            div()
                .id("soundboard-grid")
                .max_h(px(280.))
                .overflow_y_scroll()
                .child(grid)
                .into_any_element()
        }
    };
    div()
        .id("soundboard")
        .test_support()
        .role(Role::Dialog)
        .aria_label("Soundboard")
        .w(px(POPOVER_WIDTH))
        .max_w(px(POPOVER_WIDTH))
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(4.))
        .bg(sem.role.surface)
        .text_color(sem.role.text)
        .border_1()
        .border_color(sem.role.hairline)
        .shadow_lg()
        .occlude()
        .on_mouse_down_out(move |_, window, cx| close(window, cx))
        .child(text(Variant::Subtitle2, "Soundboard").text_color(sem.role.text))
        .children(
            view.error
                .as_ref()
                .filter(|_| matches!(view.state, LoadState::Ready))
                .map(|error| {
                    Alert::new(
                        "voice-soundboard-alert-2",
                        Severity::Danger,
                        format!("Couldn't play that sound: {}", error.line()),
                    )
                }),
        )
        .children(view.blocked.map(|blocked| {
            text(Variant::Caption, blocked_reason(blocked))
                .id("soundboard-blocked")
                .test_support()
                .aria_label(blocked_reason(blocked))
                .text_color(sem.role.text_secondary)
        }))
        .child(body)
        .children(view.playing.as_deref().map(|playing| {
            let stop = actions.on_stop.clone();
            // Deleted while it plays, it has no name left, as on the web.
            let name = view.sounds.iter().find(|sound| sound.id == playing);
            let name = name.map_or("sound", |sound| sound.name.as_str());
            Button::new("soundboard-stop", format!("Stop {name}"))
                .soft()
                // The popover is painted in the surface colour.
                .on_surface(Surface::Surface)
                .size(ButtonSize::Sm)
                .full_width()
                .on_click(move |_, window, cx| stop(window, cx))
        }))
        .children(actions.on_entrance_sound.map(|open| {
            Button::new("soundboard-entrance", semaphore_core::entrance::TITLE)
                .text()
                .size(ButtonSize::Sm)
                .full_width()
                .on_click(move |_, window, cx| open(window, cx))
        }))
}

/// The soundboard as the bar shows it. `view` is `Some` in a channel call (the button shows) and
/// `open` while its popover is up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundboardBar {
    pub view: Option<SoundboardView>,
    pub open: bool,
    /// Offer "Entrance sound" at the popover's foot.
    pub entrance: bool,
}

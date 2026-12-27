//! "Entrance sound" (the community menu, and the foot of the call's soundboard): the web's
//! `EntranceSoundDialog`. A select with None first, then the community's sounds, and Play, which
//! previews the pick on this device only. A pick saves at once.
//!
//! Core-free: the owner feeds [`EntranceSoundView`] (`Core::entrance_sound`) to
//! [`EntranceSoundDialog::set_view`] and acts on [`EntranceDialogEvent`].

use crate::kit::{
    Alert, Button, ButtonSize, Dialog, SelectField, Severity, Skeleton, select_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::entrance;
use semaphore_core::model::{EntranceSoundView, EntranceState, SoundboardSound};
use semaphore_design::lounge::{SPACE_SM, TEXT_BODY};

/// What the owner acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntranceDialogEvent {
    /// `Core::set_entrance_sound`; `None` is None.
    Pick(Option<String>),
    /// Preview this file here.
    Play(String),
    /// Stop the preview.
    Stop,
    /// `Core::retry_failed`.
    Retry,
    Close,
}

fn label(sound: &SoundboardSound) -> String {
    match sound.emoji.as_deref().map(str::trim) {
        Some(emoji) if !emoji.is_empty() => format!("{emoji} {}", sound.name),
        _ => sound.name.clone(),
    }
}

/// The select's rows, each with what picking it chooses, and the row that shows as chosen. Without
/// the right to use the soundboard, the only change left is to None. A choice that isn't in the
/// list reads as [`entrance::YOUR_SOUND`].
fn options(view: &EntranceSoundView) -> (Vec<(Option<String>, String)>, Option<usize>) {
    let mut rows = vec![(None, entrance::NONE.to_owned())];
    let only_chosen = view.state == EntranceState::NoRight;
    rows.extend(
        view.sounds
            .iter()
            .filter(|sound| !only_chosen || view.selected.as_ref() == Some(&sound.id))
            .map(|sound| (Some(sound.id.clone()), label(sound))),
    );
    let chosen = match &view.selected {
        Some(id) => rows
            .iter()
            .position(|(row, _)| row.as_ref() == Some(id))
            .or_else(|| {
                rows.push((Some(id.clone()), entrance::YOUR_SOUND.to_owned()));
                Some(rows.len() - 1)
            }),
        // A deleted pick shows nothing chosen (the placeholder says None), so that picking None
        // still counts as a change.
        None if view.state == EntranceState::Deleted => None,
        None => Some(0),
    };
    (rows, chosen)
}

pub struct EntranceSoundDialog {
    view: EntranceSoundView,
    select: Entity<SelectState<Vec<SharedString>>>,
    rows: Vec<(Option<String>, String)>,
    chosen: Option<usize>,
    playing: bool,
    _picked: Subscription,
}

impl EventEmitter<EntranceDialogEvent> for EntranceSoundDialog {}

impl EntranceSoundDialog {
    pub fn new(view: EntranceSoundView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let select = select_state(Vec::new(), None, window, cx);
        let picked = cx.subscribe(
            &select,
            |this, select, event: &SelectEvent<Vec<SharedString>>, cx| {
                if !matches!(event, SelectEvent::Confirm(Some(_))) {
                    return;
                }
                let Some(row) = select.read(cx).selected_index(cx).map(|index| index.row) else {
                    return;
                };
                if let Some((sound, _)) = this.rows.get(row) {
                    let sound = sound.clone();
                    this.chosen = Some(row);
                    cx.emit(EntranceDialogEvent::Pick(sound));
                }
            },
        );
        let mut dialog = Self {
            view: EntranceSoundView::default(),
            select,
            rows: Vec::new(),
            chosen: None,
            playing: false,
            _picked: picked,
        };
        dialog.set_view(view, window, cx);
        dialog
    }

    pub fn view(&self) -> &EntranceSoundView {
        &self.view
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn set_view(
        &mut self,
        view: EntranceSoundView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (rows, chosen) = options(&view);
        self.view = view;
        if rows != self.rows || chosen != self.chosen {
            let labels: Vec<SharedString> =
                rows.iter().map(|(_, label)| label.clone().into()).collect();
            self.rows = rows;
            self.chosen = chosen;
            self.select.update(cx, |select, cx| {
                select.set_items(labels, window, cx);
                select.set_selected_index(
                    chosen.map(|row| IndexPath::default().row(row)),
                    window,
                    cx,
                );
            });
        }
        cx.notify();
    }

    /// The preview button reads Stop while the preview is on.
    pub fn set_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        if self.playing != playing {
            self.playing = playing;
            cx.notify();
        }
    }

    /// The chosen sound's file, when the list has it.
    fn chosen_file(&self) -> Option<String> {
        let id = self.view.selected.as_ref()?;
        let sound = self.view.sounds.iter().find(|sound| &sound.id == id)?;
        Some(sound.file_id.clone())
    }

    /// The file Play would preview: none while there is no button or no listed pick.
    pub fn playable_file(&self) -> Option<String> {
        matches!(
            self.view.state,
            EntranceState::Ready | EntranceState::Deleted
        )
        .then(|| self.chosen_file())
        .flatten()
    }

    /// The Play or Stop press.
    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) {
        if self.playing {
            cx.emit(EntranceDialogEvent::Stop);
        } else if let Some(file) = self.chosen_file() {
            cx.emit(EntranceDialogEvent::Play(file));
        }
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let secondary = cx.sem().role.text_secondary;
        let line = |words: &'static str| {
            div()
                .id("entrance-line")
                .test_support()
                .aria_label(words)
                .text_size(px(TEXT_BODY.size))
                .text_color(secondary)
                .child(words)
                .into_any_element()
        };
        match self.view.state {
            EntranceState::Loading => div()
                .id("entrance-loading")
                .test_support()
                .role(Role::Status)
                .aria_label("Loading")
                .child(Skeleton::block("entrance-skeleton", relative(1.), 40.))
                .into_any_element(),
            EntranceState::Failed => {
                let message = self
                    .view
                    .error
                    .as_ref()
                    .map(|error| error.line().to_owned());
                let retry = cx.weak_entity();
                Alert::new(
                    "entrance-load-failed",
                    Severity::Danger,
                    message.unwrap_or_default(),
                )
                .title(entrance::LOAD_FAILED)
                .action(entrance::TRY_AGAIN, move |_, cx| {
                    retry
                        .update(cx, |_, cx| cx.emit(EntranceDialogEvent::Retry))
                        .ok();
                })
                .into_any_element()
            }
            EntranceState::NoSounds => line(entrance::EMPTY),
            EntranceState::OldServer => line(entrance::OLD_SERVER),
            state => {
                let save_failed = self.view.error.is_some();
                let mut field = SelectField::new("entrance-select", &self.select, entrance::TITLE)
                    .label_hidden()
                    .placeholder(entrance::NONE)
                    .disabled(state == EntranceState::NoRight && self.view.selected.is_none());
                if save_failed {
                    field = field.error(true).helper(entrance::SAVE_FAILED);
                }
                let preview = (state != EntranceState::NoRight).then(|| {
                    let words = if self.playing {
                        entrance::STOP
                    } else {
                        entrance::PREVIEW
                    };
                    let this = cx.weak_entity();
                    div().flex().child(
                        Button::new("entrance-preview", words)
                            .soft()
                            .size(ButtonSize::Sm)
                            .disabled(!self.playing && self.chosen_file().is_none())
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.toggle_preview(cx)).ok();
                            }),
                    )
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_SM))
                    .children((state == EntranceState::Deleted).then(|| line(entrance::DELETED)))
                    .child(field)
                    .children(preview)
                    .into_any_element()
            }
        }
    }
}

impl Render for EntranceSoundDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let description = if self.view.state == EntranceState::NoRight {
            entrance::NO_RIGHT.to_owned()
        } else {
            self.view.note.clone()
        };
        let (scrim, button) = (cx.weak_entity(), cx.weak_entity());
        let close = |this: WeakEntity<Self>, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(EntranceDialogEvent::Close))
                .ok();
        };
        Dialog::new("entrance-sound-dialog", entrance::TITLE)
            .description(description)
            .body(self.body(cx))
            .action(
                Button::new("entrance-close", "Close")
                    .soft()
                    .on_click(move |_, _, cx| close(button.clone(), cx)),
            )
            .on_close(move |_, cx| close(scrim.clone(), cx))
    }
}

#[cfg(feature = "stories")]
pub(crate) fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}

/// The dialog in each of its states (the web's `EntranceSoundDialog.stories.tsx`).
#[cfg(feature = "stories")]
mod stories {
    use super::EntranceSoundDialog;
    use crate::stories::Story;
    use crate::theme::{self, DEFAULT_BASE, SemTheme, ThemeInput};
    use gpui_kit::prelude::*;
    use gpui_kit::*;
    use semaphore_core::entrance;
    use semaphore_core::model::{EntranceSoundView, EntranceState, ErrorView, SoundboardSound};
    use semaphore_design::{Intensity, Mode};

    struct Page(Entity<EntranceSoundDialog>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ground = cx.sem().role.ground;
            div().size_full().bg(ground).child(self.0.clone())
        }
    }

    fn sound(id: &str, name: &str, emoji: &str) -> SoundboardSound {
        SoundboardSound {
            id: id.into(),
            name: name.into(),
            emoji: Some(emoji.into()),
            file_id: format!("file-{id}"),
        }
    }

    fn view(state: EntranceState, selected: Option<&str>) -> EntranceSoundView {
        let listed = matches!(
            state,
            EntranceState::Ready | EntranceState::Deleted | EntranceState::NoRight
        );
        EntranceSoundView {
            community_id: "c1".into(),
            state,
            sounds: if listed {
                vec![
                    sound("s1", "Airhorn", "\u{1f4ef}"),
                    sound("s2", "Drum roll", "\u{1f941}"),
                ]
            } else {
                Vec::new()
            },
            selected: selected.map(str::to_owned),
            note: entrance::note("Couch Co-op"),
            error: None,
        }
    }

    fn error(message: &str) -> Option<ErrorView> {
        Some(ErrorView {
            code: "INTERNAL".into(),
            message: message.into(),
            retryable: true,
            retry_after_ms: None,
        })
    }

    fn page(
        view: EntranceSoundView,
        playing: bool,
        mode: Mode,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        theme::apply(ThemeInput::new(DEFAULT_BASE, mode, Intensity::Minimal), cx);
        let dialog = cx.new(|cx| {
            let mut dialog = EntranceSoundDialog::new(view, window, cx);
            dialog.set_playing(playing, cx);
            dialog
        });
        cx.new(|_| Page(dialog)).into()
    }

    pub(super) fn stories() -> Vec<Story> {
        macro_rules! story {
            ($name:literal, $view:expr) => {
                story!($name, $view, false, Mode::Dark)
            };
            ($name:literal, $view:expr, $playing:expr, $mode:expr) => {
                Story::new($name, |_, window, cx| {
                    page($view, $playing, $mode, window, cx)
                })
            };
        }
        vec![
            story!("entrance-sound-none", view(EntranceState::Ready, None)),
            story!(
                "entrance-sound-picked",
                view(EntranceState::Ready, Some("s1"))
            ),
            story!(
                "entrance-sound-playing",
                view(EntranceState::Ready, Some("s1")),
                true,
                Mode::Dark
            ),
            story!(
                "entrance-sound-light",
                view(EntranceState::Ready, Some("s2")),
                false,
                Mode::Light
            ),
            story!("entrance-sound-long-names", {
                let mut long = view(EntranceState::Ready, Some("s1"));
                long.sounds[0].name =
                    "The longest drum roll anyone ever recorded at the Sunday session".into();
                long.note = entrance::note("The Extraordinarily Long Named Couch Co-op Society");
                long
            }),
            story!("entrance-sound-loading", view(EntranceState::Loading, None)),
            story!("entrance-sound-load-failed", {
                let mut failed = view(EntranceState::Failed, None);
                failed.error = error("The server didn't answer.");
                failed
            }),
            story!(
                "entrance-sound-no-sounds",
                view(EntranceState::NoSounds, None)
            ),
            story!(
                "entrance-sound-no-right",
                view(EntranceState::NoRight, None)
            ),
            story!(
                "entrance-sound-no-right-stored",
                view(EntranceState::NoRight, Some("s1"))
            ),
            story!("entrance-sound-deleted", view(EntranceState::Deleted, None)),
            story!("entrance-sound-save-failed", {
                let mut refused = view(EntranceState::Ready, Some("s1"));
                refused.error = error("Forbidden");
                refused
            }),
            story!(
                "entrance-sound-old-server",
                view(EntranceState::OldServer, None)
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dms::rig::{Rig, rig};
    use core::prelude::v1::test;
    use gpui_kit::TestAppContext;

    fn sound(id: &str, emoji: Option<&str>) -> SoundboardSound {
        SoundboardSound {
            id: id.into(),
            name: format!("name {id}"),
            emoji: emoji.map(str::to_owned),
            file_id: format!("file-{id}"),
        }
    }

    fn view(state: EntranceState, selected: Option<&str>) -> EntranceSoundView {
        EntranceSoundView {
            state,
            sounds: vec![sound("a", Some("*")), sound("b", None)],
            selected: selected.map(str::to_owned),
            ..Default::default()
        }
    }

    fn labels(view: &EntranceSoundView) -> (Vec<String>, Option<usize>) {
        let (rows, chosen) = options(view);
        (rows.into_iter().map(|(_, label)| label).collect(), chosen)
    }

    #[test]
    fn none_comes_first_then_the_sounds_with_their_emoji() {
        let (rows, chosen) = labels(&view(EntranceState::Ready, None));
        assert_eq!(rows, ["None", "* name a", "name b"]);
        assert_eq!(chosen, Some(0));
        assert_eq!(labels(&view(EntranceState::Ready, Some("b"))).1, Some(2));
    }

    #[test]
    fn without_the_right_only_none_and_the_stored_choice_are_offered() {
        let (rows, chosen) = labels(&view(EntranceState::NoRight, Some("b")));
        assert_eq!(rows, ["None", "name b"]);
        assert_eq!(chosen, Some(1));
        let mut unlisted = view(EntranceState::NoRight, Some("gone"));
        unlisted.sounds.clear();
        assert_eq!(
            labels(&unlisted),
            (vec!["None".into(), "Your sound".into()], Some(1))
        );
    }

    #[test]
    fn a_deleted_pick_leaves_nothing_chosen() {
        assert_eq!(labels(&view(EntranceState::Deleted, None)).1, None);
    }

    fn open(
        cx: &mut TestAppContext,
        view: EntranceSoundView,
    ) -> Rig<EntranceSoundDialog, EntranceDialogEvent> {
        rig(cx, 900., move |window, cx| {
            EntranceSoundDialog::new(view, window, cx)
        })
    }

    /// Picks `down` rows below the one chosen.
    fn pick(
        cx: &mut TestAppContext,
        rig: &Rig<EntranceSoundDialog, EntranceDialogEvent>,
        down: usize,
    ) {
        rig.click(cx, "entrance-select");
        for _ in 0..down {
            cx.simulate_keystrokes(rig.window, "down");
        }
        cx.simulate_keystrokes(rig.window, "enter");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn picking_a_row_asks_for_that_sound(cx: &mut TestAppContext) {
        let dialog = open(cx, view(EntranceState::Ready, None));
        pick(cx, &dialog, 1);
        assert_eq!(
            dialog.events(),
            [EntranceDialogEvent::Pick(Some("a".into()))]
        );
    }

    #[gpui_kit::test]
    fn without_the_right_the_choice_can_still_be_set_to_none(cx: &mut TestAppContext) {
        let dialog = open(cx, view(EntranceState::NoRight, Some("b")));
        assert!(!dialog.has(cx, "entrance-preview"));
        dialog.click(cx, "entrance-select");
        cx.simulate_keystrokes(dialog.window, "up enter");
        cx.run_until_parked();
        assert_eq!(dialog.events(), [EntranceDialogEvent::Pick(None)]);
    }

    #[gpui_kit::test]
    fn play_asks_for_the_chosen_file_and_stop_while_it_plays(cx: &mut TestAppContext) {
        let dialog = open(cx, view(EntranceState::Ready, Some("b")));
        dialog.click(cx, "entrance-preview");
        dialog.with(cx, |view, _, cx| {
            view.update(cx, |view, cx| view.set_playing(true, cx))
        });
        dialog.click(cx, "entrance-preview");
        assert_eq!(
            dialog.events(),
            [
                EntranceDialogEvent::Play("file-b".into()),
                EntranceDialogEvent::Stop
            ]
        );
    }

    #[gpui_kit::test]
    fn a_failed_load_offers_try_again_and_close_closes(cx: &mut TestAppContext) {
        let dialog = open(cx, view(EntranceState::Failed, None));
        assert!(!dialog.has(cx, "entrance-select"));
        dialog.click(cx, "entrance-close");
        assert_eq!(dialog.events(), [EntranceDialogEvent::Close]);
    }
}

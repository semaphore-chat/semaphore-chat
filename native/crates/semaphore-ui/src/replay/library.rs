//! The clip library, after `ClipLibrary.tsx`: my clips (public switch, share, delete with a
//! confirm, download) or another user's public ones (download only), each playing in the W3
//! video player.

use super::ClipEvent;
use super::model::{self, clip_attachment};
use crate::kit::IconButtonVariant;
use crate::kit::{
    Alert, Button, Dialog, IconButton, Severity, Skeleton, Spinner, Switch, TextField, Variant,
    text, text_state, with_tip,
};
use crate::messages::TimeFormat;
use crate::panel::common::{design_icon, empty_block, error_block, is_phone};
use crate::player::{AttachmentPlayer, PlayerViewEvent, Players, file_size};
use crate::theme::SemTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{CLIP_NAME_MAX_LENGTH, Clip, ClipsView, LoadState};
use semaphore_design::LoungeIcon;
use std::collections::HashMap;

/// Cards are at least this wide (the web's `minmax(260px, 1fr)` grid).
const CARD_MIN: f32 = 260.;
const GAP: f32 = 16.;
/// A card's border and the padding around its player, both sides.
const CARD_INSET: f32 = 18.;

/// The open rename dialog.
struct Renaming {
    clip_id: String,
    name: Entity<InputState>,
    /// The rename has been asked.
    asked: bool,
    /// Why the last Save was refused.
    error: Option<String>,
}

pub struct ClipLibrary {
    own: bool,
    view: ClipsView,
    downloading: Vec<String>,
    players: Option<Players>,
    made: HashMap<String, (AttachmentPlayer, Option<Subscription>)>,
    /// The clip the delete confirm is open for, and whether its delete has been asked.
    confirm: Option<(String, bool)>,
    rename: Option<Renaming>,
    width: std::rc::Rc<std::cell::Cell<f32>>,
    time: TimeFormat,
}

impl EventEmitter<ClipEvent> for ClipLibrary {}

impl ClipLibrary {
    /// `own`: my library (`Core::clips`), else another user's public clips (`Core::user_clips`).
    /// Without `players` (an app built without its player) a card shows a still box.
    pub fn new(own: bool, players: Option<Players>, _: &mut Context<Self>) -> Self {
        Self {
            own,
            view: ClipsView::default(),
            downloading: Vec::new(),
            players,
            made: HashMap::new(),
            confirm: None,
            rename: None,
            width: std::rc::Rc::new(std::cell::Cell::new(0.)),
            time: TimeFormat::default(),
        }
    }

    /// The zone a card's "Captured …" is written in: the app's, unless a story fixes it.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        cx.notify();
    }

    pub fn set_view(&mut self, view: ClipsView, cx: &mut Context<Self>) {
        // Players of clips that left go, which stops them.
        // A renamed clip's player goes too: it downloads under the name it was made with.
        let before = &self.view.clips;
        self.made.retain(|id, _| {
            let names = |clips: &[Clip]| {
                clips
                    .iter()
                    .find(|clip| &clip.id == id)
                    .map(|clip| (clip.filename.clone(), clip.name.clone()))
            };
            names(&view.clips).is_some_and(|new| names(before).is_none_or(|old| old == new))
        });
        if let Some((id, asked)) = &self.confirm {
            let gone = !view.clips.iter().any(|clip| &clip.id == id);
            let settled = *asked && !view.busy.contains(id);
            if gone || settled {
                self.confirm = None;
            }
        }
        if let Some(rename) = &self.rename {
            let gone = !view.clips.iter().any(|clip| clip.id == rename.clip_id);
            let settled = rename.asked && !view.busy.contains(&rename.clip_id);
            let refused = view.error.as_ref().filter(|_| settled && !gone);
            if gone || (settled && refused.is_none()) {
                self.rename = None;
            } else if let Some(error) = refused
                && let Some(rename) = &mut self.rename
            {
                // Kept with what was typed, to put right or try again.
                rename.asked = false;
                rename.error = Some(error.line().to_owned());
            }
        }
        self.view = view;
        cx.notify();
    }

    /// What is shown now (the stories).
    #[cfg(feature = "stories")]
    pub(crate) fn view(&self) -> &ClipsView {
        &self.view
    }

    /// The clips whose download is on its way.
    pub fn set_downloading(&mut self, clip_ids: Vec<String>, cx: &mut Context<Self>) {
        self.downloading = clip_ids;
        cx.notify();
    }

    pub fn is_own(&self) -> bool {
        self.own
    }

    /// Opens the delete confirm for a clip (the card's Delete).
    pub fn ask_delete(&mut self, clip_id: &str, cx: &mut Context<Self>) {
        self.confirm = Some((clip_id.to_owned(), false));
        cx.notify();
    }

    /// Opens the rename dialog for a clip (the card's Rename), with its name in the field.
    pub fn ask_rename(&mut self, clip_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clip) = self.view.clips.iter().find(|clip| clip.id == clip_id) else {
            return;
        };
        let title = model::clip_title(&self.time, clip);
        let name = text_state(window, cx, false);
        name.update(cx, |field, cx| field.set_value(title, window, cx));
        self.rename = Some(Renaming {
            clip_id: clip_id.to_owned(),
            name,
            asked: false,
            error: None,
        });
        cx.notify();
    }

    /// Save: an empty name takes the default for the time the clip was captured.
    pub(crate) fn confirm_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = &mut self.rename else {
            return;
        };
        let mut name = rename.name.read(cx).value().trim().to_owned();
        if rename.asked || name.chars().count() > CLIP_NAME_MAX_LENGTH {
            return;
        }
        if name.is_empty() {
            let Some(clip) = self
                .view
                .clips
                .iter()
                .find(|clip| clip.id == rename.clip_id)
            else {
                return;
            };
            name = model::default_name(&self.time, clip.captured_at_ms);
        }
        rename.asked = true;
        rename.error = None;
        let clip_id = rename.clip_id.clone();
        cx.emit(ClipEvent::Rename { clip_id, name });
        cx.notify();
    }

    pub(crate) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some((id, asked)) = &mut self.confirm else {
            return;
        };
        if *asked {
            return;
        }
        *asked = true;
        let clip_id = id.clone();
        cx.emit(ClipEvent::Delete { clip_id });
        cx.notify();
    }

    /// `room`: the width a card leaves the player, once measured.
    fn player(
        &mut self,
        clip: &Clip,
        room: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let players = self.players.clone()?;
        let (player, _) = self.made.entry(clip.id.clone()).or_insert_with(|| {
            // Its label is the clip's name, as the card's, not the file's.
            let mut attachment = clip_attachment(clip);
            attachment.filename = model::clip_title(&self.time, clip);
            let player = players.create(&attachment, cx);
            let subscription = match &player {
                AttachmentPlayer::Video(video) => {
                    let (clip_id, file_id, filename) =
                        (clip.id.clone(), clip.file_id.clone(), clip.filename.clone());
                    Some(
                        cx.subscribe(video, move |_, _, event: &PlayerViewEvent, cx| {
                            if let PlayerViewEvent::Download { .. } = event {
                                cx.emit(ClipEvent::Download {
                                    clip_id: clip_id.clone(),
                                    file_id: file_id.clone(),
                                    filename: filename.clone(),
                                });
                            }
                        }),
                    )
                }
                AttachmentPlayer::Audio(_) => None,
            };
            (player, subscription)
        });
        Some(match player {
            AttachmentPlayer::Video(video) => {
                if let Some(room) = room {
                    video.update(cx, |video, _| video.set_room(room));
                }
                video.clone().into_any_element()
            }
            AttachmentPlayer::Audio(audio) => audio.clone().into_any_element(),
        })
    }

    /// Starts a clip as its play button does, for the tests and stories.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn play(
        &mut self,
        clip_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::player::VideoPlayer>> {
        let clip = self
            .view
            .clips
            .iter()
            .find(|clip| clip.id == clip_id)?
            .clone();
        self.player(&clip, None, cx)?;
        match &self.made.get(clip_id)?.0 {
            AttachmentPlayer::Video(video) => {
                video.update(cx, |video, cx| video.toggle(cx));
                Some(video.clone())
            }
            AttachmentPlayer::Audio(_) => None,
        }
    }

    fn still(cx: &App) -> AnyElement {
        let sem = cx.sem();
        div()
            .w_full()
            .h(px(146.))
            .rounded(px(8.))
            .bg(sem
                .role
                .text
                .opacity(semaphore_design::lounge::STATE_PRESSED))
            .flex()
            .items_center()
            .justify_center()
            .child(design_icon(
                LoungeIcon::Clapperboard,
                40.,
                sem.role.text_dim,
            ))
            .into_any_element()
    }

    fn card(
        &mut self,
        clip: &Clip,
        width: Length,
        room: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.view.busy.contains(&clip.id);
        let downloading = self.downloading.contains(&clip.id);
        let media = self
            .player(clip, room, cx)
            .unwrap_or_else(|| Self::still(cx));
        let title = model::clip_title(&self.time, clip);
        let sem = cx.sem();
        let id = clip.id.clone();
        let event = |make: fn(&Clip) -> ClipEvent, clip: &Clip| {
            let event = make(clip);
            cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(event.clone()))
        };
        let download = if downloading {
            with_tip(
                div().id(SharedString::from(format!("clip-downloading-{id}"))),
                "Downloading...",
            )
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Spinner::new(SharedString::from(format!("clip-dl-{id}")))
                    .size(crate::kit::IconSize::Md),
            )
            .into_any_element()
        } else {
            IconButton::new(
                SharedString::from(format!("clip-download-{id}")),
                LoungeIcon::Download,
                format!("Download {title}"),
            )
            .tip(Some("Download"))
            .small()
            .on_click(event(
                |clip| ClipEvent::Download {
                    clip_id: clip.id.clone(),
                    file_id: clip.file_id.clone(),
                    filename: clip.filename.clone(),
                },
                clip,
            ))
            .into_any_element()
        };
        let mine = self.own.then(|| {
            let share = IconButton::new(
                SharedString::from(format!("clip-share-{id}")),
                LoungeIcon::Share2,
                format!("Share {title}"),
            )
            .tip(Some("Share to channel or DM"))
            .small()
            .disabled(busy)
            .on_click(event(
                |clip| ClipEvent::Share {
                    clip_id: clip.id.clone(),
                },
                clip,
            ));
            let rename_id = clip.id.clone();
            let rename =
                IconButton::new(
                    SharedString::from(format!("clip-rename-{id}")),
                    LoungeIcon::Pencil,
                    format!("Rename {title}"),
                )
                .tip(Some("Rename"))
                .small()
                .disabled(busy)
                .on_click(cx.listener(move |library, _, window, cx| {
                    library.ask_rename(&rename_id, window, cx)
                }));
            let delete_id = clip.id.clone();
            let delete = IconButton::new(
                SharedString::from(format!("clip-delete-{id}")),
                LoungeIcon::Trash2,
                format!("Delete {title}"),
            )
            .tip(Some("Delete"))
            .small()
            .variant(IconButtonVariant::Danger)
            .disabled(busy)
            .on_click(cx.listener(move |library, _, _, cx| library.ask_delete(&delete_id, cx)));
            (rename, share, delete)
        });
        let public = self.own.then(|| {
            let (clip_id, public) = (clip.id.clone(), clip.is_public);
            let view = cx.weak_entity();
            let label = if public {
                "Visible on profile"
            } else {
                "Private"
            };
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    Switch::new(
                        SharedString::from(format!("clip-public-{}", clip.id)),
                        label,
                        public,
                    )
                    .label_hidden()
                    .disabled(busy)
                    .on_change(move |on, _, cx| {
                        let clip_id = clip_id.clone();
                        view.update(cx, |_, cx| {
                            cx.emit(ClipEvent::SetPublic {
                                clip_id,
                                public: on,
                            })
                        })
                        .ok();
                    }),
                )
                .child(design_icon(
                    if public {
                        LoungeIcon::Globe
                    } else {
                        LoungeIcon::GlobeLock
                    },
                    18.,
                    if public {
                        sem.role.accent
                    } else {
                        sem.role.text_dim
                    },
                ))
                .child(text(Variant::Body2, label).text_color(sem.role.text_secondary))
        });
        let (rename, share, delete) = match mine {
            Some((rename, share, delete)) => (Some(rename), Some(share), Some(delete)),
            None => (None, None, None),
        };
        div()
            .id(SharedString::from(format!("clip-card-{id}")))
            .test_support()
            .w(width)
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(sem.role.hairline)
            .bg(sem.role.surface)
            .overflow_hidden()
            .child(div().w_full().p(px(8.)).pb_0().child(media))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(16.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .min_w_0()
                    .child(
                        text(Variant::Subtitle2, title.clone())
                            .text_color(sem.role.text)
                            .truncate()
                            .mb(px(4.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(16.))
                            .text_color(sem.role.text_secondary)
                            .child(text(Variant::Caption, model::clock(clip.duration_seconds)))
                            .child(text(Variant::Caption, file_size(clip.size_bytes))),
                    )
                    .child(
                        text(
                            Variant::Caption,
                            model::captured_at(&self.time, clip.captured_at_ms),
                        )
                        .text_color(sem.role.text_secondary),
                    )
                    .children(public),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(8.))
                    .pb(px(8.))
                    .child(download)
                    .when(busy, |row| {
                        row.child(
                            Spinner::new(SharedString::from(format!("clip-busy-{id}")))
                                .size(crate::kit::IconSize::Md),
                        )
                    })
                    .child(div().flex_1())
                    .children(rename)
                    .children(share)
                    .children(delete),
            )
            .into_any_element()
    }

    fn heading(&self, cx: &App) -> Div {
        let sem = cx.sem();
        let line = if self.own {
            "Manage your saved replay clips. Turn on \"Visible on profile\" to show a clip to others."
                .to_owned()
        } else {
            model::public_count(self.view.clips.len())
        };
        div()
            .flex()
            .flex_col()
            .mb(px(24.))
            .child(
                text(
                    Variant::H6,
                    if self.own {
                        "My Clip Library"
                    } else {
                        "Public Clips"
                    },
                )
                .text_color(sem.role.text)
                .mb(px(4.)),
            )
            .child(text(Variant::Body2, line).text_color(sem.role.text_secondary))
    }

    /// Over the whole window, wherever the library sits in its page.
    fn confirm_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, asked) = self.confirm.as_ref()?;
        let asked = *asked;
        let view = cx.weak_entity();
        let cancel = {
            let view = view.clone();
            move |cx: &mut App| {
                view.update(cx, |library, cx| {
                    library.confirm = None;
                    cx.notify();
                })
                .ok();
            }
        };
        let dialog = Dialog::new("delete-clip-dialog", "Delete Clip")
            .on_close({
                let cancel = cancel.clone();
                move |_, cx| cancel(cx)
            })
            .body(text(
                Variant::Body1,
                "Are you sure you want to delete this clip? This action cannot be undone.",
            ))
            .action(
                Button::new("clip-delete-cancel", "Cancel")
                    .ghost()
                    .disabled(asked)
                    .on_click(move |_, _, cx| cancel(cx)),
            )
            .action(
                Button::new(
                    "clip-delete-confirm",
                    if asked { "Deleting..." } else { "Delete" },
                )
                .danger()
                .disabled(asked)
                .on_click(move |_, _, cx| {
                    view.update(cx, |library, cx| library.confirm_delete(cx))
                        .ok();
                }),
            );
        Some(over_window(dialog, window))
    }

    fn rename_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rename = self.rename.as_ref()?;
        let asked = rename.asked;
        let too_long = rename.name.read(cx).value().trim().chars().count() > CLIP_NAME_MAX_LENGTH;
        let view = cx.weak_entity();
        let cancel = {
            let view = view.clone();
            move |cx: &mut App| {
                view.update(cx, |library, cx| {
                    library.rename = None;
                    cx.notify();
                })
                .ok();
            }
        };
        let mut field =
            TextField::new("clip-rename-name", &rename.name, "Clip name").disabled(asked);
        if too_long {
            field = field.helper(super::capture::NAME_TOO_LONG).error(true);
        } else if let Some(error) = &rename.error {
            field = field.helper(error.clone()).error(true);
        }
        let dialog = Dialog::new("rename-clip-dialog", "Rename Clip")
            .width(480.)
            .on_close({
                let cancel = cancel.clone();
                move |_, cx| cancel(cx)
            })
            .body(field)
            .action(
                Button::new("clip-rename-cancel", "Cancel")
                    .ghost()
                    .disabled(asked)
                    .on_click(move |_, _, cx| cancel(cx)),
            )
            .action(
                Button::new("clip-rename-save", if asked { "Saving..." } else { "Save" })
                    .primary()
                    .disabled(asked || too_long)
                    .on_click(move |_, _, cx| {
                        view.update(cx, |library, cx| library.confirm_rename(cx))
                            .ok();
                    }),
            );
        Some(over_window(dialog, window))
    }
}

/// A dialog over the whole window, wherever the library sits in its page.
fn over_window(dialog: Dialog, window: &Window) -> AnyElement {
    let viewport = window.viewport_size();
    deferred(
        anchored().position(Point::default()).child(
            div()
                .relative()
                .w(viewport.width)
                .h(viewport.height)
                .child(dialog),
        ),
    )
    .with_priority(2)
    .into_any_element()
}

impl Render for ClipLibrary {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phone = is_phone(window);
        let width_cell = self.width.clone();
        let measure = canvas(
            move |bounds, _, _| width_cell.set(f32::from(bounds.size.width)),
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // The web's auto-fill grid: as many columns as fit at CARD_MIN, sharing the row.
        let available = self.width.get();
        let columns = if phone || available <= 0. {
            1
        } else {
            (((available + GAP) / (CARD_MIN + GAP)).floor() as usize).max(1)
        };
        let card_width = if columns == 1 {
            relative(1.).into()
        } else {
            px((available - GAP * (columns - 1) as f32) / columns as f32).into()
        };
        let room = (available > 0.)
            .then(|| (available - GAP * (columns - 1) as f32) / columns as f32 - CARD_INSET);
        let body = match &self.view.state {
            LoadState::Loading if self.view.clips.is_empty() => {
                let sem = cx.sem();
                div()
                    .flex()
                    .flex_col()
                    .child(
                        text(
                            Variant::H6,
                            if self.own {
                                "My Clip Library"
                            } else {
                                "Public Clips"
                            },
                        )
                        .text_color(sem.role.text)
                        .mb(px(8.)),
                    )
                    .child(
                        div().mb(px(24.)).child(
                            Skeleton::text("clips-sub", 1)
                                .width(px(200.))
                                .line(crate::kit::SkeletonLine::Body),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(GAP))
                            .children((0..3).map(|i| {
                                div()
                                    .w(card_width)
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(Skeleton::block(
                                        SharedString::from(format!("clip-sk-{i}")),
                                        relative(1.),
                                        146.,
                                    ))
                                    .child(
                                        Skeleton::text(
                                            SharedString::from(format!("clip-sk-t-{i}")),
                                            1,
                                        )
                                        .width(px(160.))
                                        .line(crate::kit::SkeletonLine::Body),
                                    )
                                    .child(
                                        Skeleton::text(
                                            SharedString::from(format!("clip-sk-m-{i}")),
                                            1,
                                        )
                                        .width(px(100.))
                                        .line(crate::kit::SkeletonLine::Small),
                                    )
                            })),
                    )
                    .into_any_element()
            }
            LoadState::Failed { .. } if self.view.clips.is_empty() => error_block(
                "clips-retry",
                "Failed to load clips",
                "Something went wrong loading the clips.",
                cx.listener(|_, _, _, cx| cx.emit(ClipEvent::Retry)),
                cx,
            ),
            _ if self.view.clips.is_empty() => empty_block(
                LoungeIcon::Film,
                "No clips yet",
                if self.own {
                    "Capture a replay while screen sharing to save your best moments."
                } else {
                    "This user has no public clips to show."
                },
                cx,
            )
            .into_any_element(),
            _ => {
                let clips = self.view.clips.clone();
                let cards: Vec<AnyElement> = clips
                    .iter()
                    .map(|clip| self.card(clip, card_width, room, cx))
                    .collect();
                let error = self.view.error.as_ref().map(|error| {
                    div().mb(px(16.)).child(Alert::new(
                        "replay-library-alert",
                        Severity::Danger,
                        error.line().to_owned(),
                    ))
                });
                div()
                    .flex()
                    .flex_col()
                    .child(self.heading(cx))
                    .children(error)
                    .child(div().flex().flex_wrap().gap(px(GAP)).children(cards))
                    .into_any_element()
            }
        };
        div()
            .id(if self.own {
                "clip-library"
            } else {
                "user-clips"
            })
            .test_support()
            .relative()
            .w_full()
            .child(measure)
            .child(body)
            .children(self.confirm_dialog(window, cx))
            .children(self.rename_dialog(window, cx))
    }
}

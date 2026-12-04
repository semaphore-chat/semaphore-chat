//! The soundboard tab, after `SoundboardManagement.tsx`: the community's sounds with their emoji,
//! a preview button and delete; "Add Sound" opens a dialog with a name, an optional emoji and the
//! audio file (1 MB at most).

use super::common::{
    Confirm, action_icon, empty_line, field_error, list, loading_rows, locked_button, server_error,
    settings_group, settings_page, settings_row, upload_bar,
};
use super::rules::{
    Outcome, Pending, act, check_sound_emoji, check_sound_file, check_sound_name, failure,
    failure_of, needs, running, sound_name_from_file, state_of,
};
use crate::kit::IconButtonVariant;
use crate::kit::{Button, ButtonSize, Dialog, TextField, Variant, spacing, text, text_state};
use crate::panel::common::{design_icon, error_block};
use crate::theme::SemTheme;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AdminAction, AdminActionKind, AdminOp, CommunityCaps, DraftFile, LoadState, SoundDraft,
    SoundboardSound, SoundboardView,
};
use semaphore_design::Icon as DesignIcon;
use semaphore_design::lounge::{CONTROL_MD, ICON_LG};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundboardEvent {
    /// "Choose file": the owner opens the system's picker for audio and answers with `set_picked`
    /// (or `set_pick_error`).
    PickAudio,
    /// "Add": `Core::add_sound(community, draft)`. Its progress is the settings op.
    Add(SoundDraft),
    /// Confirmed: `Core::delete_sound(community, sound_id)`.
    Delete { sound_id: String },
    /// The preview button: the owner plays the file locally, for this user only.
    Preview { file_id: String },
    /// The list failed to load and the user asked again: `Core::retry_failed`.
    Retry,
}

pub struct SoundboardTab {
    view: SoundboardView,
    caps: CommunityCaps,
    op: AdminOp,
    pending: Vec<Pending>,
    adding: bool,
    tried: bool,
    name: Entity<InputState>,
    emoji: Entity<InputState>,
    picked: Option<DraftFile>,
    file_error: Option<String>,
    deleting: Option<SoundboardSound>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SoundboardEvent> for SoundboardTab {}

impl SoundboardTab {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = text_state(window, cx, false);
        let emoji = text_state(window, cx, false);
        let _subscriptions = vec![
            cx.observe(&name, |_, _, cx| cx.notify()),
            cx.observe(&emoji, |_, _, cx| cx.notify()),
        ];
        Self {
            view: SoundboardView::default(),
            caps: CommunityCaps::default(),
            op: AdminOp::default(),
            pending: Vec::new(),
            adding: false,
            tried: false,
            name,
            emoji,
            picked: None,
            file_error: None,
            deleting: None,
            _subscriptions,
        }
    }

    pub fn set_caps(&mut self, caps: CommunityCaps, cx: &mut Context<Self>) {
        self.caps = caps;
        cx.notify();
    }

    /// `Core::soundboard(community)`.
    pub fn set_view(&mut self, view: SoundboardView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// `CommunitySettingsView::op`, which adding and deleting sounds report on.
    pub fn set_op(&mut self, op: AdminOp, cx: &mut Context<Self>) {
        let mut added = false;
        self.pending
            .retain_mut(|pending| match pending.observe(&op) {
                Outcome::Waiting => true,
                Outcome::Failed => false,
                Outcome::Succeeded => {
                    added |= pending.action.kind == AdminActionKind::AddSound;
                    false
                }
            });
        if added {
            self.adding = false;
        }
        self.op = op;
        cx.notify();
    }

    /// The file the system's picker gave. With no name typed yet, the file's name fills it.
    pub fn set_picked(&mut self, file: DraftFile, window: &mut Window, cx: &mut Context<Self>) {
        match check_sound_file(&file) {
            Ok(()) => {
                self.file_error = None;
                if self.name.read(cx).value().trim().is_empty() {
                    let name = sound_name_from_file(&file.name);
                    self.name
                        .update(cx, |field, cx| field.set_value(name, window, cx));
                }
                self.picked = Some(file);
            }
            Err(message) => {
                self.file_error = Some(message);
                self.picked = None;
            }
        }
        cx.notify();
    }

    pub fn set_pick_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.file_error = Some(message);
        cx.notify();
    }

    /// Opens the add dialog filled in, for stories and tests.
    #[cfg(feature = "stories")]
    pub(crate) fn open_add(
        &mut self,
        name: &str,
        emoji: &str,
        file: Option<DraftFile>,
        tried: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adding = true;
        self.tried = tried;
        let (name, emoji) = (name.to_owned(), emoji.to_owned());
        self.name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.emoji
            .update(cx, |field, cx| field.set_value(emoji, window, cx));
        self.picked = file;
    }

    fn add_action() -> AdminAction {
        act(AdminActionKind::AddSound, None)
    }

    fn busy_adding(&self) -> bool {
        running(&self.op, &Self::add_action())
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.caps.create_sound || self.busy_adding() {
            return;
        }
        self.tried = true;
        let name = self.name.read(cx).value().trim().to_owned();
        let emoji = self.emoji.read(cx).value().trim().to_owned();
        let ok = check_sound_name(&name).is_ok() && check_sound_emoji(&emoji).is_ok();
        let Some(file) = self.picked.clone().filter(|_| ok) else {
            if self.picked.is_none() && self.file_error.is_none() {
                self.file_error = Some("Choose an audio file.".into());
            }
            cx.notify();
            return;
        };
        self.pending
            .push(Pending::new(Self::add_action(), &self.op));
        cx.emit(SoundboardEvent::Add(SoundDraft {
            name,
            emoji: (!emoji.is_empty()).then_some(emoji),
            file,
        }));
        cx.notify();
    }

    fn add_dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let sem = cx.sem().clone();
        let busy = self.busy_adding();
        let add = state_of(&self.op, &Self::add_action());
        let upload = add.and_then(|state| state.upload.clone());
        let add_error = failure(&self.op, &Self::add_action()).cloned();
        let name_error = check_sound_name(&self.name.read(cx).value())
            .err()
            .filter(|_| self.tried);
        let emoji_error = check_sound_emoji(&self.emoji.read(cx).value()).err();
        let mut name = TextField::new("sound-name", &self.name, "Name")
            .required(true)
            .disabled(busy)
            .error(name_error.is_some());
        if let Some(error) = name_error {
            name = name.helper(error);
        }
        let mut emoji = TextField::new("sound-emoji", &self.emoji, "Emoji (optional)")
            .placeholder("\u{1f4ef}")
            .disabled(busy)
            .error(emoji_error.is_some());
        if let Some(error) = emoji_error {
            emoji = emoji.helper(error);
        }
        let picked = self
            .picked
            .as_ref()
            .map(|file| {
                format!(
                    "{} ({})",
                    file.name,
                    crate::format::file_size(file.bytes.len() as u64)
                )
            })
            .unwrap_or_else(|| "No file chosen".to_owned());
        let cancel = cx.weak_entity();
        let close = cx.weak_entity();
        let submit = cx.weak_entity();
        Dialog::new("add-sound-dialog", "Add Sound")
            .width(480.)
            .body(
                div()
                    .pt(spacing(1.))
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .children(server_error(add_error.as_ref()))
                    .child(name)
                    .child(emoji)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(spacing(1.))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(spacing(1.5))
                                    .child(
                                        Button::new("sound-choose", "Choose file")
                                            .soft()
                                            .size(ButtonSize::Sm)
                                            .start_icon(DesignIcon::AudioFile)
                                            .disabled(busy)
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(SoundboardEvent::PickAudio)
                                            })),
                                    )
                                    .child(
                                        text(Variant::Caption, picked)
                                            .min_w_0()
                                            .max_w(px(240.))
                                            .truncate()
                                            .text_color(sem.role.text_secondary),
                                    ),
                            )
                            .child(
                                text(Variant::Caption, "MP3, WAV, OGG, WebM, or AAC. Max 1MB.")
                                    .text_color(sem.role.text_secondary),
                            )
                            .children(self.file_error.clone().map(|message| {
                                div().id("sound-file-error").child(field_error(message, cx))
                            })),
                    )
                    .children(upload_bar("sound-upload", upload.as_ref(), cx)),
            )
            .action(
                Button::new("sound-cancel", "Cancel")
                    .ghost()
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        cancel
                            .update(cx, |tab, cx| {
                                tab.adding = false;
                                cx.notify();
                            })
                            .ok();
                    }),
            )
            .action(
                Button::new("sound-submit", "Add")
                    .primary()
                    .loading(busy)
                    .disabled(self.name.read(cx).value().trim().is_empty() || self.picked.is_none())
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |tab, cx| tab.submit(cx)).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |tab, cx| {
                        if !tab.busy_adding() {
                            tab.adding = false;
                            cx.notify();
                        }
                    })
                    .ok();
            })
    }

    fn table(&self, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        match &self.view.state {
            LoadState::Loading => loading_rows("sounds-loading", "Loading sounds", 4),
            LoadState::Failed { .. } => error_block(
                "sounds-retry",
                "Failed to load soundboard",
                "Please try again.",
                cx.listener(|_, _, _, cx| cx.emit(SoundboardEvent::Retry)),
                cx,
            ),
            LoadState::Ready if self.view.sounds.is_empty() => {
                empty_line("No sounds yet", cx).into_any_element()
            }
            LoadState::Ready => {
                let locked = (!self.caps.delete_sound).then(|| needs("Delete soundboard sounds"));
                let rows: Vec<_> = self
                    .view
                    .sounds
                    .iter()
                    .map(|sound| {
                        let file_id = sound.file_id.clone();
                        let row_sound = sound.clone();
                        let busy = running(
                            &self.op,
                            &act(AdminActionKind::DeleteSound, Some(&sound.id)),
                        );
                        let face: AnyElement = match sound
                            .emoji
                            .as_deref()
                            .filter(|e| !e.is_empty())
                        {
                            Some(emoji) => text(Variant::H6, emoji.to_owned()).into_any_element(),
                            None => {
                                design_icon(DesignIcon::MusicNote, ICON_LG, sem.role.text_secondary)
                                    .into_any_element()
                            }
                        };
                        settings_row(
                            SharedString::from(format!("sound-{}", sound.id)),
                            sound.name.clone(),
                            cx,
                        )
                        .child(
                            div()
                                .size(px(CONTROL_MD))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(face),
                        )
                        .child(
                            text(Variant::Body2, sound.name.clone())
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(sem.role.text),
                        )
                        .child(action_icon(
                            format!("sound-preview-{}", sound.id),
                            DesignIcon::PlayArrow,
                            format!("Preview {}", sound.name),
                            None,
                            false,
                            Some(IconButtonVariant::Soft),
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(SoundboardEvent::Preview {
                                    file_id: file_id.clone(),
                                })
                            }),
                        ))
                        .child(action_icon(
                            format!("sound-delete-{}", sound.id),
                            DesignIcon::Delete,
                            format!("Delete {}", sound.name),
                            locked.clone(),
                            busy,
                            Some(IconButtonVariant::Danger),
                            cx.listener(move |tab, _, _, cx| {
                                tab.deleting = Some(row_sound.clone());
                                cx.notify();
                            }),
                        ))
                        .into_any_element()
                    })
                    .collect();
                list("sounds-list", "Sounds")
                    .children(rows)
                    .into_any_element()
            }
        }
    }
}

impl Render for SoundboardTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let add = locked_button(
            Button::new("sound-add", "Add Sound")
                .primary()
                .start_icon(DesignIcon::Add)
                .on_click(cx.listener(|tab, _, window, cx| {
                    tab.adding = true;
                    tab.tried = false;
                    tab.picked = None;
                    tab.file_error = None;
                    tab.name
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    tab.emoji
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                })),
            "sound-add-locked",
            (!self.caps.create_sound).then(|| needs("Add soundboard sounds")),
            cx,
        );
        let delete_error = failure_of(&self.op, &[AdminActionKind::DeleteSound])
            .and_then(|(_, error)| server_error(Some(error)));
        let title = match self.view.state {
            LoadState::Ready => format!("Sounds ({})", self.view.sounds.len()),
            _ => "Sounds".to_owned(),
        };
        let table = self.table(cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .children(delete_error)
            .child(settings_group(title, table, cx));
        let mut overlays: Vec<AnyElement> = Vec::new();
        if self.adding {
            overlays.push(self.add_dialog(cx).into_any_element());
        }
        if let Some(sound) = self.deleting.clone() {
            let confirm = cx.weak_entity();
            let cancel = cx.weak_entity();
            let id = sound.id.clone();
            overlays.push(
                Confirm {
                    id: "sound-delete",
                    title: "Delete Sound",
                    message: format!(
                        "Delete \u{201c}{}\u{201d}? Members can no longer play it.",
                        sound.name
                    ),
                    confirm: "Delete",
                    busy: false,
                }
                .dialog(
                    move |_, cx| {
                        confirm
                            .update(cx, |tab, cx| {
                                tab.deleting = None;
                                let action = act(AdminActionKind::DeleteSound, Some(&id));
                                tab.pending.push(Pending::new(action, &tab.op));
                                cx.emit(SoundboardEvent::Delete {
                                    sound_id: id.clone(),
                                });
                                cx.notify();
                            })
                            .ok();
                    },
                    move |_, cx| {
                        cancel
                            .update(cx, |tab, cx| {
                                tab.deleting = None;
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        div()
            .relative()
            .size_full()
            .child(settings_page(
                "community-soundboard",
                "Soundboard",
                Some("Upload short audio clips (max 1MB). Members can play them for everyone in a voice channel.".into()),
                vec![add],
                body,
                window,
                cx,
            ))
            .children(overlays)
    }
}

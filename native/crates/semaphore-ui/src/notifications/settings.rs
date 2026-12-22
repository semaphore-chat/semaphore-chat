//! The notification settings section, after `Settings/NotificationSettings.tsx`: switches, the
//! sound type, do not disturb with its hours, the default channel level and DM notifications,
//! saved together with a Save button.

use super::menu::level_label;
use super::{NotificationSettingsSection, SettingsEvent};
use crate::kit::{
    Button, ButtonSize, Radio, SelectField, Skeleton, Switch, TextField, Variant, select_state,
    spacing, text,
};
use crate::panel::common::error_block;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectEvent;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    LoadState, NotificationSettings, NotificationSettingsPatch, NotificationSettingsView,
    NotifyLevel, NotifySound,
};
use semaphore_design::LoungeIcon;

/// The sounds offered, as the web's `SOUND_OPTIONS`.
const SOUNDS: [(NotifySound, &str); 3] = [
    (NotifySound::Default, "Default"),
    (NotifySound::Mention, "Mention"),
    (NotifySound::Dm, "Direct message"),
];

/// What a fresh Do Not Disturb switch fills in, as the web's placeholders.
pub const DEFAULT_DND_START: &str = "22:00";
pub const DEFAULT_DND_END: &str = "08:00";

/// `HH:mm`, 24-hour, as the server keeps the DND hours.
pub fn valid_time(value: &str) -> bool {
    let Some((hours, minutes)) = value.split_once(':') else {
        return false;
    };
    hours.len() == 2
        && minutes.len() == 2
        && hours.parse::<u8>().is_ok_and(|h| h < 24)
        && minutes.parse::<u8>().is_ok_and(|m| m < 60)
}

/// Why the draft can't be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    /// A time isn't `HH:mm`.
    BadTime,
    /// One time without the other: DND would be on always, which the hours don't say.
    OneTime,
}

impl SettingsError {
    pub fn message(self) -> &'static str {
        match self {
            SettingsError::BadTime => "Use 24-hour times such as 22:00",
            SettingsError::OneTime => "Set both times, or neither for all day",
        }
    }
}

/// What was loaded and what the form shows now. The DND hours are kept as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsForm {
    pub saved: NotificationSettings,
    pub draft: NotificationSettings,
}

fn time_text(time: &Option<String>) -> &str {
    time.as_deref().unwrap_or("")
}

impl SettingsForm {
    pub fn new(saved: NotificationSettings) -> Self {
        Self {
            draft: saved.clone(),
            saved,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != self.draft
    }

    /// New settings from the server. A form with no changes takes them; one with changes keeps
    /// them, measured against what is saved now.
    pub fn load(&mut self, saved: NotificationSettings) {
        if !self.is_dirty() {
            self.draft = saved.clone();
        }
        self.saved = saved;
    }

    pub fn discard(&mut self) {
        self.draft = self.saved.clone();
    }

    pub fn set_time(&mut self, start: bool, value: &str) {
        let value = value.trim();
        let value = (!value.is_empty()).then(|| value.to_owned());
        if start {
            self.draft.dnd_start = value;
        } else {
            self.draft.dnd_end = value;
        }
    }

    /// The Do Not Disturb switch: a fresh switch fills the default hours, and turning it back off
    /// before saving clears them again, so on-then-off is not a change.
    pub fn set_dnd(&mut self, on: bool) {
        let defaults = self.draft.dnd_start.as_deref() == Some(DEFAULT_DND_START)
            && self.draft.dnd_end.as_deref() == Some(DEFAULT_DND_END);
        if on {
            if !self.saved.dnd && self.draft.dnd_start.is_none() && self.draft.dnd_end.is_none() {
                self.draft.dnd_start = Some(DEFAULT_DND_START.to_owned());
                self.draft.dnd_end = Some(DEFAULT_DND_END.to_owned());
            }
        } else if self.saved.dnd_start.is_none() && self.saved.dnd_end.is_none() && defaults {
            self.draft.dnd_start = None;
            self.draft.dnd_end = None;
        }
        self.draft.dnd = on;
    }

    pub fn error(&self) -> Option<SettingsError> {
        let (start, end) = (
            time_text(&self.draft.dnd_start),
            time_text(&self.draft.dnd_end),
        );
        if (!start.is_empty() && !valid_time(start)) || (!end.is_empty() && !valid_time(end)) {
            return Some(SettingsError::BadTime);
        }
        if self.draft.dnd && start.is_empty() != end.is_empty() {
            return Some(SettingsError::OneTime);
        }
        None
    }

    /// The fields that changed. A cleared time is sent as "". The DND hours go as a pair, when
    /// either changed or DND is turned on: `saved` can be older than the server's, and one time
    /// alone means all day there. Sent hours, or hours saved without a zone, carry
    /// `local_timezone`, so they mean this user's clock.
    pub fn patch(
        &self,
        local_timezone: Option<&str>,
    ) -> Result<NotificationSettingsPatch, SettingsError> {
        if let Some(error) = self.error() {
            return Err(error);
        }
        let (saved, draft) = (&self.saved, &self.draft);
        let changed = |a: bool, b: bool| (a != b).then_some(b);
        let mut patch = NotificationSettingsPatch {
            desktop_enabled: changed(saved.desktop_enabled, draft.desktop_enabled),
            play_sound: changed(saved.play_sound, draft.play_sound),
            sound: (saved.sound != draft.sound).then_some(draft.sound),
            dnd: changed(saved.dnd, draft.dnd),
            default_level: (saved.default_level != draft.default_level)
                .then_some(draft.default_level),
            dm_notifications: changed(saved.dm_notifications, draft.dm_notifications),
            friend_requests: draft
                .friend_requests
                .filter(|on| saved.friend_requests != Some(*on)),
            ..NotificationSettingsPatch::default()
        };
        let send_hours = saved.dnd_start != draft.dnd_start
            || saved.dnd_end != draft.dnd_end
            || (draft.dnd && !saved.dnd);
        if send_hours {
            patch.dnd_start = Some(time_text(&draft.dnd_start).to_owned());
            patch.dnd_end = Some(time_text(&draft.dnd_end).to_owned());
        }
        // Hours saved without a zone count as UTC (core's `dnd_active`, as the server's
        // `isDndActive`), so any save fills it in. A zone already stored moves only with the hours.
        let zone_missing = saved.dnd_timezone.is_none();
        if (send_hours || zone_missing)
            && draft.dnd_start.is_some()
            && let Some(zone) = local_timezone
            && saved.dnd_timezone.as_deref() != Some(zone)
        {
            patch.dnd_timezone = Some(zone.to_owned());
        }
        Ok(patch)
    }
}

impl NotificationSettingsSection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| InputState::new(window, cx));
        let end = cx.new(|cx| InputState::new(window, cx));
        let sound = select_state(
            SOUNDS
                .iter()
                .map(|(_, label)| SharedString::from(*label))
                .collect(),
            Some(0),
            window,
            cx,
        );
        let subscriptions = vec![
            cx.subscribe_in(&start, window, |section, field, event, _, cx| {
                section.on_time(true, field, event, cx)
            }),
            cx.subscribe_in(&end, window, |section, field, event, _, cx| {
                section.on_time(false, field, event, cx)
            }),
            cx.subscribe_in(&sound, window, |section, _, event, _, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some((value, _)) = SOUNDS.iter().find(|(_, name)| *name == label.as_ref()) {
                    section.edit(cx, |draft| draft.sound = *value);
                }
            }),
        ];
        Self {
            form: SettingsForm::default(),
            state: LoadState::Loading,
            start,
            end,
            sound,
            saving: false,
            sent: None,
            save_failed: false,
            local_timezone: None,
            call_sounds: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn on_time(
        &mut self,
        start: bool,
        field: &Entity<InputState>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::Change = event {
            let value = field.read(cx).value().to_string();
            self.save_failed = false;
            self.form.set_time(start, &value);
            cx.notify();
        }
    }

    /// `Core::notification_settings`, read again on `ViewChanged { NotificationSettings }`.
    pub fn set_view(
        &mut self,
        view: NotificationSettingsView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The optimistic view arrives while the save is in flight; `save_finished` owns it then.
        if self.saving {
            return;
        }
        let was_dirty = self.form.is_dirty();
        self.state = view.state;
        self.form.load(view.settings);
        if !was_dirty {
            self.sync_fields(window, cx);
        }
        cx.notify();
    }

    /// A save is on its way.
    pub fn set_saving(&mut self, saving: bool, cx: &mut Context<Self>) {
        self.saving = saving;
        cx.notify();
    }

    /// The save's answer: a success takes the fresh view as saved, unless an edit landed while
    /// it was on its way; a failure keeps the draft and says so.
    pub fn save_finished(
        &mut self,
        ok: bool,
        view: NotificationSettingsView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        self.state = view.state;
        let unchanged = self.sent.as_ref() == Some(&self.form.draft);
        self.sent = None;
        let settings = view.settings;
        if ok {
            if unchanged {
                self.form.draft = settings.clone();
                self.form.saved = settings;
                self.sync_fields(window, cx);
            } else {
                self.form.saved = settings;
            }
            self.save_failed = false;
        } else {
            self.form.saved = settings;
            self.save_failed = true;
        }
        cx.notify();
    }

    /// This device's IANA zone, such as `Europe/Berlin`, sent with changed DND hours.
    pub fn set_local_timezone(&mut self, zone: Option<String>, cx: &mut Context<Self>) {
        self.local_timezone = zone;
        cx.notify();
    }

    pub fn form(&self) -> &SettingsForm {
        &self.form
    }

    pub(crate) fn edit(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut NotificationSettings),
    ) {
        self.save_failed = false;
        f(&mut self.form.draft);
        cx.notify();
    }

    pub(crate) fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = time_text(&self.form.draft.dnd_start).to_owned();
        let end = time_text(&self.form.draft.dnd_end).to_owned();
        self.start
            .update(cx, |field, cx| field.set_value(start, window, cx));
        self.end
            .update(cx, |field, cx| field.set_value(end, window, cx));
        let sound = SOUNDS
            .iter()
            .position(|(value, _)| *value == self.form.draft.sound)
            .map(|index| IndexPath::default().row(index));
        self.sound.update(cx, |select, cx| {
            select.set_selected_index(sound, window, cx)
        });
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || !self.form.is_dirty() {
            return;
        }
        if let Ok(patch) = self.form.patch(self.local_timezone.as_deref()) {
            self.sent = Some(self.form.draft.clone());
            self.save_failed = false;
            cx.emit(SettingsEvent::Save(patch));
        }
    }

    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.discard();
        self.save_failed = false;
        self.sync_fields(window, cx);
        cx.notify();
    }
}

/// A switch with its label and the web's caption beside it, as `FormControlLabel` lays them out.
fn switch_row(switch: Switch, label: &'static str, caption: &'static str, cx: &App) -> Div {
    let sem = cx.sem();
    div().flex().items_start().gap(px(4.)).child(switch).child(
        div()
            .flex_1()
            .min_w_0()
            .pt(spacing(1.))
            .flex()
            .flex_col()
            .child(text(Variant::Body1, label).text_color(sem.role.text))
            .child(text(Variant::Caption, caption).text_color(sem.role.text_secondary)),
    )
}

impl Render for NotificationSettingsSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let view = cx.weak_entity();
        let heading = text(Variant::H6, "Notifications").text_color(sem.role.text);
        let body: AnyElement =
            match &self.state {
                LoadState::Loading => div()
                    .id("notification-settings-loading")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Loading notification settings")
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .children((0..6usize).map(|index| {
                        Skeleton::block(("settings-loading", index), relative(1.), 40.)
                    }))
                    .into_any_element(),
                LoadState::Failed { .. } => error_block(
                    "notification-settings-retry",
                    "Couldn't load notification settings",
                    "Check your connection and try again.",
                    cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Retry)),
                    cx,
                ),
                LoadState::Ready => self.form_body(cx).into_any_element(),
            };
        let bar = (matches!(self.state, LoadState::Ready) && self.form.is_dirty()).then(|| {
            let error = self.form.error();
            let danger = error.is_some() || self.save_failed;
            let message = error
                .map(SettingsError::message)
                .unwrap_or(if self.save_failed {
                    "Couldn't save. Try again."
                } else {
                    "Unsaved notification settings"
                });
            div()
                .id("notification-settings-bar")
                .test_support()
                .role(Role::Status)
                .aria_label("Unsaved notification settings")
                .flex_shrink_0()
                .px(spacing(3.))
                .py(spacing(1.5))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(spacing(1.))
                .border_t_1()
                .border_color(sem.role.hairline)
                .bg(sem.role.surface)
                .child(
                    text(Variant::Body2, message)
                        .id("notification-settings-bar-message")
                        .test_support()
                        .aria_label(message)
                        .text_color(if danger {
                            sem.role.danger
                        } else {
                            sem.role.text_secondary
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap(spacing(1.))
                        .child(
                            Button::new("notification-settings-discard", "Discard")
                                .text()
                                .disabled(self.saving)
                                .on_click({
                                    let view = view.clone();
                                    move |_, window, cx| {
                                        view.update(cx, |section, cx| section.discard(window, cx))
                                            .ok();
                                    }
                                }),
                        )
                        .child(
                            Button::new("notification-settings-save", "Save")
                                .primary()
                                .disabled(error.is_some())
                                .loading(self.saving)
                                .on_click({
                                    let view = view.clone();
                                    move |_, _, cx| {
                                        view.update(cx, |section, cx| section.save(cx)).ok();
                                    }
                                }),
                        ),
                )
        });
        // The save bar stays at the foot, as the web's sticky one does, under the scrolling form.
        div()
            .id("notification-settings")
            .test_support()
            .role(Role::Region)
            .aria_label("Notifications")
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("notification-settings-scroll")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(spacing(3.))
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(heading)
                    .child(body),
            )
            .children(bar)
    }
}

impl NotificationSettingsSection {
    fn form_body(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let draft = self.form.draft.clone();
        let view = cx.weak_entity();
        let toggle = |id: &'static str,
                      label: &'static str,
                      checked: bool,
                      set: fn(&mut NotificationSettings, bool)| {
            let view = view.clone();
            Switch::new(id, label, checked)
                .label_hidden()
                .on_change(move |on, _, cx| {
                    view.update(cx, |section, cx| section.edit(cx, |draft| set(draft, on)))
                        .ok();
                })
        };
        let level = |id: &'static str, value: NotifyLevel, caption: &'static str| {
            let view = view.clone();
            Radio::new(id, level_label(value), draft.default_level == value)
                .description(caption)
                .on_select(move |_, cx| {
                    view.update(cx, |section, cx| {
                        section.edit(cx, |draft| draft.default_level = value)
                    })
                    .ok();
                })
        };
        let preview = Button::new("notification-sound-preview", "Play")
            .soft()
            .size(ButtonSize::Sm)
            .start_icon(LoungeIcon::Play)
            .disabled(!draft.play_sound)
            .on_click(cx.listener(move |section, _, _, cx| {
                cx.emit(SettingsEvent::PreviewSound(section.form.draft.sound));
            }));
        let group = |title: &'static str, body: Div| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .child(text(Variant::Subtitle2, title).text_color(sem.role.text))
                .child(body)
        };
        let error = self.form.error();
        let desktop = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(switch_row(
                toggle(
                    "notification-desktop",
                    "Desktop notifications",
                    draft.desktop_enabled,
                    |d, on| d.desktop_enabled = on,
                ),
                "Desktop notifications",
                "Show notifications for new messages and mentions.",
                cx,
            ))
            .child(switch_row(
                toggle(
                    "notification-dms",
                    "Direct messages",
                    draft.dm_notifications,
                    |d, on| d.dm_notifications = on,
                ),
                "Direct messages",
                "Get notified for every direct message.",
                cx,
            ))
            // A server older than the setting has none to show.
            .when_some(draft.friend_requests, |column, on| {
                column.child(switch_row(
                    toggle(
                        "notification-friend-requests",
                        "Friend requests",
                        on,
                        |d, on| d.friend_requests = Some(on),
                    ),
                    "Friend requests",
                    "When someone sends you a friend request.",
                    cx,
                ))
            });
        let channels = div()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(level(
                "notification-level-all",
                NotifyLevel::All,
                "Get notified for every message in channels.",
            ))
            .child(level(
                "notification-level-mentions",
                NotifyLevel::Mentions,
                "Only get notified when someone mentions you.",
            ))
            .child(level(
                "notification-level-muted",
                NotifyLevel::Muted,
                "No channel notifications. You can still choose per channel.",
            ));
        let sound = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(switch_row(
                toggle(
                    "notification-sound",
                    "Notification sounds",
                    draft.play_sound,
                    |d, on| d.play_sound = on,
                ),
                "Notification sounds",
                "Play a sound when a notification arrives.",
                cx,
            ))
            .when(draft.play_sound, |column| {
                column.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(spacing(2.))
                        .child(div().w(px(220.)).child(SelectField::new(
                            "notification-sound-type",
                            &self.sound,
                            "Sound",
                        )))
                        .child(preview),
                )
            })
            .children(self.call_sounds_block(cx));
        let dnd_switch = {
            let view = view.clone();
            Switch::new("notification-dnd", "Do Not Disturb", draft.dnd)
                .label_hidden()
                .on_change(move |on, window, cx| {
                    view.update(cx, |section, cx| {
                        section.save_failed = false;
                        section.form.set_dnd(on);
                        section.sync_fields(window, cx);
                        cx.notify();
                    })
                    .ok();
                })
        };
        let dnd = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(switch_row(
                dnd_switch,
                "Do Not Disturb",
                "No notifications between these times, in this device's time zone.",
                cx,
            ))
            .when(draft.dnd, |column| {
                column
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(spacing(2.))
                            .child(
                                div().w(px(140.)).child(
                                    TextField::new("notification-dnd-start", &self.start, "From")
                                        .placeholder("22:00")
                                        .error(
                                            error == Some(SettingsError::BadTime)
                                                && !valid_time(time_text(&draft.dnd_start))
                                                && draft.dnd_start.is_some(),
                                        ),
                                ),
                            )
                            .child(
                                div().w(px(140.)).child(
                                    TextField::new("notification-dnd-end", &self.end, "Until")
                                        .placeholder("08:00")
                                        .error(
                                            error == Some(SettingsError::BadTime)
                                                && !valid_time(time_text(&draft.dnd_end))
                                                && draft.dnd_end.is_some(),
                                        ),
                                ),
                            ),
                    )
                    .child(
                        text(
                            Variant::Caption,
                            if draft.dnd_start.is_none() && draft.dnd_end.is_none() {
                                "No hours set: notifications stay quiet until you turn this off"
                            } else {
                                "Quiet between these times every day"
                            },
                        )
                        .text_color(sem.role.text_secondary),
                    )
            });
        let test = div().flex().child(
            Button::new("notification-send-test", "Send a test notification")
                .soft()
                .size(ButtonSize::Sm)
                .start_icon(LoungeIcon::Send)
                .disabled(!self.form.saved.desktop_enabled)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::SendTest))),
        );
        div()
            .flex()
            .flex_col()
            .gap(spacing(3.))
            .child(group("Desktop", desktop))
            .child(group("Channels", channels))
            .child(group("Sounds", sound))
            .child(group("Do Not Disturb", dnd))
            .child(group("Test", test))
    }
}

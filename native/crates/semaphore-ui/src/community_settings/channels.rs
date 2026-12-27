//! The channels tab, after `ChannelManagement.tsx`: text and voice channels in their groups, moved
//! one place at a time within a group, created (`CreateChannelDialog.tsx`), renamed, made private or
//! public and deleted. The edit dialog (`EditChannelDialog.tsx`) holds the name and privacy; a text
//! channel's webhooks live in it (`WebhookManagement.tsx`), and its Permissions tab is the roles
//! lane's override editor (a slot).

use super::common::{
    Confirm, action_icon, empty_line, list, loading_rows, locked_button, locked_note, mono, phone,
    server_error, settings_group, settings_page, settings_row, tone_chip,
};
use super::rules::{
    GENERAL_CHANNEL, Outcome, Pending, act, can_delete_channel, check_channel_name,
    check_webhook_name, date_label, failure, needs, preset_label, running, running_of,
};
use crate::kit::IconButtonVariant;
use crate::kit::{
    Alert, Button, Dialog, IconButton, SelectField, Severity, Switch, TabItem, Tabs, TextField,
    Variant, select_state, spacing, text, text_state, tipped_mark,
};
use crate::messages::TimeFormat;
use crate::panel::common::{design_icon, error_block};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::channel_slowmode::{SLOWMODE_HELPER, slowmode_label, slowmode_options};
use semaphore_core::model::{
    AdminAction, AdminActionKind, AdminOp, ChannelDraft, ChannelKind, ChannelMove, ChannelRow,
    CommunityCaps, CreatedWebhook, LoadState, WebhooksView,
};
use semaphore_core::voice_bitrate::{
    VOICE_BITRATE_LABEL, voice_bitrate_help, voice_bitrate_options,
};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::RADIUS_SM;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelsEvent {
    /// "Create Channel" in the dialog: `Core::create_channel(community, draft)`.
    Create(ChannelDraft),
    /// "Update Channel": `Core::update_channel(channel_id, draft)`. Only the name changes; the
    /// rest is the row's.
    Update {
        channel_id: String,
        draft: ChannelDraft,
    },
    /// Confirmed: `Core::delete_channel(channel_id)`.
    Delete { channel_id: String },
    /// `Core::move_channel(channel_id, direction)`.
    Move {
        channel_id: String,
        direction: ChannelMove,
    },
    /// The edit dialog opened: the owner feeds `set_webhooks` (`Core::webhooks(channel_id)`) for a
    /// text channel, and `set_permissions_slot` with the roles lane's override editor.
    OpenEdit { channel_id: String },
    /// The edit dialog closed.
    CloseEdit,
    /// `Core::create_webhook(channel_id, name, avatar_url)`, answered with `set_created_webhook`.
    CreateWebhook {
        channel_id: String,
        name: String,
        avatar_url: Option<String>,
    },
    /// Confirmed: `Core::delete_webhook(channel_id, webhook_id)`.
    DeleteWebhook {
        channel_id: String,
        webhook_id: String,
    },
    /// The webhooks failed to load and the user asked again: `Core::retry_failed`.
    RetryWebhooks,
    /// The channels failed to load and the user asked again: `Core::retry_failed`.
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditTab {
    General,
    Permissions,
}

struct Editing {
    channel_id: String,
    tab: EditTab,
    tried: bool,
    /// The channel's stored slow mode when the field last read it.
    slowmode_stored: u32,
    /// The choice the user made, or `None` while it still follows the stored value.
    slowmode_picked: Option<u32>,
    /// The select's choices, presets plus any unlisted stored or picked value.
    slowmode_options: Vec<(u32, String)>,
    /// The channel's stored bitrate when the field last read it.
    bitrate_stored: Option<u32>,
    /// The choice the user made, or `None` while it still follows the stored value.
    bitrate_picked: Option<Option<u32>>,
    bitrate_options: Vec<(Option<u32>, String)>,
}

pub struct ChannelsTab {
    state: LoadState,
    channels: Vec<ChannelRow>,
    caps: CommunityCaps,
    op: AdminOp,
    /// Channel changes on their way, each followed through its own entry.
    pending: Vec<Pending>,
    creating: bool,
    create_tried: bool,
    create_kind: ChannelKind,
    create_private: bool,
    create_name: Entity<InputState>,
    editing: Option<Editing>,
    edit_name: Entity<InputState>,
    edit_slowmode: Entity<SelectState<Vec<SharedString>>>,
    edit_bitrate: Entity<SelectState<Vec<SharedString>>>,
    /// The server's voice channels can set a bitrate (`Core::takes_channel_bitrate`).
    bitrate_supported: bool,
    deleting: Option<String>,
    webhooks: WebhooksView,
    webhook_pending: Vec<Pending>,
    webhook_tried: bool,
    webhook_name: Entity<InputState>,
    webhook_avatar: Entity<InputState>,
    deleting_webhook: Option<String>,
    created: Option<CreatedWebhook>,
    copied: bool,
    permissions_slot: Option<AnyView>,
    time: TimeFormat,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChannelsEvent> for ChannelsTab {}

fn kind_label(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Voice => "Voice Channel",
        _ => "Text Channel",
    }
}

/// The private switch with what it does, in the create dialog.
fn private_switch(
    id: impl Into<ElementId>,
    on: bool,
    hint: impl Into<SharedString>,
    disabled: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Switch {
    Switch::new(id, "Private Channel", on)
        .description(hint)
        .disabled(disabled)
        .on_change(on_change)
}

/// The edit dialog's tallest body: what the window leaves beside the title and the buttons (which
/// stack on a phone), so those never leave the window.
fn edit_body_height(window: &Window, narrow: bool) -> Pixels {
    let (most, chrome) = if narrow { (520., 240.) } else { (600., 180.) };
    (window.viewport_size().height - px(chrome)).min(px(most))
}

fn channel_bitrate_of(channels: &[ChannelRow], id: &str) -> Option<u32> {
    channels
        .iter()
        .find(|channel| channel.id == id)
        .and_then(|channel| channel.voice_bitrate_kbps)
}

/// The slow mode select's choices: the presets, plus an unlisted stored or picked value in its
/// place, so both stay reachable.
fn edit_slowmode_choices(stored: u32, picked: Option<u32>) -> Vec<(u32, String)> {
    let mut choices = slowmode_options(stored);
    if let Some(picked) = picked
        && !choices.iter().any(|(seconds, _)| *seconds == picked)
    {
        let at = choices.partition_point(|(seconds, _)| *seconds < picked);
        choices.insert(at, (picked, slowmode_label(picked)));
    }
    choices
}

fn slowmode_labels(choices: &[(u32, String)]) -> Vec<SharedString> {
    choices
        .iter()
        .map(|(_, label)| SharedString::from(label.clone()))
        .collect()
}

impl ChannelsTab {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let create_name = text_state(window, cx, false);
        let edit_name = text_state(window, cx, false);
        let edit_slowmode = select_state(Vec::new(), None, window, cx);
        let edit_bitrate = select_state(Vec::new(), None, window, cx);
        let webhook_name = text_state(window, cx, false);
        let webhook_avatar = text_state(window, cx, false);
        let mut _subscriptions: Vec<Subscription> =
            [&create_name, &edit_name, &webhook_name, &webhook_avatar]
                .into_iter()
                .map(|field| cx.observe(field, |_, _, cx| cx.notify()))
                .collect();
        _subscriptions.push(cx.subscribe(
            &edit_slowmode,
            |tab: &mut Self, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                let Some(editing) = tab.editing.as_mut() else {
                    return;
                };
                if let Some((seconds, _)) = editing
                    .slowmode_options
                    .iter()
                    .find(|(_, option)| option.as_str() == label.as_ref())
                {
                    editing.slowmode_picked = Some(*seconds);
                }
                cx.notify();
            },
        ));
        _subscriptions.push(cx.subscribe(
            &edit_bitrate,
            |tab: &mut Self, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                let Some(editing) = tab.editing.as_mut() else {
                    return;
                };
                if let Some((kbps, _)) = editing
                    .bitrate_options
                    .iter()
                    .find(|(_, option)| option.as_str() == label.as_ref())
                {
                    editing.bitrate_picked = Some(*kbps);
                }
                cx.notify();
            },
        ));
        Self {
            edit_bitrate,
            bitrate_supported: false,
            state: LoadState::Loading,
            channels: Vec::new(),
            caps: CommunityCaps::default(),
            op: AdminOp::default(),
            pending: Vec::new(),
            creating: false,
            create_tried: false,
            create_kind: ChannelKind::Text,
            create_private: false,
            create_name,
            editing: None,
            edit_name,
            edit_slowmode,
            deleting: None,
            webhooks: WebhooksView::default(),
            webhook_pending: Vec::new(),
            webhook_tried: false,
            webhook_name,
            webhook_avatar,
            deleting_webhook: None,
            created: None,
            copied: false,
            permissions_slot: None,
            time: TimeFormat::default(),
            _subscriptions,
        }
    }

    pub fn set_caps(&mut self, caps: CommunityCaps, cx: &mut Context<Self>) {
        self.caps = caps;
        cx.notify();
    }

    /// Whether the server's voice channels can set a bitrate: the field shows only then.
    pub fn set_bitrate_supported(&mut self, supported: bool, cx: &mut Context<Self>) {
        self.bitrate_supported = supported;
        cx.notify();
    }

    /// The zone a webhook's "Created …" is written in: the app's, unless a story fixes it.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        cx.notify();
    }

    /// `Core::channels(community)`, and whether they have loaded.
    pub fn set_channels(
        &mut self,
        state: LoadState,
        channels: Vec<ChannelRow>,
        cx: &mut Context<Self>,
    ) {
        self.state = state;
        self.channels = channels;
        if let Some(editing) = &self.editing
            && !self.channels.iter().any(|c| c.id == editing.channel_id)
            && matches!(self.state, LoadState::Ready)
        {
            self.editing = None;
        }
        cx.notify();
    }

    /// `CommunitySettingsView::op`, which channel changes report on.
    pub fn set_op(&mut self, op: AdminOp, cx: &mut Context<Self>) {
        let mut done = Vec::new();
        self.pending
            .retain_mut(|pending| match pending.observe(&op) {
                Outcome::Waiting => true,
                Outcome::Failed => false,
                Outcome::Succeeded => {
                    done.push(pending.action.clone());
                    false
                }
            });
        for action in done {
            match action.kind {
                AdminActionKind::CreateChannel => self.creating = false,
                AdminActionKind::UpdateChannel
                    if self.editing.as_ref().map(|e| e.channel_id.as_str())
                        == action.target_id.as_deref() =>
                {
                    self.editing = None;
                    cx.emit(ChannelsEvent::CloseEdit);
                }
                _ => {}
            }
        }
        self.op = op;
        cx.notify();
    }

    /// `Core::webhooks(channel_id)` for the channel being edited.
    pub fn set_webhooks(
        &mut self,
        view: WebhooksView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut created = false;
        self.webhook_pending
            .retain_mut(|pending| match pending.observe(&view.op) {
                Outcome::Waiting => true,
                Outcome::Failed => false,
                Outcome::Succeeded => {
                    created |= pending.action.kind == AdminActionKind::CreateWebhook;
                    false
                }
            });
        if created {
            self.webhook_name
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.webhook_avatar
                .update(cx, |field, cx| field.set_value("", window, cx));
            self.webhook_tried = false;
        }
        self.webhooks = view;
        cx.notify();
    }

    /// What `Core::create_webhook` returned: its URL shows once, with a copy button.
    pub fn set_created_webhook(&mut self, created: CreatedWebhook, cx: &mut Context<Self>) {
        self.created = Some(created);
        self.copied = false;
        cx.notify();
    }

    /// The roles lane's channel permission overrides, for the edit dialog's Permissions tab.
    pub fn set_permissions_slot(&mut self, view: Option<AnyView>, cx: &mut Context<Self>) {
        self.permissions_slot = view;
        cx.notify();
    }

    /// Opens the create dialog with these fields: the sidebar's "+" (W5-app, `""`, text, not
    /// private), stories and tests.
    pub fn open_create(
        &mut self,
        name: &str,
        kind: ChannelKind,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.creating = true;
        self.create_kind = kind;
        self.create_private = private;
        let name = name.to_owned();
        self.create_name
            .update(cx, |field, cx| field.set_value(name, window, cx));
    }

    /// Opens the edit dialog on `channel_id`, for stories and tests.
    #[cfg(feature = "stories")]
    pub(crate) fn open_edit(
        &mut self,
        channel_id: &str,
        permissions: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_edit(channel_id.to_owned(), window, cx);
        if permissions && let Some(editing) = self.editing.as_mut() {
            editing.tab = EditTab::Permissions;
        }
    }

    #[cfg(feature = "stories")]
    pub(crate) fn open_delete(&mut self, channel_id: &str) {
        self.deleting = Some(channel_id.to_owned());
    }

    /// Fills the edit dialog's name, for tests.
    #[cfg(test)]
    pub(crate) fn set_edit_name(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.to_owned();
        self.edit_name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        cx.notify();
    }

    /// The slow mode field, for tests.
    #[cfg(test)]
    pub(crate) fn edit_slowmode_select(&self) -> Entity<SelectState<Vec<SharedString>>> {
        self.edit_slowmode.clone()
    }

    /// The row and label of `seconds` in the slow mode field's choices, for tests.
    #[cfg(test)]
    pub(crate) fn edit_slowmode_option(&self, seconds: u32) -> Option<(usize, SharedString)> {
        let editing = self.editing.as_ref()?;
        let (row, (_, label)) = editing
            .slowmode_options
            .iter()
            .enumerate()
            .find(|(_, (value, _))| *value == seconds)?;
        Some((row, SharedString::from(label.clone())))
    }

    /// The slow mode choice the field shows, for tests.
    #[cfg(test)]
    pub(crate) fn edit_slowmode_selected(&self, cx: &App) -> Option<u32> {
        let editing = self.editing.as_ref()?;
        let row = self.edit_slowmode.read(cx).selected_index(cx)?.row;
        editing
            .slowmode_options
            .get(row)
            .map(|(seconds, _)| *seconds)
    }

    /// The slow mode values the field offers, for tests.
    #[cfg(test)]
    pub(crate) fn edit_slowmode_values(&self) -> Vec<u32> {
        self.editing
            .as_ref()
            .map(|editing| {
                editing
                    .slowmode_options
                    .iter()
                    .map(|(seconds, _)| *seconds)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn send(&mut self, action: AdminAction, event: ChannelsEvent, cx: &mut Context<Self>) {
        self.pending.push(Pending::new(action, &self.op));
        cx.emit(event);
        cx.notify();
    }

    fn create_action() -> AdminAction {
        act(AdminActionKind::CreateChannel, None)
    }

    /// A move is on its way: the web moves one channel at a time.
    fn moving(&self) -> bool {
        running_of(&self.op, &[AdminActionKind::MoveChannel])
            .next()
            .is_some()
    }

    fn start_edit(&mut self, channel_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(channel) = self.channels.iter().find(|c| c.id == channel_id) else {
            return;
        };
        let name = channel.name.clone();
        let kind = channel.kind;
        let stored = channel.slowmode_seconds;
        self.edit_name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        let choices: Vec<(u32, String)> = if kind == ChannelKind::Voice {
            Vec::new()
        } else {
            edit_slowmode_choices(stored, None)
        };
        let row = choices.iter().position(|(seconds, _)| *seconds == stored);
        let labels = slowmode_labels(&choices);
        self.edit_slowmode.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(row.map(|row| IndexPath::default().row(row)), window, cx);
        });
        let bitrate = channel_bitrate_of(&self.channels, &channel_id);
        let bitrate_options = voice_bitrate_options(&[bitrate]);
        self.set_bitrate_items(&bitrate_options, bitrate, window, cx);
        self.editing = Some(Editing {
            bitrate_stored: bitrate,
            bitrate_picked: None,
            bitrate_options,
            channel_id: channel_id.clone(),
            tab: EditTab::General,
            tried: false,
            slowmode_stored: stored,
            slowmode_picked: None,
            slowmode_options: choices,
        });
        self.webhooks = WebhooksView {
            channel_id: channel_id.clone(),
            ..WebhooksView::default()
        };
        self.webhook_tried = false;
        cx.emit(ChannelsEvent::OpenEdit { channel_id });
        cx.notify();
    }

    /// Keeps the slow mode select in step with the channel's stored value: an untouched choice
    /// follows it, while a picked one is kept and the stored value stays listed.
    fn sync_edit_slowmode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let Some(channel) = self.channels.iter().find(|c| c.id == editing.channel_id) else {
            return;
        };
        if channel.kind == ChannelKind::Voice {
            editing.slowmode_picked = None;
            return;
        }
        let stored = channel.slowmode_seconds;
        let choices = edit_slowmode_choices(stored, editing.slowmode_picked);
        if editing.slowmode_stored == stored && editing.slowmode_options == choices {
            return;
        }
        let chosen = editing.slowmode_picked.unwrap_or(stored);
        editing.slowmode_stored = stored;
        editing.slowmode_options = choices.clone();
        let row = choices.iter().position(|(seconds, _)| *seconds == chosen);
        let labels = slowmode_labels(&choices);
        self.edit_slowmode.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(row.map(|row| IndexPath::default().row(row)), window, cx);
        });
    }

    fn set_bitrate_items(
        &self,
        options: &[(Option<u32>, String)],
        chosen: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let labels: Vec<SharedString> = options
            .iter()
            .map(|(_, label)| SharedString::from(label.clone()))
            .collect();
        let row = options.iter().position(|(kbps, _)| *kbps == chosen);
        self.edit_bitrate.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(row.map(|row| IndexPath::default().row(row)), window, cx);
        });
    }

    /// As [`Self::sync_edit_slowmode`], for a voice channel's bitrate.
    fn sync_edit_bitrate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let stored = channel_bitrate_of(&self.channels, &editing.channel_id);
        let options = voice_bitrate_options(&[stored, editing.bitrate_picked.flatten()]);
        if editing.bitrate_stored == stored && editing.bitrate_options == options {
            return;
        }
        let chosen = editing.bitrate_picked.unwrap_or(stored);
        editing.bitrate_stored = stored;
        editing.bitrate_options = options.clone();
        self.set_bitrate_items(&options, chosen, window, cx);
    }

    fn close_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            cx.emit(ChannelsEvent::CloseEdit);
        }
        cx.notify();
    }

    pub(crate) fn submit_create(&mut self, cx: &mut Context<Self>) {
        if !self.caps.create_channel || running(&self.op, &Self::create_action()) {
            return;
        }
        self.create_tried = true;
        let name = self.create_name.read(cx).value().trim().to_owned();
        if check_channel_name(&name).is_err() {
            cx.notify();
            return;
        }
        let draft = ChannelDraft {
            name,
            kind: self.create_kind,
            is_private: self.create_private,
            slowmode_seconds: 0,
            voice_bitrate_kbps: None,
        };
        self.send(Self::create_action(), ChannelsEvent::Create(draft), cx);
    }

    pub(crate) fn submit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        if !self.caps.update_channel {
            return;
        }
        editing.tried = true;
        let picked_slowmode = editing.slowmode_picked;
        let picked_bitrate = editing.bitrate_picked;
        let channel_id = editing.channel_id.clone();
        let name = self.edit_name.read(cx).value().trim().to_owned();
        let Some(channel) = self.channels.iter().find(|c| c.id == channel_id) else {
            return;
        };
        if check_channel_name(&name).is_err() {
            cx.notify();
            return;
        }
        // The kind is fixed; privacy is changed on the Permissions tab.
        let slowmode_seconds = if channel.kind == ChannelKind::Voice {
            channel.slowmode_seconds
        } else {
            picked_slowmode.unwrap_or(channel.slowmode_seconds)
        };
        let draft = ChannelDraft {
            name,
            kind: channel.kind,
            is_private: channel.is_private,
            slowmode_seconds,
            voice_bitrate_kbps: picked_bitrate.unwrap_or(channel.voice_bitrate_kbps),
        };
        self.send(
            act(AdminActionKind::UpdateChannel, Some(&channel_id)),
            ChannelsEvent::Update { channel_id, draft },
            cx,
        );
    }

    pub(crate) fn submit_webhook(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let create = act(AdminActionKind::CreateWebhook, None);
        if !self.caps.manage_webhooks || running(&self.webhooks.op, &create) {
            return;
        }
        self.webhook_tried = true;
        let name = self.webhook_name.read(cx).value().trim().to_owned();
        if check_webhook_name(&name).is_err() {
            cx.notify();
            return;
        }
        let avatar = self.webhook_avatar.read(cx).value().trim().to_owned();
        self.webhook_pending
            .push(Pending::new(create, &self.webhooks.op));
        cx.emit(ChannelsEvent::CreateWebhook {
            channel_id: editing.channel_id.clone(),
            name,
            avatar_url: (!avatar.is_empty()).then_some(avatar),
        });
        cx.notify();
    }

    fn group(&self, kind: ChannelKind) -> Vec<ChannelRow> {
        let mut rows: Vec<_> = self
            .channels
            .iter()
            .filter(|channel| match kind {
                ChannelKind::Voice => channel.kind == ChannelKind::Voice,
                _ => channel.kind != ChannelKind::Voice,
            })
            .cloned()
            .collect();
        rows.sort_by_key(|channel| channel.position);
        rows
    }

    fn channel_row(
        &self,
        channel: &ChannelRow,
        first: bool,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let moving = self.moving();
        let delete_action = act(AdminActionKind::DeleteChannel, Some(&channel.id));
        let move_action = act(AdminActionKind::MoveChannel, Some(&channel.id));
        let deleting_this = running(&self.op, &delete_action);
        let this_busy = deleting_this || running(&self.op, &move_action);
        // This row's own failure: its delete's, else its move's.
        let row_error = failure(&self.op, &delete_action)
            .or_else(|| failure(&self.op, &move_action))
            .map(|error| error.line().to_owned());
        let update_locked = (!self.caps.update_channel).then(|| needs("Edit channels"));
        let delete_locked = (!self.caps.delete_channel).then(|| needs("Delete channels"));
        let show_delete = channel.name != GENERAL_CHANNEL;
        let id = channel.id.clone();
        let (up, down, edit, delete) = (id.clone(), id.clone(), id.clone(), id.clone());
        let icon = if channel.kind == ChannelKind::Voice {
            LoungeIcon::Volume2
        } else {
            LoungeIcon::Hash
        };
        let preset = preset_label(channel.preset)
            .map(|label| tone_chip(label, crate::kit::PillTone::Accent));
        let row = settings_row(
            SharedString::from(format!("channel-row-{id}")),
            channel.name.clone(),
            cx,
        )
        .child(tipped_mark(
            SharedString::from(format!("channel-kind-{id}")),
            design_icon(icon, 20., sem.role.text_secondary),
            if channel.kind == ChannelKind::Voice {
                "Voice channel"
            } else {
                "Text channel"
            },
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing(1.))
                .child(
                    text(Variant::Body2, channel.name.clone())
                        .font_weight(FontWeight(500.))
                        .min_w_0()
                        .truncate()
                        .text_color(sem.role.text),
                )
                .when(channel.is_private, |names| {
                    names.child(tone_chip("Private", crate::kit::PillTone::Warning))
                })
                .children(preset),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .when(this_busy, |actions| {
                    actions.child(
                        crate::kit::Spinner::new(SharedString::from(format!("channel-busy-{id}")))
                            .size(crate::kit::IconSize::Md),
                    )
                })
                .child(action_icon(
                    format!("channel-up-{id}"),
                    LoungeIcon::ArrowUp,
                    format!("Move {} up", channel.name),
                    update_locked.clone(),
                    first || moving,
                    None,
                    cx.listener(move |tab, _, _, cx| {
                        tab.send(
                            act(AdminActionKind::MoveChannel, Some(&up)),
                            ChannelsEvent::Move {
                                channel_id: up.clone(),
                                direction: ChannelMove::Up,
                            },
                            cx,
                        )
                    }),
                ))
                .child(action_icon(
                    format!("channel-down-{id}"),
                    LoungeIcon::ArrowDown,
                    format!("Move {} down", channel.name),
                    update_locked.clone(),
                    last || moving,
                    None,
                    cx.listener(move |tab, _, _, cx| {
                        tab.send(
                            act(AdminActionKind::MoveChannel, Some(&down)),
                            ChannelsEvent::Move {
                                channel_id: down.clone(),
                                direction: ChannelMove::Down,
                            },
                            cx,
                        )
                    }),
                ))
                .child(action_icon(
                    format!("channel-edit-{id}"),
                    LoungeIcon::Pencil,
                    format!("Edit {}", channel.name),
                    update_locked,
                    false,
                    Some(IconButtonVariant::Soft),
                    cx.listener(move |tab, _, window, cx| tab.start_edit(edit.clone(), window, cx)),
                ))
                .when(show_delete, |actions| {
                    actions.child(action_icon(
                        format!("channel-delete-{id}"),
                        LoungeIcon::Trash2,
                        format!("Delete {}", channel.name),
                        delete_locked,
                        deleting_this,
                        Some(IconButtonVariant::Danger),
                        cx.listener(move |tab, _, _, cx| {
                            tab.deleting = Some(delete.clone());
                            cx.notify();
                        }),
                    ))
                })
                // `general` has none: its place stays empty, so the buttons line up down the list.
                .when(!show_delete, |actions| {
                    actions.child(
                        div()
                            .flex_shrink_0()
                            .size(px(crate::kit::ControlSize::Sm.height())),
                    )
                }),
        );
        match row_error {
            None => row.into_any_element(),
            Some(message) => div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(row)
                .child(
                    div()
                        .id(SharedString::from(format!("channel-error-{id}")))
                        .test_support()
                        .role(Role::Alert)
                        .aria_label(SharedString::from(message.clone()))
                        .px(spacing(1.5))
                        .child(super::common::field_error(message, cx)),
                )
                .into_any_element(),
        }
    }

    fn group_card(&self, kind: ChannelKind, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.group(kind);
        let (title, key) = match kind {
            ChannelKind::Voice => ("Voice Channels", "voice"),
            _ => ("Text Channels", "text"),
        };
        let count = rows.len();
        let body: AnyElement = if rows.is_empty() {
            empty_line(
                match kind {
                    ChannelKind::Voice => "No voice channels yet",
                    _ => "No text channels yet",
                },
                cx,
            )
            .into_any_element()
        } else {
            let items: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(index, channel)| {
                    self.channel_row(channel, index == 0, index + 1 == count, cx)
                })
                .collect();
            list(SharedString::from(format!("channels-{key}")), title)
                .children(items)
                .into_any_element()
        };
        settings_group(format!("{title} ({count})"), body, cx).into_any_element()
    }

    fn create_dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let sem = cx.sem().clone();
        let busy = running(&self.op, &Self::create_action());
        let create_error = failure(&self.op, &Self::create_action()).cloned();
        let name_error = check_channel_name(&self.create_name.read(cx).value())
            .err()
            .filter(|_| self.create_tried);
        let mut name = TextField::new("channel-create-name", &self.create_name, "Channel Name")
            .placeholder("general, announcements, etc.")
            .required(true)
            .disabled(busy)
            .error(name_error.is_some());
        if let Some(error) = name_error {
            name = name.helper(error);
        }
        let kind_items = [ChannelKind::Text, ChannelKind::Voice]
            .into_iter()
            .map(|kind| {
                let key = if kind == ChannelKind::Voice {
                    "voice"
                } else {
                    "text"
                };
                TabItem::new(kind_label(kind))
                    .id(format!("channel-create-kind-{key}"))
                    .disabled(busy)
            })
            .collect();
        let chosen_kind = usize::from(self.create_kind == ChannelKind::Voice);
        let kinds = div().flex().child(
            Tabs::items("channel-create-kind", kind_items, chosen_kind)
                .segmented()
                .on_select({
                    let view = cx.weak_entity();
                    move |index, _, cx| {
                        view.update(cx, |tab, cx| {
                            tab.create_kind = if index == 1 {
                                ChannelKind::Voice
                            } else {
                                ChannelKind::Text
                            };
                            cx.notify();
                        })
                        .ok();
                    }
                }),
        );
        let private = self.create_private;
        let toggle = cx.weak_entity();
        let close = cx.weak_entity();
        let cancel = cx.weak_entity();
        let submit = cx.weak_entity();
        Dialog::new("create-new-channel-dialog", "Create New Channel")
            .width(480.)
            .body(
                div()
                    .pt(spacing(1.))
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .children(server_error(create_error.as_ref()))
                    .child(name)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(spacing(1.))
                            .child(
                                text(Variant::Caption, "Channel Type")
                                    .text_color(sem.role.text_secondary),
                            )
                            .child(kinds),
                    )
                    .child(private_switch(
                        "channel-create-private",
                        private,
                        "Only members you add can see it.",
                        busy,
                        move |on, _, cx| {
                            toggle
                                .update(cx, |tab, cx| {
                                    tab.create_private = on;
                                    cx.notify();
                                })
                                .ok();
                        },
                    )),
            )
            .action(
                Button::new("channel-create-cancel", "Cancel")
                    .ghost()
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        cancel
                            .update(cx, |tab, cx| {
                                tab.creating = false;
                                cx.notify();
                            })
                            .ok();
                    }),
            )
            .action(
                Button::new("channel-create-submit", "Create Channel")
                    .primary()
                    .loading(busy)
                    .disabled(self.create_name.read(cx).value().trim().is_empty())
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |tab, cx| tab.submit_create(cx)).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |tab, cx| {
                        if !running(&tab.op, &Self::create_action()) {
                            tab.creating = false;
                            cx.notify();
                        }
                    })
                    .ok();
            })
    }

    fn webhooks_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        if !self.caps.manage_webhooks {
            return div()
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .child(text(Variant::Subtitle1, "Webhooks").text_color(sem.role.text))
                .child(locked_note("webhooks-locked", needs("Manage webhooks"), cx))
                .into_any_element();
        }
        let create = act(AdminActionKind::CreateWebhook, None);
        let creating = running(&self.webhooks.op, &create);
        let create_error = failure(&self.webhooks.op, &create).cloned();
        let name_error = check_webhook_name(&self.webhook_name.read(cx).value())
            .err()
            .filter(|_| self.webhook_tried);
        let mut name = TextField::new("webhook-name", &self.webhook_name, "Name")
            .placeholder("CI Bot")
            .disabled(creating)
            .error(name_error.is_some());
        if let Some(error) = name_error {
            name = name.helper(error);
        }
        let form = div()
            .flex()
            .flex_col()
            .gap(spacing(1.5))
            .child(name)
            .child(
                TextField::new(
                    "webhook-avatar",
                    &self.webhook_avatar,
                    "Avatar URL (optional)",
                )
                .placeholder("https://example.com/avatar.png")
                .disabled(creating),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("webhook-create", "Create Webhook")
                        .primary()
                        .start_icon(LoungeIcon::Plus)
                        .loading(creating)
                        .disabled(self.webhook_name.read(cx).value().trim().is_empty())
                        .on_click(cx.listener(|tab, _, _, cx| tab.submit_webhook(cx))),
                ),
            );
        let listing: AnyElement = match &self.webhooks.state {
            LoadState::Loading => loading_rows("webhooks-loading", "Loading webhooks", 2),
            LoadState::Failed { .. } => error_block(
                "webhooks-retry",
                "Failed to load webhooks",
                "Please try again.",
                cx.listener(|_, _, _, cx| cx.emit(ChannelsEvent::RetryWebhooks)),
                cx,
            ),
            LoadState::Ready if self.webhooks.webhooks.is_empty() => {
                empty_line("No webhooks yet", cx).into_any_element()
            }
            LoadState::Ready => {
                let rows: Vec<_> = self
                    .webhooks
                    .webhooks
                    .iter()
                    .map(|hook| {
                        let id = hook.id.clone();
                        let delete = act(AdminActionKind::DeleteWebhook, Some(&hook.id));
                        let busy = running(&self.webhooks.op, &delete);
                        let delete_error = failure(&self.webhooks.op, &delete)
                            .map(|error| error.line().to_owned());
                        settings_row(
                            SharedString::from(format!("webhook-{id}")),
                            hook.name.clone(),
                            cx,
                        )
                        .child(design_icon(LoungeIcon::Link, 20., sem.role.text_secondary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    text(Variant::Body2, hook.name.clone())
                                        .truncate()
                                        .text_color(sem.role.text),
                                )
                                .child(
                                    text(
                                        Variant::Caption,
                                        format!(
                                            "Created {}",
                                            date_label(&self.time, hook.created_at_ms)
                                        ),
                                    )
                                    .text_color(sem.role.text_secondary),
                                )
                                .children(
                                    delete_error
                                        .map(|message| super::common::field_error(message, cx)),
                                ),
                        )
                        .child(action_icon(
                            format!("webhook-delete-{id}"),
                            LoungeIcon::Trash2,
                            format!("Delete webhook {}", hook.name),
                            None,
                            busy,
                            Some(IconButtonVariant::Danger),
                            cx.listener(move |tab, _, _, cx| {
                                tab.deleting_webhook = Some(id.clone());
                                cx.notify();
                            }),
                        ))
                        .into_any_element()
                    })
                    .collect();
                list("webhooks-list", "Webhooks")
                    .children(rows)
                    .into_any_element()
            }
        };
        div()
            .id("webhooks")
            .test_support()
            .role(Role::Group)
            .aria_label("Webhooks")
            .flex()
            .flex_col()
            .gap(spacing(1.5))
            .child(text(Variant::Subtitle1, "Webhooks").text_color(sem.role.text))
            .child(
                text(
                    Variant::Caption,
                    "Let other services post messages to this channel.",
                )
                .text_color(sem.role.text_secondary),
            )
            .children(server_error(create_error.as_ref()))
            .child(form)
            .child(listing)
            .into_any_element()
    }

    fn edit_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Dialog> {
        let editing = self.editing.as_ref()?;
        let channel = self
            .channels
            .iter()
            .find(|c| c.id == editing.channel_id)?
            .clone();
        let update = act(AdminActionKind::UpdateChannel, Some(&channel.id));
        let busy = running(&self.op, &update);
        let update_error = failure(&self.op, &update).cloned();
        let can_permissions = self.caps.manage_channel_permissions;
        let tab = if can_permissions {
            editing.tab
        } else {
            EditTab::General
        };
        let tabs = can_permissions.then(|| {
            div().flex().pb(spacing(1.)).child(
                Tabs::items(
                    "channel-edit-tab",
                    vec![
                        TabItem::new("General").id("channel-edit-tab-general"),
                        TabItem::new("Permissions").id("channel-edit-tab-permissions"),
                    ],
                    usize::from(tab == EditTab::Permissions),
                )
                .segmented()
                .on_select({
                    let view = cx.weak_entity();
                    move |index, _, cx| {
                        view.update(cx, |tab, cx| {
                            if let Some(editing) = tab.editing.as_mut() {
                                editing.tab = if index == 1 {
                                    EditTab::Permissions
                                } else {
                                    EditTab::General
                                };
                            }
                            cx.notify();
                        })
                        .ok();
                    }
                }),
            )
        });
        let close = cx.weak_entity();
        let cancel = cx.weak_entity();
        let submit = cx.weak_entity();
        let narrow = phone(window);
        let mut dialog = Dialog::new(
            "edit-channel-dialog",
            format!("Edit Channel: {}", channel.name),
        )
        .width(600.);
        let body = div()
            .id("channel-edit-body")
            .max_h(edit_body_height(window, narrow))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .children(tabs);
        if tab == EditTab::Permissions {
            let slot: AnyElement = match &self.permissions_slot {
                Some(view) => view.clone().into_any_element(),
                None => empty_line("Not available yet.", cx).into_any_element(),
            };
            dialog = dialog.body(body.child(slot)).action(
                Button::new("channel-edit-close", "Close")
                    .ghost()
                    .on_click(move |_, _, cx| {
                        cancel.update(cx, |tab, cx| tab.close_edit(cx)).ok();
                    }),
            );
        } else {
            let name_error = check_channel_name(&self.edit_name.read(cx).value())
                .err()
                .filter(|_| editing.tried);
            let mut name = TextField::new("channel-edit-name", &self.edit_name, "Channel Name")
                .required(true)
                .disabled(busy)
                .error(name_error.is_some());
            if let Some(error) = name_error {
                name = name.helper(error);
            }
            let slowmode = (channel.kind != ChannelKind::Voice).then(|| {
                SelectField::new("channel-edit-slowmode", &self.edit_slowmode, "Slow mode")
                    .helper(SLOWMODE_HELPER)
                    .disabled(busy || !self.caps.update_channel)
            });
            let bitrate =
                (channel.kind == ChannelKind::Voice && self.bitrate_supported).then(|| {
                    let chosen = editing.bitrate_picked.unwrap_or(editing.bitrate_stored);
                    SelectField::new(
                        "channel-edit-bitrate",
                        &self.edit_bitrate,
                        VOICE_BITRATE_LABEL,
                    )
                    .helper(voice_bitrate_help(chosen))
                    .disabled(busy || !self.caps.update_channel)
                });
            let webhooks = (channel.kind != ChannelKind::Voice).then(|| self.webhooks_section(cx));
            dialog = dialog
                .body(
                    body.pt(spacing(1.))
                        .children(server_error(update_error.as_ref()))
                        .child(name)
                        .children(slowmode)
                        .children(bitrate)
                        .children(webhooks),
                )
                .action(
                    Button::new("channel-edit-cancel", "Cancel")
                        .ghost()
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            cancel.update(cx, |tab, cx| tab.close_edit(cx)).ok();
                        }),
                )
                .action(
                    Button::new("channel-edit-submit", "Update Channel")
                        .primary()
                        .loading(busy)
                        .disabled(self.edit_name.read(cx).value().trim().is_empty())
                        .on_click(move |_, _, cx| {
                            submit.update(cx, |tab, cx| tab.submit_edit(cx)).ok();
                        }),
                );
        }
        Some(dialog.on_close(move |_, cx| {
            close
                .update(cx, |tab, cx| {
                    if tab.created.is_none() && tab.deleting_webhook.is_none() {
                        tab.close_edit(cx)
                    }
                })
                .ok();
        }))
    }

    fn created_dialog(&self, cx: &mut Context<Self>) -> Option<Dialog> {
        let created = self.created.as_ref()?;
        let sem = cx.sem().clone();
        let url = created.url.clone();
        let done = cx.weak_entity();
        let close = cx.weak_entity();
        let copy = cx.weak_entity();
        Some(
            Dialog::new("webhook-created-dialog", "Webhook Created")
                .width(520.)
                .body(
                    div()
                        .flex()
                        .flex_col()
                        .gap(spacing(1.5))
                        .child(Alert::new("community-settings-channels-alert", 
                            Severity::Warning,
                            "Copy this URL now \u{2014} for security, you won't be able to see it again.",
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(spacing(1.))
                                .p(spacing(1.))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .border_color(sem.role.hairline)
                                .bg(sem.role.ground)
                                .child(
                                    div()
                                        .id("webhook-url")
                                        .test_support()
                                        .role(Role::Status)
                                        .aria_label(SharedString::from(url.clone()))
                                        .flex_1()
                                        .min_w_0()
                                        .child(mono(url.clone(), cx)),
                                )
                                .child(
                                    IconButton::new("webhook-copy", LoungeIcon::Copy, "Copy webhook URL")
                                        .small()
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                                            copy.update(cx, |tab, cx| {
                                                tab.copied = true;
                                                cx.notify();
                                            })
                                            .ok();
                                        }),
                                ),
                        )
                        .when(self.copied, |col| {
                            col.child(
                                div()
                                    .id("webhook-copied")
                                    .test_support()
                                    .role(Role::Status)
                                    .child(text(Variant::Caption, "Copied to clipboard.").text_color(sem.role.positive)),
                            )
                        }),
                )
                .action(Button::new("webhook-created-done", "Done").primary().on_click(
                    move |_, _, cx| {
                        done.update(cx, |tab, cx| {
                            tab.created = None;
                            cx.notify();
                        })
                        .ok();
                    },
                ))
                .on_close(move |_, cx| {
                    close
                        .update(cx, |tab, cx| {
                            tab.created = None;
                            cx.notify();
                        })
                        .ok();
                }),
        )
    }

    fn confirm_dialogs(&self, cx: &mut Context<Self>) -> Vec<Dialog> {
        let mut dialogs = Vec::new();
        if let Some(channel) = self
            .deleting
            .as_ref()
            .and_then(|id| self.channels.iter().find(|c| c.id == *id))
        {
            let id = channel.id.clone();
            let confirm = cx.weak_entity();
            let cancel = cx.weak_entity();
            dialogs.push(
                Confirm {
                    id: "channel-delete",
                    title: "Delete Channel",
                    message: format!(
                        "Are you sure you want to delete the channel \u{201c}{}\u{201d}? This action cannot be undone and all messages in this channel will be permanently lost.",
                        channel.name
                    ),
                    confirm: "Delete Channel",
                    busy: false,
                }
                .dialog(
                    move |_, cx| {
                        confirm
                            .update(cx, |tab, cx| {
                                tab.deleting = None;
                                let allowed = tab
                                    .channels
                                    .iter()
                                    .find(|c| c.id == id)
                                    .is_some_and(|c| can_delete_channel(&c.name, &tab.caps));
                                if allowed {
                                    tab.send(
                                        act(AdminActionKind::DeleteChannel, Some(&id)),
                                        ChannelsEvent::Delete { channel_id: id.clone() },
                                        cx,
                                    );
                                } else {
                                    cx.notify();
                                }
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
                ),
            );
        }
        if let (Some(webhook_id), Some(editing)) =
            (self.deleting_webhook.clone(), self.editing.as_ref())
        {
            let name = self
                .webhooks
                .webhooks
                .iter()
                .find(|hook| hook.id == webhook_id)
                .map(|hook| hook.name.clone())
                .unwrap_or_default();
            let channel_id = editing.channel_id.clone();
            let confirm = cx.weak_entity();
            let cancel = cx.weak_entity();
            dialogs.push(
                Confirm {
                    id: "webhook-delete",
                    title: "Delete Webhook",
                    message: format!(
                        "Delete the webhook \u{201c}{name}\u{201d}? Anything posting to its URL will stop working."
                    ),
                    confirm: "Delete",
                    busy: false,
                }
                .dialog(
                    move |_, cx| {
                        confirm
                            .update(cx, |tab, cx| {
                                tab.deleting_webhook = None;
                                let action =
                                    act(AdminActionKind::DeleteWebhook, Some(&webhook_id));
                                tab.webhook_pending
                                    .push(Pending::new(action, &tab.webhooks.op));
                                cx.emit(ChannelsEvent::DeleteWebhook {
                                    channel_id: channel_id.clone(),
                                    webhook_id: webhook_id.clone(),
                                });
                                cx.notify();
                            })
                            .ok();
                    },
                    move |_, cx| {
                        cancel
                            .update(cx, |tab, cx| {
                                tab.deleting_webhook = None;
                                cx.notify();
                            })
                            .ok();
                    },
                    cx,
                ),
            );
        }
        dialogs
    }
}

impl Render for ChannelsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_edit_slowmode(window, cx);
        self.sync_edit_bitrate(window, cx);
        let create_locked = (!self.caps.create_channel).then(|| needs("Create channels"));
        let create = locked_button(
            Button::new("channel-create", "Create Channel")
                .primary()
                .start_icon(LoungeIcon::Plus)
                .on_click(cx.listener(|tab, _, window, cx| {
                    tab.creating = true;
                    tab.create_tried = false;
                    tab.create_kind = ChannelKind::Text;
                    tab.create_private = false;
                    tab.create_name
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                })),
            "channel-create-locked",
            create_locked,
            cx,
        );
        let body: AnyElement = match &self.state {
            LoadState::Loading => loading_rows("channels-loading", "Loading channels", 5),
            LoadState::Failed { .. } => error_block(
                "channels-retry",
                "Failed to load channels",
                "Please try again.",
                cx.listener(|_, _, _, cx| cx.emit(ChannelsEvent::Retry)),
                cx,
            ),
            LoadState::Ready => {
                let text_card = self.group_card(ChannelKind::Text, cx);
                let voice_card = self.group_card(ChannelKind::Voice, cx);
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(3.))
                    .child(text_card)
                    .child(voice_card)
                    .into_any_element()
            }
        };
        let mut overlays: Vec<AnyElement> = Vec::new();
        if self.creating {
            overlays.push(self.create_dialog(cx).into_any_element());
        }
        if let Some(dialog) = self.edit_dialog(window, cx) {
            overlays.push(dialog.into_any_element());
        }
        for dialog in self.confirm_dialogs(cx) {
            overlays.push(dialog.into_any_element());
        }
        if let Some(dialog) = self.created_dialog(cx) {
            overlays.push(dialog.into_any_element());
        }
        div()
            .relative()
            .size_full()
            .child(settings_page(
                "community-channels",
                "Channels",
                None,
                vec![create],
                body,
                window,
                cx,
            ))
            .children(overlays)
    }
}

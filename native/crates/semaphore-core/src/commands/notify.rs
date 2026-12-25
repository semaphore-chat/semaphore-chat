//! Notifications: the centre, settings, per-channel levels, the tray badge, and the decision to
//! raise an OS notification (`CoreEvent::Notify`, rules in [`crate::notify`]). Unit W2-core.
//!
//! The server keeps a few changes quiet, so core reads again after them: `read-all`, `dismiss`,
//! and the notifications a conversation's read mark reads (`markAsRead` marks a channel's or DM's
//! mentions and messages read with no `notificationRead`). Only a single mark-read is announced.
//!
//! Optimistic changes (mark read, settings, a channel's level) are overlays on what the server last
//! said: a view shows the cache with the overlays on top. A change that fails drops only its own
//! overlay, so it puts back only the fields it wrote, and only where no later change covers them.
//! Each overlay carries its change number; an answer for a change that isn't the newest for its
//! field leaves the overlay to the newer one. Every answer is dropped once the session it began in
//! has ended (`State::session_epoch`).

use crate::cache::{CacheValue, NotificationPages, QueryKey, keys};
use crate::client::{Core, Effect, State};
use crate::commands::queries::route_missing;
use crate::model::{
    ChannelNotifyLevelView, Conversation, FriendRequestAlert, LoadState, MessageLink,
    NotificationKind, NotificationList, NotificationRow, NotificationSettings,
    NotificationSettingsPatch, NotificationSettingsView, NotifyLevel, NotifySound, OsNotification,
    UserView, ViewKey,
};
use crate::notify::{NotifyInput, Verdict, decide, friend_request_skip};
use crate::platform::{CoreError, CoreEvent, ReadMark};
use crate::resync::unavailable;
use crate::retry::RetryClass;
use crate::store::{channel_ref, span_input};
use crate::text::spans_to_text;
use semaphore_wire::enums::{NotificationLevel, NotificationSoundType, NotificationType};
use semaphore_wire::types as wire;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

/// A page of the notification centre, the web's default.
pub const NOTIFICATION_PAGE: u64 = 50;
/// The most the server sends in one page.
const MAX_PAGE: u64 = 100;
/// How many raised notification ids are remembered, to raise each once.
const RAISED_KEPT: usize = 256;
/// How long an OS notification's body gets.
const BODY_CHARS: usize = 200;
/// How much of a sender's name a friend request alert shows.
const NAME_CHARS: usize = 64;
const FRIEND_REQUEST_BODY: &str = "Sent you a friend request";

/// What W2's commands keep between calls. Forgotten at sign-out.
#[derive(Debug, Default)]
pub(crate) struct W2State {
    /// Notifications shown read before the server agreed, by id: the change, and whether a
    /// `notificationRead` for it arrived meanwhile (the server has spoken: no rollback).
    pending_reads: HashMap<String, PendingRead>,
    /// A mark-all on its way: the badge and the count show 0 meanwhile.
    pub(crate) all_read_pending: Option<u64>,
    /// Settings changes on their way, oldest first.
    settings_overlays: Vec<(u64, NotificationSettingsPatch)>,
    /// A channel level change on its way, by channel: the change and the level shown.
    level_overlays: HashMap<String, (u64, Option<NotifyLevel>)>,
    level_applied: HashMap<String, u64>,
    /// Level changes made here whose event hasn't come back yet: change, channel, level.
    level_unheard: Vec<(u64, String, Option<NotifyLevel>)>,
    /// The community whose channels' levels are loading, and which load it is.
    levels_loading: Option<(String, u64)>,
    levels_loads: u64,
    /// Connection gaps so far: levels asked for before one are asked for again.
    pub(crate) level_gaps: u64,
    /// The server has no route for all the levels (until the next gap).
    pub(crate) no_level_list: bool,
    /// A next page of notifications is on its way.
    more_loading: bool,
    /// Notification ids raised lately, oldest first.
    raised: VecDeque<String>,
    /// Friend requests with an alert raised here, by friendship id (`raised` keeps them to one
    /// each).
    pub(crate) friend_alerts: HashSet<String>,
    /// Friend requests seen answered or withdrawn lately: a late alert for one is dropped.
    friend_ended: VecDeque<String>,
    /// Alerts that arrived before the settings had.
    pub(crate) friend_waiting: Vec<wire::FriendRequestNotifyPayloadDto>,
    /// Tags with a notification up, so a read takes them down.
    pub(crate) raised_tags: HashSet<String>,
    /// What was last told to the server about idleness.
    pub idle: bool,
    /// The last read mark acted on. A DM's mark arrives twice (to this user, and to the group with
    /// this user's id), and the second must not read everything again.
    last_context_read: Option<(Conversation, String)>,
    /// Friendships with a change on its way, and which change.
    pub busy_friendships: HashMap<String, u64>,
    /// Users with a block or unblock on its way, and which change.
    pub busy_blocks: HashMap<String, u64>,
    /// Notification ids the auto-mark has tried this session. A failed one is dropped, so the
    /// next visit tries again.
    auto_read_attempted: HashSet<String>,
    /// Auto-marks on their way, so a redraw asks for nothing twice.
    auto_read_in_flight: HashSet<String>,
    /// `userOnline`/`userOffline` that came before the presence map, by user as `(online, idle)`,
    /// the latest winning: laid over the map when it arrives (an answer started before them is
    /// older than they are). Dropped on a disconnect, after which the next answer is newer than
    /// any of them.
    pub pending_presence: HashMap<String, (bool, bool)>,
    /// Outdated answers dropped in a row, by count query (`fetch_query`).
    pub dropped_counts: HashMap<QueryKey, u8>,
}

#[derive(Debug, Clone, Copy)]
struct PendingRead {
    change: u64,
    heard: bool,
}

pub(crate) fn level_from_wire(level: &str) -> NotifyLevel {
    match level {
        "all" => NotifyLevel::All,
        "none" => NotifyLevel::Muted,
        _ => NotifyLevel::Mentions,
    }
}

fn level_to_wire(level: NotifyLevel) -> NotificationLevel {
    match level {
        NotifyLevel::All => NotificationLevel::All,
        NotifyLevel::Mentions => NotificationLevel::Mentions,
        NotifyLevel::Muted => NotificationLevel::None,
    }
}

fn level_wire_str(level: NotifyLevel) -> &'static str {
    match level {
        NotifyLevel::All => "all",
        NotifyLevel::Mentions => "mentions",
        NotifyLevel::Muted => "none",
    }
}

fn sound_from_wire(sound: &str) -> NotifySound {
    match sound {
        "mention" => NotifySound::Mention,
        "dm" => NotifySound::Dm,
        _ => NotifySound::Default,
    }
}

fn sound_to_wire(sound: NotifySound) -> NotificationSoundType {
    match sound {
        NotifySound::Default => NotificationSoundType::Default,
        NotifySound::Mention => NotificationSoundType::Mention,
        NotifySound::Dm => NotificationSoundType::Dm,
    }
}

pub(crate) fn kind_from_wire(kind: &NotificationType) -> NotificationKind {
    match kind {
        NotificationType::UserMention => NotificationKind::Mention,
        NotificationType::SpecialMention => NotificationKind::MentionEveryone,
        NotificationType::DirectMessage => NotificationKind::DirectMessage,
        NotificationType::ThreadReply => NotificationKind::ThreadReply,
        // The wire contract: a type this build doesn't know is a channel message.
        _ => NotificationKind::ChannelMessage,
    }
}

fn settings_from_wire(dto: &wire::UserNotificationSettingsDto) -> NotificationSettings {
    NotificationSettings {
        desktop_enabled: dto.desktop_enabled,
        play_sound: dto.play_sound,
        sound: sound_from_wire(&dto.sound_type),
        dnd: dto.do_not_disturb,
        dnd_start: dto.dnd_start_time.clone(),
        dnd_end: dto.dnd_end_time.clone(),
        dnd_timezone: dto.dnd_timezone.clone(),
        default_level: level_from_wire(&dto.default_channel_level),
        dm_notifications: dto.dm_notifications,
        friend_requests: dto.friend_request_notifications,
    }
}

/// An empty string clears an optional text field.
fn text_field(value: &Option<String>) -> Option<Option<String>> {
    value
        .as_ref()
        .map(|text| Some(text.clone()).filter(|text| !text.is_empty()))
}

fn apply_patch(settings: &mut NotificationSettings, patch: &NotificationSettingsPatch) {
    if let Some(value) = patch.desktop_enabled {
        settings.desktop_enabled = value;
    }
    if let Some(value) = patch.play_sound {
        settings.play_sound = value;
    }
    if let Some(value) = patch.sound {
        settings.sound = value;
    }
    if let Some(value) = patch.dnd {
        settings.dnd = value;
    }
    if let Some(value) = text_field(&patch.dnd_start) {
        settings.dnd_start = value;
    }
    if let Some(value) = text_field(&patch.dnd_end) {
        settings.dnd_end = value;
    }
    if let Some(value) = text_field(&patch.dnd_timezone) {
        settings.dnd_timezone = value;
    }
    if let Some(value) = patch.default_level {
        settings.default_level = value;
    }
    if let Some(value) = patch.dm_notifications {
        settings.dm_notifications = value;
    }
    // A server without the setting keeps none.
    if let (Some(current), Some(value)) = (settings.friend_requests.as_mut(), patch.friend_requests)
    {
        *current = value;
    }
}

/// The request body: only the fields the patch sets, a cleared text field as `null`.
fn patch_body(patch: &NotificationSettingsPatch) -> Result<Value, CoreError> {
    let mut body = Map::new();
    let mut put = |name: &str, value: Value| {
        body.insert(name.to_owned(), value);
    };
    if let Some(value) = patch.desktop_enabled {
        put("desktopEnabled", json!(value));
    }
    if let Some(value) = patch.play_sound {
        put("playSound", json!(value));
    }
    if let Some(value) = patch.sound {
        put("soundType", json!(sound_to_wire(value).as_str()));
    }
    if let Some(value) = patch.dnd {
        put("doNotDisturb", json!(value));
    }
    for (name, field, time) in [
        ("dndStartTime", &patch.dnd_start, true),
        ("dndEndTime", &patch.dnd_end, true),
        ("dndTimezone", &patch.dnd_timezone, false),
    ] {
        match text_field(field) {
            None => {}
            Some(None) => put(name, Value::Null),
            Some(Some(text)) => {
                if time && crate::notify::parse_time(Some(&text)).is_none() {
                    return Err(CoreError::Failed {
                        message: format!("{name} must be HH:mm, not {text:?}"),
                    });
                }
                put(name, json!(text));
            }
        }
    }
    if let Some(value) = patch.default_level {
        put("defaultChannelLevel", json!(level_wire_str(value)));
    }
    if let Some(value) = patch.dm_notifications {
        put("dmNotifications", json!(value));
    }
    if let Some(value) = patch.friend_requests {
        put("friendRequestNotifications", json!(value));
    }
    Ok(Value::Object(body))
}

fn author_view(author: Option<&wire::NotificationAuthorDto>, author_id: &str) -> UserView {
    match author {
        Some(author) => UserView {
            id: author.id.clone(),
            username: author.username.clone(),
            display_name: author.display_name.clone(),
            avatar_file_id: author.avatar_url.clone(),
        },
        None => UserView {
            id: author_id.to_owned(),
            ..UserView::default()
        },
    }
}

fn spans_text(cache: &crate::cache::QueryCache, spans: &[wire::SpanDto]) -> String {
    let inputs: Vec<_> = spans.iter().map(span_input).collect();
    let channel_name = |id: &str| channel_ref(cache, id).map(|channel| channel.name);
    spans_to_text(&inputs, Some(&channel_name))
}

fn conversation_of(channel_id: &Option<String>, dm_id: &Option<String>) -> Option<Conversation> {
    match (channel_id, dm_id) {
        (Some(id), _) if !id.is_empty() => Some(Conversation::Channel { id: id.clone() }),
        (_, Some(id)) if !id.is_empty() => Some(Conversation::DirectMessage { id: id.clone() }),
        _ => None,
    }
}

/// One tag per conversation, so a newer notification replaces the older.
pub(crate) fn tag_for(conversation: &Conversation) -> Option<String> {
    match conversation {
        Conversation::Channel { id } => Some(format!("channel:{id}")),
        Conversation::DirectMessage { id } => Some(format!("dm:{id}")),
        Conversation::Thread { .. } => None,
    }
}

/// At most `graphemes` characters as a reader counts them, then `…`: an emoji of several code
/// points (a family, a flag, a skin tone) or a letter with its accent is never cut in two.
fn truncate(text: &str, graphemes: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut kept = text.graphemes(true);
    let mut out: String = kept.by_ref().take(graphemes).collect();
    if kept.next().is_some() {
        out.push('…');
    }
    out
}

/// The tag one friend request's alert is shown and taken down under, the server's
/// `friendRequestPushTag`.
pub(crate) fn friend_request_tag(friendship_id: &str) -> String {
    format!("friend-request:{friendship_id}")
}

/// A name as an alert shows it: no bidi controls, and no longer than `NAME_CHARS`.
fn alert_name(name: &str) -> String {
    truncate(crate::links::strip_bidi(name).trim(), NAME_CHARS)
}

/// The alert for a request, from the socket event or a push: the display name, else the
/// username, is all it says about the sender. `None` when neither is left to show.
pub(crate) fn friend_request_alert(
    friendship_id: &str,
    sender: UserView,
    sent_at_ms: i64,
) -> Option<FriendRequestAlert> {
    let title = sender
        .display_name
        .as_deref()
        .map(alert_name)
        .filter(|name| !name.is_empty())
        .or_else(|| Some(alert_name(&sender.username)).filter(|name| !name.is_empty()))?;
    Some(FriendRequestAlert {
        friendship_id: friendship_id.to_owned(),
        tag: friend_request_tag(friendship_id),
        title,
        body: FRIEND_REQUEST_BODY.to_owned(),
        sender,
        sent_at_ms,
    })
}

/// A push endpoint's host, for logs. Its path is the subscription's secret, so the endpoint is
/// never logged.
fn push_host(endpoint: &str) -> String {
    url::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "an unknown host".to_owned())
}

fn dm_title(group: &wire::DmGroupResponseDto, me_id: &str) -> Option<String> {
    if let Some(name) = group.name.as_ref().filter(|name| !name.is_empty()) {
        return Some(name.clone());
    }
    if !group.is_group {
        return None;
    }
    let names: Vec<String> = group
        .members
        .iter()
        .filter(|member| member.user_id != me_id)
        .map(|member| {
            member
                .user
                .display_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| member.user.username.clone())
        })
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

impl State {
    /// The settings in effect: the server's, or its defaults while they load, with changes on
    /// their way on top.
    pub(crate) fn effective_settings(&self) -> NotificationSettings {
        let mut settings = self
            .cache
            .notify_settings(&keys::op(keys::NOTIFY_SETTINGS))
            .map(settings_from_wire)
            .unwrap_or_default();
        for (_, patch) in &self.w2.settings_overlays {
            apply_patch(&mut settings, patch);
        }
        settings
    }

    /// [`Self::effective_settings`] as the rules for raising here read them: a device with its own
    /// switch has it in place of `desktopEnabled`.
    fn delivery_settings(&self) -> NotificationSettings {
        let mut settings = self.effective_settings();
        if let Some(on) = self.device_notifications {
            settings.desktop_enabled = on;
        }
        settings
    }

    fn text_channels(&self, community_id: &str) -> Vec<String> {
        self.cache
            .channels(&keys::scoped(keys::CHANNELS, community_id))
            .into_iter()
            .flatten()
            .filter(|channel| channel.type_ == semaphore_wire::enums::ChannelType::Text)
            .map(|channel| channel.id.clone())
            .collect()
    }

    /// Not known (or stale), and no read of its own on its way.
    fn level_wanted(&self, channel_id: &str) -> bool {
        let key = keys::scoped(keys::CHANNEL_LEVEL, channel_id);
        self.cache.get(&key).is_none_or(|entry| entry.stale) && !self.fetching.contains_key(&key)
    }

    /// The channels whose held level a gap left stale.
    fn stale_levels(&self) -> Vec<String> {
        self.cache
            .keys_with_op(keys::CHANNEL_LEVEL)
            .into_iter()
            .filter_map(|key| key.segments.get(1).cloned())
            .filter(|id| self.level_wanted(id))
            .collect()
    }

    /// Every channel a read of all the levels answers for.
    fn wanted_levels(&self) -> HashSet<String> {
        self.cache
            .keys_with_op(keys::CHANNELS)
            .into_iter()
            .filter_map(|key| key.segments.get(1).cloned())
            .flat_map(|community_id| self.text_channels(&community_id))
            .filter(|id| self.level_wanted(id))
            .chain(self.stale_levels())
            .collect()
    }

    /// A channel's own level as shown: a change on its way, else the server's, else unknown.
    fn shown_level(&self, channel_id: &str) -> Option<Option<NotifyLevel>> {
        if let Some((_, level)) = self.w2.level_overlays.get(channel_id) {
            return Some(*level);
        }
        self.cache
            .channel_level(&keys::scoped(keys::CHANNEL_LEVEL, channel_id))
            .copied()
    }

    pub(crate) fn channel_name(&self, channel_id: &str) -> Option<String> {
        self.cache
            .keys_with_op(keys::CHANNELS)
            .iter()
            .find_map(|key| {
                self.cache
                    .channels(key)?
                    .iter()
                    .find(|channel| channel.id == channel_id)
                    .map(|channel| channel.name.clone())
            })
    }

    fn notification_read_shown(&self, dto: &wire::NotificationDto) -> bool {
        dto.read
            || self.w2.pending_reads.contains_key(&dto.id)
            || self.w2.all_read_pending.is_some()
    }

    fn notifications_changed(&mut self) {
        self.view_changed(ViewKey::Notifications);
    }

    /// A read of the centre that was on its way when `newNotification` added a row was answered
    /// before that row existed. Replacing the list with it would drop the row until the read again
    /// lands (#1224), so the rows cached since, newer than anything in the answer, are kept on top.
    /// The read again that follows a dirty answer replaces the list as usual.
    pub(crate) fn w2_keep_newer_notifications(&self, key: &QueryKey, value: &mut CacheValue) {
        let CacheValue::Notifications(answer) = value else {
            return;
        };
        let Some(cached) = self.cache.notifications(key) else {
            return;
        };
        let newest = answer.rows.iter().map(|row| row.created_at).max();
        let kept: Vec<wire::NotificationDto> = cached
            .rows
            .iter()
            .filter(|row| {
                newest.is_none_or(|newest| row.created_at > newest)
                    && !answer.rows.iter().any(|known| known.id == row.id)
            })
            .cloned()
            .collect();
        answer.rows.splice(0..0, kept);
    }

    pub(crate) fn badge_changed(&mut self) {
        self.view_changed(ViewKey::Badge);
        self.view_changed(ViewKey::Rail);
    }

    /// After the server changed read state without saying so.
    pub(crate) fn recount_notifications(&mut self) {
        let key = keys::op(keys::NOTIFICATION_COUNT);
        if self.invalidate(&key).is_empty() {
            self.ensure_query(key);
        }
    }

    /// The web's `useAutoMarkNotificationsRead`: a conversation that's open has its unread
    /// notifications read. Reads the centre's list first when it isn't loaded (once a session),
    /// then marks each unread row of this conversation, leaving other conversations alone. A
    /// notification that arrives while the conversation is open comes through here too.
    pub(crate) fn w2_auto_read(&mut self, conversation: &Conversation) {
        // Only an app in front reads on its own: in the background (or behind other windows) the
        // rows stay unread, so the OS notification they raised stands until the conversation is
        // looked at (or the window is focused again: `Core::set_focused`).
        if !self.focused {
            return;
        }
        let context_id = match conversation {
            Conversation::Channel { id } | Conversation::DirectMessage { id } => id,
            Conversation::Thread { .. } => return,
        };
        let key = keys::op(keys::NOTIFICATIONS);
        let Some(pages) = self.cache.notifications(&key) else {
            // One read tells which notifications belong to this conversation; what arrives marks
            // from `query_changed`.
            self.ensure_query(key);
            return;
        };
        let ids: Vec<String> = pages
            .rows
            .iter()
            .filter(|row| {
                !row.read
                    && !row.dismissed
                    && (row.channel_id.as_deref() == Some(context_id)
                        || row.direct_message_group_id.as_deref() == Some(context_id))
            })
            .map(|row| row.id.clone())
            .filter(|id| {
                !self.w2.auto_read_attempted.contains(id)
                    && !self.w2.auto_read_in_flight.contains(id)
            })
            .collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            self.w2.auto_read_attempted.insert(id.clone());
            self.w2.auto_read_in_flight.insert(id.clone());
        }
        self.push_effect(Effect::AutoReadNotifications(ids));
    }

    /// Signed in: what notifications need before anything reads them.
    pub(crate) fn w2_signed_in(&mut self) {
        self.ensure_query(keys::op(keys::NOTIFY_SETTINGS));
        self.ensure_query(keys::op(keys::NOTIFICATION_COUNT));
    }

    /// `newNotification`: into the centre if it's loaded, and raised if [`decide`] says so.
    pub(crate) fn w2_on_new_notification(
        &mut self,
        event: &wire::NewNotificationPayloadDto,
        now: u64,
    ) {
        let key = keys::op(keys::NOTIFICATIONS);
        self.note_direct_update(&key);
        let me_id = self.me_id().to_owned();
        if let Some(pages) = self.cache.notifications_mut(&key)
            && !pages.rows.iter().any(|row| row.id == event.notification_id)
        {
            pages.rows.insert(
                0,
                wire::NotificationDto {
                    author: event.author.clone(),
                    author_id: event.author_id.clone(),
                    channel_id: event.channel_id.clone(),
                    channel_name: event.channel_name.clone(),
                    community_id: event.community_id.clone(),
                    created_at: event.created_at,
                    direct_message_group_id: event.direct_message_group_id.clone(),
                    dismissed: false,
                    id: event.notification_id.clone(),
                    message: event.message.clone(),
                    message_id: event.message_id.clone(),
                    parent_message_id: event.parent_message_id.clone(),
                    read: event.read,
                    type_: event.type_.clone(),
                    user_id: me_id,
                },
            );
            self.notifications_changed();
        }
        self.badge_changed();
        self.raise_if_due(event, now);
        // Open on screen: marked read, as the web's effect does when its data changes.
        if let Some(conversation) =
            conversation_of(&event.channel_id, &event.direct_message_group_id)
            && self.main_conversation.as_ref() == Some(&conversation)
        {
            self.w2_auto_read(&conversation);
        }
    }

    fn raise_if_due(&mut self, event: &wire::NewNotificationPayloadDto, now: u64) {
        let Some(conversation) = conversation_of(&event.channel_id, &event.direct_message_group_id)
        else {
            return;
        };
        let kind = kind_from_wire(&event.type_);
        let settings = self.delivery_settings();
        let channel_level = match &conversation {
            Conversation::Channel { id } => self.shown_level(id).flatten(),
            _ => None,
        };
        let me_id = self.me_id().to_owned();
        let verdict = decide(&NotifyInput {
            kind,
            author_id: &event.author_id,
            read: event.read,
            conversation: &conversation,
            parent_message_id: event.parent_message_id.as_deref(),
            me_id: &me_id,
            already_raised: self.w2.raised.contains(&event.notification_id),
            settings: &settings,
            channel_level,
            window_focused: self.focused,
            main_conversation: self.main_conversation.as_ref(),
            thread_conversation: self.thread_conversation.as_ref(),
            now_ms: now,
        });
        let sound = match verdict {
            Verdict::Raise { sound } => sound,
            Verdict::SoundOnly { sound } => {
                self.w2.raised.push_back(event.notification_id.clone());
                if self.w2.raised.len() > RAISED_KEPT {
                    self.w2.raised.pop_front();
                }
                self.push_event(CoreEvent::NotificationSound { sound });
                return;
            }
            Verdict::Skip(_) => {
                log::debug!("not raising {}: {verdict:?}", event.notification_id);
                return;
            }
        };
        let Some(tag) = tag_for(&conversation) else {
            return;
        };
        let author = event
            .author
            .as_ref()
            .map(|author| {
                author
                    .display_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| author.username.clone())
            })
            .unwrap_or_else(|| "Someone".to_owned());
        let channel_name = event.channel_name.clone().or_else(|| {
            event
                .channel_id
                .as_deref()
                .and_then(|id| self.channel_name(id))
        });
        let text = event
            .message
            .as_ref()
            .map(|message| spans_text(&self.cache, &message.spans))
            .unwrap_or_default();
        let in_channel = channel_name
            .as_ref()
            .map(|name| format!(" in #{name}"))
            .unwrap_or_default();
        // The DM's group, when the list is cached: its name (or members) and whether it is one.
        let dm_group = event.direct_message_group_id.as_deref().and_then(|id| {
            self.cache
                .dm_groups(&keys::op(keys::DMS))
                .and_then(|groups| groups.iter().find(|group| group.id == id))
                .map(|group| (dm_title(group, &me_id), group.is_group))
        });
        let dm_name = dm_group.as_ref().and_then(|(name, _)| name.clone());
        let (conversation_title, is_group) = match &conversation {
            Conversation::DirectMessage { .. } => (
                dm_name.clone(),
                dm_group.as_ref().is_some_and(|(_, group)| *group),
            ),
            _ => (channel_name.as_ref().map(|name| format!("#{name}")), true),
        };
        let (title, fallback) = match kind {
            NotificationKind::Mention => {
                (format!("{author} mentioned you{in_channel}"), "New mention")
            }
            NotificationKind::MentionEveryone => (
                format!("{author} mentioned everyone{in_channel}"),
                "New mention",
            ),
            NotificationKind::DirectMessage => (
                dm_name.clone().unwrap_or_else(|| author.clone()),
                "New message",
            ),
            NotificationKind::ChannelMessage => (format!("{author}{in_channel}"), "New message"),
            NotificationKind::ThreadReply => (
                format!("{author} replied in a thread{in_channel}"),
                "New reply",
            ),
            // `kind_from_wire` never yields this: a call rings from `w4_ring`.
            NotificationKind::IncomingCall => (author.clone(), "New message"),
        };
        let body = if text.trim().is_empty() {
            fallback.to_owned()
        } else {
            truncate(text.trim(), BODY_CHARS)
        };
        self.w2.raised.push_back(event.notification_id.clone());
        if self.w2.raised.len() > RAISED_KEPT {
            self.w2.raised.pop_front();
        }
        self.w2.raised_tags.insert(tag.clone());
        self.push_event(CoreEvent::Notify {
            notification: OsNotification {
                id: event.notification_id.clone(),
                tag,
                kind,
                title,
                body,
                link: MessageLink {
                    community_id: event.community_id.clone(),
                    conversation,
                    message_id: event.message_id.clone(),
                },
                parent_message_id: event.parent_message_id.clone(),
                sound,
                sender: Some(author_view(event.author.as_ref(), &event.author_id)),
                conversation_title,
                is_group,
                sent_at_ms: Some(event.created_at.as_millisecond()),
            },
        });
    }

    /// `friendRequestNotify`: the server has decided the request deserves an alert; this applies
    /// the reader's side. It waits for the settings rather than assume their defaults.
    pub(crate) fn w2_on_friend_request(
        &mut self,
        event: wire::FriendRequestNotifyPayloadDto,
        now: u64,
    ) {
        // A read of the friends already on its way may not hold this request yet.
        self.mark_fetches_dirty(&keys::op(keys::FRIENDS));
        if self.focused {
            return;
        }
        let key = keys::op(keys::NOTIFY_SETTINGS);
        if self.cache.notify_settings(&key).is_none() {
            self.ensure_query(key.clone());
            // Twice failed and backing off: stay quiet rather than alert late.
            if self.fetching.contains_key(&key) || self.failed_queries.attempts(&key) < 2 {
                self.w2.friend_waiting.push(event);
            }
            return;
        }
        self.raise_friend_request(&event, now);
    }

    /// The settings arrived.
    pub(crate) fn w2_raise_waiting_friend_requests(&mut self) {
        let now = self.w4_platform.now_ms;
        for event in std::mem::take(&mut self.w2.friend_waiting) {
            self.raise_friend_request(&event, now);
        }
    }

    fn raise_friend_request(&mut self, event: &wire::FriendRequestNotifyPayloadDto, now: u64) {
        let id = &event.friendship_id;
        if self.w2.friend_ended.contains(id) || self.w2.raised.contains(id) {
            return;
        }
        if let Some(skip) = friend_request_skip(&self.delivery_settings(), self.focused, now) {
            log::debug!("not raising friend request {id}: {skip:?}");
            return;
        }
        let sender = author_view(Some(&event.sender), &event.sender.id);
        let sent_at_ms = event
            .sent_at
            .parse::<jiff::Timestamp>()
            .map_or(now as i64, |at| at.as_millisecond());
        let Some(request) = friend_request_alert(id, sender, sent_at_ms) else {
            return;
        };
        self.w2.raised.push_back(id.clone());
        if self.w2.raised.len() > RAISED_KEPT {
            self.w2.raised.pop_front();
        }
        self.w2.friend_alerts.insert(id.clone());
        self.push_event(CoreEvent::FriendRequestNotify { request });
    }

    /// The request was accepted, declined or withdrawn, here or elsewhere. Its alert goes, also
    /// one this process didn't raise (a push).
    pub(crate) fn w2_friend_request_ended(&mut self, friendship_id: &str) {
        if !self.w2.friend_ended.iter().any(|id| id == friendship_id) {
            self.w2.friend_ended.push_back(friendship_id.to_owned());
            if self.w2.friend_ended.len() > RAISED_KEPT {
                self.w2.friend_ended.pop_front();
            }
        }
        self.w2
            .friend_waiting
            .retain(|event| event.friendship_id != friendship_id);
        self.w2.friend_alerts.remove(friendship_id);
        self.push_event(CoreEvent::WithdrawNotifications {
            tag: friend_request_tag(friendship_id),
            read: None,
        });
    }

    /// A list of friends that is current: an alert whose request it no longer holds ended
    /// unheard (while the socket was down).
    pub(crate) fn w2_reconcile_friend_alerts(&mut self) {
        let Some(data) = self.cache.friends(&keys::op(keys::FRIENDS)) else {
            return;
        };
        let pending: HashSet<&str> = data
            .requests
            .received
            .iter()
            .map(|request| request.id.as_str())
            .collect();
        let ended: Vec<String> = self
            .w2
            .friend_alerts
            .iter()
            .chain(
                self.w2
                    .friend_waiting
                    .iter()
                    .map(|event| &event.friendship_id),
            )
            .filter(|id| !pending.contains(id.as_str()))
            .cloned()
            .collect();
        for id in ended {
            self.w2_friend_request_ended(&id);
        }
    }

    /// The account is leaving: its requests' alerts go with it.
    pub(crate) fn w2_withdraw_friend_alerts(&mut self) {
        for id in std::mem::take(&mut self.w2.friend_alerts) {
            self.push_event(CoreEvent::WithdrawNotifications {
                tag: friend_request_tag(&id),
                read: None,
            });
        }
    }

    /// `channelNotificationLevelUpdated`: a level of this user's, set or cleared here or on another
    /// device. It is newer than any read on its way. Events come in the server's order, so once a
    /// change made here has come back as one, its answer has nothing to add
    /// ([`Core::set_channel_notify_level`]).
    pub(crate) fn w2_on_channel_level(
        &mut self,
        channel_id: &str,
        level: Option<NotifyLevel>,
        now: u64,
    ) {
        let key = keys::scoped(keys::CHANNEL_LEVEL, channel_id);
        self.note_direct_update(&key);
        let echoed = self
            .w2
            .level_unheard
            .iter()
            .position(|(_, id, sent)| id == channel_id && *sent == level);
        if let Some(index) = echoed {
            self.w2.level_unheard.remove(index);
        }
        self.failed_queries.remove(&key);
        self.cache
            .set(key.clone(), CacheValue::ChannelLevel(level), now);
        self.query_changed(&key);
    }

    /// `notificationSettingsUpdated`: the settings as saved, here or on another device. Changes
    /// still on their way stay on top.
    pub(crate) fn w2_on_settings_updated(
        &mut self,
        settings: wire::UserNotificationSettingsDto,
        now: u64,
    ) {
        let key = keys::op(keys::NOTIFY_SETTINGS);
        if self.store_settings(settings, now) {
            self.failed_queries.remove(&key);
            self.query_changed(&key);
        }
    }

    /// Keeps a saved settings row (an event's, or a change's answer), unless the one held was
    /// saved after it. True when kept.
    fn store_settings(&mut self, settings: wire::UserNotificationSettingsDto, now: u64) -> bool {
        let key = keys::op(keys::NOTIFY_SETTINGS);
        let held = self.cache.notify_settings(&key);
        if held.is_some_and(|held| held.updated_at > settings.updated_at) {
            return false;
        }
        self.note_direct_update(&key);
        self.cache
            .set(key, CacheValue::NotifySettings(settings), now);
        true
    }

    /// `notificationRead`, from any device: the row is read, and no rollback may undo it.
    pub(crate) fn w2_on_notification_read(&mut self, notification_id: &str) {
        let key = keys::op(keys::NOTIFICATIONS);
        self.note_direct_update(&key);
        if let Some(pending) = self.w2.pending_reads.get_mut(notification_id) {
            pending.heard = true;
        }
        if let Some(row) = self
            .cache
            .notifications_mut(&key)
            .and_then(|pages| pages.rows.iter_mut().find(|row| row.id == notification_id))
        {
            row.read = true;
            self.notifications_changed();
        }
        self.badge_changed();
    }

    /// This user read a channel or DM, here or on another device. The server marked its mentions
    /// and messages read and said nothing about them. False: this read was handled already (a DM's
    /// receipt comes twice).
    pub(crate) fn w2_on_context_read(
        &mut self,
        conversation: &Conversation,
        mark: &ReadMark,
    ) -> bool {
        let seen = (conversation.clone(), mark.message_id.clone());
        if self.w2.last_context_read.as_ref() == Some(&seen) {
            return false;
        }
        self.w2.last_context_read = Some(seen);
        let key = keys::op(keys::NOTIFICATIONS);
        self.note_direct_update(&key);
        let (channel, dm) = match conversation {
            Conversation::Channel { id } => (Some(id.as_str()), None),
            Conversation::DirectMessage { id } => (None, Some(id.as_str())),
            Conversation::Thread { .. } => return true,
        };
        let mut changed = false;
        if let Some(pages) = self.cache.notifications_mut(&key) {
            for row in pages.rows.iter_mut().filter(|row| {
                let here = match (channel, dm) {
                    (Some(id), _) => row.channel_id.as_deref() == Some(id),
                    (_, Some(id)) => row.direct_message_group_id.as_deref() == Some(id),
                    _ => false,
                };
                here && !row.read && row.type_ != NotificationType::ThreadReply
            }) {
                row.read = true;
                changed = true;
            }
        }
        if changed {
            self.notifications_changed();
        }
        self.recount_notifications();
        // Reading a channel leaves its thread replies unread. The server sends no read push while
        // one is, so a pushed notification stays here too.
        let reply_unread = self.cache.notifications(&key).is_some_and(|pages| {
            pages.rows.iter().any(|row| {
                row.type_ == NotificationType::ThreadReply
                    && !self.notification_read_shown(row)
                    && conversation_of(&row.channel_id, &row.direct_message_group_id).as_ref()
                        == Some(conversation)
            })
        });
        let raised = tag_for(conversation).is_some_and(|tag| self.w2.raised_tags.contains(&tag));
        if raised || !reply_unread {
            self.w2_withdraw_conversation(conversation, Some(mark.clone()));
        }
        true
    }

    /// The unread notifications of a DM, its `mentionCount`; 0 for a channel.
    pub(crate) fn dm_mentions(&self, conversation: &Conversation) -> i64 {
        let Conversation::DirectMessage { id } = conversation else {
            return 0;
        };
        self.cache
            .unread_counts(&keys::op(keys::UNREAD))
            .into_iter()
            .flatten()
            .find(|count| count.direct_message_group_id.as_deref() == Some(id))
            .map_or(0, |count| count.mention_count)
    }

    /// A DM's `mentionCount` went down by `read`. The notification count holds those too, so it
    /// goes down with it: until it is read again, the difference (`inbox_unread`) would show them
    /// as mentions. The caller has it read again.
    pub(crate) fn dm_mentions_read(&mut self, read: i64) {
        if read <= 0 {
            return;
        }
        let key = keys::op(keys::NOTIFICATION_COUNT);
        self.note_direct_update(&key);
        if let Some(count) = self.cache.notification_count_mut(&key) {
            *count = (*count - read).max(0);
            self.badge_changed();
        }
    }

    /// Every notification was read, here or on another device: both counts say so at once, and the
    /// pop-ups this process raised go.
    pub(crate) fn all_notifications_read(&mut self) {
        let key = keys::op(keys::NOTIFICATION_COUNT);
        self.note_direct_update(&key);
        if let Some(count) = self.cache.notification_count_mut(&key) {
            *count = 0;
        }
        let key = keys::op(keys::UNREAD);
        self.note_direct_update(&key);
        if let Some(counts) = self.cache.unread_counts_mut(&key) {
            for count in counts {
                count.mention_count = 0;
            }
        }
        self.mention_notifications.clear();
        self.invalidate(&key);
        self.recount_notifications();
        self.badge_changed();
        for tag in std::mem::take(&mut self.w2.raised_tags) {
            self.push_event(CoreEvent::WithdrawNotifications { tag, read: None });
        }
    }

    pub(crate) fn notification_list(&mut self) -> NotificationList {
        let key = keys::op(keys::NOTIFICATIONS);
        self.ensure_query(key.clone());
        self.ensure_query(keys::op(keys::NOTIFICATION_COUNT));
        let state = self.query_load_state(&key);
        let Some(pages) = self.cache.notifications(&key) else {
            return NotificationList {
                state,
                ..NotificationList::default()
            };
        };
        // Only undismissed rows arrive (`includeDismissed=false`), and dismissing one takes it
        // out of the pages below, so no row here is filtered out.
        let rows = pages
            .rows
            .iter()
            .filter_map(|row| {
                let conversation = conversation_of(&row.channel_id, &row.direct_message_group_id)?;
                Some(NotificationRow {
                    id: row.id.clone(),
                    kind: kind_from_wire(&row.type_),
                    author: author_view(row.author.as_ref(), &row.author_id),
                    link: MessageLink {
                        community_id: row.community_id.clone(),
                        conversation,
                        message_id: row.message_id.clone(),
                    },
                    parent_message_id: row.parent_message_id.clone(),
                    channel_name: row.channel_name.clone().or_else(|| {
                        row.channel_id
                            .as_deref()
                            .and_then(|id| self.channel_name(id))
                    }),
                    preview: row
                        .message
                        .as_ref()
                        .map(|message| spans_text(&self.cache, &message.spans))
                        .unwrap_or_default(),
                    created_at_ms: row.created_at.as_millisecond(),
                    read: self.notification_read_shown(row),
                })
            })
            .collect();
        NotificationList {
            state,
            rows,
            unread_count: self.badge(),
            has_more: pages.has_more,
        }
    }

    pub(crate) fn badge(&self) -> u32 {
        if self.me.is_none() || self.w2.all_read_pending.is_some() {
            return 0;
        }
        self.cache
            .notification_count(&keys::op(keys::NOTIFICATION_COUNT))
            .map_or(0, |count| (*count).max(0) as u32)
    }

    /// Takes down a channel's or DM's OS notifications, also ones this process didn't raise (a push).
    /// `read` is how far a receipt says it was read; `None`: the conversation is being looked at.
    pub(crate) fn w2_withdraw_conversation(
        &mut self,
        conversation: &Conversation,
        read: Option<ReadMark>,
    ) {
        let Some(tag) = tag_for(conversation) else {
            return;
        };
        self.w2.raised_tags.remove(&tag);
        self.push_event(CoreEvent::WithdrawNotifications { tag, read });
    }

    /// Loading until it arrives, failed if the last read failed.
    pub(crate) fn query_load_state(&self, key: &QueryKey) -> LoadState {
        if let Some(error) = self.failed_queries.get(key) {
            return LoadState::Failed {
                error: error.clone(),
            };
        }
        if self.cache.get(key).is_some() {
            LoadState::Ready
        } else {
            LoadState::Loading
        }
    }
}

/// At most four channel levels a second, for the server's rate limits.
const LEVEL_PACE: std::time::Duration = std::time::Duration::from_millis(250);

impl Core {
    /// The first page of the centre, or as many rows as are loaded now, for a refetch.
    pub(crate) async fn fetch_notifications(&self) -> Result<CacheValue, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        let wanted = self.read(|state| {
            state
                .cache
                .notifications(&keys::op(keys::NOTIFICATIONS))
                .map_or(0, |pages| pages.rows.len() as u64)
                .max(NOTIFICATION_PAGE)
        });
        let mut rows: Vec<wire::NotificationDto> = Vec::new();
        let mut has_more;
        loop {
            let limit = (wanted - rows.len() as u64).min(MAX_PAGE);
            let page = backend
                .notifications_controller_get_notifications(
                    Some(limit),
                    Some(rows.len() as u64),
                    None,
                )
                .await
                .map_err(|error| self.backend_failed(error))?;
            let got = page.notifications.len() as u64;
            has_more = got >= limit;
            for row in page.notifications {
                if !rows.iter().any(|known| known.id == row.id) {
                    rows.push(row);
                }
            }
            if !has_more || rows.len() as u64 >= wanted {
                break;
            }
        }
        Ok(CacheValue::Notifications(NotificationPages {
            rows,
            has_more,
        }))
    }

    pub(crate) async fn fetch_notify_settings(&self) -> Result<CacheValue, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        Ok(CacheValue::NotifySettings(
            backend
                .notifications_controller_get_settings()
                .await
                .map_err(|error| self.backend_failed(error))?,
        ))
    }

    pub(crate) async fn fetch_channel_level(
        &self,
        channel_id: String,
    ) -> Result<CacheValue, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        let dto = backend
            .notifications_controller_get_channel_override(channel_id)
            .await
            .map_err(|error| self.backend_failed(error))?;
        Ok(CacheValue::ChannelLevel(
            dto.map(|dto| level_from_wire(&dto.level)),
        ))
    }

    /// The services, and the session this call belongs to.
    pub(crate) fn begin(&self, what: &str) -> Result<(crate::client::Services, u64), CoreError> {
        let services = self.services().ok_or_else(|| unavailable(what))?.clone();
        let epoch = self.read(|state| state.me.is_some().then_some(state.session_epoch));
        let epoch = epoch.ok_or_else(|| CoreError::Failed {
            message: "signed out".into(),
        })?;
        Ok((services, epoch))
    }

    /// The notification centre's first page, and what's loaded since. `ViewKey::Notifications` says
    /// when to read again.
    pub fn notifications(&self) -> NotificationList {
        self.write(|state, _| state.notification_list())
    }

    /// Reads the next page. Nothing to do when `has_more` is false, or while a page is on its way.
    pub async fn load_more_notifications(&self) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("notifications")?;
        let key = keys::op(keys::NOTIFICATIONS);
        let offset = self.write(|state, _| {
            if state.w2.more_loading {
                return None;
            }
            let pages = state.cache.notifications(&key)?;
            if !pages.has_more {
                return None;
            }
            let offset = pages.rows.len() as u64;
            state.w2.more_loading = true;
            Some(offset)
        });
        let Some(offset) = offset else {
            return Ok(());
        };
        let result = services
            .backend
            .notifications_controller_get_notifications(Some(NOTIFICATION_PAGE), Some(offset), None)
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            state.w2.more_loading = false;
            let Ok(page) = &result else {
                return;
            };
            state.note_direct_update(&key);
            if let Some(pages) = state.cache.notifications_mut(&key) {
                // Rows that arrived meanwhile push the older ones down: this page may repeat some.
                for row in &page.notifications {
                    if !pages.rows.iter().any(|known| known.id == row.id) {
                        pages.rows.push(row.clone());
                    }
                }
                pages.has_more = page.notifications.len() as u64 >= NOTIFICATION_PAGE;
            }
            state.notifications_changed();
        });
        result.map(|_| ())
    }

    /// Reads the notifications the auto-mark picked, one call each as the server takes them. A
    /// failure is forgotten so a later visit tries again; a sign-out stops the rest.
    pub(crate) async fn run_auto_read_notifications(&self, ids: Vec<String>) {
        let epoch = self.read(|state| state.session_epoch);
        for id in ids {
            if self.read(|state| state.session_epoch != epoch) {
                break;
            }
            let result = self.mark_notification_read(id.clone()).await;
            let failed = result.is_err();
            self.write(|state, _| {
                state.w2.auto_read_in_flight.remove(&id);
                if failed {
                    state.w2.auto_read_attempted.remove(&id);
                }
            });
        }
    }

    /// Shown read at once; back if the server refuses, unless the server said meanwhile that it is
    /// read.
    pub async fn mark_notification_read(&self, notification_id: String) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("notifications")?;
        let change = self.write(|state, _| {
            let change = state.next_change();
            state.w2.pending_reads.insert(
                notification_id.clone(),
                PendingRead {
                    change,
                    heard: false,
                },
            );
            state.notifications_changed();
            change
        });
        let result = services
            .backend
            .notifications_controller_mark_as_read(notification_id.clone())
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            let pending = state.w2.pending_reads.get(&notification_id).copied();
            let latest = pending.is_some_and(|pending| pending.change == change);
            if latest {
                state.w2.pending_reads.remove(&notification_id);
            }
            if result.is_ok() || pending.is_some_and(|pending| pending.heard) {
                let key = keys::op(keys::NOTIFICATIONS);
                state.note_direct_update(&key);
                if let Some(row) = state
                    .cache
                    .notifications_mut(&key)
                    .and_then(|pages| pages.rows.iter_mut().find(|row| row.id == notification_id))
                {
                    row.read = true;
                }
            }
            state.notifications_changed();
            state.recount_notifications();
        });
        result.map(|_| ())
    }

    /// Every notification read. The count shows 0 at once; back if the server refuses.
    pub async fn mark_all_notifications_read(&self) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("notifications")?;
        let change = self.write(|state, _| {
            let change = state.next_change();
            state.w2.all_read_pending = Some(change);
            state.notifications_changed();
            state.badge_changed();
            change
        });
        let result = services
            .backend
            .notifications_controller_mark_all_as_read()
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            if state.w2.all_read_pending == Some(change) {
                state.w2.all_read_pending = None;
            }
            if result.is_ok() {
                let key = keys::op(keys::NOTIFICATIONS);
                state.note_direct_update(&key);
                if let Some(pages) = state.cache.notifications_mut(&key) {
                    for row in &mut pages.rows {
                        row.read = true;
                    }
                }
                state.all_notifications_read();
            }
            state.notifications_changed();
            state.badge_changed();
            state.recount_notifications();
        });
        result.map(|_| ())
    }

    /// Marks an unread row read first, then takes it off the list once the server agrees.
    pub async fn dismiss_notification(&self, notification_id: String) -> Result<(), CoreError> {
        let unread = self.read(|state| {
            state
                .cache
                .notifications(&keys::op(keys::NOTIFICATIONS))
                .and_then(|pages| pages.rows.iter().find(|row| row.id == notification_id))
                .is_some_and(|row| !row.read)
        });
        if unread {
            self.mark_notification_read(notification_id.clone()).await?;
        }
        let (services, epoch) = self.begin("notifications")?;
        let result = services
            .backend
            .notifications_controller_dismiss_notification(notification_id.clone())
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch || result.is_err() {
                return;
            }
            let key = keys::op(keys::NOTIFICATIONS);
            state.note_direct_update(&key);
            if let Some(pages) = state.cache.notifications_mut(&key) {
                // Gone from the page, as the server now leaves it out: the rows after it move up
                // by one, which is what `load_more_notifications` continues after.
                pages.rows.retain(|row| row.id != notification_id);
            }
            state.notifications_changed();
            state.recount_notifications();
        });
        result.map(|_| ())
    }

    /// `ViewKey::NotificationSettings` says when to read again.
    pub fn notification_settings(&self) -> NotificationSettingsView {
        self.write(|state, _| {
            let key = keys::op(keys::NOTIFY_SETTINGS);
            state.ensure_query(key.clone());
            NotificationSettingsView {
                state: state.query_load_state(&key),
                settings: state.effective_settings(),
            }
        })
    }

    /// Changes the fields the patch sets. Shown at once; back if the server refuses. The DND times
    /// are `HH:mm`, and an empty string clears one; the timezone should be set with them, as the web
    /// sends the device's own.
    pub async fn update_notification_settings(
        &self,
        patch: NotificationSettingsPatch,
    ) -> Result<(), CoreError> {
        let body = patch_body(&patch)?;
        let (services, epoch) = self.begin("notification settings")?;
        let change = self.write(|state, _| {
            let change = state.next_change();
            state.w2.settings_overlays.push((change, patch));
            state.view_changed(ViewKey::NotificationSettings);
            change
        });
        let result = services
            .backend
            .notifications_controller_update_settings(body)
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            state
                .w2
                .settings_overlays
                .retain(|(overlay, _)| *overlay != change);
            if let Ok(dto) = &result {
                state.store_settings(dto.clone(), now);
            }
            state.view_changed(ViewKey::NotificationSettings);
        });
        result.map(|_| ())
    }

    /// `ViewKey::ChannelNotifyLevel` says when to read again.
    pub fn channel_notify_level(&self, channel_id: String) -> ChannelNotifyLevelView {
        self.write(|state, _| {
            let key = keys::scoped(keys::CHANNEL_LEVEL, &channel_id);
            state.ensure_query(key.clone());
            state.ensure_query(keys::op(keys::NOTIFY_SETTINGS));
            let level = state.shown_level(&channel_id).flatten();
            ChannelNotifyLevelView {
                state: if state.w2.level_overlays.contains_key(&channel_id) {
                    LoadState::Ready
                } else {
                    state.query_load_state(&key)
                },
                level,
                effective: level.unwrap_or(state.effective_settings().default_level),
            }
        })
    }

    /// A channel's level if it is already known; unlike `channel_notify_level`, asks for nothing.
    pub fn channel_notify_level_known(&self, channel_id: String) -> Option<ChannelNotifyLevelView> {
        self.read(|state| {
            let level = state.shown_level(&channel_id)?;
            Some(ChannelNotifyLevelView {
                state: LoadState::Ready,
                level,
                effective: level.unwrap_or(state.effective_settings().default_level),
            })
        })
    }

    /// Reads the levels that aren't known, or are stale after a gap, of the text channels in the
    /// cached lists (a reconnect does it by itself). All of them in one request, or on a server
    /// without it `community_id`'s channels one at a time, `LEVEL_PACE` apart (the server's rate
    /// limits), which another community's call stops. Nothing to read once they are known (events
    /// keep them current), so call it whenever the channel list changes: that is how a new channel
    /// gets its level. Does nothing for a community whose list isn't in.
    pub async fn load_channel_levels(&self, community_id: String) {
        // Channels that arrive while one pass is out get the next one; each is asked for once, so
        // a failure isn't asked again from here.
        let mut asked = HashSet::new();
        while self
            .load_channel_levels_pass(&community_id, &mut asked)
            .await
        {}
    }

    /// One pass of [`Core::load_channel_levels`]. True when it ran to its end, so there may be
    /// channels that arrived meanwhile.
    async fn load_channel_levels_pass(
        &self,
        community_id: &str,
        asked: &mut HashSet<String>,
    ) -> bool {
        let begun = self.write(|state, now| {
            let loading = state.w2.levels_loading.as_ref();
            if loading.is_some_and(|(id, _)| id == community_id) {
                return None;
            }
            state.w2.levels_loading = None;
            if state
                .failed_queries
                .waiting(&keys::op(keys::CHANNEL_LEVEL), now)
            {
                return None;
            }
            let channels: Vec<String> = state
                .text_channels(community_id)
                .into_iter()
                .filter(|id| !asked.contains(id) && state.level_wanted(id))
                .collect();
            // A read for all of them that failed leaves others stale: any call reads those.
            if channels.is_empty() && (state.w2.no_level_list || state.stale_levels().is_empty()) {
                return None;
            }
            state.w2.levels_loads += 1;
            let load = state.w2.levels_loads;
            state.w2.levels_loading = Some((community_id.to_owned(), load));
            Some((state.session_epoch, load, channels))
        });
        let Some((epoch, load, channels)) = begun else {
            return false;
        };
        asked.extend(channels.iter().cloned());
        let current = |state: &State| {
            state.session_epoch == epoch
                && state
                    .w2
                    .levels_loading
                    .as_ref()
                    .is_some_and(|(_, now)| *now == load)
        };
        if !self.read_all_channel_levels().await {
            // Not loaded: a call after the wait asks again.
            self.write(|state, _| {
                if current(state) {
                    state.w2.levels_loading = None;
                }
            });
            return false;
        }
        for channel_id in channels {
            let asked = self.write(|state, _| {
                if !current(state) {
                    return None;
                }
                state.ensure_query(keys::op(keys::NOTIFY_SETTINGS));
                if !state.level_wanted(&channel_id) {
                    return Some(false);
                }
                let key = keys::scoped(keys::CHANNEL_LEVEL, &channel_id);
                state.ensure_query(key.clone());
                Some(state.fetching.contains_key(&key))
            });
            match asked {
                None => return false,
                Some(true) => tokio::time::sleep(LEVEL_PACE).await,
                Some(false) => {}
            }
        }
        self.write(|state, _| {
            let finished = current(state);
            if finished {
                state.w2.levels_loading = None;
            }
            finished
        })
    }

    /// Reads every level of this user's in one request, for all the channels that want one. One
    /// such read at a time, so callers that come while it is out find nothing left to ask. An
    /// answer asked for before a gap is dropped and asked again. False when it failed; true also
    /// when the server has no such route.
    pub(crate) async fn read_all_channel_levels(&self) -> bool {
        let Some(services) = self.services() else {
            return true;
        };
        let bulk = keys::op(keys::CHANNEL_LEVEL);
        let epoch = self.read(|state| state.session_epoch);
        let _one = self.levels_turn().lock().await;
        loop {
            let begun = self.write(|state, now| {
                if state.session_epoch != epoch || state.failed_queries.waiting(&bulk, now) {
                    return Err(false);
                }
                if state.wanted_levels().is_empty() {
                    return Err(true);
                }
                state.ensure_query(keys::op(keys::NOTIFY_SETTINGS));
                Ok(state.w2.level_gaps)
            });
            let gaps = match begun {
                Ok(gaps) => gaps,
                Err(done) => return done,
            };
            let answer = services
                .backend
                .notifications_controller_get_channel_overrides()
                .await;
            match answer {
                Ok(overrides) => {
                    let kept = self.write(|state, now| {
                        if state.session_epoch != epoch || state.w2.level_gaps != gaps {
                            return false;
                        }
                        state.failed_queries.remove(&bulk);
                        for channel_id in state.wanted_levels() {
                            let level = overrides
                                .iter()
                                .find(|row| row.channel_id == channel_id)
                                .map(|row| level_from_wire(&row.level));
                            let key = keys::scoped(keys::CHANNEL_LEVEL, &channel_id);
                            state
                                .cache
                                .set(key.clone(), CacheValue::ChannelLevel(level), now);
                            state.failed_queries.remove(&key);
                            state.query_changed(&key);
                        }
                        true
                    });
                    if kept {
                        return true;
                    }
                }
                Err(error) if route_missing(&error) => {
                    self.write(|state, _| state.w2.no_level_list = true);
                    return true;
                }
                Err(error) => {
                    let class = RetryClass::of(&error);
                    self.backend_failed(error);
                    self.write(|state, now| {
                        if state.session_epoch == epoch {
                            let seed = state.retry_seed;
                            state.failed_queries.record(bulk, None, class, now, seed);
                        }
                    });
                    return false;
                }
            }
        }
    }

    /// Gives a channel its own level, or (`None`) puts it back to the default. Shown at once; back
    /// if the server refuses.
    pub async fn set_channel_notify_level(
        &self,
        channel_id: String,
        level: Option<NotifyLevel>,
    ) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("channel notification levels")?;
        let change = self.write(|state, _| {
            let change = state.next_change();
            state
                .w2
                .level_overlays
                .insert(channel_id.clone(), (change, level));
            state
                .w2
                .level_unheard
                .push((change, channel_id.clone(), level));
            state.view_changed(ViewKey::ChannelNotifyLevel {
                channel_id: channel_id.clone(),
            });
            change
        });
        let result = match level {
            Some(level) => services
                .backend
                .notifications_controller_set_channel_override(
                    channel_id.clone(),
                    wire::UpdateChannelOverrideDto {
                        level: level_to_wire(level),
                    },
                )
                .await
                .map(Some),
            None => services
                .backend
                .notifications_controller_delete_channel_override(channel_id.clone())
                .await
                .map(|()| None),
        }
        .map_err(|error| self.backend_failed(error));
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            if state
                .w2
                .level_overlays
                .get(&channel_id)
                .is_some_and(|(overlay, _)| *overlay == change)
            {
                state.w2.level_overlays.remove(&channel_id);
            }
            // Still unheard: nothing heard so far is newer than this answer.
            let unheard = state
                .w2
                .level_unheard
                .iter()
                .position(|(sent, ..)| *sent == change)
                .map(|index| state.w2.level_unheard.remove(index))
                .is_some();
            let applied = state
                .w2
                .level_applied
                .entry(channel_id.clone())
                .or_default();
            if let Ok(dto) = &result
                && unheard
                && change > *applied
            {
                *applied = change;
                let key = keys::scoped(keys::CHANNEL_LEVEL, &channel_id);
                state.note_direct_update(&key);
                let level = dto.as_ref().map(|dto| level_from_wire(&dto.level));
                state
                    .cache
                    .set(key.clone(), CacheValue::ChannelLevel(level), now);
                state.failed_queries.remove(&key);
            }
            state.view_changed(ViewKey::ChannelNotifyLevel {
                channel_id: channel_id.clone(),
            });
        });
        result.map(|_| ())
    }

    /// The instance's VAPID public key, for the push subscription's `applicationServerKey`, or
    /// `None` when push is not configured. `GET /api/push/vapid-public-key`.
    ///
    /// Works while suspended: [`Core::suspend`] parks the socket, and REST goes through the
    /// backend directly, so no `resume` is needed first.
    pub async fn push_vapid_key(&self) -> Result<Option<String>, CoreError> {
        let (services, _) = self.begin("push notifications")?;
        let response = services
            .backend
            .push_notifications_controller_get_vapid_public_key()
            .await
            .map_err(|error| self.backend_failed(error))?;
        Ok(response.public_key)
    }

    /// Registers a UnifiedPush distributor's Web Push subscription with this server
    /// (`POST /api/push/subscribe`). The server sends `aes128gcm` (RFC 8291) to it from now on;
    /// `from_push_payload` turns what the distributor delivers into an `OsNotification`.
    ///
    /// Works while suspended, as [`Core::push_vapid_key`]: nothing here needs the socket.
    pub async fn push_subscribe(
        &self,
        endpoint: String,
        p256dh: String,
        auth: String,
        user_agent: Option<String>,
    ) -> Result<(), CoreError> {
        let (services, _) = self.begin("push notifications")?;
        if log::log_enabled!(log::Level::Debug) {
            log::debug!("subscribing to push at {}", push_host(&endpoint));
        }
        services
            .backend
            .push_notifications_controller_subscribe(wire::SubscribePushDto {
                endpoint,
                keys: wire::PushSubscriptionKeys { auth, p256dh },
                user_agent,
            })
            .await
            .map(|_| ())
            .map_err(|error| self.backend_failed(error))
    }

    /// Forgets a subscription (`DELETE /api/push/unsubscribe`), for a distributor that was
    /// uninstalled or a topic that changed. Works while suspended, as [`Core::push_vapid_key`].
    pub async fn push_unsubscribe(&self, endpoint: String) -> Result<(), CoreError> {
        let (services, _) = self.begin("push notifications")?;
        if log::log_enabled!(log::Level::Debug) {
            log::debug!("unsubscribing from push at {}", push_host(&endpoint));
        }
        services
            .backend
            .push_notifications_controller_unsubscribe(wire::UnsubscribePushDto { endpoint })
            .await
            .map(|_| ())
            .map_err(|error| self.backend_failed(error))
    }

    /// Sends a test push to every one of the user's subscriptions (`POST /api/push/test`): the
    /// notification troubleshooter's "Send a test notification". `sent == 0` means the server has
    /// no subscription for this user. A 404 (`CODE (404)`) means push is not configured, and the
    /// server allows 3 a minute (429). Works while suspended, as [`Core::push_vapid_key`].
    pub async fn push_test(&self) -> Result<crate::model::PushTestResult, CoreError> {
        let (services, _) = self.begin("push notifications")?;
        let response = services
            .backend
            .push_notifications_controller_send_test_push_to_self()
            .await
            .map_err(|error| self.backend_failed(error))?;
        Ok(crate::model::PushTestResult {
            sent: u32::try_from(response.sent.max(0)).unwrap_or(u32::MAX),
            failed: u32::try_from(response.failed.max(0)).unwrap_or(u32::MAX),
        })
    }

    /// The tray, dock and Inbox badge: unread DMs plus mentions. 0 when signed out.
    /// `ViewKey::Badge` says when to read again.
    pub fn badge_count(&self) -> u32 {
        self.inbox_unread().total
    }

    pub(crate) async fn send_idle(&self, idle: bool) {
        if let Some(services) = self.services()
            && let Err(error) = services
                .realtime
                .emit(
                    semaphore_wire::events::PRESENCE_ONLINE.to_owned(),
                    json!({ "idle": idle }),
                )
                .await
        {
            log::debug!("presenceOnline not sent: {error}");
        }
    }

    pub(crate) fn queue_idle(&self, idle: bool) {
        self.write(|state, _| {
            if state.w2.idle == idle {
                return;
            }
            // Kept before sign-in too, as the transport keeps it: coming back after signing in while
            // away is then a change, and sent at once.
            state.w2.idle = idle;
            if state.me.is_some() {
                state.push_effect(Effect::Idle(idle));
            }
        });
        if let Some(services) = self.services() {
            services.realtime.set_idle(idle);
        }
    }
}

#[cfg(test)]
mod truncate_tests {
    use super::truncate;

    #[test]
    fn short_text_is_left_alone_and_long_text_gets_an_ellipsis() {
        assert_eq!(truncate("", 5), "");
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello!", 5), "hello…");
        assert_eq!(truncate("hello", 0), "…");
    }

    #[test]
    fn a_character_made_of_several_code_points_is_never_split() {
        // A family (four people and three joiners), a flag (two regional indicators), an accent.
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        assert_eq!(
            truncate(&format!("ab{family}cd"), 3),
            format!("ab{family}…")
        );
        assert_eq!(
            truncate(&format!("{family}{family}"), 1),
            format!("{family}…")
        );
        let flag = "\u{1F1EF}\u{1F1F5}";
        assert_eq!(truncate(&format!("x{flag}{flag}"), 2), format!("x{flag}…"));
        assert_eq!(truncate("cafe\u{301}s", 4), "cafe\u{301}…");
        // Counted as the reader sees them: three, so not cut.
        assert_eq!(
            truncate(&format!("{family}{flag}e\u{301}"), 3),
            format!("{family}{flag}e\u{301}")
        );
    }
}

#[cfg(test)]
mod kind_tests {
    use super::{NotificationType, kind_from_wire};
    use crate::model::NotificationKind;

    #[test]
    fn every_wire_type_maps_to_its_notification_kind() {
        let rows = [
            (NotificationType::UserMention, NotificationKind::Mention),
            (
                NotificationType::SpecialMention,
                NotificationKind::MentionEveryone,
            ),
            (
                NotificationType::DirectMessage,
                NotificationKind::DirectMessage,
            ),
            (NotificationType::ThreadReply, NotificationKind::ThreadReply),
            (
                NotificationType::ChannelMessage,
                NotificationKind::ChannelMessage,
            ),
            // The wire contract: a type from a newer server is a channel message.
            (
                NotificationType::Unknown("NEW_TYPE_FROM_A_NEWER_SERVER".into()),
                NotificationKind::ChannelMessage,
            ),
        ];
        for (wire, expected) in rows {
            assert_eq!(kind_from_wire(&wire), expected, "{wire:?}");
        }
    }
}

#[cfg(test)]
mod push_host_tests {
    use super::push_host;

    #[test]
    fn only_the_host_reaches_a_log() {
        assert_eq!(push_host("https://ntfy.sh/a-secret-topic"), "ntfy.sh");
        assert_eq!(
            push_host("https://push.example.com:8443/a/secret/topic"),
            "push.example.com"
        );
        assert_eq!(push_host("not a URL"), "an unknown host");
        assert_eq!(push_host(""), "an unknown host");
    }
}

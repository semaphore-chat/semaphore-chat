//! What a UI can ask core to do and read back. The signatures are frozen by U0.
//!
//! Commands return once core has accepted them. Their results arrive as `CoreEvent`s. A load the UI
//! is waiting on returns its failure, because no event says so. Reads return what's cached at once,
//! and fetch what's missing or stale, as `useQuery` does: `CoreEvent::ViewChanged` says when to read
//! again.
//!
//! # The landing rule (#1415)
//!
//! `CoreEvent::Landed` tells a client where to put its list, and a read mark needs the client's
//! report for the newest landing. A landing is due:
//!
//! 1. when a conversation is chosen (an open, a jump), also when that fails with rows to show; and
//! 2. when core changes the rows other than by ordinary events and paging: a load ending with rows,
//!    or a resync that adds rows (`Kept`) or replaces them (`Newest` or `Unread`).
//!
//! A cover also keeps the reader's last report. Coming back to a conversation they had at its
//! newest, with something unread now, is a new visit's landing (at the divider), not `Kept`; a
//! reader up in the history gets `Kept`. A landing covered before any report is owed again.
//!
//! It is paid by who is looking. On screen: sent now. `Covered`: the window owes it, and the next
//! `Kept` sends it instead. A later landing replaces an owed one, except `Kept`, which moves
//! nothing. `Left`: nothing is owed, as the next open is a new visit.
//!
//! After a gap, a reader who was at the newest row and has missed as many messages as make a visit
//! open at the first unread lands there too, not `Kept`: a list that follows its newest row would
//! show them past all of it. A reader up in the history, or with a selection, gets `Kept`; the
//! selection's landing comes when it ends. Where core has to put a reader past unread messages
//! (the reads around the first unread keep failing), being at the newest row marks nothing until
//! the reader has been up as far as the divider, or over as many of others' messages as were
//! unread, never while a selection holds the list (`Window::passed_unread`,
//! `State::reader_was_up`).
//!
//! While rows may be missing (`stale`, or a load running) nothing is marked read. A gap during a
//! load leaves the window stale when it ends, and it is read again.

pub mod account;
pub(crate) mod actions;
pub mod browser_sign_in;
pub mod calls;
mod clip_upload;
mod communities;
pub(crate) mod community_admin;
mod community_assets;
pub mod device_link;
mod diagnostics;
pub mod dictionary;
mod dms;
pub mod gifs;
pub mod instance_admin;
pub(crate) mod local;
pub mod messages;
pub(crate) mod moderation;
pub(crate) mod notify;
pub mod onboarding;
pub mod overwrites;
mod permissions;
mod profile;
mod queries;
pub(crate) mod reading;
mod replay;
pub(crate) mod replay_voices;
pub(crate) mod role_styles;
mod roles;
/// W5-B: the channel preset port (`shared/src/permissions/channel-presets.ts`).
pub use roles::presets;
mod session;
pub mod slowmode;
pub mod social;
mod soundboard;
pub(crate) mod soundboard_events;
mod voice;

use crate::cache::{CacheValue, MemberPages, QueryKey, keys};
use crate::client::{Core, Effect, State, user_view};
use crate::lifecycle::ConnectionState;
use crate::model::{
    BrowserSignInView, Conversation, Landing, SessionState, SignOutReason, UserView, ViewKey,
    VoiceView,
};
use crate::platform::{CoreError, CoreEvent};
use crate::store::{Load, LoadTarget, Presence, Window};
use reading::OPEN_AT_UNREAD_FROM;
use semaphore_wire::types as wire;
use std::collections::hash_map::Entry;

/// How many members a mention search asks for.
const MENTION_SEARCH_LIMIT: i64 = 10;
/// Special mentions, from the web's `useMentionAutocomplete`.
const SPECIAL_MENTIONS: [&str; 2] = ["here", "channel"];
/// A page of members, and the most rows read. `MemberList::truncated` says when that wasn't all.
const MEMBER_PAGE_SIZE: i64 = 100;
const MAX_MEMBERS: usize = 1000;
/// How many mention searches stay cached, most recently used first.
const MEMBER_SEARCHES_KEPT: usize = 32;
/// How many messages to ask for around an anchor: half on each side.
pub(crate) const AROUND_LIMIT: i64 = 50;

/// What an open asks for.
#[derive(Debug, Clone)]
pub(crate) enum Want {
    /// The conversation as core holds it: threads, Retry.
    Plain,
    /// Chosen by the reader: kept, or a new visit that lands at the first unread, else the newest.
    Visit,
    /// A jump to a message.
    At(String),
    /// Back to the newest. Doesn't put the conversation on screen.
    Newest,
}

/// What the caller of [`State::begin_open`] does next.
pub(crate) enum Step {
    Done,
    /// Another call's load is this call's too.
    Wait(tokio::sync::watch::Receiver<Option<Result<(), CoreError>>>),
    /// Run this load (`Core::run_load`).
    Load(u64),
    Refused(CoreError),
}

/// How closely a mention candidate matches the typed needle, as the web's
/// `useMentionAutocomplete` ranks people: exact handle, handle prefix, display-name prefix, then
/// any other substring match. Case-insensitive.
pub(crate) fn mention_rank(needle: &str, handle: &str, display: &str) -> u8 {
    let needle = needle.to_lowercase();
    let handle = handle.to_lowercase();
    let display = display.to_lowercase();
    if handle == needle {
        0
    } else if handle.starts_with(&needle) {
        1
    } else if display.starts_with(&needle) {
        2
    } else {
        // The callers only offer candidates that contain the needle.
        3
    }
}

/// The `exp` claim of a JWT, in Unix milliseconds. Core doesn't verify it, only schedules by it.
fn jwt_expiry_ms(token: &str) -> Option<u64> {
    let payload = token.split('.').nth(1)?;
    let mut bytes = Vec::with_capacity(payload.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in payload.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    claims.get("exp")?.as_u64()?.checked_mul(1000)
}

/// Queries more than one view shows a loading or failed state for, rather than one [`view_for`]:
/// the presence map, which every open members panel needs before it can say who is online.
fn fans_out(key: &QueryKey) -> bool {
    // A voice channel's people show in the sidebar and the call views: a failed read is theirs.
    // A DM call's people decide its replay notice: a failed read is tried again.
    matches!(
        key.op(),
        keys::PRESENCE | keys::VOICE_PRESENCE | keys::DM_VOICE_PRESENCE
    )
}

/// The view that shows a query's data, for the queries a UI shows a loading or failed state for.
fn view_for(key: &QueryKey) -> Option<ViewKey> {
    let id = || key.segments.get(1).cloned().unwrap_or_default();
    match key.op() {
        keys::COMMUNITIES => Some(ViewKey::Communities),
        keys::CHANNELS => Some(ViewKey::Channels { community_id: id() }),
        keys::MEMBERS => Some(ViewKey::Members { community_id: id() }),
        keys::PINS => Some(ViewKey::Pins { channel_id: id() }),
        keys::ROLE_STYLES => Some(ViewKey::RoleStyles { community_id: id() }),
        keys::ONLINE_MEMBERS => Some(ViewKey::Members { community_id: id() }),
        keys::CHANNEL_ROLES => Some(ViewKey::ChannelModeration { channel_id: id() }),
        // W1 part B: so a missing thread fails once, not on every read.
        keys::THREAD_META => Some(ViewKey::Thread {
            parent_message_id: id(),
        }),
        keys::DMS => Some(ViewKey::DirectMessages),
        keys::FRIENDS => Some(ViewKey::Friends),
        keys::NOTIFICATIONS => Some(ViewKey::Notifications),
        keys::NOTIFY_SETTINGS => Some(ViewKey::NotificationSettings),
        keys::CHANNEL_LEVEL => Some(ViewKey::ChannelNotifyLevel { channel_id: id() }),
        keys::SESSIONS | keys::SIGN_IN_METHODS => Some(ViewKey::Sessions),
        keys::APPEARANCE => Some(ViewKey::Appearance),
        keys::DICTIONARY => Some(ViewKey::Dictionary),
        keys::INSTANCE_ROLES => Some(ViewKey::InstancePermissions),
        keys::SOUNDBOARD => Some(ViewKey::Soundboard { community_id: id() }),
        keys::ENTRANCE_SOUND => Some(ViewKey::EntranceSound { community_id: id() }),
        keys::CLIPS => Some(ViewKey::Clips),
        keys::USER_CLIPS => Some(ViewKey::UserClips { user_id: id() }),
        keys::REPLAY_SESSION => Some(ViewKey::ReplaySession),
        keys::USER => Some(ViewKey::Profile { user_id: id() }),
        // W5: each lane maps its own queries.
        _ => community_admin::view_for(key)
            .or_else(|| moderation::view_for(key))
            // W6 and W7: each hub maps its own queries.
            .or_else(|| instance_admin::view_for(key))
            .or_else(|| gifs::view_for(key))
            .or_else(|| reading::view_for(key)),
    }
}

/// The query behind a view's list, the reverse of [`view_for`].
fn key_for(view: &ViewKey) -> Option<QueryKey> {
    match view {
        ViewKey::Communities => Some(keys::op(keys::COMMUNITIES)),
        ViewKey::Channels { community_id } => Some(keys::scoped(keys::CHANNELS, community_id)),
        ViewKey::Members { community_id } => Some(keys::scoped(keys::MEMBERS, community_id)),
        ViewKey::Pins { channel_id } => Some(keys::scoped(keys::PINS, channel_id)),
        ViewKey::RoleStyles { community_id } => Some(keys::scoped(keys::ROLE_STYLES, community_id)),
        ViewKey::ChannelModeration { channel_id } => {
            Some(keys::scoped(keys::CHANNEL_ROLES, channel_id))
        }
        ViewKey::DirectMessages => Some(keys::op(keys::DMS)),
        ViewKey::Friends => Some(keys::op(keys::FRIENDS)),
        ViewKey::Notifications => Some(keys::op(keys::NOTIFICATIONS)),
        ViewKey::NotificationSettings => Some(keys::op(keys::NOTIFY_SETTINGS)),
        ViewKey::ChannelNotifyLevel { channel_id } => {
            Some(keys::scoped(keys::CHANNEL_LEVEL, channel_id))
        }
        ViewKey::Sessions => Some(keys::op(keys::SESSIONS)),
        ViewKey::Appearance => Some(keys::op(keys::APPEARANCE)),
        ViewKey::Dictionary => Some(keys::op(keys::DICTIONARY)),
        ViewKey::InstancePermissions => Some(keys::op(keys::INSTANCE_ROLES)),
        ViewKey::Soundboard { community_id } => Some(keys::scoped(keys::SOUNDBOARD, community_id)),
        ViewKey::EntranceSound { community_id } => {
            Some(keys::scoped(keys::ENTRANCE_SOUND, community_id))
        }
        ViewKey::Clips => Some(keys::op(keys::CLIPS)),
        ViewKey::UserClips { user_id } => Some(keys::scoped(keys::USER_CLIPS, user_id)),
        ViewKey::ReplaySession => Some(keys::op(keys::REPLAY_SESSION)),
        // W5: each lane maps its own views.
        _ => community_admin::key_for(view)
            .or_else(|| moderation::key_for(view))
            .or_else(|| instance_admin::key_for(view))
            .or_else(|| gifs::key_for(view))
            .or_else(|| reading::key_for(view)),
    }
}

impl Core {
    /// Runs `change`, which supersedes any sign-in or restore running, and then tells the backend
    /// to abandon it when a new sign-in was still running before the change (never a restore,
    /// never a signed-in session). `change` returning `None` declines and changes nothing. Call
    /// before the new attempt talks to the backend, and never under core's lock.
    pub(crate) fn supersede_sign_in<R>(
        &self,
        change: impl FnOnce(&mut State) -> Option<R>,
    ) -> Option<R> {
        let (result, abandon) = self.write(|state, _| {
            let abandon = state.new_sign_in_running();
            let result = change(state);
            let changed = result.is_some();
            (result, abandon && changed)
        });
        if abandon && let Some(services) = self.services() {
            services.backend.abandon_sign_in();
        }
        result
    }
}

impl State {
    /// Makes a sign-in or restore that is still running stale, and returns the new attempt's
    /// number. The stale one writes nothing when it ends, so its `SigningIn` is taken back here:
    /// a new attempt that ends without a session would leave the app waiting for ever.
    pub(crate) fn take_over_sign_in(&mut self) -> u64 {
        self.sign_in_attempt += 1;
        self.sign_in_is_new = false;
        if matches!(self.session, SessionState::SigningIn) {
            self.session = SessionState::SignedOut;
            self.view_changed(ViewKey::Session);
        }
        self.sign_in_attempt
    }

    /// Whether a new sign-in is running and the backend may hold a login for it: a password
    /// sign-in still `SigningIn`, or a browser sign-in being redeemed. A restore's token must be
    /// kept, and a signed-in session is not running.
    pub(crate) fn new_sign_in_running(&self) -> bool {
        self.sign_in_is_new
            && (matches!(self.session, SessionState::SigningIn)
                || matches!(self.auth.browser, BrowserSignInView::Redeeming)
                || self.code_sign_in_redeeming())
    }

    /// A session the server ended or refused: forgotten, with the reason the sign-in screen says.
    /// The server's `sessionTerminated` reason, if one came, wins over `fallback`, unless it only
    /// says the session expired: then `fallback` may know why it can't be renewed.
    pub(crate) fn end_session(&mut self, fallback: SignOutReason) {
        let reason = self
            .termination
            .take()
            .filter(|reason| *reason != SignOutReason::Expired)
            .unwrap_or(fallback);
        self.reset_signed_out();
        self.sign_out_reason = Some(reason);
    }

    /// The live socket is being dropped, and none of its events, its own `Disconnected` included,
    /// reach core any more. Offline and suspended stand: they carry their own way back.
    pub(crate) fn socket_ended(&mut self) {
        if !matches!(
            self.connection,
            ConnectionState::Offline | ConnectionState::Suspended
        ) {
            self.set_connection(ConnectionState::Disconnected);
        }
    }

    /// Everything a session leaves behind, forgotten. Sign-out and a lost session both end here.
    pub(crate) fn reset_signed_out(&mut self) {
        self.socket_ended();
        self.termination = None;
        self.sign_in_is_new = false;
        let call_live = self.voice.channel_id.is_some() || self.voice.room.is_some();
        self.w4_signed_out();
        self.device_link_signed_out();
        self.cache.clear();
        self.fetching.clear();
        self.failed_queries.clear();
        self.failed_extras.clear();
        self.style_indexes.clear();
        self.windows.clear();
        // Unsettled sends die with the session: remembered, so nobody reads them as delivered.
        let ended: Vec<String> = self.sends.drain().map(|(nonce, _)| nonce).collect();
        self.ended_sends.extend(ended);
        while self.ended_sends.len() > crate::send::ENDED_SENDS_KEPT {
            self.ended_sends.pop_front();
        }
        self.send_turns.clear();
        self.typing.clear();
        self.slowmode.clear();
        self.mention_notifications.clear();
        // Dropping each upload's cancel sender stops a running upload too.
        self.uploads.clear();
        self.actions = Default::default();
        self.reading = Default::default();
        self.w2_withdraw_friend_alerts();
        self.w2 = Default::default();
        self.w3 = Default::default();
        self.dictionary = Default::default();
        self.w4 = Default::default();
        self.w5a = Default::default();
        self.w5b = Default::default();
        self.w6 = Default::default();
        self.w7 = Default::default();
        self.session_epoch += 1;
        self.sealed = Default::default();
        if self.e2ee.clear_view() {
            self.view_changed(crate::model::ViewKey::E2ee);
        }
        self.e2ee.wake();
        // The sleep inhibitor isn't the session's: a change to it queued just now still runs.
        self.effects
            .retain(|effect| matches!(effect, Effect::KeepAwake { .. }));
        self.main_conversation = None;
        self.thread_conversation = None;
        self.me = None;
        self.session = SessionState::SignedOut;
        self.voice = VoiceView::default();
        self.media = None;
        self.call_ended_early = None;
        self.had_connection = false;
        self.rooms = None;
        self.connect_on_resume = false;
        self.token_expires_at_ms = None;
        self.view_changed(ViewKey::Session);
        self.view_changed(ViewKey::Voice);
        self.view_changed(ViewKey::Badge);
        // After the queue was cleared above: a call mustn't outlive the session.
        if call_live {
            self.push_effect(Effect::EndCall(self.call));
        }
    }

    /// Forgets which queries failed, and their waits, and fetches again the ones a view is
    /// showing. The rest go on their next read.
    pub(crate) fn retry_failed_queries(&mut self) {
        for key in self.failed_queries.drain_shown() {
            for view in self.views_showing(&key) {
                self.view_changed(view);
            }
            self.ensure_query(key);
        }
    }

    /// Whether a failure of this query is shown, and so kept as an error and retried by the timer.
    pub(crate) fn shows_failure(key: &QueryKey) -> bool {
        fans_out(key) || view_for(key).is_some()
    }

    /// The views that show this query's loading or failed state: its [`view_for`], or for a query
    /// that fans out, every view reading it (the reconnect table's mapping).
    pub(crate) fn views_showing(&self, key: &QueryKey) -> Vec<ViewKey> {
        let mut views = if fans_out(key) {
            self.views_reading(key)
        } else {
            view_for(key).into_iter().collect()
        };
        // The member list waits for its first styles, so their failure is its news too.
        if key.op() == keys::ROLE_STYLES {
            let community_id = key.segments.get(1).cloned().unwrap_or_default();
            views.push(ViewKey::Members { community_id });
            // A restricted channel's list waits for the styles too.
            views.extend(self.private_member_views(None));
        }
        // The private members sheet joins the presence map, so its failure is its failed state.
        if key.op() == keys::PRESENCE {
            views.extend(self.private_member_views(None));
        }
        // Whose list a channel's member list shows waits for the capabilities, failed or not.
        if key.op() == keys::CAPABILITIES {
            views.push(ViewKey::Channels {
                community_id: key.segments.get(1).cloned().unwrap_or_default(),
            });
        }
        // The entrance dialog reads the community's sounds and my roles with its own query.
        if matches!(
            key.op(),
            keys::SOUNDBOARD | crate::commands::moderation::keys::MY_ROLES
        ) {
            views.push(ViewKey::EntranceSound {
                community_id: key.segments.get(1).cloned().unwrap_or_default(),
            });
        }
        views
    }

    pub(crate) fn user_or_stub(&self, id: &str) -> UserView {
        if self.me_id() == id
            && let Some(me) = &self.me
        {
            return me.clone();
        }
        self.cache
            .user(&keys::scoped(keys::USER, id))
            .map(user_view)
            .unwrap_or_else(|| UserView {
                id: id.to_owned(),
                ..UserView::default()
            })
    }

    fn unread_for(&self, context_id: &str) -> (u32, u32) {
        self.cache
            .unread_counts(&keys::op(keys::UNREAD))
            .and_then(|counts| {
                counts.iter().find(|count| {
                    count.channel_id.as_deref() == Some(context_id)
                        || count.direct_message_group_id.as_deref() == Some(context_id)
                })
            })
            .map_or((0, 0), |count| {
                (
                    count.unread_count.max(0) as u32,
                    count.mention_count.max(0) as u32,
                )
            })
    }

    /// A query arrived. What reads it should read again.
    fn query_changed(&mut self, key: &QueryKey) {
        let id = key.segments.get(1).cloned().unwrap_or_default();
        match key.op() {
            keys::PROFILE => {
                if let Some(profile) = self.cache.profile(key) {
                    self.me = Some(user_view(profile));
                    self.session = SessionState::SignedIn {
                        me: user_view(profile),
                    };
                    self.e2ee.wake();
                    let user_id = profile.id.clone();
                    self.w2_signed_in();
                    self.view_changed(ViewKey::Profile { user_id });
                    self.view_changed(ViewKey::InstancePermissions);
                }
                self.view_changed(ViewKey::Session);
            }
            keys::USER => {
                self.view_changed(ViewKey::Profile {
                    user_id: id.clone(),
                });
                for window in self.windows.values_mut() {
                    window.touch_author(&id, &self.sealed);
                }
                self.reaction_users_changed(None);
                self.view_changed(ViewKey::Voice);
                self.members_changed(Some(&id));
            }
            keys::COMMUNITIES => {
                self.view_changed(ViewKey::Communities);
                // A community's badge needs its channels, to know which counts belong to it.
                let communities: Vec<String> = self
                    .cache
                    .communities(key)
                    .map(|list| list.iter().map(|community| community.id.clone()).collect())
                    .unwrap_or_default();
                for community_id in communities {
                    self.ensure_query(keys::scoped(keys::CHANNELS, &community_id));
                }
            }
            keys::CHANNELS => {
                self.channel_mentions_changed();
                self.view_changed(ViewKey::Communities);
                self.view_changed(ViewKey::Channels { community_id: id });
            }
            keys::CAPABILITIES => {
                self.view_changed(ViewKey::Channels { community_id: id });
            }
            keys::MEMBERS | keys::ONLINE_MEMBERS => {
                self.view_changed(ViewKey::Members { community_id: id });
            }
            keys::ROLE_STYLES => self.role_styles_changed(&id),
            community_admin::admin_keys::VIEWERS => {
                self.view_changed(ViewKey::PrivateMembers { channel_id: id });
            }
            keys::PRESENCE => {
                self.members_changed(None);
                self.w2_presence_changed();
                self.own_presence_changed();
            }
            keys::NOTIFICATION_COUNT => self.badge_changed(),
            keys::DMS => {
                self.view_changed(ViewKey::DirectMessages);
                self.w4_dms_arrived();
            }
            keys::FRIENDS => {
                self.view_changed(ViewKey::Friends);
                self.view_changed(ViewKey::Badge);
                if !self.w4.answer_dirty {
                    self.w2_reconcile_friend_alerts();
                }
            }
            keys::NOTIFICATIONS => {
                self.view_changed(ViewKey::Notifications);
                // The list arrived for a conversation that's open: its rows are read now.
                if let Some(conversation) = self.main_conversation.clone() {
                    self.w2_auto_read(&conversation);
                }
            }
            keys::NOTIFY_SETTINGS => {
                self.w2_raise_waiting_friend_requests();
                self.view_changed(ViewKey::NotificationSettings);
                for key in self.cache.keys_with_op(keys::CHANNEL_LEVEL) {
                    if let Some(channel_id) = key.segments.get(1).cloned() {
                        self.view_changed(ViewKey::ChannelNotifyLevel { channel_id });
                    }
                }
            }
            keys::CHANNEL_LEVEL => {
                self.view_changed(ViewKey::ChannelNotifyLevel { channel_id: id })
            }
            keys::SESSIONS | keys::SIGN_IN_METHODS => self.view_changed(ViewKey::Sessions),
            keys::APPEARANCE => self.view_changed(ViewKey::Appearance),
            keys::DICTIONARY => {
                self.view_changed(ViewKey::Dictionary);
                self.upload_device_words();
            }
            keys::INSTANCE_ROLES => self.view_changed(ViewKey::InstancePermissions),
            keys::DM_VOICE_PRESENCE => {
                self.view_changed(ViewKey::Voice);
                self.w4_ring_presence(&id);
            }
            keys::SOUNDBOARD => {
                self.view_changed(ViewKey::Soundboard {
                    community_id: id.clone(),
                });
                self.view_changed(ViewKey::EntranceSound { community_id: id });
            }
            keys::ENTRANCE_SOUND => {
                self.view_changed(ViewKey::EntranceSound {
                    community_id: id.clone(),
                });
                self.advance_entrance_queries(&id);
            }
            keys::CLIPS => self.view_changed(ViewKey::Clips),
            keys::USER_CLIPS => self.view_changed(ViewKey::UserClips { user_id: id }),
            keys::REPLAY_SESSION => self.view_changed(ViewKey::ReplaySession),
            keys::THREAD_META => self.reading_meta_arrived(id),
            keys::DM_PEER_READS => self.seen_by_changed(&id),
            // A search's first page lands as later pages do: on its own `ViewKey::Search`.
            keys::MESSAGE_READERS
            | keys::SEARCH_CHANNEL
            | keys::SEARCH_DM
            | keys::SEARCH_COMMUNITY => {
                if let Some(view) = view_for(key) {
                    self.view_changed(view);
                }
            }
            keys::UNREAD => {
                // The badge counts unread DMs, so it changes even when the notification count landed first.
                self.view_changed(ViewKey::Badge);
                self.reading_counts_arrived();
                self.w2_dms_touched();
                self.view_changed(ViewKey::Communities);
                self.view_changed(ViewKey::Rail);
                for channels_key in self.cache.keys_with_op(keys::CHANNELS) {
                    if let Some(community_id) = channels_key.segments.get(1).cloned() {
                        self.view_changed(ViewKey::Channels { community_id });
                    }
                }
            }
            keys::VOICE_PRESENCE => {
                let community = self
                    .cache
                    .keys_with_op(keys::CHANNELS)
                    .iter()
                    .find_map(|key| {
                        let channels = self.cache.channels(key)?;
                        channels
                            .iter()
                            .find(|channel| channel.id == id)
                            .map(|channel| channel.community_id.clone())
                    });
                if let Some(community_id) = community {
                    self.view_changed(ViewKey::Channels { community_id });
                }
                self.view_changed(ViewKey::Voice);
            }
            keys::PINS => self.view_changed(ViewKey::Pins { channel_id: id }),
            keys::CHANNEL_ROLES => {
                self.view_changed(ViewKey::ChannelModeration { channel_id: id });
            }
            keys::MEMBER_SEARCH | keys::MENTIONABLE | keys::EMOJIS => {
                self.view_changed(ViewKey::Mentionables { community_id: id });
            }
            // W5: each lane says what its own queries change.
            _ => {
                let changed = self.w5a_query_changed(key)
                    || self.w5b_query_changed(key)
                    || self.w6_query_changed(key)
                    || self.w7_query_changed(key);
                if changed
                    && key.op() == crate::commands::moderation::keys::MY_ROLES
                    && let Some(community_id) = key.segments.get(1)
                {
                    self.retry_refused_sounds(community_id);
                    self.advance_entrance_queries(community_id);
                }
            }
        }
    }

    /// A channel list changed: rows mentioning a channel (or quoting one) and the surfaces that
    /// resolve names from the cache read again.
    pub(crate) fn channel_mentions_changed(&mut self) {
        for window in self.windows.values_mut() {
            window.touch_channel_mentions(&self.sealed);
        }
        for key in self.cache.keys_with_op(keys::PINS) {
            if let Some(channel_id) = key.segments.get(1).cloned() {
                self.view_changed(ViewKey::Pins { channel_id });
            }
        }
        for op in [
            keys::SEARCH_CHANNEL,
            keys::SEARCH_DM,
            keys::SEARCH_COMMUNITY,
        ] {
            for key in self.cache.keys_with_op(op) {
                if let Some(view) = view_for(&key) {
                    self.view_changed(view);
                }
            }
        }
        if self.cache.get(&keys::op(keys::NOTIFICATIONS)).is_some() {
            self.view_changed(ViewKey::Notifications);
        }
        if self.cache.get(&keys::op(keys::DMS)).is_some() {
            self.view_changed(ViewKey::DirectMessages);
        }
    }

    /// A member list that shows this user, or any if `None`, should read again.
    pub(crate) fn members_changed(&mut self, user_id: Option<&str>) {
        for key in self.cache.keys_with_op(keys::MEMBERS) {
            let listed = user_id.is_none_or(|user_id| {
                self.cache.members(&key).is_some_and(|pages| {
                    pages.members.iter().any(|member| member.user_id == user_id)
                })
            });
            if listed && let Some(community_id) = key.segments.get(1).cloned() {
                self.view_changed(ViewKey::Members { community_id });
            }
        }
        for key in self.cache.keys_with_op(keys::ONLINE_MEMBERS) {
            let listed = user_id.is_none_or(|user_id| {
                matches!(self.cache.online_members(&key), Some(Some(online))
                    if online.members.iter().any(|member| member.user_id == user_id))
            });
            if listed && let Some(community_id) = key.segments.get(1).cloned() {
                self.view_changed(ViewKey::Members { community_id });
            }
        }
        self.private_members_changed(user_id);
    }
}

/// Opening, leaving and landing (#1415).
impl State {
    /// Puts the conversation on screen, and returns where it was until now.
    fn enter(&mut self, conversation: &Conversation) -> Presence {
        let was = self
            .windows
            .get(conversation)
            .map_or(Presence::Left, |window| window.place);
        self.reading_opened(conversation, was);
        let previous = match conversation {
            Conversation::Thread { .. } => self.thread_conversation.replace(conversation.clone()),
            _ => {
                self.reading.opens += 1;
                self.main_conversation.replace(conversation.clone())
            }
        };
        self.hide_if_replaced(previous, conversation);
        self.use_counter += 1;
        let used = self.use_counter;
        let window = self.window_entry(conversation);
        window.last_used = used;
        window.place = Presence::Shown;
        // A visit is a reason to try a failed catch-up again now.
        window.catch_up.retry_at_ms = 0;
        window.catch_up.ended = false;
        self.trim_windows();
        was
    }

    /// The conversation's window, made and numbered if there's none.
    fn window_entry(&mut self, conversation: &Conversation) -> &mut Window {
        match self.windows.entry(conversation.clone()) {
            Entry::Occupied(window) => window.into_mut(),
            Entry::Vacant(free) => {
                self.next_load += 1;
                free.insert(Window::numbered(self.next_load))
            }
        }
    }

    /// The one decision every open and jump goes through.
    pub(crate) fn begin_open(&mut self, conversation: &Conversation, want: Want) -> Step {
        if matches!(want, Want::Newest) {
            return self.begin_newest(conversation);
        }
        let was = self.enter(conversation);
        let Some(window) = self.windows.get_mut(conversation) else {
            return Step::Done;
        };
        // A list that was dropped, or never had the rows, needs all of them.
        if matches!(want, Want::Plain) || was == Presence::Left || !window.is_shown() {
            window.show();
        }
        match want {
            // A thread reads to its end, so a jump only opens it.
            Want::At(id) if !matches!(conversation, Conversation::Thread { .. }) => {
                self.begin_at(conversation, id, was)
            }
            Want::Visit => self.begin_visit(conversation, was, false),
            _ => self.begin_plain(conversation, was),
        }
    }

    fn begin_plain(&mut self, conversation: &Conversation, was: Presence) -> Step {
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        if let Some(load) = &window.load {
            let visit = load.visit;
            let hides = window.is_loaded() && was == Presence::Left;
            return self.join_load(conversation, visit, hides);
        }
        if !window.is_loaded() {
            return self.start_load(conversation, LoadTarget::Newest, true, false);
        }
        if window.stale {
            if window.is_detached_from_live_edge() {
                self.request_reset(conversation, LoadTarget::Visit);
            } else {
                self.push_effect(Effect::ResyncWindow(conversation.clone()));
            }
        }
        self.land(conversation, Landing::Kept);
        Step::Done
    }

    /// The new-visit rule. `reset` is a reload of rows that may have missed events, or never
    /// came: it neither keeps the reader's place nor settles for what's held.
    fn begin_visit(&mut self, conversation: &Conversation, was: Presence, reset: bool) -> Step {
        let unread = self.unread_target(conversation, was == Presence::Shown);
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        let loaded = window.is_loaded();
        let detached = window.is_detached_from_live_edge();
        let stale = window.stale;
        let stale_detached = window.is_stale_and_detached();
        let hides = loaded && was == Presence::Left;
        // A reader who was at the newest, and has unread now, would be taken past what they
        // haven't seen by staying there. A jump that is owed still goes to its message.
        let behind = was == Presence::Covered
            && window.followed
            && unread.is_some()
            && !matches!(window.owed, Some(Landing::Message { .. }));
        let target = match &unread {
            Some((anchor, count)) if *count >= OPEN_AT_UNREAD_FROM => {
                LoadTarget::Around(anchor.clone())
            }
            _ => LoadTarget::Newest,
        };
        // The rows of a running load are on their way out, so they don't count.
        if let Some(load) = &window.load {
            return if load.target == target {
                self.join_load(conversation, true, hides)
            } else {
                self.start_load(conversation, target, true, hides)
            };
        }
        let at = if !reset && !behind && loaded && was != Presence::Left && !stale_detached {
            Some(Landing::Kept)
        } else if let Some((anchor, count)) = &unread {
            if loaded && !stale_detached && window.holds_row_after(anchor) {
                window
                    .seq_of(anchor)
                    .map(|after_seq| Landing::Unread { after_seq })
            } else {
                // The message last read was deleted: the rows held are what a read would give.
                (*count < OPEN_AT_UNREAD_FROM
                    && loaded
                    && !detached
                    && !stale
                    && !window.holds_id(anchor))
                .then_some(Landing::Newest)
            }
        } else {
            (!reset && loaded && !detached).then_some(Landing::Newest)
        };
        if let Some(at) = at {
            if stale && !detached {
                self.push_effect(Effect::ResyncWindow(conversation.clone()));
            }
            self.land(conversation, at);
            return Step::Done;
        }
        if window.is_held() {
            // The selection's rows can't be replaced yet.
            self.request_reset(conversation, LoadTarget::Visit);
            if !reset {
                self.land(conversation, Landing::Kept);
            }
            return Step::Done;
        }
        self.start_load(conversation, target, true, hides)
    }

    fn begin_at(&mut self, conversation: &Conversation, id: String, was: Presence) -> Step {
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        // Held rows are the answer, whatever is on its way to replace them.
        if window.is_loaded() && window.holds_id(&id) && !window.is_stale_and_detached() {
            if window.stale {
                self.push_effect(Effect::ResyncWindow(conversation.clone()));
            }
            self.cancel_load(conversation);
            let at = self.landing_at(conversation, id);
            self.land(conversation, at);
            return Step::Done;
        }
        if window.is_held() {
            self.land(conversation, Landing::Kept);
            return Step::Refused(CoreError::Failed {
                message: "a selection holds the rows".into(),
            });
        }
        let hides = window.is_loaded() && was == Presence::Left;
        let target = LoadTarget::Around(id);
        if window
            .load
            .as_ref()
            .is_some_and(|load| load.target == target)
        {
            return self.join_load(conversation, false, hides);
        }
        self.start_load(conversation, target, false, hides)
    }

    fn begin_newest(&mut self, conversation: &Conversation) -> Step {
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        if window.load.is_none() && window.is_loaded() && !window.is_detached_from_live_edge() {
            // A reload that's moot by now moves nobody who has covered the conversation.
            if self.is_on_screen(conversation) {
                self.land(conversation, Landing::Newest);
            }
            return Step::Done;
        }
        if window.is_held() {
            self.request_reset(conversation, LoadTarget::Newest);
            return Step::Done;
        }
        let hides = window.is_loaded() && window.place == Presence::Left;
        if window
            .load
            .as_ref()
            .is_some_and(|load| load.target == LoadTarget::Newest)
        {
            return self.join_load(conversation, false, hides);
        }
        self.start_load(conversation, LoadTarget::Newest, false, hides)
    }

    /// A reload that was due: after a gap, or one that failed and may work now.
    pub(crate) fn begin_reset_visit(&mut self, conversation: &Conversation) -> Step {
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        // Another read since got there first, or what the reader has just asked for is on its way.
        if (window.is_loaded() && !window.stale)
            || window.load.as_ref().is_some_and(|load| !load.visit)
        {
            return Step::Done;
        }
        let was = window.place;
        self.retake_marker(conversation);
        let step = self.begin_visit(conversation, was, true);
        if let Some(load) = self
            .windows
            .get_mut(conversation)
            .and_then(|window| window.load.as_mut())
        {
            load.reset = true;
        }
        step
    }

    /// Reads a jump's rows again, after a gap opened while they loaded.
    pub(crate) fn begin_reload(&mut self, conversation: &Conversation, id: String) -> Step {
        let on_screen = self.is_on_screen(conversation);
        let Some(window) = self.windows.get(conversation) else {
            return Step::Done;
        };
        // Off screen, it waits for the next open.
        if !on_screen || !window.stale || window.load.is_some() {
            return Step::Done;
        }
        if window.is_held() {
            self.request_reset(conversation, LoadTarget::Around(id));
            return Step::Done;
        }
        self.start_load(conversation, LoadTarget::Around(id), false, false)
    }

    /// Starts a load, superseding the one running: its caller finds its number gone.
    fn start_load(
        &mut self,
        conversation: &Conversation,
        target: LoadTarget,
        visit: bool,
        mut hides_rows: bool,
    ) -> Step {
        // The window first: one made here is numbered before this load, so it doesn't predate it.
        self.window_entry(conversation);
        self.next_load += 1;
        let id = self.next_load;
        let window = self.window_entry(conversation);
        if let Some(old) = window.load.take() {
            old.done.send_replace(Some(Ok(())));
            hides_rows |= old.hides_rows;
        }
        // Pages and resyncs on their way are for the rows this replaces.
        window.epoch += 1;
        // Including the catch-up, whose end no longer counts: if this load fails or is cancelled,
        // the next one may start.
        window.catch_up.reading = None;
        window.begin_fetch();
        window.load = Some(Load {
            id,
            target,
            visit,
            hides_rows,
            reset: false,
            gapped: false,
            before_rooms: false,
            asked_at: 0,
            done: tokio::sync::watch::channel(None).0,
        });
        Step::Load(id)
    }

    /// Waits on the running load, which now also serves this call.
    fn join_load(&mut self, conversation: &Conversation, visit: bool, hides_rows: bool) -> Step {
        let Some(load) = self
            .windows
            .get_mut(conversation)
            .and_then(|window| window.load.as_mut())
        else {
            return Step::Done;
        };
        load.visit = visit;
        load.hides_rows |= hides_rows;
        Step::Wait(load.done.subscribe())
    }

    fn cancel_load(&mut self, conversation: &Conversation) {
        if let Some(load) = self
            .windows
            .get_mut(conversation)
            .and_then(|window| window.load.take())
        {
            load.done.send_replace(Some(Ok(())));
        }
    }

    /// Where a landing on this held message is: at the divider, if it's the one above it.
    pub(crate) fn landing_at(&self, conversation: &Conversation, id: String) -> Landing {
        let seq = self
            .windows
            .get(conversation)
            .and_then(|window| window.seq_of(&id));
        match seq {
            Some(after_seq) if self.marker_after(conversation) == Some(id.as_str()) => {
                Landing::Unread { after_seq }
            }
            _ => Landing::Message { message_id: id },
        }
    }

    /// Tells the client where to put its list, after this change's rows: now, or on return if
    /// the conversation is covered (the module's landing rule).
    pub(crate) fn land(&mut self, conversation: &Conversation, at: Landing) {
        let on_screen = self.is_on_screen(conversation);
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if at != Landing::Kept {
            window.passed_unread = false;
        }
        let owed = window.owed.take();
        let at = match at {
            Landing::Kept => owed.unwrap_or(Landing::Kept),
            at => at,
        };
        if !on_screen {
            if window.place == Presence::Covered {
                window.owed = Some(at);
            }
            return;
        }
        self.next_landing += 1;
        window.landing = self.next_landing;
        window.at_newest = None;
        window.sent = Some(at.clone());
        if at != Landing::Kept {
            window.marked = None;
            window.at_end = !matches!(at, Landing::Message { .. });
        }
        window.retry_on_connect = false;
        self.landings.push(CoreEvent::Landed {
            conversation: conversation.clone(),
            id: self.next_landing,
            at,
        });
    }

    /// The conversation is no longer on screen: still underneath (`Covered`), or gone from there
    /// (`Left`). Its window stays loaded either way.
    pub(crate) fn leave(&mut self, conversation: &Conversation, to: Presence) {
        if self.reading.waiting.as_ref() == Some(conversation) {
            // The open waiting for the counts opens nothing.
            self.reading.opens += 1;
            self.reading.waiting = None;
        }
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        // A late cover never undoes a leave.
        if to == Presence::Covered && window.place != Presence::Shown {
            return;
        }
        window.place = to;
        // The client's last word says whether the reader was at the newest. With none, it never
        // placed the landing: that is owed again, and what is known of the reader stays.
        if to == Presence::Covered {
            match window.at_newest {
                Some(at) => window.followed = at,
                None if window.owed.is_none() => {
                    window.owed = window.sent.clone().filter(|at| *at != Landing::Kept);
                }
                None => {}
            }
        }
        window.at_newest = None;
        let unseen = std::mem::take(&mut window.unseen);
        // A covered window keeps sending its changes, so a return resends nothing.
        if to == Presence::Left {
            window.hide();
            window.hold(None);
            window.reset_deferred = None;
            window.owed = None;
            window.sent = None;
            window.followed = false;
            // A list drawn anew starts at its newest row.
            window.at_end = true;
        }
        let slot = match conversation {
            Conversation::Thread { .. } => &mut self.thread_conversation,
            _ => &mut self.main_conversation,
        };
        if slot.as_ref() == Some(conversation) {
            *slot = None;
        }
        if unseen > 0
            && let Conversation::Channel { id } | Conversation::DirectMessage { id } = conversation
        {
            self.bump_unread(conversation, id, i64::from(unseen), 0);
        }
    }

    /// Being replaced isn't being left: the client says when it is.
    fn hide_if_replaced(&mut self, previous: Option<Conversation>, next: &Conversation) {
        if let Some(previous) = previous
            && previous != *next
        {
            self.leave(&previous, Presence::Covered);
        }
    }

    /// Marks the conversation read up to its newest message while the reader is there to see it:
    /// on screen in the main column, the app focused, its rows current, and the client's word
    /// that the newest is in view.
    pub(crate) fn mark_if_reading(&mut self) {
        if !self.has_services || !self.focused {
            return;
        }
        let Some(conversation) = &self.main_conversation else {
            return;
        };
        let has_divider = self.marker_after(conversation).is_some();
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if !window.is_loaded()
            || window.stale
            || window.load.is_some()
            || window.is_detached_from_live_edge()
            || window.at_newest != Some(true)
        {
            return;
        }
        if window.passed_unread {
            if has_divider {
                return;
            }
            window.passed_unread = false;
        }
        window.unseen = 0;
        let Some(newest) = window.newest_settled_id().map(str::to_owned) else {
            return;
        };
        if window.marked.as_ref() == Some(&newest) {
            return;
        }
        window.marked = Some(newest.clone());
        window.mark_failed = false;
        let conversation = conversation.clone();
        self.push_effect(Effect::MarkRead(conversation, newest));
    }

    /// Read marks that failed may go again. Only a connection, focus or a report does this, so
    /// that being offline doesn't loop.
    pub(crate) fn retry_failed_marks(&mut self) {
        for window in self.windows.values_mut() {
            if std::mem::take(&mut window.mark_failed) {
                window.marked = None;
            }
        }
    }
}

impl State {
    /// A members page carries each user, so nothing needs a request of its own. A user already cached
    /// is told about only if they changed, because telling redraws every row they wrote, and a big
    /// community would do that a thousand times over.
    fn seed_users_from_members(&mut self, pages: &MemberPages, now: u64) {
        self.seed_users(pages.members.iter().filter_map(|m| m.user.as_ref()), now);
    }

    fn seed_users<'a>(&mut self, users: impl Iterator<Item = &'a wire::UserEntity>, now: u64) {
        let same = |a: &wire::UserEntity, b: &wire::UserEntity| {
            a.username == b.username
                && a.display_name == b.display_name
                && a.avatar_url == b.avatar_url
                && a.status == b.status
        };
        for user in users {
            let key = keys::scoped(keys::USER, &user.id);
            let known = self.cache.user(&key).map(|known| same(known, user));
            self.cache
                .set(key.clone(), CacheValue::User(user.clone()), now);
            if known == Some(false) {
                self.query_changed(&key);
            }
        }
    }
}

//! Socket event to state: the generated `ServerEvent`, then the rule for each event, either
//! "invalidate these queries" or a direct update, the same three patterns as the web client's
//! `socket-hub/handlers` (`docs-site/docs/architecture/websocket-patterns.md`).
//!
//! [`rule`] is the web's table, held to `fixtures/cache/socket-rules.json` by a test, so a handler
//! changing there fails here at the next re-export. Reading `rule` tells you what an event means
//! on the web; the reducer below says what core does about it. Core caches fewer queries than the
//! web, and invalidating one it doesn't hold is a no-op, so the table stays whole. Direct updates
//! to queries it doesn't hold (notifications, peer reads, presence) have nothing to change.

use crate::cache::keys;
use crate::client::{Core, Rooms, State};
use crate::commands::community_admin::admin_keys::VIEWERS;
use crate::lifecycle::ConnectionState;
use crate::model::VoiceRoom;
use crate::model::{Conversation, SessionState, SignOutReason, UserView, ViewKey};
use crate::platform::ReadMark;
use crate::realtime::RealtimeEvent;
use crate::store::{LoadTarget, Presence, Window};
use semaphore_wire::enums::{NotificationType, NotificationsReadScope, PresenceStatus};
use semaphore_wire::events::ServerEvent;
use semaphore_wire::types::{self as wire, MessageDto, ReauthenticateResultDto};

/// How long someone shows as typing with no further signal: the web's `useTypingUsers`.
pub const TYPING_TIMEOUT_MS: u64 = 8_000;

/// What an event touches, by query `_id`. `op:param` means only that query's entry for an id in
/// the payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventRule {
    pub invalidate: &'static [&'static str],
    pub set: &'static [&'static str],
    pub remove: &'static [&'static str],
    pub reset: &'static [&'static str],
}

const CHANNEL_PERMISSIONS: [&str; 4] = [
    "channelPermissionsControllerGetMyChannelPermissions",
    "channelPermissionsControllerGetMyCommunityChannelPermissions",
    "channelPermissionsControllerGetOverwrites",
    "channelPermissionsControllerListChannelPermissions",
];
const CONTEXT_MESSAGES: [&str; 2] = [
    "messagesControllerFindAllForChannel:channelId",
    "messagesControllerFindAllForGroup:groupId",
];
/// One channel's pins, which the web reads again when the event's message is among them. Core
/// patches the pin instead, except on a pin or unpin.
const PINNED_LIST: &str = "moderationControllerGetPinnedMessages:channelId";
/// Everywhere the web writes a changed message besides threads and the pins. Core holds no query
/// for the last three: a jump is the conversation's own window, and a thread's parent is its
/// channel's row.
const MESSAGE_COPIES: [&str; 5] = [
    CONTEXT_MESSAGES[0],
    CONTEXT_MESSAGES[1],
    "messagesControllerFindAroundForChannel:channelId",
    "messagesControllerFindAroundForGroup:groupId",
    "messagesControllerFindOne:id",
];
/// [`MESSAGE_COPIES`] and the thread, for an event that can be about a reply.
const MESSAGE_AND_REPLY_COPIES: [&str; 6] = [
    MESSAGE_COPIES[0],
    MESSAGE_COPIES[1],
    MESSAGE_COPIES[2],
    MESSAGE_COPIES[3],
    MESSAGE_COPIES[4],
    "threadsControllerGetReplies:parentMessageId",
];
const VOICE_FALLBACK: &[&str] = &[
    "dmVoicePresenceControllerGetDmPresence",
    "userVoicePresenceControllerGetMyVoiceChannels",
    "voicePresenceControllerGetChannelPresence",
];

const fn invalidates(invalidate: &'static [&'static str]) -> EventRule {
    EventRule {
        invalidate,
        set: &[],
        remove: &[],
        reset: &[],
    }
}

const fn sets(set: &'static [&'static str]) -> EventRule {
    EventRule {
        invalidate: &[],
        set,
        remove: &[],
        reset: &[],
    }
}

const NEW_MESSAGE_RULE: EventRule = EventRule {
    invalidate: &["directMessagesControllerFindUserDmGroups"],
    set: &[
        CONTEXT_MESSAGES[0],
        CONTEXT_MESSAGES[1],
        "readReceiptsControllerGetUnreadCounts",
    ],
    remove: &[],
    reset: &CONTEXT_MESSAGES,
};
const MESSAGE_CHANGE_RULE: EventRule = EventRule {
    invalidate: &[PINNED_LIST],
    set: &MESSAGE_AND_REPLY_COPIES,
    remove: &[],
    reset: &[],
};
const PIN_RULE: EventRule = EventRule {
    invalidate: &[PINNED_LIST],
    set: &[
        "messagesControllerFindAllForChannel:channelId",
        "messagesControllerFindAroundForChannel:channelId",
        "messagesControllerFindOne:id",
    ],
    remove: &[],
    reset: &[],
};
const PRESENCE_RULE: EventRule = sets(&[
    "presenceControllerGetBulkPresence",
    "presenceControllerGetUserPresence:userId",
]);
const MODERATION_REMOVED_RULE: EventRule = invalidates(&[
    "communityControllerFindAllMine",
    "membershipControllerFindAllForCommunity",
    "membershipControllerFindOne",
    "membershipControllerFindViewersForChannel",
    "moderationControllerGetBanList",
    "moderationControllerGetModerationLogs",
    "moderationControllerGetTimeoutStatus",
]);
const TIMEOUT_RULE: EventRule = invalidates(&[
    CHANNEL_PERMISSIONS[0],
    CHANNEL_PERMISSIONS[1],
    CHANNEL_PERMISSIONS[2],
    CHANNEL_PERMISSIONS[3],
    "membershipControllerFindAllForCommunity",
    "moderationControllerGetBanList",
    "moderationControllerGetModerationLogs",
    "moderationControllerGetTimeoutList",
    "moderationControllerGetTimeoutStatus",
]);
const ROLE_ASSIGNMENT_RULE: EventRule = EventRule {
    invalidate: &[
        CHANNEL_PERMISSIONS[0],
        CHANNEL_PERMISSIONS[1],
        CHANNEL_PERMISSIONS[2],
        CHANNEL_PERMISSIONS[3],
        "channelsControllerFindAllForCommunity",
        "membershipControllerFindAllForCommunity",
        "membershipControllerFindOne",
        "membershipControllerFindOnline:communityId",
        "membershipControllerFindViewersForChannel",
        "moderationControllerGetTimeoutStatus",
        "rolesControllerGetCommunityRoles",
        "rolesControllerGetMyRolesForChannel",
        "rolesControllerGetMyRolesForCommunity",
        "rolesControllerGetRoleStyles:communityId",
        "voicePresenceControllerGetChannelPresence",
    ],
    set: &[],
    remove: &[],
    reset: &ONLINE_AND_STYLES,
};
const ROLE_CHANGE_RULE: EventRule = invalidates(&[
    CHANNEL_PERMISSIONS[0],
    CHANNEL_PERMISSIONS[1],
    CHANNEL_PERMISSIONS[2],
    CHANNEL_PERMISSIONS[3],
    "membershipControllerFindAllForCommunity",
    "membershipControllerFindOne",
    "membershipControllerFindViewersForChannel",
    "moderationControllerGetTimeoutStatus",
    "rolesControllerGetCommunityRoles",
    "rolesControllerGetMyRolesForChannel",
    "rolesControllerGetMyRolesForCommunity",
    "rolesControllerGetRoleStyles",
    "voicePresenceControllerGetChannelPresence",
]);
const ONLINE_AND_STYLES: [&str; 2] = [
    "membershipControllerFindOnline:communityId",
    "rolesControllerGetRoleStyles:communityId",
];
const DM_GROUP_RULE: EventRule = invalidates(&[
    "directMessagesControllerFindDmGroup",
    "directMessagesControllerFindUserDmGroups",
]);
const FRIENDS_RULE: EventRule = invalidates(&[
    "friendsControllerGetFriends",
    "friendsControllerGetFriendshipStatus",
    "friendsControllerGetPendingRequests",
]);

/// What a role event's rule names that the reducer reads again more narrowly, or not at all:
/// presence only for the call I'm in (`reread_moderation`), channel lists only for my own roles,
/// the styles and online list of that community alone (`role_styles_event`), and only the
/// timeout statuses of that community that are running (`w5b_reread_timed_out`).
const ROLE_EVENT_NARROWED: [&str; 5] = [
    keys::VOICE_PRESENCE,
    keys::CHANNELS,
    keys::ROLE_STYLES,
    keys::ONLINE_MEMBERS,
    crate::commands::moderation::keys::TIMEOUT_STATUS,
];
/// What a timeout's rule names that `w5b_moderated` reads again for that community alone, and
/// the member list, whose rows show nothing of a timeout.
const TIMEOUT_NARROWED: [&str; 4] = [
    keys::MEMBERS,
    "moderationControllerGetBanList",
    "moderationControllerGetModerationLogs",
    "moderationControllerGetTimeoutList",
];

/// The rule for an event by wire name. An event not listed has no cache handler on the web.
pub fn rule(name: &str) -> Option<EventRule> {
    Some(match name {
        "channelCreated" | "channelDeleted" | "channelsReordered" | "channelUpdated" => {
            invalidates(&["channelsControllerFindAllForCommunity"])
        }
        "channelPermissionsUpdated" => invalidates(&[
            CHANNEL_PERMISSIONS[0],
            CHANNEL_PERMISSIONS[1],
            CHANNEL_PERMISSIONS[2],
            CHANNEL_PERMISSIONS[3],
            "channelsControllerFindAllForCommunity",
            "channelsControllerFindOne:id",
            "membershipControllerFindViewersForChannel",
            "voicePresenceControllerGetChannelPresence:channelId",
        ]),
        "communityDeleted" => invalidates(&["communityControllerFindAllMine"]),
        "memberAddedToCommunity" => EventRule {
            invalidate: &[
                "communityControllerFindAllMine",
                ONLINE_AND_STYLES[0],
                ONLINE_AND_STYLES[1],
            ],
            set: &[],
            remove: &[],
            reset: &ONLINE_AND_STYLES,
        },
        // Sent to the one who left, about themselves.
        "memberLeftCommunity" => invalidates(&[
            "channelsControllerFindAllForCommunity:communityId",
            "communityControllerFindAllMine",
            "communityControllerFindOne:id",
            "moderationControllerGetTimeoutStatus",
        ]),
        "communityUpdated" => invalidates(&[
            "communityControllerFindAllMine",
            "communityControllerFindOne",
        ]),
        "deleteMessage" => EventRule {
            invalidate: &["messagesControllerFindOne:id", PINNED_LIST],
            // Without the by-id copy, which is read again rather than written.
            set: &[
                CONTEXT_MESSAGES[0],
                CONTEXT_MESSAGES[1],
                "messagesControllerFindAroundForChannel:channelId",
                "messagesControllerFindAroundForGroup:groupId",
                "threadsControllerGetReplies:parentMessageId",
            ],
            remove: &["threadsControllerGetReplies:parentMessageId"],
            reset: &[],
        },
        "dmVoiceCallStarted" => invalidates(VOICE_FALLBACK),
        "dmVoiceUserJoined" | "dmVoiceUserLeft" => EventRule {
            invalidate: VOICE_FALLBACK,
            set: &["dmVoicePresenceControllerGetDmPresence:dmGroupId"],
            remove: &[],
            reset: &[],
        },
        "dmVoiceUserUpdated" => EventRule {
            // As VOICE_FALLBACK, plus the web's re-read of a fetch in flight for this group
            invalidate: &[
                "dmVoicePresenceControllerGetDmPresence",
                "dmVoicePresenceControllerGetDmPresence:dmGroupId",
                "userVoicePresenceControllerGetMyVoiceChannels",
                "voicePresenceControllerGetChannelPresence",
            ],
            set: &["dmVoicePresenceControllerGetDmPresence:dmGroupId"],
            remove: &[],
            reset: &[],
        },
        "voiceChannelUserJoined" | "voiceChannelUserLeft" => EventRule {
            invalidate: VOICE_FALLBACK,
            set: &["voicePresenceControllerGetChannelPresence:channelId"],
            remove: &[],
            reset: &[],
        },
        "voiceChannelUserUpdated" => EventRule {
            // As VOICE_FALLBACK, plus the web's re-read soon of one channel
            invalidate: &[
                "dmVoicePresenceControllerGetDmPresence",
                "userVoicePresenceControllerGetMyVoiceChannels",
                "voicePresenceControllerGetChannelPresence",
                "voicePresenceControllerGetChannelPresence:channelId",
            ],
            set: &["voicePresenceControllerGetChannelPresence:channelId"],
            remove: &[],
            reset: &[],
        },
        "messagePinned" | "messageUnpinned" => PIN_RULE,
        "newMessage" | "newDirectMessage" => NEW_MESSAGE_RULE,
        "newNotification" => EventRule {
            invalidate: &["readReceiptsControllerGetUnreadCounts"],
            set: &[
                "notificationsControllerGetNotifications",
                "notificationsControllerGetUnreadCount",
                "readReceiptsControllerGetUnreadCounts",
            ],
            remove: &[],
            reset: &[],
        },
        "notificationRead" => EventRule {
            invalidate: &["notificationsControllerGetUnreadCount"],
            set: &["notificationsControllerGetNotifications"],
            remove: &[],
            reset: &[],
        },
        "notificationDismissed" => invalidates(&[
            "notificationsControllerGetNotifications",
            "notificationsControllerGetUnreadCount",
            "readReceiptsControllerGetUnreadCounts",
        ]),
        // This user's own levels and settings, changed here or on another device (#1556).
        "channelNotificationLevelUpdated" => invalidates(&[
            "notificationsControllerGetChannelOverride",
            "notificationsControllerGetChannelOverrides",
        ]),
        "notificationSettingsUpdated" => invalidates(&["notificationsControllerGetSettings"]),
        // The scope that says which rows is read by the reducer; the unread counts are its own.
        "notificationsRead" => invalidates(&[
            "notificationsControllerGetNotifications",
            "notificationsControllerGetUnreadCount",
        ]),
        "newThreadReply" => sets(&["threadsControllerGetReplies:parentMessageId"]),
        "reactionAdded" | "reactionRemoved" | "updateMessage" => MESSAGE_CHANGE_RULE,
        "readReceiptUpdated" => EventRule {
            invalidate: &["readReceiptsControllerGetDmPeerReads:directMessageGroupId"],
            set: &[
                "readReceiptsControllerGetDmPeerReads:directMessageGroupId",
                "readReceiptsControllerGetUnreadCounts",
            ],
            remove: &[],
            reset: &[],
        },
        "roleAssigned" | "roleUnassigned" => ROLE_ASSIGNMENT_RULE,
        "roleCreated" => invalidates(&[
            "membershipControllerFindAllForCommunity",
            "membershipControllerFindOne",
            "membershipControllerFindViewersForChannel",
            "rolesControllerGetCommunityRoles",
            "rolesControllerGetRoleStyles",
        ]),
        "dmGroupCreated" | "dmGroupMemberAdded" | "dmGroupMemberLeft" => DM_GROUP_RULE,
        "friendRemoved"
        | "friendRequestAccepted"
        | "friendRequestCancelled"
        | "friendRequestDeclined"
        | "friendRequestSent" => FRIENDS_RULE,
        "userBlocksChanged" => invalidates(&[
            "userControllerGetBlockedUsers",
            "userControllerIsUserBlocked",
        ]),
        "instanceRolesUpdated" => invalidates(&["rolesControllerGetMyInstanceRoles"]),
        "roleDeleted" | "roleUpdated" => ROLE_CHANGE_RULE,
        // A mention group changed: the lists and the one group read again (the web invalidates
        // both of its queries whole).
        "aliasGroupCreated"
        | "aliasGroupDeleted"
        | "aliasGroupMembersUpdated"
        | "aliasGroupUpdated" => invalidates(&[
            "aliasGroupsControllerGetCommunityAliasGroups",
            "aliasGroupsControllerGetAliasGroup",
        ]),
        // The community's assets: the picker's list and the settings tab's share this query.
        "customEmojiCreated" | "customEmojiDeleted" => {
            invalidates(&["customEmojiControllerListCommunityEmojis:communityId"])
        }
        "soundboardSoundCreated" => {
            invalidates(&["soundboardControllerListCommunitySounds:communityId"])
        }
        // A deleted sound may be somebody's entrance choice.
        "soundboardSoundDeleted" => invalidates(&[
            "soundboardControllerGetEntranceSound:communityId",
            "soundboardControllerListCommunitySounds:communityId",
        ]),
        "entranceSoundUpdated" => {
            invalidates(&["soundboardControllerGetEntranceSound:communityId"])
        }
        // A private channel joined or left this user's list: the channel appears or goes, and the
        // mentionable channels and effective permissions change with it.
        "privateChannelAdded" | "privateChannelRemoved" => invalidates(&[
            "channelsControllerFindAllForCommunity:communityId",
            "channelsControllerGetMentionableChannels",
            CHANNEL_PERMISSIONS[0],
            CHANNEL_PERMISSIONS[1],
            CHANNEL_PERMISSIONS[2],
            CHANNEL_PERMISSIONS[3],
        ]),
        "threadReplyCountUpdated" => EventRule {
            invalidate: &[PINNED_LIST],
            set: &MESSAGE_COPIES,
            remove: &[],
            reset: &[],
        },
        "timeoutRemoved" | "userTimedOut" => TIMEOUT_RULE,
        // A ban was lifted: the ban list and the log have a new entry; the membership list does
        // not change, as the user has to rejoin.
        "userUnbanned" => invalidates(&[
            "moderationControllerGetBanList",
            "moderationControllerGetModerationLogs",
        ]),
        "userBanned" | "userKicked" => MODERATION_REMOVED_RULE,
        "webhookCreated" | "webhookDeleted" => {
            invalidates(&["webhooksControllerFindAllForChannel:channelId"])
        }
        "userOffline" | "userOnline" => PRESENCE_RULE,
        "userProfileUpdated" => {
            invalidates(&["userControllerGetProfile", "userControllerGetUserById:id"])
        }
        _ => return None,
    })
}

fn context(channel_id: &Option<String>, group_id: &Option<String>) -> Option<Conversation> {
    match (channel_id, group_id) {
        (Some(id), _) if !id.is_empty() => Some(Conversation::Channel { id: id.clone() }),
        (_, Some(id)) if !id.is_empty() => Some(Conversation::DirectMessage { id: id.clone() }),
        _ => None,
    }
}

/// A socket event's presence user in the REST answer's shape. The events carry no
/// `canModerate`; the contract says so too.
fn channel_presence_user(user: wire::VoicePresenceUserDto) -> wire::ChannelVoicePresenceUserDto {
    wire::ChannelVoicePresenceUserDto {
        id: user.id,
        username: user.username,
        display_name: user.display_name,
        avatar_url: user.avatar_url,
        is_server_muted: user.is_server_muted,
        is_deafened: user.is_deafened,
        joined_at: user.joined_at,
        voice_in_replays: user.voice_in_replays,
        records_voices: user.records_voices,
        can_moderate: None,
    }
}

fn presence_user_view(user: crate::commands::calls::PresenceUser<'_>) -> UserView {
    UserView {
        id: user.id.to_owned(),
        username: user.username.to_owned(),
        display_name: user.display_name.map(str::to_owned),
        avatar_file_id: user.avatar_url.map(str::to_owned),
    }
}

impl State {
    /// Everything in `rule(name).invalidate` that isn't scoped to one id: the handlers whose whole
    /// effect is a refetch.
    pub(crate) fn invalidate_for(&mut self, name: &str) {
        let Some(rule) = rule(name) else {
            return;
        };
        for op in rule.invalidate {
            let op = op.split(':').next().unwrap_or(op);
            self.invalidate(&keys::op(op));
        }
    }

    /// [`State::invalidate_for`] for the events that read some of their rule's queries more
    /// narrowly: everything in the rule but those.
    fn invalidate_for_but(&mut self, name: &str, narrowed: &[&str]) {
        let Some(rule) = rule(name) else {
            return;
        };
        for op in rule.invalidate {
            let op = op.split(':').next().unwrap_or(op);
            if !narrowed.contains(&op) {
                self.invalidate(&keys::op(op));
            }
        }
    }

    /// A role change can flip `canModerate` in its community's rooms. Each cached room of each
    /// community at once would pass the server's request limit, so only the call I'm in is read
    /// now; the community's other rooms go stale and are read when next shown.
    fn reread_moderation(&mut self, community_id: &str) {
        let current = match &self.voice.room {
            Some(VoiceRoom::Channel { channel_id, .. }) => Some(channel_id.clone()),
            _ => None,
        };
        let mut keys = self.cache.keys_with_op(keys::VOICE_PRESENCE);
        // A first read on its way has no entry yet, and may be answered from before the change.
        keys.extend(
            self.fetching
                .keys()
                .filter(|key| key.op() == keys::VOICE_PRESENCE)
                .cloned(),
        );
        let mut marked = Vec::new();
        for key in keys {
            let Some(channel_id) = key.segments.get(1).cloned() else {
                continue;
            };
            // A room in no cached channel list counts: better one read too many.
            if self
                .community_of_channel(&channel_id)
                .is_some_and(|community| community != community_id)
            {
                continue;
            }
            if current.as_ref() == Some(&channel_id) {
                self.invalidate(&key);
            } else {
                marked.extend(self.mark_stale(&key));
            }
        }
        self.note_invalidated(marked);
    }

    pub(crate) fn community_of_channel(&self, channel_id: &str) -> Option<String> {
        self.cache
            .keys_with_op(keys::CHANNELS)
            .iter()
            .find_map(|key| {
                let channels = self.cache.channels(key)?;
                channels
                    .iter()
                    .find(|channel| channel.id == channel_id)
                    .map(|channel| channel.community_id.clone())
            })
    }

    /// Unread counts changed for this context.
    pub(crate) fn unread_views_changed(&mut self, context_id: &str) {
        self.w2_dms_touched();
        self.view_changed(ViewKey::Communities);
        self.view_changed(ViewKey::Rail);
        self.view_changed(ViewKey::Badge);
        if let Some(community_id) = self.community_of_channel(context_id) {
            self.view_changed(ViewKey::Channels { community_id });
        }
    }

    /// Adds to a context's unread entry, or starts one. Nothing to change if the list isn't loaded.
    pub(crate) fn bump_unread(
        &mut self,
        conversation: &Conversation,
        context_id: &str,
        unread: i64,
        mention: i64,
    ) {
        let key = keys::op(keys::UNREAD);
        self.note_direct_update(&key);
        let Some(counts) = self.cache.unread_counts_mut(&key) else {
            return;
        };
        match counts
            .iter_mut()
            .find(|count| count_id(count) == Some(context_id))
        {
            Some(count) => {
                count.unread_count += unread;
                count.mention_count = (count.mention_count + mention).max(0);
            }
            // Taking away from an entry that isn't there: nothing to take from.
            None if mention < 0 => return,
            None => counts.push(wire::UnreadCountDto {
                channel_id: matches!(conversation, Conversation::Channel { .. })
                    .then(|| context_id.to_owned()),
                // Hints for the web's badges; this client reads neither.
                channel_type: None,
                community_id: None,
                direct_message_group_id: matches!(conversation, Conversation::DirectMessage { .. })
                    .then(|| context_id.to_owned()),
                last_read_at: None,
                last_read_message_id: None,
                mention_count: mention.max(0),
                unread_count: unread,
            }),
        }
        self.unread_views_changed(context_id);
    }

    /// The echo of a send: it's done, unless its row is still waiting (a detached window takes
    /// no echo). Then it stays until a page brings the message (`settle_loaded_sends`).
    fn forget_echoed_send(&mut self, nonce: &str) {
        let waiting = self.sends.get(nonce).is_some_and(|send| {
            self.windows
                .get(&send.conversation)
                .is_some_and(|window| window.holds_placeholder(&send.client_id))
        });
        if !waiting && let Some(send) = self.sends.remove(nonce) {
            // The ack will find nothing left to settle: the slow-mode wait starts here.
            let now = self.w4_platform.now_ms;
            self.slowmode_delivered(send.slowmode_channel.as_deref(), now);
        }
    }

    /// `handleNewMessage`.
    fn on_new_message(&mut self, dto: MessageDto) {
        let Some(conversation) = context(&dto.channel_id, &dto.direct_message_group_id) else {
            return;
        };
        let context_id = match &conversation {
            Conversation::Channel { id } | Conversation::DirectMessage { id } => id.clone(),
            Conversation::Thread { .. } => return,
        };
        let detached = self
            .windows
            .get(&conversation)
            .is_some_and(Window::is_detached_from_live_edge);
        self.take_rows(std::slice::from_ref(&dto));
        let is_mine = !self.me_id().is_empty() && dto.author_id.as_deref() == Some(self.me_id());
        if is_mine && let Some(nonce) = &dto.client_nonce {
            // The echo can beat the ack: either one means the message exists to upload against.
            self.uploads_may_start(nonce, &dto.id);
        }
        if let Some(window) = self.windows.get_mut(&conversation) {
            // A detached window doesn't take it, but a page on its way may be the one that reattaches
            // the window, and may predate it.
            window.note_upsert(&dto.id, Some(dto.clone()));
            if !detached {
                window.reconcile_echo(dto.clone());
                window.evict_oldest();
            }
        }
        if is_mine && let Some(nonce) = &dto.client_nonce {
            self.forget_echoed_send(nonce);
        }
        if dto.direct_message_group_id.is_some() {
            self.w2_dm_message(&dto);
        }
        if is_mine {
            // Own message while detached: sending implies "take me to the present".
            if detached {
                self.request_reset(&conversation, LoadTarget::Newest);
            }
            return;
        }
        // It would be cleared moments later by the read mark, as a badge flash. Not while detached:
        // the message isn't visible, so the bump is the only sign one arrived.
        if !detached && self.focused && self.is_on_screen(&conversation) {
            // Scrolled up, with rows on their way, or put past unread messages, the reader isn't
            // taken to have seen it: it counts if they leave first. A client that never reports
            // counts nothing.
            if let Some(window) = self.windows.get_mut(&conversation)
                && let Some(at_newest) = window.at_newest
                && (!at_newest || window.load.is_some() || window.stale || window.passed_unread)
            {
                window.unseen += 1;
                // A counts read on its way may predate it, and would drop it.
                self.note_direct_update(&keys::op(keys::UNREAD));
            }
            return;
        }
        self.bump_unread(&conversation, &context_id, 1, 0);
    }

    /// `handleUpdateMessage`, and the thread window for a reply, and the channel's cached pins.
    ///
    /// The server blanks a removed message in every broadcast (`toWireMessage`), so for a reader
    /// who may see removed messages the socket copy would wipe text they're shown. For them a
    /// loaded removed row is read again over REST instead, which answers them in full.
    fn on_update_message(&mut self, mut dto: MessageDto) {
        let id = dto.id.clone();
        self.take_rows(std::slice::from_ref(&dto));
        if dto.deleted_at.is_some() {
            let may_see = dto
                .channel_id
                .as_deref()
                .is_some_and(|channel_id| self.may_see_removed(channel_id));
            if may_see {
                if self.find_message(&id).is_some() {
                    self.push_effect(crate::client::Effect::RefetchMessage(id));
                }
                return;
            }
        }
        self.blank_for_reader(&mut dto);
        self.adopt_whole_message(&mut dto);
        self.edit_pins(&id, |pinned| *pinned = dto.clone());
        self.w2_dm_message_changed(&dto);
        let targets = [
            context(&dto.channel_id, &dto.direct_message_group_id),
            dto.parent_message_id
                .clone()
                .map(|parent_message_id| Conversation::Thread { parent_message_id }),
        ];
        for conversation in targets.into_iter().flatten() {
            if let Some(window) = self.windows.get_mut(&conversation) {
                window.note_update(&id, Some(dto.clone()));
                window.update(dto.clone(), None);
            }
        }
    }

    /// `handleDeleteMessage`. `removal` says which it was: `hard`, the author's own delete or the
    /// server's cleanup, takes the row away; `soft`, a moderator's removal, leaves it removed for
    /// a reader who may see removed messages (the row keeps its text) and takes it away for one
    /// who may not, as the web shows both. The field is optional on the wire; without it, for a
    /// reader who may see removed messages the payload can't say which it was: the row turns
    /// removed and is read again, and goes if that read finds nothing.
    fn on_delete_message(&mut self, payload: wire::DeleteMessagePayloadDto, now: u64) {
        self.drop_from_pins(payload.channel_id.as_deref(), &payload.message_id);
        if payload.removal == Some(semaphore_wire::enums::MessageRemoval::Hard) {
            self.remove_message(&payload);
            return;
        }
        if self.removal_kept(&payload, now) {
            return;
        }
        self.remove_message(&payload);
    }

    /// The row goes, wherever it's loaded. The payload doesn't say if this was a reply, so threads
    /// are checked too.
    pub(crate) fn remove_message(&mut self, payload: &wire::DeleteMessagePayloadDto) {
        self.w2_dm_message_gone(
            payload.direct_message_group_id.as_deref(),
            &payload.message_id,
        );
        if let Some(chat) = &payload.direct_message_group_id {
            self.forget_sealed(chat, &payload.message_id);
        }
        let thread = Conversation::Thread {
            parent_message_id: payload.message_id.clone(),
        };
        // A thread on screen, or covered, empties, so a UI hears of it. Otherwise it's forgotten.
        let held = self
            .windows
            .get(&thread)
            .is_some_and(|window| window.place == Presence::Covered);
        if self.is_on_screen(&thread) || held {
            if let Some(window) = self.windows.get_mut(&thread) {
                window.apply_thread(Vec::new());
            }
        } else {
            self.windows.remove(&thread);
        }
        for (conversation, window) in &mut self.windows {
            let in_context = context(&payload.channel_id, &payload.direct_message_group_id)
                .as_ref()
                == Some(conversation);
            if in_context || matches!(conversation, Conversation::Thread { .. }) {
                window.note_delete(&payload.message_id);
                window.delete(&payload.message_id);
            }
        }
    }

    /// Changes a row in its conversation and in a thread, wherever it's loaded.
    fn edit_rows(
        &mut self,
        conversation: Option<Conversation>,
        parent_message_id: Option<&str>,
        message_id: &str,
        change: impl Fn(&mut MessageDto),
    ) {
        let thread = parent_message_id.map(|parent| Conversation::Thread {
            parent_message_id: parent.to_owned(),
        });
        for conversation in [conversation, thread].into_iter().flatten() {
            if let Some(window) = self.windows.get_mut(&conversation)
                && window.edit(message_id, &change)
            {
                window.note_update(message_id, None);
            }
        }
    }

    /// `handleReadReceiptUpdated`. A read mark for a DM arrives twice: once with no `userId`, to
    /// the reader's other devices, and once with one, to everyone in the room.
    fn on_read_receipt(&mut self, payload: wire::ReadReceiptUpdatedPayloadDto) {
        let is_peer = payload
            .user_id
            .as_deref()
            .is_some_and(|user_id| user_id != self.me_id());
        if is_peer {
            self.peer_read_arrived(&payload);
            return;
        }
        let Some(conversation) = context(&payload.channel_id, &payload.direct_message_group_id)
        else {
            return;
        };
        let (Conversation::Channel { id: context_id }
        | Conversation::DirectMessage { id: context_id }) = &conversation
        else {
            return;
        };
        if let Some(window) = self.windows.get_mut(&conversation) {
            window.unseen = 0;
        }
        let mark = ReadMark {
            message_id: payload.last_read_message_id.clone(),
            at_ms: payload.last_read_at.as_millisecond(),
        };
        let key = keys::op(keys::UNREAD);
        self.note_direct_update(&key);
        let Some(counts) = self.cache.unread_counts_mut(&key) else {
            self.w2_on_context_read(&conversation, &mark);
            return;
        };
        let read_at = Some(payload.last_read_at);
        let read_message = Some(payload.last_read_message_id.clone());
        let mut mentions_read = 0;
        match counts
            .iter_mut()
            .find(|count| count_id(count) == Some(context_id))
        {
            Some(count) => {
                count.unread_count = 0;
                mentions_read = std::mem::take(&mut count.mention_count);
                count.last_read_at = read_at;
                count.last_read_message_id = read_message;
            }
            None => counts.push(wire::UnreadCountDto {
                channel_id: payload.channel_id.clone(),
                channel_type: None,
                community_id: None,
                direct_message_group_id: payload.direct_message_group_id.clone(),
                last_read_at: read_at,
                last_read_message_id: read_message,
                mention_count: 0,
                unread_count: 0,
            }),
        }
        let context_id = context_id.clone();
        self.unread_views_changed(&context_id);
        if matches!(conversation, Conversation::DirectMessage { .. }) {
            self.dm_mentions_read(mentions_read);
        }
        if !self.w2_on_context_read(&conversation, &mark) && mentions_read > 0 {
            self.recount_notifications();
        }
    }

    /// `readReceiptUpdated` naming someone else, to a DM's room: their watermark moved, so "seen
    /// by" of my messages there may now name them. Applied directly when the watermarks are
    /// loaded; otherwise the next read gets them as they are then.
    fn peer_read_arrived(&mut self, payload: &wire::ReadReceiptUpdatedPayloadDto) {
        let (Some(dm_group_id), Some(user_id)) = (
            payload.direct_message_group_id.clone(),
            payload.user_id.clone(),
        ) else {
            // A channel's receipts stay private, and a mark without a user is my own other device.
            return;
        };
        let key = keys::scoped(keys::DM_PEER_READS, &dm_group_id);
        // First: a first read on its way may answer without this mark, so it is asked again.
        self.note_direct_update(&key);
        if self.cache.dm_peer_reads_mut(&key).is_none() {
            return;
        }
        if let Some(peers) = self.cache.dm_peer_reads_mut(&key) {
            match peers.iter_mut().find(|peer| peer.user_id == user_id) {
                Some(peer) => peer.last_read_at = payload.last_read_at,
                None => peers.push(wire::DmPeerReadDto {
                    user_id,
                    last_read_at: payload.last_read_at,
                }),
            }
        }
        self.seen_by_changed(&dm_group_id);
    }

    /// The hybrid pattern: an update if this channel's presence is loaded, a refetch if not.
    fn on_voice_presence(
        &mut self,
        channel_id: &str,
        name: &str,
        change: impl FnOnce(&mut Vec<wire::ChannelVoicePresenceUserDto>),
    ) {
        let key = keys::scoped(keys::VOICE_PRESENCE, channel_id);
        self.note_direct_update(&key);
        if let Some(presence) = self.cache.voice_presence_mut(&key) {
            change(&mut presence.users);
            presence.count = presence.users.len() as i64;
            if let Some(community_id) = self.community_of_channel(channel_id) {
                self.view_changed(ViewKey::Channels { community_id });
            }
            self.view_changed(ViewKey::Voice);
        } else {
            self.invalidate_for(name);
        }
    }

    /// Direct, as these fire on every connect, disconnect and online<->idle change in the
    /// instance. `None` (no `status`) is online. Before the map has loaded they
    /// wait, and go on top of it when it comes (`w2_presence_changed`).
    fn on_presence(&mut self, user_id: &str, status: Option<PresenceStatus>) {
        let online = !matches!(status, Some(PresenceStatus::Offline));
        let idle = matches!(status, Some(PresenceStatus::Idle));
        let key = keys::op(keys::PRESENCE);
        self.note_direct_update(&key);
        if let Some(presence) = self.cache.presence_mut(&key) {
            presence.apply(user_id, online, idle);
            self.members_changed(Some(user_id));
            self.w2_presence_changed();
            if user_id == self.me_id() {
                self.own_presence_changed();
            }
        } else {
            self.w2
                .pending_presence
                .insert(user_id.to_owned(), (online, idle));
        }
    }

    fn on_typing(&mut self, payload: wire::UserTypingPayloadDto, now: u64) {
        if payload.user_id == self.me_id() {
            return;
        }
        let Some(conversation) = context(&payload.channel_id, &payload.direct_message_group_id)
        else {
            return;
        };
        let users = self.typing.entry(conversation.clone()).or_default();
        users.retain(|(user, at)| {
            *user != payload.user_id && now.saturating_sub(*at) < TYPING_TIMEOUT_MS
        });
        if payload.is_typing {
            users.push((payload.user_id, now));
        }
        self.view_changed(ViewKey::Typing { conversation });
    }

    /// A payload this build can't read. Whatever it would have changed may now be wrong, so refetch
    /// what its rule touches: that recovers everything but the moment.
    fn on_malformed(&mut self, name: &str, payload: &serde_json::Value, error: &str) {
        log::warn!("malformed {name} payload, invalidating its queries: {error}");
        let Some(rule) = rule(name) else {
            return;
        };
        let scope = ["channelId", "directMessageGroupId", "dmGroupId"]
            .iter()
            .find_map(|field| payload.get(field)?.as_str());
        // A query named in both lists is read once: a second invalidation would mark the read
        // the first one started as old.
        let mut stale = std::collections::BTreeSet::new();
        // The rule names the web's block queries; this client's block list comes with friends.
        if name == "userBlocksChanged" {
            stale.insert(keys::op(keys::FRIENDS));
        }
        for op in rule.invalidate.iter().chain(rule.set) {
            let (op, scoped) = match op.split_once(':') {
                Some((op, _)) => (op, true),
                None => (*op, false),
            };
            stale.insert(match (scoped, scope) {
                (true, Some(id)) if op != keys::THREAD_REPLIES => keys::scoped(op, id),
                _ => keys::op(op),
            });
        }
        for key in stale {
            self.invalidate(&key);
        }
    }

    /// One event from the server.
    pub fn apply_event(&mut self, name: &str, payload: serde_json::Value, now: u64) {
        let event = ServerEvent::decode(name, payload);
        self.replay_voices_event(name);
        // Sounds play and stop by these (#1309). First: a deleted sound is still listed here.
        self.w4_sound_event(&event, now);
        // W5: each lane's own handling, before the shared rules below (which only invalidate).
        self.w5a_event(&event, now);
        self.w5b_event(&event, now);
        self.role_styles_event(&event);
        self.w6_event(&event, now);
        self.w7_event(&event, now);
        match event {
            ServerEvent::NewMessage(event) | ServerEvent::NewDirectMessage(event) => {
                self.on_new_message(event.message);
            }
            ServerEvent::UpdateMessage(event) => self.on_update_message(event.message),
            ServerEvent::DeleteMessage(event) => self.on_delete_message(event, now),
            ServerEvent::NewThreadReply(event) => {
                let conversation = Conversation::Thread {
                    parent_message_id: event.parent_message_id,
                };
                let is_mine = event.reply.author_id.as_deref() == Some(self.me_id());
                let my_nonce = event.reply.client_nonce.clone().filter(|_| is_mine);
                if let Some(nonce) = &my_nonce {
                    self.uploads_may_start(nonce, &event.reply.id);
                }
                if is_mine && let Conversation::Thread { parent_message_id } = &conversation {
                    self.reading_my_reply(parent_message_id);
                }
                self.take_rows(std::slice::from_ref(&event.reply));
                if let Some(window) = self.windows.get_mut(&conversation) {
                    window.note_upsert(&event.reply.id, Some(event.reply.clone()));
                    window.reconcile_echo(event.reply);
                }
                if let Some(nonce) = &my_nonce {
                    self.forget_echoed_send(nonce);
                }
            }
            ServerEvent::ReactionAdded(event) => {
                let reaction = event.reaction;
                self.heard_reaction(&event.message_id);
                self.confirm_reaction_added(&event.message_id, &reaction);
                self.reaction_users_changed(Some(&event.message_id));
                let change = |dto: &mut MessageDto| {
                    match dto.reactions.iter_mut().find(|r| r.emoji == reaction.emoji) {
                        Some(existing) => *existing = reaction.clone(),
                        None => dto.reactions.push(reaction.clone()),
                    }
                };
                self.edit_rows(
                    context(&event.channel_id, &event.direct_message_group_id),
                    event.parent_message_id.as_deref(),
                    &event.message_id,
                    change,
                );
                self.edit_pins(&event.message_id, change);
                self.reapply_pending_reactions(&event.message_id);
            }
            ServerEvent::ReactionRemoved(event) => {
                let reactions = event.reactions;
                self.heard_reaction(&event.message_id);
                self.confirm_reactions(&event.message_id, &reactions);
                self.reaction_users_changed(Some(&event.message_id));
                let change = |dto: &mut MessageDto| dto.reactions = reactions.clone();
                self.edit_rows(
                    context(&event.channel_id, &event.direct_message_group_id),
                    event.parent_message_id.as_deref(),
                    &event.message_id,
                    change,
                );
                self.edit_pins(&event.message_id, change);
                self.reapply_pending_reactions(&event.message_id);
            }
            ServerEvent::MessagePinned(event) => {
                if !self.pin_event(
                    &event.message_id,
                    true,
                    &event.pinned_by,
                    Some(event.pinned_at),
                ) {
                    let conversation = Conversation::Channel {
                        id: event.channel_id,
                    };
                    self.edit_rows(Some(conversation), None, &event.message_id, |dto| {
                        dto.pinned = true;
                        dto.pinned_by = Some(event.pinned_by.clone());
                        dto.pinned_at = Some(event.pinned_at);
                    });
                }
                self.invalidate_for(name);
            }
            ServerEvent::MessageUnpinned(event) => {
                if !self.pin_event(&event.message_id, false, &event.unpinned_by, None) {
                    let conversation = Conversation::Channel {
                        id: event.channel_id,
                    };
                    self.edit_rows(Some(conversation), None, &event.message_id, |dto| {
                        dto.pinned = false;
                        dto.pinned_by = None;
                        dto.pinned_at = None;
                    });
                }
                self.invalidate_for(name);
            }
            ServerEvent::ThreadReplyCountUpdated(event) => {
                self.reading_reply_count(
                    &event.parent_message_id,
                    event.reply_count,
                    event.last_reply_at,
                );
            }
            ServerEvent::ReadReceiptUpdated(event) => self.on_read_receipt(event),
            ServerEvent::NewNotification(event) => {
                self.w2_on_new_notification(&event, now);
                if !event.read {
                    let key = keys::op(keys::NOTIFICATION_COUNT);
                    self.note_direct_update(&key);
                    if let Some(count) = self.cache.notification_count_mut(&key) {
                        *count += 1;
                        self.view_changed(ViewKey::Rail);
                    }
                    // As for the unread counts below: a read already answered may have counted
                    // this one.
                    self.invalidate(&key);
                }
                let is_mention = matches!(
                    event.type_,
                    NotificationType::UserMention
                        | NotificationType::SpecialMention
                        | NotificationType::DirectMessage
                );
                let conversation = context(&event.channel_id, &event.direct_message_group_id);
                if let Some(conversation) = conversation
                    && is_mention
                    && !event.read
                {
                    let (Conversation::Channel { id } | Conversation::DirectMessage { id }) =
                        &conversation
                    else {
                        return;
                    };
                    let id = id.clone();
                    self.mention_notifications
                        .insert(event.notification_id, conversation.clone());
                    self.bump_unread(&conversation, &id, 0, 1);
                    // The bump is for an instant badge. A read already answered may have counted
                    // the row, and only the server's count is exact (the web's #817).
                    self.invalidate_for(name);
                }
            }
            ServerEvent::NotificationRead(event) => {
                self.w2_on_notification_read(&event.notification_id);
                if let Some(conversation) =
                    self.mention_notifications.remove(&event.notification_id)
                    && let Conversation::Channel { id } | Conversation::DirectMessage { id } =
                        &conversation
                {
                    let id = id.clone();
                    let before = self.dm_mentions(&conversation);
                    self.bump_unread(&conversation, &id, 0, -1);
                    self.dm_mentions_read(before - self.dm_mentions(&conversation));
                }
                // The server has the last word: its counts may have left this one out already,
                // and another device may have read the same one.
                self.invalidate(&keys::op(keys::UNREAD));
                self.invalidate(&keys::op(keys::NOTIFICATION_COUNT));
            }
            ServerEvent::VoiceChannelUserJoined(event) => {
                let user = channel_presence_user(event.user);
                self.on_voice_presence(&event.channel_id, name, |users| {
                    if !users.iter().any(|existing| existing.id == user.id) {
                        users.push(user);
                    }
                });
            }
            ServerEvent::VoiceChannelUserLeft(event) => {
                let user_id = event.user_id;
                self.on_voice_presence(&event.channel_id, name, |users| {
                    users.retain(|existing| existing.id != user_id);
                });
            }
            ServerEvent::VoiceChannelUserUpdated(event) => {
                let user = channel_presence_user(event.user);
                let mut listed = true;
                self.on_voice_presence(&event.channel_id, name, |users| {
                    listed = users.iter().any(|existing| existing.id == user.id);
                    if let Some(existing) = users.iter_mut().find(|existing| existing.id == user.id)
                    {
                        // Only the REST answer says whether the caller may moderate them.
                        let can_moderate = existing.can_moderate;
                        *existing = user;
                        existing.can_moderate = can_moderate;
                    }
                });
                // Not added from the event, which may come after they left: the server's list says.
                if !listed {
                    self.invalidate(&keys::scoped(keys::VOICE_PRESENCE, &event.channel_id));
                }
            }
            // W4: the web refetches; the ring is ours.
            ServerEvent::DmVoiceCallStarted(event) => {
                self.invalidate_for(name);
                self.w4_ring(&event, now);
            }
            ServerEvent::DmVoiceUserJoined(event) => {
                let user_id = event.user.id.clone();
                self.w4_dm_presence(&event.dm_group_id, &user_id, Some(event.user), name);
            }
            ServerEvent::DmVoiceUserLeft(event) => {
                self.w4_dm_presence(&event.dm_group_id, &event.user_id, None, name);
            }
            ServerEvent::DmVoiceUserUpdated(event) => {
                self.w4_dm_updated(&event.dm_group_id, event.user);
            }
            ServerEvent::UserProfileUpdated(event) => {
                if event.user_id == self.me_id() {
                    self.invalidate(&keys::op(keys::PROFILE));
                }
                self.invalidate(&keys::scoped(keys::USER, &event.user_id));
            }
            ServerEvent::UserTyping(event) => self.on_typing(event, now),
            // The transport refreshes and reauthenticates; only the expiry is kept, for `resume`.
            ServerEvent::TokenExpiring(event) => {
                self.token_expires_at_ms = Some(event.expires_at.as_millisecond().max(0) as u64);
            }
            ServerEvent::UserOnline(event) => self.on_presence(&event.user_id, event.status),
            ServerEvent::UserOffline(event) => {
                self.on_presence(&event.user_id, Some(PresenceStatus::Offline))
            }
            // The reason is kept for the end of the session: it picks which of our sentences the
            // sign-in screen says, and ends nothing (the refused refresh does). Only a live
            // session has one; the last event wins.
            ServerEvent::SessionTerminated(event) => {
                if matches!(self.session, SessionState::SignedIn { .. }) {
                    self.termination = Some(SignOutReason::from_wire(&event.reason.as_str()));
                }
            }
            // W4: the buffer the trim timeline reads grew.
            ServerEvent::EgressSegmentsReady(_) => {
                self.invalidate(&keys::op(keys::REPLAY_SESSION));
            }
            ServerEvent::ReplayBufferStopped(event) => {
                self.w4_replay_ended(&event.session_id, None);
            }
            ServerEvent::ReplayBufferFailed(event) => {
                self.w4_replay_ended(&event.session_id, Some(event.error));
            }
            // A clip queued by `queue_replay_capture` was made, or wasn't.
            ServerEvent::ReplayClipReady(event) => {
                let whole = |n: f64| {
                    if n.is_finite() {
                        n.max(0.0).round()
                    } else {
                        0.0
                    }
                };
                let clip = crate::model::CapturedClip {
                    clip_id: event.clip_id,
                    file_id: event.file_id,
                    duration_seconds: whole(event.duration_seconds).min(f64::from(u32::MAX)) as u32,
                    size_bytes: whole(event.size_bytes) as u64,
                    download_url: event.download_url,
                    message_id: event.message_id,
                };
                self.w4_clip_finished(
                    &event.job_id,
                    crate::model::ReplayClipResult::Saved { clip },
                );
            }
            ServerEvent::ReplayClipFailed(event) => {
                let message = if event.error.trim().is_empty() {
                    "Failed to capture replay".to_owned()
                } else {
                    event.error
                };
                self.w4_clip_finished(
                    &event.job_id,
                    crate::model::ReplayClipResult::Failed { message },
                );
            }
            // A new way into the account: a warning, and maybe a new row in the sessions.
            ServerEvent::DesktopSignIn(event) => {
                self.push_event(crate::platform::CoreEvent::DesktopSignedIn {
                    user_id: self.me_id().to_owned(),
                    ip_address: event.ip_address.clone().filter(|ip| !ip.is_empty()),
                    at_ms: event.signed_in_at.as_millisecond(),
                    provider_linked: matches!(
                        event.kind,
                        Some(semaphore_wire::types::DesktopSignInPayloadDtoKind::Link)
                    ),
                });
                self.invalidate(&keys::op(keys::SESSIONS));
            }
            // Who's listed changed. Named here rather than from the rules, which hold the web's
            // wider keys: `role_styles_event` and `w5b_event` read those by community.
            ServerEvent::MemberAddedToCommunity(_)
            | ServerEvent::MemberLeftCommunity(_)
            | ServerEvent::UserBanned(_)
            | ServerEvent::UserKicked(_) => {
                self.invalidate(&keys::op(keys::COMMUNITIES));
                self.invalidate(&keys::op(keys::MEMBERS));
                self.invalidate(&keys::op(VIEWERS));
            }
            // After a role given to or taken from this user, which channels they see changed
            // too (the web's `invalidateOwnChannels`).
            ServerEvent::RoleAssigned(ref event) => {
                self.invalidate_for_but(name, &ROLE_EVENT_NARROWED);
                self.reread_moderation(&event.community_id);
                if event.user_id == self.me_id() {
                    self.invalidate(&keys::op(keys::CHANNELS));
                }
            }
            ServerEvent::RoleUnassigned(ref event) => {
                self.invalidate_for_but(name, &ROLE_EVENT_NARROWED);
                self.reread_moderation(&event.community_id);
                if event.user_id == self.me_id() {
                    self.invalidate(&keys::op(keys::CHANNELS));
                }
            }
            // Overrides carry MUTE_PARTICIPANT too: that room's presence, no other.
            ServerEvent::ChannelPermissionsUpdated(ref event) => {
                self.invalidate_for_but(name, &[keys::VOICE_PRESENCE]);
                self.invalidate(&keys::scoped(keys::VOICE_PRESENCE, &event.channel_id));
            }
            ServerEvent::RoleDeleted(ref event) => {
                self.invalidate_for_but(name, &ROLE_EVENT_NARROWED);
                self.reread_moderation(&event.community_id);
            }
            ServerEvent::RoleUpdated(ref event) => {
                self.invalidate_for_but(name, &ROLE_EVENT_NARROWED);
                self.reread_moderation(&event.community_id);
            }
            ServerEvent::RoleCreated(_) => {
                self.invalidate_for_but(name, &ROLE_EVENT_NARROWED);
            }
            ServerEvent::TimeoutRemoved(_) | ServerEvent::UserTimedOut(_) => {
                self.invalidate_for_but(name, &TIMEOUT_NARROWED);
            }
            ServerEvent::ChannelCreated(_)
            | ServerEvent::ChannelDeleted(_)
            | ServerEvent::ChannelsReordered(_)
            | ServerEvent::ChannelUpdated(_)
            | ServerEvent::CommunityDeleted(_)
            | ServerEvent::CommunityUpdated(_) => self.invalidate_for(name),
            ServerEvent::PrivateChannelAdded(_) | ServerEvent::PrivateChannelRemoved(_) => {
                self.invalidate(&keys::op(VIEWERS));
            }
            // W5-A's hub changed the caches for these (a private channel joined or left, the
            // community's assets), and W5-B's for the unban.
            ServerEvent::AliasGroupCreated(_)
            | ServerEvent::AliasGroupDeleted(_)
            | ServerEvent::AliasGroupMembersUpdated(_)
            | ServerEvent::AliasGroupUpdated(_)
            | ServerEvent::CustomEmojiCreated(_)
            | ServerEvent::CustomEmojiDeleted(_)
            | ServerEvent::SoundboardSoundCreated(_)
            | ServerEvent::UserUnbanned(_)
            | ServerEvent::WebhookCreated(_)
            | ServerEvent::WebhookDeleted(_) => {}
            // A deleted sound may be this member's entrance choice, which now reads as deleted.
            ServerEvent::SoundboardSoundDeleted(event) => {
                self.invalidate(&keys::scoped(keys::ENTRANCE_SOUND, &event.community_id));
            }
            // Encrypted DMs: the device engine reads its devices and lists again.
            ServerEvent::E2eeDeviceAdded(_)
            | ServerEvent::E2eeDeviceWaiting(_) => self.e2ee.nudge(),
            ServerEvent::E2eeListChanged(event) => self.e2ee.list_changed(&event.user_id),
            ServerEvent::DmEncryptionChanged(event) => {
                self.e2ee.records_changed(&event.direct_message_group_id);
            }
            // A sealed reaction changed; clients read the message's rows.
            ServerEvent::SealedReactionChanged(_) => {}
            // My entrance sound choice changed on another device: read it again.
            ServerEvent::EntranceSoundUpdated(event) => {
                self.invalidate(&keys::scoped(keys::ENTRANCE_SOUND, &event.community_id));
            }
            // `w4_sound_event` above.
            ServerEvent::SoundboardSoundPlayed(_) | ServerEvent::SoundboardSoundStopped(_) => {}
            // W4: a DM call the other person declined, or one that ended.
            ServerEvent::DmVoiceCallDeclined(event) => self.w4_declined(&event),
            ServerEvent::DmVoiceCallEnded(event) => self.w4_ended(&event.dm_group_id),
            // A DM group was created, gained members or lost one, here or on another device. A
            // loaded list is never stale by itself, so nothing else would show it.
            ServerEvent::DmGroupCreated(_)
            | ServerEvent::DmGroupMemberAdded(_)
            | ServerEvent::DmGroupMemberLeft(_) => self.invalidate_for(name),
            // A friendship changed, here or by the other person: the friends list (and with it a
            // pending-request badge) is read again at once, not only when next shown (#1174).
            ServerEvent::FriendRequestNotify(event) => self.w2_on_friend_request(event, now),
            ServerEvent::FriendRequestAccepted(event)
            | ServerEvent::FriendRequestCancelled(event)
            | ServerEvent::FriendRequestDeclined(event) => {
                self.w2_friend_request_ended(&event.friendship_id);
                self.invalidate(&keys::op(keys::FRIENDS));
            }
            ServerEvent::FriendRemoved(_)
            | ServerEvent::FriendRequestSent(_)
            // This user blocked or unblocked someone, maybe on another device: the block list
            // (with the friends) is read again, and with it an open DM's composer notice (#1259).
            | ServerEvent::UserBlocksChanged(_) => {
                self.invalidate(&keys::op(keys::FRIENDS));
            }
            // An instance role given or taken: the admin entry and screens follow.
            ServerEvent::InstanceRolesUpdated(_) => self.invalidate_for(name),
            ServerEvent::ChannelNotificationLevelUpdated(event) => {
                let level = event
                    .level
                    .as_ref()
                    .map(|level| crate::commands::notify::level_from_wire(&level.as_str()));
                self.w2_on_channel_level(&event.channel_id, level, now);
            }
            ServerEvent::NotificationSettingsUpdated(event) => {
                self.w2_on_settings_updated(event, now);
            }
            ServerEvent::NotificationDismissed(event) => {
                let key = keys::op(keys::NOTIFICATIONS);
                self.note_direct_update(&key);
                let removed = self.cache.notifications_mut(&key).is_some_and(|pages| {
                    let before = pages.rows.len();
                    pages.rows.retain(|row| row.id != event.notification_id);
                    pages.rows.len() != before
                });
                if removed {
                    self.view_changed(ViewKey::Notifications);
                }
                self.invalidate(&keys::op(keys::NOTIFICATION_COUNT));
                self.invalidate(&keys::op(keys::UNREAD));
            }
            ServerEvent::NotificationsRead(event) => {
                self.invalidate(&keys::op(keys::NOTIFICATIONS));
                self.invalidate(&keys::op(keys::NOTIFICATION_COUNT));
                self.invalidate(&keys::op(keys::UNREAD));
                // A scope this version doesn't know is only refetched.
                if event.scope == NotificationsReadScope::All {
                    self.all_notifications_read();
                }
            }
            ServerEvent::Unknown { name, .. } => log::debug!("ignoring unknown event {name}"),
            ServerEvent::Malformed {
                name,
                payload,
                error,
            } => {
                self.on_malformed(&name, &payload, &error);
            }
        }
    }

    /// One thing the transport reported.
    pub fn apply_realtime(&mut self, event: RealtimeEvent, now: u64) {
        match event {
            RealtimeEvent::Connected { .. } => {
                log::debug!("socket connected");
                // Those of changes answered while the socket was down.
                self.actions.forget_pin_echoes();
                // The session survived whatever the server said about ending it.
                self.termination = None;
                if self.connection != ConnectionState::Suspended {
                    self.set_connection(ConnectionState::Connected);
                }
                // What was sent while the socket was down is missing, and more can be until the
                // server has joined the rooms: windows are marked now, before this connection's
                // events land in them, and read on `Subscribed`. The first connection follows no
                // gap, only what was asked before it.
                let after_gap = std::mem::replace(&mut self.had_connection, true);
                self.rooms = Some(Rooms {
                    after_gap,
                    joined: false,
                });
                let conversations: Vec<Conversation> = self.windows.keys().cloned().collect();
                for conversation in conversations {
                    if after_gap {
                        self.mark_window_stale(&conversation);
                    } else {
                        self.catch_up_live_edge(&conversation);
                    }
                }
                // Whatever failed may have failed for want of this connection.
                self.retry_failed_queries();
                self.release_parked_sends();
            }
            RealtimeEvent::Subscribed => {
                self.e2ee.reconnected();
                // Nothing to do if its connection is gone.
                if let Some(rooms) = &mut self.rooms {
                    rooms.joined = true;
                    let after_gap = rooms.after_gap;
                    // Role, overwrite and timeout events sent while the socket was down never
                    // reached core: read each held community's channel capabilities again, as
                    // the web's handlers would have, so the composer and the timeout notice are
                    // current.
                    self.refresh_channel_capabilities();
                    if after_gap {
                        self.start_resync();
                    } else {
                        self.catch_up_first_connection();
                    }
                }
            }
            RealtimeEvent::Disconnected { reason } => {
                log::debug!("socket disconnected: {reason}");
                self.rooms = None;
                // Events missed from here on would make the waiting ones wrong.
                self.w2.pending_presence.clear();
                self.actions.forget_pin_echoes();
                // Offline and suspended win, because they explain the drop and carry their own way back.
                if self.connection == ConnectionState::Connected {
                    self.set_connection(ConnectionState::Disconnected);
                }
            }
            RealtimeEvent::ConnectError { message } => {
                log::debug!("socket connect error: {message}");
                self.expire_parked_sends(now);
            }
            RealtimeEvent::Event { name, payload } => self.apply_event(&name, payload, now),
            // The socket survived, so no event was lost and nothing goes stale.
            RealtimeEvent::Resumed => {
                self.e2ee.nudge();
                log::debug!("socket resumed");
                self.set_connection(ConnectionState::Connected);
                self.had_connection = true;
                self.release_parked_sends();
            }
            // The session can't be recovered, so end it as a sign-out would, without a logout call.
            RealtimeEvent::AuthLost { reason } => {
                log::warn!(
                    "session lost: {}",
                    reason.as_deref().unwrap_or("no reason given")
                );
                // Its own reason, when it is one of ours, wins over a `sessionTerminated` one.
                let own = reason
                    .as_deref()
                    .map(SignOutReason::from_wire)
                    .filter(|own| *own != SignOutReason::Expired);
                if own.is_some() {
                    self.termination = own;
                }
                self.end_session(SignOutReason::Expired);
            }
            RealtimeEvent::Reauthenticated { result } => {
                match serde_json::from_value::<ReauthenticateResultDto>(result) {
                    Ok(ReauthenticateResultDto {
                        ok: true,
                        expires_at: Some(expires_at),
                        ..
                    }) => {
                        self.token_expires_at_ms = Some(expires_at.as_millisecond().max(0) as u64);
                    }
                    Ok(result) => log::warn!("reauthentication refused: {:?}", result.error),
                    Err(error) => log::warn!("unreadable reauthentication result: {error}"),
                }
            }
        }
    }
}

fn count_id(count: &wire::UnreadCountDto) -> Option<&str> {
    count
        .channel_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .or(count.direct_message_group_id.as_deref())
}

impl Core {
    /// A burst from the transport, as one change: a host draining its channel on wakeup gets one
    /// `MessagesChanged` per conversation, however many events there were.
    pub fn ingest_batch(&self, events: Vec<RealtimeEvent>) {
        self.ingest_batch_while(events, || true);
    }

    /// [`Self::ingest`] for a transport that may be ending: `current` is asked under core's lock,
    /// so once it says no, nothing more of that transport's is applied. Nobody waits for anybody,
    /// so a listener may end the transport from inside a delivery.
    pub fn ingest_while(&self, event: RealtimeEvent, current: impl FnOnce() -> bool) {
        self.ingest_batch_while(vec![event], current);
    }

    fn ingest_batch_while(&self, events: Vec<RealtimeEvent>, current: impl FnOnce() -> bool) {
        let mut lost = events
            .iter()
            .any(|event| matches!(event, RealtimeEvent::AuthLost { .. }));
        self.write(|state, now| {
            if !current() {
                lost = false;
                return;
            }
            for event in events {
                state.apply_realtime(event, now);
            }
            state.trim_windows();
        });
        // Ending the session forgot idle here; the transport must not carry it into the next one.
        if lost && let Some(services) = self.services() {
            services.realtime.set_idle(false);
        }
    }

    /// Who's typing here now, by wall clock: expiry needs no timer in core, but a UI that wants it
    /// to disappear on time re-reads after [`TYPING_TIMEOUT_MS`].
    pub fn typing_users(&self, conversation: Conversation) -> Vec<UserView> {
        let now = self.now_ms();
        self.write(|state, _| {
            let ids: Vec<String> = state
                .typing
                .get(&conversation)
                .map(|users| {
                    users
                        .iter()
                        .filter(|(_, at)| now.saturating_sub(*at) < TYPING_TIMEOUT_MS)
                        .map(|(id, _)| id.clone())
                        .collect()
                })
                .unwrap_or_default();
            ids.iter().map(|id| state.user_or_stub(id)).collect()
        })
    }

    /// Who in this cached presence is deafened, and who a moderator muted, by user id.
    pub(crate) fn presence_marks(state: &State, channel_id: &str) -> (Vec<String>, Vec<String>) {
        let mut deafened = Vec::new();
        let mut server_muted = Vec::new();
        if let Some(presence) = state
            .cache
            .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, channel_id))
        {
            for user in crate::commands::calls::PresenceUsers::channel(&presence.users) {
                if user.is_deafened {
                    deafened.push(user.id.to_owned());
                }
                if user.is_server_muted {
                    server_muted.push(user.id.to_owned());
                }
            }
        }
        (deafened, server_muted)
    }

    /// Every voice user in this cached presence, for diagnostics and views.
    pub(crate) fn presence_users(state: &State, channel_id: &str) -> Vec<UserView> {
        state
            .cache
            .voice_presence(&keys::scoped(keys::VOICE_PRESENCE, channel_id))
            .map(|presence| {
                crate::commands::calls::PresenceUsers::channel(&presence.users)
                    .map(presence_user_view)
                    .collect()
            })
            .unwrap_or_default()
    }
}

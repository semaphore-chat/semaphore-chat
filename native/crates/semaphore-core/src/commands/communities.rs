//! Communities, channels, members, emoji and mention candidates.

use super::community_admin::admin_keys;
use super::{SPECIAL_MENTIONS, mention_rank};
use crate::cache::{QueryKey, keys};
use crate::client::{Core, State, user_view};
use crate::model::{
    ChannelKind, ChannelPermissions, ChannelPreset, ChannelRow, CommunityRow, DisplayRole,
    DraftLength, EmojiView, InboxUnread, LoadState, MemberList, MemberSource, MemberView,
    MentionCandidate, MentionKind, MessageDraft, RailCounts, RemovalCause, UserView,
};
use crate::platform::CoreError;
use semaphore_wire::enums::ChannelType;
use semaphore_wire::types as wire;

/// How many mention groups the `@` list offers, as the web's `useMentionAutocomplete` does.
const MENTION_GROUPS_OFFERED: usize = 5;

/// W5: the wire preset as the model's.
pub(crate) fn channel_preset(preset: &semaphore_wire::enums::ChannelPreset) -> ChannelPreset {
    use semaphore_wire::enums::ChannelPreset as Wire;
    match preset {
        Wire::Normal => ChannelPreset::Normal,
        Wire::ReadOnly => ChannelPreset::ReadOnly,
        Wire::Announcement => ChannelPreset::Announcement,
        Wire::ModsOnly => ChannelPreset::ModsOnly,
        Wire::Custom => ChannelPreset::Custom,
        Wire::Unknown(_) => ChannelPreset::Unknown,
    }
}

fn channel_permissions(capability: &wire::ChannelCapabilitiesDto) -> ChannelPermissions {
    ChannelPermissions {
        post: capability.post,
        attach: capability.attach,
        react: capability.react,
        thread_reply: capability.thread_reply,
        connect: capability.connect,
        speak: capability.speak,
        video: capability.video,
        share: capability.share,
        manage_permissions: capability.manage_permissions,
        posting_role_names: capability.posting_role_names.clone(),
        timed_out_until_ms: capability.timed_out_until.map(|at| at.as_millisecond()),
    }
}

impl State {
    /// A community member as the lists show one.
    pub(crate) fn member_view(
        &self,
        member: &wire::MembershipResponseDto,
        presence: Option<&crate::cache::Presence>,
        me_id: &str,
    ) -> MemberView {
        // The user's own entry is what events keep fresh.
        let user = self
            .cache
            .user(&keys::scoped(keys::USER, &member.user_id))
            .or(member.user.as_ref());
        // The web's `computeDisplayRole`: every role but the default Member one, highest (lowest
        // position) first: the profile's "Roles". The first is the list's display role.
        let mut roles: Vec<DisplayRole> = member
            .roles
            .iter()
            .filter(|role| !super::roles::is_fixed(role))
            .map(|role| DisplayRole {
                name: role.name.clone(),
                position: role.position as i32,
            })
            .collect();
        // Stable: equal positions keep the server's order, as `min_by_key` did.
        roles.sort_by_key(|role| role.position);
        let display_role = roles.first().cloned();
        MemberView {
            user: user.map(user_view).unwrap_or_else(|| UserView {
                id: member.user_id.clone(),
                ..UserView::default()
            }),
            status: user.and_then(|user| user.status.clone()),
            // This client is connected even before the map says so.
            online: member.user_id == me_id
                || presence.is_some_and(|presence| presence.is_online(&member.user_id)),
            idle: presence.is_some_and(|presence| presence.is_idle(&member.user_id)),
            display_role,
            roles,
            joined_at_ms: Some(member.joined_at.as_millisecond()),
        }
    }

    /// `memberSource`, and whether the channel's own list is who sees it (`restricted` said by
    /// the server) or its member rows (an older one).
    pub(crate) fn member_source(&mut self, channel_id: &str) -> (MemberSource, bool) {
        let Some(community_id) = self.community_of_channel(channel_id) else {
            return (MemberSource::Pending, false);
        };
        let channels_key = keys::scoped(keys::CHANNELS, &community_id);
        self.ensure_query(channels_key.clone());
        let Some(is_private) = self
            .cache
            .channels(&channels_key)
            .and_then(|channels| channels.iter().find(|c| c.id == channel_id))
            .map(|c| c.is_private)
        else {
            return (MemberSource::Pending, false);
        };
        let key = keys::scoped(keys::CAPABILITIES, &community_id);
        self.ensure_query(key.clone());
        let restricted = match self.cache.capabilities(&key) {
            Some(caps) => caps
                .channels
                .iter()
                .find(|c| c.channel_id == channel_id)
                .and_then(|c| c.restricted),
            // No view shows these reads, so their failure is counted, not kept as an error.
            None if self.failed_queries.attempts(&key) == 0 => {
                return (MemberSource::Pending, false);
            }
            None => None,
        };
        match restricted {
            Some(true) => (MemberSource::Channel, true),
            // A cached "not restricted" from before it was made private still asks the server.
            Some(false) if is_private => (MemberSource::Channel, true),
            None if is_private => (MemberSource::Channel, false),
            _ => (MemberSource::Community, false),
        }
    }
}

impl Core {
    pub fn communities(&self) -> Vec<CommunityRow> {
        self.write(|state, _| {
            let key = keys::op(keys::COMMUNITIES);
            state.ensure_query(key.clone());
            state.ensure_query(keys::op(keys::UNREAD));
            let communities = state.cache.communities(&key).cloned().unwrap_or_default();
            communities
                .into_iter()
                .map(|community| {
                    let (mut unread, mut mention) = (0, 0);
                    let channels = state
                        .cache
                        .channels(&keys::scoped(keys::CHANNELS, &community.id));
                    for channel in channels.into_iter().flatten() {
                        let (channel_unread, channel_mention) = state.unread_for(&channel.id);
                        unread += channel_unread;
                        mention += channel_mention;
                    }
                    CommunityRow {
                        id: community.id,
                        name: community.name,
                        avatar_file_id: community.avatar,
                        unread_count: unread,
                        mention_count: mention,
                    }
                })
                .collect()
        })
    }

    pub fn channels(&self, community_id: String) -> Vec<ChannelRow> {
        self.write(|state, _| {
            let key = keys::scoped(keys::CHANNELS, &community_id);
            state.ensure_query(key.clone());
            state.ensure_query(keys::op(keys::UNREAD));
            let capabilities_key = keys::scoped(keys::CAPABILITIES, &community_id);
            state.ensure_query(capabilities_key.clone());
            let mut channels = state.cache.channels(&key).cloned().unwrap_or_default();
            channels.sort_by_key(|channel| channel.position);
            channels
                .into_iter()
                .map(|channel| {
                    let kind = match channel.type_ {
                        ChannelType::Text => ChannelKind::Text,
                        ChannelType::Voice => ChannelKind::Voice,
                        _ => ChannelKind::Unknown,
                    };
                    if kind == ChannelKind::Voice {
                        state.ensure_query(keys::scoped(keys::VOICE_PRESENCE, &channel.id));
                    }
                    let (unread_count, mention_count) = state.unread_for(&channel.id);
                    let voice_users = Core::presence_users(state, &channel.id);
                    let (voice_deafened, voice_server_muted) =
                        Core::presence_marks(state, &channel.id);
                    let permissions =
                        state
                            .cache
                            .capabilities(&capabilities_key)
                            .and_then(|capabilities| {
                                capabilities
                                    .channels
                                    .iter()
                                    .find(|capability| capability.channel_id == channel.id)
                                    .map(channel_permissions)
                            });
                    ChannelRow {
                        preset: channel_preset(&channel.preset),
                        slowmode_seconds: channel.slowmode_seconds.max(0) as u32,
                        permissions,
                        community_id: channel.community_id,
                        is_private: channel.is_private,
                        position: channel.position as i32,
                        name: channel.name,
                        id: channel.id,
                        kind,
                        unread_count,
                        mention_count,
                        voice_users,
                        voice_deafened,
                        voice_server_muted,
                    }
                })
                .collect()
        })
    }

    /// `None` until the first page has loaded. `ViewKey::Members` says when to read again.
    pub fn members(&self, community_id: String) -> Option<MemberList> {
        self.write(|state, _| {
            let key = keys::scoped(keys::MEMBERS, &community_id);
            let presence_key = keys::op(keys::PRESENCE);
            state.ensure_query(key.clone());
            state.ensure_query(presence_key.clone());
            let me_id = state.me_id().to_owned();
            let pages = state.cache.members(&key)?;
            let presence = state.cache.presence(&presence_key);
            let members = pages
                .members
                .iter()
                .map(|member| state.member_view(member, presence, &me_id))
                .collect();
            Some(MemberList {
                members,
                truncated: pages.truncated,
            })
        })
    }

    /// Whether the online map the members panel reads has loaded: until it has, everyone but us
    /// would read as offline, so the panel waits for it (as the web's counts its presence query).
    /// `Failed` once its fetch is recorded as failed.
    pub fn members_presence(&self) -> LoadState {
        self.write(|state, _| {
            let key = keys::op(keys::PRESENCE);
            state.ensure_query(key.clone());
            if state.cache.presence(&key).is_some() {
                LoadState::Ready
            } else if let Some(error) = state.failed_queries.get(&key) {
                LoadState::Failed {
                    error: error.clone(),
                }
            } else {
                LoadState::Loading
            }
        })
    }

    /// The mentions of this user waiting in text channels, every community's (the web's inbox
    /// count, `inboxUnread`, beside `RailCounts::dm_unread`). Read from the unread counts, so a
    /// community whose channels aren't loaded counts too, and a DM's notification is not counted
    /// again. Zero until they load; `ViewKey::Rail` says when to read again.
    pub fn inbox_mentions(&self) -> u32 {
        self.write(|state, _| {
            let unread_key = keys::op(keys::UNREAD);
            state.ensure_query(unread_key.clone());
            state
                .cache
                .unread_counts(&unread_key)
                .into_iter()
                .flatten()
                .filter(|count| {
                    count.direct_message_group_id.is_none() && count.channel_id.is_some()
                })
                // An entry without a type (one the socket inserted) counts, as on the web.
                .filter(|count| !matches!(count.channel_type, Some(ChannelType::Voice)))
                .map(|count| count.mention_count.max(0) as u32)
                .sum()
        })
    }

    /// The tray, dock and Inbox's counters: unread DM messages plus mentions, where mentions are
    /// the unread notifications without the DMs' own. Zero signed out; `ViewKey::Badge` says when
    /// to read again.
    pub fn inbox_unread(&self) -> InboxUnread {
        self.write(|state, _| {
            state.ensure_query(keys::op(keys::UNREAD));
            state.ensure_query(keys::op(keys::NOTIFICATION_COUNT));
            state.ensure_query(keys::op(keys::FRIENDS));
            state.inbox_unread()
        })
    }

    /// The rail's counters. Zero until they load; `ViewKey::Rail` says when to read again.
    pub fn rail_counts(&self) -> RailCounts {
        self.write(|state, _| {
            let unread_key = keys::op(keys::UNREAD);
            let notifications_key = keys::op(keys::NOTIFICATION_COUNT);
            state.ensure_query(unread_key.clone());
            state.ensure_query(notifications_key.clone());
            let dm_unread = state
                .cache
                .unread_counts(&unread_key)
                .into_iter()
                .flatten()
                .filter(|count| count.direct_message_group_id.is_some())
                .map(|count| count.unread_count.max(0) as u32)
                .sum();
            RailCounts {
                dm_unread,
                notifications_unread: state
                    .cache
                    .notification_count(&notifications_key)
                    .map_or(0, |count| (*count).max(0) as u32),
            }
        })
    }

    /// A community's custom emoji. `ViewKey::Mentionables` says when to read again.
    pub fn custom_emojis(&self, community_id: String) -> Vec<EmojiView> {
        self.write(|state, _| {
            let key = keys::scoped(keys::EMOJIS, &community_id);
            state.ensure_query(key.clone());
            state
                .cache
                .emojis(&key)
                .into_iter()
                .flatten()
                .map(|emoji| EmojiView {
                    id: emoji.id.clone(),
                    name: emoji.name.clone(),
                    file_id: emoji.file_id.clone(),
                })
                .collect()
        })
    }

    /// One of a community's custom emoji by id, without copying the list. Same query and cache
    /// key as [`Self::custom_emojis`].
    pub fn custom_emoji_by_id(&self, community_id: String, emoji_id: String) -> Option<EmojiView> {
        self.write(|state, _| {
            let key = keys::scoped(keys::EMOJIS, &community_id);
            state.ensure_query(key.clone());
            state
                .cache
                .emojis(&key)
                .into_iter()
                .flatten()
                .find(|emoji| emoji.id == emoji_id)
                .map(|emoji| EmojiView {
                    id: emoji.id.clone(),
                    name: emoji.name.clone(),
                    file_id: emoji.file_id.clone(),
                })
        })
    }

    /// Whether a community's custom emoji list has arrived, so an id it lacks really is unknown
    /// (deleted, or another community's) and not just not fetched yet.
    pub fn custom_emojis_loaded(&self, community_id: String) -> bool {
        self.read(|state| {
            state
                .cache
                .emojis(&keys::scoped(keys::EMOJIS, &community_id))
                .is_some()
        })
    }

    /// [`Core::mention_candidates`] in a channel: for a restricted one, only the people who see
    /// it are offered (nobody until that is known).
    pub fn channel_mention_candidates(
        &self,
        community_id: String,
        channel_id: String,
        query: String,
    ) -> Vec<MentionCandidate> {
        let mut candidates = self.mention_candidates(community_id, query.clone());
        if query.starts_with('#') {
            return candidates;
        }
        let needle = query.strip_prefix('@').unwrap_or(&query).to_lowercase();
        match self.member_source(channel_id.clone()) {
            MemberSource::Community => candidates,
            MemberSource::Pending => {
                candidates.retain(|c| c.kind != MentionKind::User);
                candidates
            }
            MemberSource::Channel => {
                // The server's search is over the community, a few at a time: filtering its
                // answer could lose everyone, so match against the channel's own list.
                let mut people: Vec<(u8, String, MentionCandidate)> = self
                    .channel_members(channel_id)
                    .members
                    .into_iter()
                    .filter_map(|member| {
                        let user = member.user;
                        let display = user.display_name.clone().unwrap_or(user.username.clone());
                        let (handle, shown) =
                            (user.username.to_lowercase(), display.to_lowercase());
                        (handle.contains(&needle) || shown.contains(&needle)).then(|| {
                            (
                                mention_rank(&needle, &handle, &shown),
                                handle,
                                MentionCandidate {
                                    kind: MentionKind::User,
                                    id: user.id,
                                    label: display,
                                    insert_text: format!("@{}", user.username),
                                    avatar_file_id: user.avatar_file_id,
                                },
                            )
                        })
                    })
                    .collect();
                people.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
                people.truncate(super::MENTION_SEARCH_LIMIT as usize);
                // They go where the community's people were: after `@here` and the groups when
                // nothing is typed, else after a special typed in full.
                let at = if needle.is_empty() {
                    candidates.retain(|c| c.kind != MentionKind::User);
                    candidates.len()
                } else {
                    candidates.retain(|c| c.kind != MentionKind::User);
                    candidates
                        .iter()
                        .position(|c| {
                            c.kind != MentionKind::Special || c.label.to_lowercase() != needle
                        })
                        .unwrap_or(candidates.len())
                };
                candidates.splice(at..at, people.into_iter().map(|(_, _, c)| c));
                candidates
            }
        }
    }

    /// Completions for what's typed after `@` or `#`, with or without its trigger: `@here` and
    /// `@channel`, the community's mention groups, then people, or its channels after `#`. A
    /// non-empty query ranks matches best first (see [`mention_rank`]), then people, groups and
    /// specials (a special typed in full comes first), then by handle; an empty query keeps the
    /// unranked order.
    pub fn mention_candidates(&self, community_id: String, query: String) -> Vec<MentionCandidate> {
        self.write(|state, _| {
            if let Some(channel_query) = query.strip_prefix('#') {
                let key = keys::scoped(keys::MENTIONABLE, &community_id);
                state.ensure_query(key.clone());
                let needle = channel_query.to_lowercase();
                let mut channels: Vec<(u8, String, MentionCandidate)> = state
                    .cache
                    .mentionable_channels(&key)
                    .into_iter()
                    .flatten()
                    .filter(|channel| channel.name.to_lowercase().contains(&needle))
                    .map(|channel| {
                        let handle = channel.name.to_lowercase();
                        let rank = mention_rank(&needle, &handle, &handle);
                        (
                            rank,
                            handle,
                            MentionCandidate {
                                kind: MentionKind::Channel,
                                id: channel.id.clone(),
                                label: channel.name.clone(),
                                insert_text: format!("#{}", channel.name),
                                avatar_file_id: None,
                            },
                        )
                    })
                    .collect();
                if !needle.is_empty() {
                    channels.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
                }
                return channels
                    .into_iter()
                    .map(|(_, _, candidate)| candidate)
                    .collect();
            }
            let needle = query.strip_prefix('@').unwrap_or(&query).to_lowercase();
            let specials: Vec<(String, MentionCandidate)> = SPECIAL_MENTIONS
                .iter()
                .filter_map(|special| {
                    let handle = special.to_lowercase();
                    (needle.is_empty() || handle.contains(&needle)).then(|| {
                        (
                            handle,
                            MentionCandidate {
                                kind: MentionKind::Special,
                                id: (*special).to_owned(),
                                label: (*special).to_owned(),
                                insert_text: format!("@{special}"),
                                avatar_file_id: None,
                            },
                        )
                    })
                })
                .collect();
            let groups_key = keys::scoped(admin_keys::ALIAS_GROUPS, &community_id);
            state.ensure_query(groups_key.clone());
            let mut groups: Vec<(String, &wire::AliasGroupSummaryDto)> = state
                .w5a_alias_groups(&groups_key)
                .into_iter()
                .flatten()
                .filter_map(|group| {
                    let name = group.name.to_lowercase();
                    (needle.is_empty() || name.contains(&needle)).then_some((name, group))
                })
                .collect();
            groups.sort_by(|(a, _), (b, _)| {
                if !needle.is_empty() {
                    mention_rank(&needle, a, a)
                        .cmp(&mention_rank(&needle, b, b))
                        .then_with(|| a.cmp(b))
                } else {
                    a.cmp(b)
                }
            });
            let groups: Vec<(String, MentionCandidate)> = groups
                .into_iter()
                .take(MENTION_GROUPS_OFFERED)
                .map(|(name, group)| {
                    (
                        name,
                        MentionCandidate {
                            kind: MentionKind::Alias,
                            id: group.id.clone(),
                            label: format!(
                                "{} member{}",
                                group.member_count,
                                if group.member_count == 1 { "" } else { "s" }
                            ),
                            insert_text: format!("@{}", group.name),
                            avatar_file_id: None,
                        },
                    )
                })
                .collect();
            let key = QueryKey::new(&[keys::MEMBER_SEARCH, &community_id, &needle]);
            state.ensure_query(key.clone());
            state.cache.touch(&key);
            let users: Vec<(String, String, MentionCandidate)> = state
                .cache
                .member_search(&key)
                .into_iter()
                .flatten()
                .filter_map(|member| member.user.as_ref())
                .map(|user| {
                    let display = user
                        .display_name
                        .clone()
                        .unwrap_or_else(|| user.username.clone());
                    (
                        user.username.to_lowercase(),
                        display.to_lowercase(),
                        MentionCandidate {
                            kind: MentionKind::User,
                            id: user.id.clone(),
                            label: display,
                            insert_text: format!("@{}", user.username),
                            avatar_file_id: user.avatar_url.clone(),
                        },
                    )
                })
                .collect();
            if needle.is_empty() {
                let mut candidates = Vec::new();
                candidates.extend(specials.into_iter().map(|(_, candidate)| candidate));
                candidates.extend(groups.into_iter().map(|(_, candidate)| candidate));
                candidates.extend(users.into_iter().map(|(_, _, candidate)| candidate));
                return candidates;
            }
            let mut ranked: Vec<(u8, u8, String, MentionCandidate)> = Vec::new();
            for (handle, candidate) in specials {
                let rank = mention_rank(&needle, &handle, &handle);
                // Typed in full it is the special, whoever took the name: the composers read an
                // unpicked `@channel` from the first candidate that inserts it.
                let kind = if rank == 0 { 0 } else { 3 };
                ranked.push((rank, kind, handle, candidate));
            }
            for (handle, candidate) in groups {
                let rank = mention_rank(&needle, &handle, &handle);
                ranked.push((rank, 2, handle, candidate));
            }
            for (handle, display, candidate) in users {
                let rank = mention_rank(&needle, &handle, &display);
                ranked.push((rank, 1, handle, candidate));
            }
            ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
            ranked
                .into_iter()
                .map(|(_, _, _, candidate)| candidate)
                .collect()
        })
    }
}

impl Core {
    /// This user leaves the community. Only once the server agrees does anything change: core
    /// then drops the community at once, as for a kick (leaving its call, if this user is in one
    /// there), and sends `CoreEvent::CommunityRemoved { cause: Left }`, which closes what's open
    /// there without a notice. The `memberLeftCommunity` that follows changes nothing more. The
    /// owner is refused: `CoreError::Refused` with the server's message, and their call stays.
    /// A 404 (not a member any more: left or removed while this client didn't hear it) is the
    /// same as leaving.
    pub async fn leave_community(&self, community_id: String) -> Result<(), CoreError> {
        let services = self
            .services()
            .ok_or_else(|| crate::resync::unavailable("leaving a community"))?;
        match services
            .backend
            .membership_controller_leave_community(community_id.clone())
            .await
        {
            Ok(()) => {}
            Err(error) if error.status == 404 => {}
            Err(error) => return Err(self.backend_refused(error)),
        }
        self.write(|state, _| state.w5b_removed(&community_id, RemovalCause::Left));
        Ok(())
    }

    /// How long `draft` is as the server counts it, against the server's `maxMessageLength`, and
    /// whether the composer shows a counter (`DraftLength`). Cheap: call it on every change.
    pub fn draft_length(&self, draft: &MessageDraft) -> DraftLength {
        crate::text::draft_length(draft, self.max_message_length())
    }

    /// The server's `maxMessageLength`; 0 (no limit) before a probe and from an older server.
    pub fn max_message_length(&self) -> u32 {
        self.read(|state| {
            state
                .auth
                .server_info
                .as_ref()
                .map_or(0, |info| info.max_message_length)
        })
    }

    /// The draft is over the server's limit: refused here, as the server would, before anything
    /// is shown or sent.
    pub(crate) fn refuse_too_long(&self, draft: &MessageDraft) -> Result<(), CoreError> {
        let length = self.draft_length(draft);
        if !length.over {
            return Ok(());
        }
        Err(CoreError::Refused {
            code: "MESSAGE_TOO_LONG".into(),
            message: format!(
                "Messages can be at most {} characters. This one has {}.",
                length.limit, length.count
            ),
        })
    }
}

impl State {
    /// The Inbox counters from what's cached: a DM's mentionCount is already in the notification
    /// count, so subtracting it leaves the channel mentions and replies.
    pub(crate) fn inbox_unread(&self) -> InboxUnread {
        if self.me.is_none() {
            return InboxUnread::default();
        }
        let non_negative = |value: i64| u32::try_from(value.max(0)).unwrap_or(u32::MAX);
        let (mut direct_messages, mut dm_mentions) = (0u32, 0u32);
        for count in self
            .cache
            .unread_counts(&keys::op(keys::UNREAD))
            .into_iter()
            .flatten()
            .filter(|count| count.direct_message_group_id.is_some())
        {
            direct_messages = direct_messages.saturating_add(non_negative(count.unread_count));
            dm_mentions = dm_mentions.saturating_add(non_negative(count.mention_count));
        }
        let notifications = self
            .cache
            .notification_count(&keys::op(keys::NOTIFICATION_COUNT))
            .map_or(0, |count| non_negative(*count));
        let mentions = if self.w2.all_read_pending.is_some() {
            0
        } else {
            notifications.saturating_sub(dm_mentions)
        };
        // Requests are no notification rows, so a mark-all on its way leaves them counted.
        let friend_requests = self
            .cache
            .friends(&keys::op(keys::FRIENDS))
            .map_or(0, |data| {
                u32::try_from(data.requests.received.len()).unwrap_or(u32::MAX)
            });
        InboxUnread {
            direct_messages,
            mentions,
            friend_requests,
            total: direct_messages
                .saturating_add(mentions)
                .saturating_add(friend_requests),
        }
    }
}

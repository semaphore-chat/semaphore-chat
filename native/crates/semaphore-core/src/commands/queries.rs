//! Fetching queries into the cache, and what a UI reads about their load state.

use super::community_admin::admin_keys;
use super::{MAX_MEMBERS, MEMBER_PAGE_SIZE, MENTION_SEARCH_LIMIT, key_for};
use crate::cache::{CacheValue, MemberPages, QueryKey, keys};
use crate::client::{Core, State};
use crate::model::{LoadState, SessionState, SignOutReason, ViewKey};
use crate::platform::CoreError;
use crate::realtime::RealtimeEvent;
use crate::resync::{failed, unavailable};
use crate::retry::RetryClass;

/// How many outdated counts in a row are dropped before one is shown anyway.
const MAX_DROPPED_COUNTS: u8 = 2;

impl Core {
    pub(crate) async fn fetch_query(&self, key: QueryKey) {
        log::debug!("query fetch start op={}", key.op());
        let epoch = self.read(|state| state.session_epoch);
        let probe = self.probing();
        let result = probe.fetch_value(&key).await;
        // What the failure says about asking again; a failure core made itself (no backend, no
        // fetch for the key) is permanent.
        let class = probe
            .take_probed_failure()
            .map_or(RetryClass::Permanent, |error| RetryClass::of(&error));
        // An outdated count was dropped, so its waiters wait on for the next one.
        let mut dropped = false;
        self.write(|state, now| {
            // A session has ended since: this answer, and the `fetching` mark, aren't the next one's.
            if state.session_epoch != epoch {
                return;
            }
            // Gone means the session it belonged to is over: sign-out clears these.
            let Some(dirty) = state.fetching.remove(&key) else {
                return;
            };
            let dropped_in_a_row = state.w2.dropped_counts.remove(&key).unwrap_or(0);
            match result {
                // Role styles that changed while this was in flight: the cached ones have the
                // change patched in, and this answer may not. The next read replaces them.
                Ok(_)
                    if dirty
                        && key.op() == keys::ROLE_STYLES
                        && state.cache.get(&key).is_some() =>
                {
                    state.failed_queries.remove(&key);
                    state.invalidate(&key);
                }
                // A level or the settings written while this read was out (an event, or a
                // change's answer): the cache is newer than the answer.
                Ok(_)
                    if dirty
                        && matches!(key.op(), keys::CHANNEL_LEVEL | keys::NOTIFY_SETTINGS)
                        && state.cache.get(&key).is_some_and(|entry| !entry.stale) =>
                {
                    state.failed_queries.remove(&key);
                }
                // A count that changed while this was in flight: showing the answer would move
                // the badge back until the next read. Only so many in a row, or a steady stream
                // of events would keep the count from ever landing.
                Ok(_)
                    if dirty
                        && matches!(key.op(), keys::UNREAD | keys::NOTIFICATION_COUNT)
                        && dropped_in_a_row < MAX_DROPPED_COUNTS
                        && state.cache.get(&key).is_some() =>
                {
                    dropped = true;
                    state
                        .w2
                        .dropped_counts
                        .insert(key.clone(), dropped_in_a_row + 1);
                    state.failed_queries.remove(&key);
                    state.invalidate(&key);
                }
                Ok(mut value) => {
                    if dirty && key.op() == keys::NOTIFICATIONS {
                        state.w2_keep_newer_notifications(&key, &mut value);
                    }
                    if let CacheValue::MemberSearch(members) = &value {
                        // Members carry their user, so authors need no request of their own.
                        for user in members.iter().filter_map(|member| member.user.as_ref()) {
                            let user_key = keys::scoped(keys::USER, &user.id);
                            state
                                .cache
                                .set(user_key.clone(), CacheValue::User(user.clone()), now);
                            state.query_changed(&user_key);
                        }
                    }
                    if let CacheValue::Members(pages) = &value {
                        state.seed_users_from_members(pages, now);
                    }
                    if let CacheValue::OnlineMembers(Some(online)) = &value {
                        state.seed_users(online.members.iter().map(|member| &member.user), now);
                    }
                    let search = matches!(value, CacheValue::MemberSearch(_));
                    let lost = match &value {
                        CacheValue::Channels(new) if key.op() == keys::CHANNELS => {
                            state.w5a_lost_channels(&key, new, dirty)
                        }
                        _ => Vec::new(),
                    };
                    let channels = matches!(value, CacheValue::Channels(_));
                    state.cache.set(key.clone(), value, now);
                    // Who a sealed message is from is checked against the list of chats.
                    if key.op() == keys::DMS {
                        state.take_previews();
                        state.e2ee.wake();
                    }
                    if channels {
                        state.sync_channel_bitrate();
                    }
                    for channel_id in lost {
                        state
                            .w5a_drop_channel(key.segments.get(1).map_or("", |id| id), &channel_id);
                    }
                    state.failed_queries.remove(&key);
                    log::debug!("query fetch ok op={}", key.op());
                    if search {
                        // One per typed mention query: keep the recent ones, not the session's.
                        state
                            .cache
                            .evict_least_used(keys::MEMBER_SEARCH, super::MEMBER_SEARCHES_KEPT);
                    }
                    // W4: an answer that was out when its data changed is from before the change.
                    state.w4.answer_dirty = dirty;
                    state.query_changed(&key);
                    state.w4.answer_dirty = false;
                    if dirty {
                        // It changed while this was in flight, so this answer may be old.
                        state.invalidate(&key);
                    }
                }
                Err(error) => {
                    if matches!(key.op(), keys::ROLE_STYLES | keys::ONLINE_MEMBERS) {
                        state.failed_extras.insert(key.clone());
                    }
                    let shown = State::shows_failure(&key);
                    let retry_at = state.failed_queries.record(
                        key.clone(),
                        shown.then(|| error.view()),
                        class,
                        now,
                        state.retry_seed,
                    );
                    // Alerts waiting for the settings get one retry; after that they'd be late.
                    if key.op() == keys::NOTIFY_SETTINGS && state.failed_queries.attempts(&key) > 1
                    {
                        state.w2.friend_waiting.clear();
                    }
                    // The operation only: a key's later segments can hold typed search text.
                    log::warn!(
                        "fetching {} failed (try {}, again in {} ms): {error}",
                        key.op(),
                        state.failed_queries.attempts(&key),
                        retry_at.saturating_sub(now)
                    );
                    for view in state.views_showing(&key) {
                        state.view_changed(view);
                    }
                }
            }
        });
        if key.op() == keys::UNREAD && !dropped {
            self.counts_read_ended().notify_waiters();
        }
    }

    async fn fetch_value(&self, key: &QueryKey) -> Result<CacheValue, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        let id = key.segments.get(1).cloned().unwrap_or_default();
        let value = match key.op() {
            keys::PROFILE => CacheValue::Profile(
                backend
                    .user_controller_get_profile()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::USER => CacheValue::User(
                backend
                    .user_controller_get_user_by_id(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::COMMUNITIES => CacheValue::Communities(
                backend
                    .community_controller_find_all_mine()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::CHANNELS => CacheValue::Channels(
                backend
                    .channels_controller_find_all_for_community(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::SEARCH_CHANNEL | keys::SEARCH_DM | keys::SEARCH_COMMUNITY => {
                CacheValue::Search(self.fetch_search(key).await?)
            }
            keys::CAPABILITIES => CacheValue::Capabilities(
                backend
                    .channel_permissions_controller_get_my_community_channel_permissions(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::UNREAD => CacheValue::UnreadCounts(
                backend
                    .read_receipts_controller_get_unread_counts()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::DM_PEER_READS => CacheValue::DmPeerReads(
                backend
                    .read_receipts_controller_get_dm_peer_reads(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::MESSAGE_READERS => {
                let context = key.segments.get(3).cloned().unwrap_or_default();
                let channel = (key.segments.get(2).map(String::as_str) == Some("channel"))
                    .then(|| context.clone());
                let dm = channel.is_none().then_some(context);
                CacheValue::MessageReaders(
                    backend
                        .read_receipts_controller_get_message_readers(id, channel, dm)
                        .await
                        .map_err(|error| self.backend_failed(error))?,
                )
            }
            keys::VOICE_PRESENCE => CacheValue::VoicePresence(
                backend
                    .voice_presence_controller_get_channel_presence(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::MEMBER_SEARCH => CacheValue::MemberSearch(
                backend
                    .membership_controller_search_community_members(
                        id,
                        key.segments.get(2).cloned().unwrap_or_default(),
                        Some(MENTION_SEARCH_LIMIT),
                    )
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::MENTIONABLE => CacheValue::MentionableChannels(
                backend
                    .channels_controller_get_mentionable_channels(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::MEMBERS => CacheValue::Members(self.fetch_members(id, false).await?),
            admin_keys::VIEWERS => CacheValue::Members(self.fetch_members(id, true).await?),
            // Someone without READ_MEMBER is refused (403), and a community that is gone
            // answers 404: nothing to show, kept as the answer until an event or a reconnect asks
            // again. Any other failure is retried.
            keys::ROLE_STYLES => {
                CacheValue::RoleStyles(match backend.roles_controller_get_role_styles(id).await {
                    Ok(dto) => Some(dto),
                    Err(error) if matches!(error.status, 403 | 404) => None,
                    Err(error) => return Err(self.backend_failed(error)),
                })
            }
            keys::ONLINE_MEMBERS => CacheValue::OnlineMembers(
                match backend.membership_controller_find_online(id).await {
                    Ok(dto) => Some(dto),
                    Err(error) if matches!(error.status, 403 | 404) => None,
                    Err(error) => return Err(self.backend_failed(error)),
                },
            ),
            keys::PRESENCE => CacheValue::Presence(crate::cache::Presence::from_bulk(
                backend
                    .presence_controller_get_bulk_presence()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            )),
            keys::NOTIFICATION_COUNT => CacheValue::NotificationCount(
                backend
                    .notifications_controller_get_unread_count()
                    .await
                    .map_err(|error| self.backend_failed(error))?
                    .count,
            ),
            keys::EMOJIS => CacheValue::Emojis(
                backend
                    .custom_emoji_controller_list_community_emojis(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::PINS => CacheValue::Pins(
                backend
                    .moderation_controller_get_pinned_messages(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::THREAD_META => CacheValue::ThreadMeta(
                backend
                    .threads_controller_get_metadata(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::CHANNEL_ROLES => CacheValue::ChannelRoles(
                backend
                    .roles_controller_get_my_roles_for_channel(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::DMS => self.fetch_dms().await?,
            keys::FRIENDS => self.fetch_friends().await?,
            keys::NOTIFICATIONS => self.fetch_notifications().await?,
            keys::NOTIFY_SETTINGS => self.fetch_notify_settings().await?,
            keys::CHANNEL_LEVEL => self.fetch_channel_level(id).await?,
            keys::SIGN_IN_METHODS => CacheValue::SignInMethods(Box::new(
                backend
                    .auth_methods_controller_methods()
                    .await
                    .map_err(failed)?,
            )),
            keys::SESSIONS => CacheValue::Sessions(
                backend
                    .auth_controller_get_sessions()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::INSTANCE_ROLES => CacheValue::InstanceRoles(
                backend
                    .roles_controller_get_my_instance_roles()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::DICTIONARY => CacheValue::Dictionary(
                backend
                    .dictionary_controller_get_words()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::APPEARANCE => CacheValue::Appearance(Box::new(
                backend
                    .appearance_settings_controller_get_settings()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            )),
            keys::DM_VOICE_PRESENCE => CacheValue::DmVoicePresence(
                backend
                    .dm_voice_presence_controller_get_dm_presence(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::SOUNDBOARD => CacheValue::Soundboard(
                backend
                    .soundboard_controller_list_community_sounds(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::ENTRANCE_SOUND => CacheValue::EntranceSound(
                match backend.soundboard_controller_get_entrance_sound(id).await {
                    Ok(dto) => Some(dto),
                    Err(error) if error.status == 404 => None,
                    Err(error) => return Err(self.backend_failed(error)),
                },
            ),
            keys::CLIPS => CacheValue::Clips(
                backend
                    .livekit_controller_get_my_clips()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::USER_CLIPS => CacheValue::Clips(
                backend
                    .livekit_controller_get_user_public_clips(id)
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            keys::REPLAY_SESSION => CacheValue::ReplaySession(
                backend
                    .livekit_controller_get_session_info()
                    .await
                    .map_err(|error| self.backend_failed(error))?,
            ),
            // W5: each lane fetches its own queries.
            op => {
                if let Some(value) = self.w5a_fetch(key).await {
                    return value;
                }
                if let Some(value) = self.w5b_fetch(key).await {
                    return value;
                }
                // W6 and W7: each hub fetches its own queries.
                if let Some(value) = self.w6_fetch(key).await {
                    return value;
                }
                if let Some(value) = self.w7_fetch(key).await {
                    return value;
                }
                return Err(CoreError::Failed {
                    message: format!("no fetch for {op}"),
                });
            }
        };
        Ok(value)
    }

    /// A community's members (with `viewers`, the people who see the channel `id`), a page at a time, up to [`MAX_MEMBERS`]. A failed page fails the read,
    /// so what's cached stays until one succeeds, rather than a list that silently shrank.
    async fn fetch_members(&self, id: String, viewers: bool) -> Result<MemberPages, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        let mut members = Vec::new();
        let mut token = None;
        loop {
            let left = MAX_MEMBERS - members.len();
            let limit = Some(MEMBER_PAGE_SIZE.min(left as i64));
            let page = if viewers {
                backend
                    .membership_controller_find_viewers_for_channel(id.clone(), limit, token)
                    .await
            } else {
                backend
                    .membership_controller_find_all_for_community(id.clone(), limit, token)
                    .await
            }
            .map_err(|error| self.backend_failed(error))?;
            // A page that adds nothing can't be followed: a server that keeps saying more follow
            // would otherwise be asked forever. What was read stands, marked as not all of it.
            let added = page.members.len();
            members.extend(page.members);
            token = page.continuation_token.filter(|token| !token.is_empty());
            if token.is_none() || added == 0 || members.len() >= MAX_MEMBERS {
                let truncated = token.is_some();
                members.truncate(MAX_MEMBERS);
                return Ok(MemberPages { members, truncated });
            }
        }
    }

    /// The transport hands every event here. Not part of a UI's surface.
    pub fn ingest(&self, event: RealtimeEvent) {
        self.ingest_batch(vec![event]);
    }

    /// A failed REST call. A 401 here comes after the backend has already tried a refresh and been
    /// refused (`HttpBackend` refreshes on the first 401 and retries once), so the session is over:
    /// it ends as `AuthLost` would, rather than leaving a signed-in UI whose every call fails.
    pub(crate) fn backend_failed(&self, error: crate::backend::BackendError) -> CoreError {
        self.probe_failure(&error);
        if error.status == 401 {
            let lost = self.write(|state, _| {
                if !matches!(state.session, SessionState::SignedIn { .. }) {
                    return false;
                }
                log::warn!("the server refused the session: {error}");
                state.end_session(SignOutReason::from_wire(&error.code.as_str()));
                true
            });
            if lost && let Some(services) = self.services() {
                services.realtime.disconnect();
            }
        }
        failed(error)
    }

    /// As [`Self::backend_failed`], for a read begun in session `session`: one that has ended
    /// since says nothing about this one, so its refusal doesn't end it.
    pub(crate) fn read_failed(
        &self,
        session: u64,
        error: crate::backend::BackendError,
    ) -> CoreError {
        if self.read(|state| state.session_epoch) != session {
            return failed(error);
        }
        self.backend_failed(error)
    }

    /// As [`Self::backend_failed`], but a refusal the server explained (a 4xx other than 401 and
    /// 429, with a message) is `CoreError::Refused`, its message shown as it is.
    pub(crate) fn backend_refused(&self, error: crate::backend::BackendError) -> CoreError {
        let explained = (400..500).contains(&error.status)
            && !matches!(error.status, 401 | 429)
            && !crate::platform::server_words(&error.code.as_str(), error.status, &error.message)
                .trim()
                .is_empty();
        if explained {
            self.probe_failure(&error);
            return CoreError::Refused {
                code: error.code.as_str().into_owned(),
                message: error.message,
            };
        }
        self.backend_failed(error)
    }

    /// Whether a list has arrived. For `Communities`, `Channels` and `Members`; anything else reads
    /// as `Ready`.
    pub fn load_state(&self, view: ViewKey) -> LoadState {
        let Some(key) = key_for(&view) else {
            return LoadState::Ready;
        };
        self.read(|state| {
            if let Some(error) = state.failed_queries.get(&key) {
                return LoadState::Failed {
                    error: error.clone(),
                };
            }
            // `members` answers nothing until these are in too.
            let pending = matches!(&view, ViewKey::Members { community_id }
                if state.member_extras_pending(community_id));
            if state.cache.get(&key).is_some() && !pending {
                LoadState::Ready
            } else {
                LoadState::Loading
            }
        })
    }

    /// Whether the people in a voice channel are known yet: a list that is loading or failed is
    /// not an empty room.
    pub fn voice_people_state(&self, channel_id: &str) -> LoadState {
        self.read(|state| state.load_of(&keys::scoped(keys::VOICE_PRESENCE, channel_id)))
    }

    /// The file id of a community's banner, from the communities list already read.
    pub fn community_banner(&self, community_id: &str) -> Option<String> {
        self.read(|state| {
            state
                .cache
                .communities(&keys::op(keys::COMMUNITIES))?
                .iter()
                .find(|community| community.id == community_id)?
                .banner
                .clone()
        })
    }

    /// Fetches again whatever failed. A new connection does this by itself.
    pub fn retry_failed(&self) {
        self.write(|state, _| {
            state.retry_failed_queries();
            state.retry_failed_invites();
        });
    }
}

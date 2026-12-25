//! Friends, friend requests, blocking and idle presence. Unit W2-core.
//!
//! The list is read again when the server says a friendship changed (`friendRequestSent`,
//! `…Accepted`, `…Declined`, `…Cancelled`, `friendRemoved`: to both people, this user's own
//! changes included), after each change made here (block and unblock have no event), and after a
//! gap in the connection. Nothing else reads it: presence only changes who shows online, which comes
//! from the presence map over the cached list. A change isn't shown before the server agrees: its
//! row shows `busy` meanwhile, and the server's answer settles it. One busy mark per friendship,
//! numbered, so an earlier change finishing doesn't clear a later one's.

use crate::cache::{CacheValue, FriendsData, keys};
use crate::client::{Core, State, user_view};
use crate::model::{
    BlockedRow, FriendRequestRow, FriendRow, FriendsView, FriendshipState, OwnPresence, UserView,
    ViewKey,
};
use crate::platform::{CoreError, IdleReading};
use crate::resync::unavailable;
use semaphore_wire::enums::{FriendshipDirection, FriendshipStatus};
use semaphore_wire::types as wire;

/// No input for this long makes the user idle, as the web's `useActivityDetector`. The app calls
/// [`Core::set_idle`]; the desktop's rule is [`user_is_idle`]. The
/// server shows the user as idle to others once every live connection has been idle past its
/// own five-minute grace.
pub const IDLE_AFTER_MS: u64 = 5 * 60 * 1000;

/// Whether to tell the server the user is idle (the desktop's rule).
///
/// - A locked screen is idle at once.
/// - Where the OS says how long the whole computer has been idle, that decides, and a hidden
///   window doesn't matter: working in another program is not idle.
/// - Otherwise only the app's own window counts: hidden, or no input for [`IDLE_AFTER_MS`].
///
/// `app_quiet_ms` is the time since the last input in the app's window.
pub fn user_is_idle(system: Option<IdleReading>, app_quiet_ms: u64, hidden: bool) -> bool {
    let Some(system) = system else {
        return hidden || app_quiet_ms >= IDLE_AFTER_MS;
    };
    system.locked
        || match system.idle_ms {
            Some(idle_ms) => idle_ms.min(app_quiet_ms) >= IDLE_AFTER_MS,
            None => hidden || app_quiet_ms >= IDLE_AFTER_MS,
        }
}

#[derive(Clone, Copy)]
enum FriendChange {
    Send,
    Accept,
    Decline,
    Cancel,
    Remove,
    /// The id is the user's. The server ends any friendship or request between the two.
    Block,
    /// The id is the user's.
    Unblock,
}

impl State {
    fn request_row(
        &self,
        request: &wire::FriendshipWithUsersDto,
        other: &wire::UserEntity,
    ) -> FriendRequestRow {
        FriendRequestRow {
            friendship_id: request.id.clone(),
            user: user_view(other),
            sent_at_ms: request.created_at.as_millisecond(),
            busy: self.w2.busy_friendships.contains_key(&request.id),
        }
    }

    fn friend_presence(&self, user_id: &str) -> (bool, bool) {
        self.cache
            .presence(&keys::op(keys::PRESENCE))
            .map_or((false, false), |presence| {
                (presence.is_online(user_id), presence.is_idle(user_id))
            })
    }

    /// [`Core::own_presence`]'s read.
    pub(crate) fn own_presence_now(&self) -> OwnPresence {
        let me = self.me_id();
        self.cache
            .presence(&keys::op(keys::PRESENCE))
            .filter(|presence| presence.online.contains_key(me))
            .map(|presence| OwnPresence {
                online: presence.is_online(me),
                idle: presence.is_idle(me),
            })
            .unwrap_or_default()
    }

    /// Our own presence may have changed: the account card reads it with the profile.
    pub(crate) fn own_presence_changed(&mut self) {
        let user_id = self.me_id().to_owned();
        if !user_id.is_empty() {
            self.view_changed(ViewKey::Profile { user_id });
        }
    }

    /// Presence changed: friends show it. Their view is told to read again, which lays the new
    /// presence over the cached list: no fetch.
    pub(crate) fn w2_presence_changed(&mut self) {
        // The map just arrived: what was heard while it was on its way goes on top.
        if !self.w2.pending_presence.is_empty()
            && let Some(presence) = self.cache.presence_mut(&keys::op(keys::PRESENCE))
        {
            for (user_id, (online, idle)) in self.w2.pending_presence.drain() {
                presence.apply(&user_id, online, idle);
            }
        }
        if self.cache.friends(&keys::op(keys::FRIENDS)).is_some() {
            self.view_changed(ViewKey::Friends);
        }
        self.w2_dms_touched();
    }

    /// What a change the server agreed to does to the cached lists before they're read again.
    fn apply_friend_change(&mut self, change: FriendChange, friendship_id: &str) {
        let key = keys::op(keys::FRIENDS);
        self.note_direct_update(&key);
        // Answering one (or blocking its sender) takes its alert down without waiting to hear so.
        let answered: Vec<String> = match change {
            FriendChange::Accept | FriendChange::Decline => vec![friendship_id.to_owned()],
            FriendChange::Block => self
                .cache
                .friends(&key)
                .into_iter()
                .flat_map(|data| &data.requests.received)
                .filter(|request| request.user_a_id == friendship_id)
                .map(|request| request.id.clone())
                .collect(),
            _ => Vec::new(),
        };
        for id in &answered {
            self.w2_friend_request_ended(id);
        }
        let Some(data) = self.cache.friends_mut(&key) else {
            return;
        };
        match change {
            FriendChange::Send => {}
            FriendChange::Accept | FriendChange::Decline => {
                data.requests
                    .received
                    .retain(|request| request.id != friendship_id);
            }
            FriendChange::Cancel => {
                data.requests
                    .sent
                    .retain(|request| request.id != friendship_id);
            }
            FriendChange::Remove => {
                data.friends
                    .retain(|friend| friend.friendship_id != friendship_id);
            }
            // As the server: the friendship and any request between the two go with the block.
            FriendChange::Block => {
                let user_id = friendship_id;
                data.friends.retain(|friend| friend.id != user_id);
                data.requests
                    .received
                    .retain(|request| request.user_a_id != user_id);
                data.requests
                    .sent
                    .retain(|request| request.user_b_id != user_id);
            }
            FriendChange::Unblock => {
                data.blocked.retain(|user| user.id != friendship_id);
            }
        }
    }
}

impl Core {
    pub(crate) async fn fetch_friends(&self) -> Result<CacheValue, CoreError> {
        let backend = &self
            .services()
            .ok_or_else(|| unavailable("the backend"))?
            .backend;
        let ((friends, requests), blocked) = futures_join(
            futures_join(
                backend.friends_controller_get_friends(),
                backend.friends_controller_get_pending_requests(),
            ),
            backend.user_controller_get_blocked_users(),
        )
        .await;
        Ok(CacheValue::Friends(FriendsData {
            friends: friends.map_err(|error| self.backend_failed(error))?,
            requests: requests.map_err(|error| self.backend_failed(error))?,
            blocked: blocked.map_err(|error| self.backend_failed(error))?,
        }))
    }

    /// This user's own presence, from the map the server's `userOnline` events keep (it sends
    /// ours to us too): online and active until the map has loaded or has no entry for us.
    /// `ViewKey::Profile` of this user says when to read again.
    pub fn own_presence(&self) -> OwnPresence {
        self.write(|state, _| {
            state.ensure_query(keys::op(keys::PRESENCE));
            state.own_presence_now()
        })
    }

    /// Friends and pending requests. `ViewKey::Friends` says when to read again. A read fetches
    /// only the first time, or after something marked the list stale (see the module doc).
    pub fn friends(&self) -> FriendsView {
        self.write(|state, _| {
            let key = keys::op(keys::FRIENDS);
            state.ensure_query(key.clone());
            state.ensure_query(keys::op(keys::PRESENCE));
            let load = state.query_load_state(&key);
            let Some(data) = state.cache.friends(&key) else {
                return FriendsView {
                    state: load,
                    ..FriendsView::default()
                };
            };
            FriendsView {
                state: load,
                friends: data
                    .friends
                    .iter()
                    .map(|friend| {
                        let (online, idle) = state.friend_presence(&friend.id);
                        FriendRow {
                            friendship_id: friend.friendship_id.clone(),
                            user: UserView {
                                id: friend.id.clone(),
                                username: friend.username.clone(),
                                display_name: friend.display_name.clone(),
                                avatar_file_id: friend.avatar_url.clone(),
                            },
                            online,
                            idle,
                            status: friend
                                .status
                                .as_deref()
                                .map(str::trim)
                                .filter(|status| !status.is_empty())
                                .map(str::to_owned),
                            last_seen_ms: friend.last_seen.map(|at| at.as_millisecond()),
                            busy: state
                                .w2
                                .busy_friendships
                                .contains_key(&friend.friendship_id)
                                || state.w2.busy_blocks.contains_key(&friend.id),
                        }
                    })
                    .collect(),
                incoming: data
                    .requests
                    .received
                    .iter()
                    .map(|request| state.request_row(request, &request.user_a))
                    .collect(),
                outgoing: data
                    .requests
                    .sent
                    .iter()
                    .map(|request| state.request_row(request, &request.user_b))
                    .collect(),
                blocked: data
                    .blocked
                    .iter()
                    .map(|user| BlockedRow {
                        user: user_view(user),
                        busy: state.w2.busy_blocks.contains_key(&user.id),
                    })
                    .collect(),
            }
        })
    }

    /// Where this user stands with another.
    pub async fn friendship_status(&self, user_id: String) -> Result<FriendshipState, CoreError> {
        let (services, epoch) = self.begin("friends")?;
        let status = services
            .backend
            .friends_controller_get_friendship_status(user_id)
            .await
            .map_err(|error| self.backend_failed(error))?;
        self.same_session(epoch)?;
        let Some(id) = status.friendship_id.filter(|id| !id.is_empty()) else {
            return Ok(FriendshipState::None);
        };
        Ok(match (status.status, status.direction) {
            (Some(FriendshipStatus::Accepted), _) => FriendshipState::Friends { friendship_id: id },
            (Some(FriendshipStatus::Pending), Some(FriendshipDirection::Sent)) => {
                FriendshipState::RequestSent { friendship_id: id }
            }
            (Some(FriendshipStatus::Pending), Some(FriendshipDirection::Received)) => {
                FriendshipState::RequestReceived { friendship_id: id }
            }
            _ => FriendshipState::None,
        })
    }

    async fn friend_change(&self, change: FriendChange, id: String) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("friends")?;
        // A request is addressed to a user; the others name the friendship, which shows busy.
        let blocking = matches!(change, FriendChange::Block | FriendChange::Unblock);
        let mark = self.write(|state, _| {
            if matches!(change, FriendChange::Send) {
                return None;
            }
            let number = state.next_change();
            let busy = if blocking {
                &mut state.w2.busy_blocks
            } else {
                &mut state.w2.busy_friendships
            };
            busy.insert(id.clone(), number);
            state.view_changed(ViewKey::Friends);
            Some(number)
        });
        let backend = &services.backend;
        let result = match change {
            FriendChange::Send => backend
                .friends_controller_send_friend_request(id.clone())
                .await
                .map(|_| ()),
            FriendChange::Accept => backend
                .friends_controller_accept_friend_request(id.clone())
                .await
                .map(|_| ()),
            FriendChange::Decline => {
                backend
                    .friends_controller_decline_friend_request(id.clone())
                    .await
            }
            FriendChange::Cancel => {
                backend
                    .friends_controller_cancel_friend_request(id.clone())
                    .await
            }
            FriendChange::Remove => backend.friends_controller_remove_friend(id.clone()).await,
            FriendChange::Block => backend.user_controller_block_user(id.clone()).await,
            FriendChange::Unblock => backend.user_controller_unblock_user(id.clone()).await,
        }
        .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            let busy = if blocking {
                &mut state.w2.busy_blocks
            } else {
                &mut state.w2.busy_friendships
            };
            if let Some(number) = mark
                && busy.get(&id) == Some(&number)
            {
                busy.remove(&id);
            }
            if result.is_ok() {
                state.apply_friend_change(change, &id);
            }
            // Read again even though the server echoes the change to this user too (that event
            // reads it as well, so an own change reads it twice): the echo is not guaranteed (a
            // socket that is up in name only, a server or fake that sends none), and a list that
            // waits on it would show a stale row. Block and unblock are echoed the same way, as
            // `userBlocksChanged` to this user's own sockets.
            let key = keys::op(keys::FRIENDS);
            state.failed_queries.remove(&key);
            if state.invalidate(&key).is_empty() {
                state.ensure_query(key);
            }
            state.view_changed(ViewKey::Friends);
            state.view_changed(ViewKey::Badge);
        });
        result
    }

    /// Asks someone to be friends. If they already asked this user, the server makes them friends.
    pub async fn send_friend_request(&self, user_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Send, user_id).await
    }

    pub async fn accept_friend_request(&self, friendship_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Accept, friendship_id)
            .await
    }

    pub async fn decline_friend_request(&self, friendship_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Decline, friendship_id)
            .await
    }

    /// Takes back a request this user sent.
    pub async fn cancel_friend_request(&self, friendship_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Cancel, friendship_id)
            .await
    }

    pub async fn remove_friend(&self, friendship_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Remove, friendship_id)
            .await
    }

    /// Blocks a user. The server also ends any friendship and pending request between the two,
    /// so this is the whole of "Block" on a friend's row: no separate removal.
    pub async fn block_user(&self, user_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Block, user_id).await
    }

    pub async fn unblock_user(&self, user_id: String) -> Result<(), CoreError> {
        self.friend_change(FriendChange::Unblock, user_id).await
    }

    /// The user went idle, or came back. Sent to the server at once and with every later
    /// heartbeat. The server shows the user as idle once every live connection has been idle for
    /// five minutes; meanwhile idle stops push notifications.
    pub fn set_idle(&self, idle: bool) {
        self.queue_idle(idle);
    }
}

/// Both at once, without a dependency on an executor: core runs on whatever the host has.
async fn futures_join<A, B>(a: A, b: B) -> (A::Output, B::Output)
where
    A: std::future::Future,
    B: std::future::Future,
{
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let (mut out_a, mut out_b) = (None, None);
    std::future::poll_fn(|cx| {
        if out_a.is_none()
            && let std::task::Poll::Ready(value) = a.as_mut().poll(cx)
        {
            out_a = Some(value);
        }
        if out_b.is_none()
            && let std::task::Poll::Ready(value) = b.as_mut().poll(cx)
        {
            out_b = Some(value);
        }
        if out_a.is_some() && out_b.is_some() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    (
        out_a.expect("polled to completion"),
        out_b.expect("polled to completion"),
    )
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    const LONG: u64 = IDLE_AFTER_MS;

    fn system(idle_ms: Option<u64>, locked: bool) -> Option<IdleReading> {
        Some(IdleReading { idle_ms, locked })
    }

    #[test]
    fn without_the_os_only_our_window_counts() {
        assert!(!user_is_idle(None, 0, false));
        assert!(!user_is_idle(None, LONG - 1, false));
        assert!(user_is_idle(None, LONG, false));
        assert!(user_is_idle(None, 0, true));
    }

    #[test]
    fn using_another_program_is_not_idle() {
        // Our window untouched for an hour, or hidden; the computer in use.
        assert!(!user_is_idle(system(Some(0), false), 12 * LONG, false));
        assert!(!user_is_idle(
            system(Some(LONG - 1), false),
            12 * LONG,
            true
        ));
    }

    #[test]
    fn an_idle_computer_is_idle_after_the_same_five_minutes() {
        assert!(user_is_idle(system(Some(LONG), false), LONG, false));
        assert!(user_is_idle(system(Some(3 * LONG), false), 3 * LONG, true));
    }

    #[test]
    fn input_in_our_window_counts_even_if_the_os_has_not_caught_up() {
        assert!(!user_is_idle(system(Some(3 * LONG), false), 0, false));
    }

    #[test]
    fn a_locked_screen_is_idle_at_once() {
        assert!(user_is_idle(system(Some(0), true), 0, false));
        assert!(user_is_idle(system(None, true), 0, false));
    }

    #[test]
    fn a_reading_with_no_idle_time_falls_back_to_our_window() {
        assert!(!user_is_idle(system(None, false), 0, false));
        assert!(user_is_idle(system(None, false), 0, true));
        assert!(user_is_idle(system(None, false), LONG, false));
    }
}

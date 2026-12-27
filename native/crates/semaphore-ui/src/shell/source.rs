//! What the shell reads, through this trait: stories implement it over a scenario, and the app over
//! `Core` ([`CoreSource`]).

use semaphore_core::Core;
use semaphore_core::model::{
    ChannelNotifyLevelView, ChannelRow, CommunityCaps, CommunityRow, DisplayRole, ErrorView,
    LoadState, MemberSource, MemberView, OwnPresence, SessionState, UserView, ViewKey, VoiceView,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// A list that may still be on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load<T> {
    Loading,
    Failed(ErrorView),
    Ready(T),
}

/// One row of the members panel: core's `MemberView`, with the role as the panel groups by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub user: UserView,
    pub status: Option<String>,
    pub online: bool,
    /// Online but idle (the away dot; still counted online).
    pub idle: bool,
    /// Their highest role shown separately. The rest group under Online and Offline.
    pub display_role: Option<DisplayRole>,
    /// The stored colour of their highest coloured role, drawn through `Sem::role_colour`.
    pub colour: Option<String>,
}

fn member_row(member: MemberView) -> MemberRow {
    MemberRow {
        user: member.user,
        status: member.status,
        online: member.online,
        idle: member.idle,
        display_role: member.display_role,
        colour: member.colour,
    }
}

/// `MemberList`'s online numbers. `total` is none where the server can't say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OnlineCount {
    pub total: Option<u32>,
    pub truncated: bool,
}

/// One read of a community's members, or of a restricted channel's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberPage {
    pub rows: Load<Vec<MemberRow>>,
    /// The community has more members than these.
    pub truncated: bool,
    pub online: OnlineCount,
}

/// The last list each community and each restricted channel drew: core answers nothing again
/// while it reads the styles or the online list anew, and the list must not go back to its
/// skeleton. Channels are kept apart, so one list never stands in for another.
#[derive(Default)]
struct Drawn {
    communities: RefCell<HashMap<String, Rc<MemberPage>>>,
    channels: RefCell<HashMap<String, Rc<MemberPage>>>,
}

impl Drawn {
    fn keep(&self, community_id: &str, page: MemberPage) -> Rc<MemberPage> {
        let mut drawn = self.communities.borrow_mut();
        match page.rows {
            Load::Loading => drawn
                .get(community_id)
                .cloned()
                .unwrap_or_else(|| Rc::new(page)),
            Load::Ready(_) => {
                let page = Rc::new(page);
                drawn.insert(community_id.to_owned(), page.clone());
                page
            }
            // Nothing from before a failure is drawn again: after a kick and a rejoin it is
            // another roster.
            Load::Failed(_) => {
                drawn.remove(community_id);
                Rc::new(page)
            }
        }
    }

    /// As `keep`, for a restricted channel. Its kept list is drawn again only while core still
    /// holds exactly those people as the channel's (`held`, `Core::channel_member_ids`): once
    /// who sees it may have changed, it is dropped.
    fn keep_channel(
        &self,
        channel_id: &str,
        page: MemberPage,
        held: impl FnOnce() -> Option<HashSet<String>>,
    ) -> Rc<MemberPage> {
        let mut drawn = self.channels.borrow_mut();
        match &page.rows {
            Load::Loading => {
                let same = drawn.get(channel_id).is_some_and(|kept| {
                    let Load::Ready(rows) = &kept.rows else {
                        return false;
                    };
                    held().is_some_and(|held| {
                        held.len() == rows.len()
                            && rows.iter().all(|row| held.contains(&row.user.id))
                    })
                });
                if same {
                    return drawn[channel_id].clone();
                }
                drawn.remove(channel_id);
                Rc::new(page)
            }
            Load::Ready(_) => {
                let page = Rc::new(page);
                drawn.insert(channel_id.to_owned(), page.clone());
                page
            }
            Load::Failed(_) => {
                drawn.remove(channel_id);
                Rc::new(page)
            }
        }
    }
}

/// The rail's counters: core's `RailCounts`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RailCounts {
    pub dm_unread: u32,
    pub notifications_unread: u32,
}

pub trait ShellSource {
    fn session(&self) -> SessionState;
    fn communities(&self) -> Load<Vec<CommunityRow>>;
    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>>;
    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>>;
    /// Whose list the channel's members island shows. By default a private channel its own,
    /// anything else the community's.
    fn member_source(&self, community_id: &str, channel_id: &str) -> MemberSource {
        let private = |rows: &[ChannelRow]| {
            rows.iter()
                .any(|row| row.id == channel_id && row.is_private)
        };
        match self.channels(community_id) {
            Load::Ready(rows) if private(&rows) => MemberSource::Channel,
            _ => MemberSource::Community,
        }
    }
    /// The channel's own list has more people than `channel_members` lists.
    fn channel_members_truncated(&self, _channel_id: &str) -> bool {
        false
    }
    /// A restricted channel's own members. Loading by default, so a source that can't list them
    /// never shows the whole community in a private channel.
    fn channel_members(&self, _channel_id: &str) -> Load<Vec<MemberRow>> {
        Load::Loading
    }
    /// A restricted channel's members with what the list knows about them, in one read. The
    /// server counts no online members for a channel, so the listed rows are counted.
    fn channel_list(&self, channel_id: &str) -> Rc<MemberPage> {
        Rc::new(MemberPage {
            rows: self.channel_members(channel_id),
            truncated: self.channel_members_truncated(channel_id),
            online: OnlineCount::default(),
        })
    }
    /// The community has more members than `members` lists.
    fn members_truncated(&self, _community_id: &str) -> bool {
        false
    }
    /// The community's members with what the list knows about them, in one read.
    fn member_list(&self, community_id: &str) -> Rc<MemberPage> {
        Rc::new(MemberPage {
            rows: self.members(community_id),
            truncated: self.members_truncated(community_id),
            online: OnlineCount::default(),
        })
    }
    fn rail_counts(&self) -> RailCounts;
    /// The channel mentions waiting for this user, the inbox's own count
    /// (`Core::inbox_unread().mentions`). Sources without one sum the communities' rows, so the
    /// dock and the inbox tabs agree.
    fn inbox_mentions(&self, communities: &[CommunityRow]) -> u32 {
        super::lounge::lines::community_mentions(communities)
    }
    fn voice(&self) -> VoiceView;
    /// A community's banner picture, if it has one.
    fn community_banner(&self, _community_id: &str) -> Option<String> {
        None
    }
    /// A channel's notification level; `None` in sources that have none.
    fn channel_notify(&self, _channel_id: &str) -> Option<ChannelNotifyLevelView> {
        None
    }
    /// The level only if it is already known, without asking for it: what the list dims by.
    fn channel_notify_known(&self, channel_id: &str) -> Option<ChannelNotifyLevelView> {
        self.channel_notify(channel_id)
    }
    /// Whether the people in a voice channel are known: loading and failed are not empty rooms.
    fn voice_people_state(&self, _channel_id: &str) -> LoadState {
        LoadState::Ready
    }
    /// Whose voice this user turned off for themselves (volume 0), for their rows' mark.
    fn muted_for_you(&self) -> std::collections::HashSet<String> {
        Default::default()
    }
    /// W5: what this user may do in the community, for the shell's gated entries (the settings
    /// button, the channel list's "+"). All false until known, and in sources that don't say.
    fn community_caps(&self, _community_id: &str) -> CommunityCaps {
        CommunityCaps::default()
    }
    /// The community menu offers "Entrance sound" (`Core::has_own_entrance`).
    fn has_own_entrance(&self, _community_id: &str) -> bool {
        false
    }
    /// The instance lets this user create a community (`CREATE_COMMUNITY`): the sheet offers it.
    fn can_create_community(&self) -> bool {
        false
    }
    /// The account menu offers the admin area (`InstanceAdminCaps::show_admin`).
    fn show_instance_admin(&self) -> bool {
        false
    }
    /// This user's own presence, for the account card's dot and word: online and active unless
    /// the server says idle.
    fn own_presence(&self) -> OwnPresence {
        OwnPresence::default()
    }
    /// This user's custom status, for the account card's line.
    fn own_status(&self) -> Option<String> {
        None
    }
}

/// The app's source: core's reads, with `Core::load_state` saying whether each list is there yet.
pub struct CoreSource(pub Arc<Core>, Drawn);

impl CoreSource {
    pub fn new(core: Arc<Core>) -> Self {
        Self(core, Drawn::default())
    }

    fn load<T>(&self, view: ViewKey, read: impl FnOnce() -> T) -> Load<T> {
        // Read first: the read is what asks core to fetch.
        let value = read();
        match self.0.load_state(view) {
            LoadState::Loading => Load::Loading,
            LoadState::Failed { error } => Load::Failed(error),
            LoadState::Ready => Load::Ready(value),
        }
    }
}

impl ShellSource for CoreSource {
    fn session(&self) -> SessionState {
        self.0.session()
    }

    fn communities(&self) -> Load<Vec<CommunityRow>> {
        self.load(ViewKey::Communities, || self.0.communities())
    }

    fn channels(&self, community_id: &str) -> Load<Vec<ChannelRow>> {
        let view = ViewKey::Channels {
            community_id: community_id.to_owned(),
        };
        self.load(view, || self.0.channels(community_id.to_owned()))
    }

    fn members(&self, community_id: &str) -> Load<Vec<MemberRow>> {
        self.member_list(community_id).rows.clone()
    }

    fn member_list(&self, community_id: &str) -> Rc<MemberPage> {
        let view = ViewKey::Members {
            community_id: community_id.to_owned(),
        };
        let list = self.0.members(community_id.to_owned());
        // Online comes from the presence map: without it everyone would read as offline.
        let presence = self.0.members_presence();
        let truncated = list.as_ref().is_some_and(|list| list.truncated);
        let online = list.as_ref().map(|list| OnlineCount {
            total: list.online_total,
            truncated: list.online_truncated,
        });
        let rows = match (self.0.load_state(view), presence, list) {
            (LoadState::Failed { error }, _, _) | (_, LoadState::Failed { error }, _) => {
                Load::Failed(error)
            }
            (_, _, None) | (_, LoadState::Loading, _) => Load::Loading,
            (_, LoadState::Ready, Some(list)) => {
                Load::Ready(list.members.into_iter().map(member_row).collect())
            }
        };
        let page = MemberPage {
            rows,
            truncated,
            online: online.unwrap_or_default(),
        };
        self.1.keep(community_id, page)
    }

    fn community_banner(&self, community_id: &str) -> Option<String> {
        self.0.community_banner(community_id)
    }

    fn channel_notify(&self, channel_id: &str) -> Option<ChannelNotifyLevelView> {
        Some(self.0.channel_notify_level(channel_id.to_owned()))
    }

    fn channel_notify_known(&self, channel_id: &str) -> Option<ChannelNotifyLevelView> {
        self.0.channel_notify_level_known(channel_id.to_owned())
    }

    fn voice_people_state(&self, channel_id: &str) -> LoadState {
        self.0.voice_people_state(channel_id)
    }

    fn member_source(&self, _community_id: &str, channel_id: &str) -> MemberSource {
        self.0.member_source(channel_id.to_owned())
    }

    fn channel_members_truncated(&self, channel_id: &str) -> bool {
        self.channel_list(channel_id).truncated
    }

    fn channel_members(&self, channel_id: &str) -> Load<Vec<MemberRow>> {
        self.channel_list(channel_id).rows.clone()
    }

    fn channel_list(&self, channel_id: &str) -> Rc<MemberPage> {
        // The view's state is Failed if either the list or presence failed, so never fall back
        // to the community's members.
        let view = self.0.channel_members(channel_id.to_owned());
        let rows = match view.state {
            LoadState::Loading => Load::Loading,
            LoadState::Failed { error } => Load::Failed(error),
            LoadState::Ready => Load::Ready(view.members.into_iter().map(member_row).collect()),
        };
        let page = MemberPage {
            rows,
            truncated: view.truncated,
            online: OnlineCount::default(),
        };
        self.1.keep_channel(channel_id, page, || {
            self.0.channel_member_ids(channel_id.to_owned())
        })
    }

    fn members_truncated(&self, community_id: &str) -> bool {
        self.member_list(community_id).truncated
    }

    fn rail_counts(&self) -> RailCounts {
        let counts = self.0.rail_counts();
        RailCounts {
            dm_unread: counts.dm_unread,
            notifications_unread: counts.notifications_unread,
        }
    }

    fn inbox_mentions(&self, _: &[CommunityRow]) -> u32 {
        self.0.inbox_unread().mentions
    }

    fn voice(&self) -> VoiceView {
        self.0.voice()
    }

    fn muted_for_you(&self) -> std::collections::HashSet<String> {
        self.0.muted_for_you()
    }

    fn community_caps(&self, community_id: &str) -> CommunityCaps {
        self.0.community_permissions(community_id.to_owned()).caps
    }

    fn has_own_entrance(&self, community_id: &str) -> bool {
        self.0.has_own_entrance(community_id.to_owned())
    }

    fn can_create_community(&self) -> bool {
        self.0.instance_permissions().can_create_community
    }

    fn show_instance_admin(&self) -> bool {
        self.0.instance_permissions().admin.show_admin
    }

    fn own_presence(&self) -> OwnPresence {
        self.0.own_presence()
    }

    fn own_status(&self) -> Option<String> {
        let SessionState::SignedIn { me } = self.0.session() else {
            return None;
        };
        self.0.profile(me.id).profile?.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_member_list_stays_while_core_reads_again() {
        let page = |rows| MemberPage {
            rows,
            truncated: false,
            online: OnlineCount::default(),
        };
        let drawn = Drawn::default();
        assert_eq!(drawn.keep("c", page(Load::Loading)).rows, Load::Loading);
        let listed = page(Load::Ready(Vec::new()));
        drawn.keep("c", listed.clone());
        assert_eq!(*drawn.keep("c", page(Load::Loading)), listed);
        assert_eq!(drawn.keep("other", page(Load::Loading)).rows, Load::Loading);
        let failed = Load::Failed(ErrorView {
            code: "X".into(),
            message: "failed".into(),
            retryable: true,
            retry_after_ms: None,
        });
        assert_eq!(drawn.keep("c", page(failed.clone())).rows, failed);
        assert_eq!(drawn.keep("c", page(Load::Loading)).rows, Load::Loading);
    }

    #[test]
    fn a_kept_channel_list_stays_only_while_core_holds_the_same_people() {
        let page = |rows| MemberPage {
            rows,
            truncated: false,
            online: OnlineCount::default(),
        };
        let row = |id: &str| MemberRow {
            user: UserView {
                id: id.into(),
                ..UserView::default()
            },
            status: None,
            online: true,
            idle: false,
            display_role: None,
            colour: None,
        };
        let listed = page(Load::Ready(vec![row("ana")]));
        let held = |ids: &[&str]| Some(ids.iter().map(|id| id.to_string()).collect());
        let drawn = Drawn::default();
        drawn.keep_channel("secret", listed.clone(), || None);
        assert_eq!(
            *drawn.keep_channel("secret", page(Load::Loading), || held(&["ana"])),
            listed
        );
        // Another channel, and the community, never get it.
        assert_eq!(
            drawn
                .keep_channel("other", page(Load::Loading), || held(&["ana"]))
                .rows,
            Load::Loading
        );
        assert_eq!(
            drawn.keep("secret", page(Load::Loading)).rows,
            Load::Loading
        );
        // Someone else sees it now, or core holds no list to trust: dropped for good.
        for changed in [held(&["bob"]), held(&["ana", "bob"]), held(&[]), None] {
            drawn.keep_channel("secret", listed.clone(), || None);
            let kept = drawn.keep_channel("secret", page(Load::Loading), || changed);
            assert_eq!(kept.rows, Load::Loading);
            let kept = drawn.keep_channel("secret", page(Load::Loading), || held(&["ana"]));
            assert_eq!(kept.rows, Load::Loading);
        }
        let failed = Load::Failed(ErrorView {
            code: "X".into(),
            message: "failed".into(),
            retryable: true,
            retry_after_ms: None,
        });
        drawn.keep_channel("secret", listed.clone(), || None);
        assert_eq!(
            drawn
                .keep_channel("secret", page(failed.clone()), || None)
                .rows,
            failed
        );
        let kept = drawn.keep_channel("secret", page(Load::Loading), || held(&["ana"]));
        assert_eq!(kept.rows, Load::Loading);
    }
}

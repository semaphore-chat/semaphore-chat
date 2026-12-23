//! Role colours and groups (#1285): who holds a coloured role (their name's colour) or one shown
//! separately (their group in the member list), and the member list that joins them with the
//! online members, whenever they joined.
//!
//! Role events patch or refetch the styles; membership and presence events the online list
//! (`State::role_styles_event`). A patch leaves a stale entry stale, and marks a read on its way
//! to be repeated, so neither hides a change. A community busy with arrivals is asked for its
//! online list at most once per [`ONLINE_REFETCH_INTERVAL_MS`], after a delay of up to
//! [`ONLINE_REFETCH_JITTER_MS`] so that clients don't all ask together.

use super::roles::is_fixed;
use super::user_view;
use crate::cache::{QueryKey, keys};
use crate::client::{Core, Effect, State};
use crate::model::{DisplayRole, MemberList, MemberView, UserView, ViewKey};
use semaphore_wire::events::ServerEvent;
use semaphore_wire::types as wire;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const ONLINE_REFETCH_INTERVAL_MS: u64 = 10_000;
pub(crate) const ONLINE_REFETCH_JITTER_MS: u64 = 5_000;
/// Failed presence checks in a row after which the people waiting on one wait for an event.
const PRESENCE_CHECK_TRIES: u32 = 3;

/// Online-list refetches waiting for their turn.
#[derive(Default)]
pub(crate) struct OnlineRefetch {
    /// The session these belong to.
    epoch: u64,
    scheduled: bool,
    last_ms: Option<u64>,
    /// Communities an event said enough about.
    wanted: BTreeSet<String>,
    /// People seen coming online whom a list lacks: a reason to ask again only if they are of
    /// that community (presence events also come from DMs and friends).
    candidates: BTreeMap<String, BTreeSet<String>>,
    /// Presence checks that failed in a row.
    failures: u32,
}

#[cfg(test)]
thread_local! {
    static INDEX_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The stored colour of each person who has one, shared with the index.
#[derive(Default)]
pub(crate) struct Colours(Option<Arc<StyleIndex>>);

impl Colours {
    fn to_map(&self) -> HashMap<String, String> {
        self.0
            .as_ref()
            .map(|index| index.colours.clone())
            .unwrap_or_default()
    }
}

/// A person's role on each of the two counts: the first in rank order that has the property.
/// The server lists highest rank first (position, then id), so the first one met wins. Roles are
/// held as indexes into `roles`.
#[derive(Default)]
pub(crate) struct StyleIndex {
    roles: Vec<DisplayRole>,
    by_id: HashMap<String, usize>,
    /// Each person's stored colour.
    colours: HashMap<String, String>,
    group: HashMap<String, usize>,
    held: HashMap<String, Vec<usize>>,
}

impl StyleIndex {
    fn of(dto: &wire::CommunityRoleStylesDto) -> Self {
        #[cfg(test)]
        INDEX_BUILDS.with(|builds| builds.set(builds.get() + 1));
        let mut index = Self::default();
        for (at, role) in dto.roles.iter().enumerate() {
            index.roles.push(style_role(role));
            index.by_id.insert(role.id.clone(), at);
            for user_id in &role.user_ids {
                if let Some(colour) = &role.colour {
                    index
                        .colours
                        .entry(user_id.clone())
                        .or_insert_with(|| colour.clone());
                }
                if role.hoist {
                    index.group.entry(user_id.clone()).or_insert(at);
                }
                index.held.entry(user_id.clone()).or_default().push(at);
            }
        }
        index
    }

    pub(crate) fn colour(&self, user_id: &str) -> Option<&String> {
        self.colours.get(user_id)
    }

    fn role(&self, at: usize) -> DisplayRole {
        self.roles[at].clone()
    }
}

fn style_role(role: &wire::RoleStyleDto) -> DisplayRole {
    DisplayRole {
        id: role.id.clone(),
        name: role.name.clone(),
        position: role.position as i32,
        colour: role.colour.clone(),
    }
}

/// A member's `roles`, `display_role` and `colour`: from the styles when there are any, else from
/// the roles the member row carries (an older server, whose roles all group, or a refusal).
fn display(
    user_id: &str,
    held: &[wire::RoleDto],
    styles: Option<&StyleIndex>,
) -> (Vec<DisplayRole>, Option<DisplayRole>, Option<String>) {
    let mut held: Vec<&wire::RoleDto> = held.iter().filter(|role| !is_fixed(role)).collect();
    held.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
    let mut roles: Vec<DisplayRole> = held
        .iter()
        .map(|role| DisplayRole {
            id: role.id.clone(),
            name: role.name.clone(),
            position: role.position as i32,
            colour: match styles.and_then(|styles| styles.by_id.get(&role.id)) {
                Some(&at) => styles.and_then(|styles| styles.roles[at].colour.clone()),
                None => role.colour.clone(),
            },
        })
        .collect();
    let Some(styles) = styles else {
        let group = held
            .iter()
            .position(|role| role.hoist != Some(false))
            .map(|index| roles[index].clone());
        let colour = roles.iter().find_map(|role| role.colour.clone());
        return (roles, group, colour);
    };
    // Someone beyond the loaded pages has no row of roles: the styled ones they hold.
    if roles.is_empty() {
        roles = styles
            .held
            .get(user_id)
            .into_iter()
            .flatten()
            .map(|&at| styles.role(at))
            .collect();
    }
    (
        roles,
        styles.group.get(user_id).map(|&at| styles.role(at)),
        styles.colours.get(user_id).cloned(),
    )
}

/// What a member list's rows are joined with.
pub(crate) struct MemberContext<'a> {
    pub me_id: &'a str,
    pub presence: Option<&'a crate::cache::Presence>,
    pub styles: Option<&'a StyleIndex>,
    /// The online list's idle flag, if it has this person: fills what presence doesn't say.
    pub listed_idle: Option<bool>,
}

fn styles_key(community_id: &str) -> QueryKey {
    keys::scoped(keys::ROLE_STYLES, community_id)
}

fn online_key(community_id: &str) -> QueryKey {
    keys::scoped(keys::ONLINE_MEMBERS, community_id)
}

impl State {
    /// As [`Core::author_colours`], asking for the styles.
    pub(crate) fn colours_of(&mut self, community_id: &str) -> Colours {
        self.ensure_query(styles_key(community_id));
        Colours(self.styles_of(community_id))
    }

    /// The styles' index, asking for the styles.
    pub(crate) fn styles_of(&mut self, community_id: &str) -> Option<Arc<StyleIndex>> {
        self.ensure_query(styles_key(community_id));
        self.style_index(community_id)
    }

    /// A community member as the lists show one.
    pub(crate) fn member_view(
        &self,
        user_id: &str,
        row: Option<&wire::UserEntity>,
        held: &[wire::RoleDto],
        joined_at_ms: i64,
        context: &MemberContext<'_>,
    ) -> MemberView {
        // The user's own entry is what events keep fresh.
        let user = self.cache.user(&keys::scoped(keys::USER, user_id)).or(row);
        // The presence map follows the events; the online list only fills what it doesn't say.
        let known = context
            .presence
            .and_then(|presence| presence.online.get(user_id).copied());
        // This client is connected even before the map says so.
        let online =
            user_id == context.me_id || known.unwrap_or_else(|| context.listed_idle.is_some());
        let idle = match known {
            Some(_) => context
                .presence
                .is_some_and(|presence| presence.is_idle(user_id)),
            None => context.listed_idle.unwrap_or(false),
        };
        let (roles, display_role, colour) = display(user_id, held, context.styles);
        MemberView {
            user: user.map(user_view).unwrap_or_else(|| UserView {
                id: user_id.to_owned(),
                ..UserView::default()
            }),
            status: user.and_then(|user| user.status.clone()),
            online,
            idle,
            display_role,
            colour,
            roles,
            joined_at_ms: Some(joined_at_ms),
        }
    }

    /// The cached styles' index, built on the first read after they change.
    fn style_index(&mut self, community_id: &str) -> Option<Arc<StyleIndex>> {
        let dto = self
            .cache
            .role_styles(&styles_key(community_id))?
            .as_ref()?;
        let index = self
            .style_indexes
            .entry(community_id.to_owned())
            .or_insert_with(|| Arc::new(StyleIndex::of(dto)));
        Some(index.clone())
    }

    pub(crate) fn role_styles_changed(&mut self, community_id: &str) {
        self.style_indexes.remove(community_id);
        let community_id = community_id.to_owned();
        self.view_changed(ViewKey::RoleStyles {
            community_id: community_id.clone(),
        });
        self.view_changed(ViewKey::Members {
            community_id: community_id.clone(),
        });
        self.private_members_changed(None);
    }

    /// Whether a member list still waits for its first styles or online list: drawn before them,
    /// its groups would move under the reader. A failure is not waited for, then or when it is
    /// asked again: the list has been drawn without it.
    pub(crate) fn member_extras_pending(&self, community_id: &str) -> bool {
        [styles_key(community_id), online_key(community_id)]
            .iter()
            .any(|key| {
                self.cache.get(key).is_none()
                    && self.fetching.contains_key(key)
                    && !self.failed_extras.contains(key)
            })
    }

    /// Changes the cached styles in place. `change` says whether it changed anything. The entry
    /// keeps its staleness, and a read on its way is repeated: it may predate the event.
    fn patch_styles(
        &mut self,
        community_id: &str,
        change: impl FnOnce(&mut wire::CommunityRoleStylesDto) -> bool,
    ) {
        let key = styles_key(community_id);
        self.note_direct_update(&key);
        if let Some(Some(dto)) = self.cache.role_styles_mut(&key)
            && change(dto)
        {
            self.role_styles_changed(community_id);
        }
    }

    fn set_role_holder(&mut self, community_id: &str, role_id: &str, user_id: &str, holds: bool) {
        // A role that isn't listed has no style, so there is nothing to change.
        self.patch_styles(community_id, |dto| {
            let Some(role) = dto.roles.iter_mut().find(|role| role.id == role_id) else {
                return false;
            };
            let had = role.user_ids.iter().any(|id| id == user_id);
            if holds && !had {
                role.user_ids.push(user_id.to_owned());
            } else if !holds {
                role.user_ids.retain(|id| id != user_id);
            }
            had != holds
        });
    }

    /// Someone left, was kicked or banned: they lose their styles and leave the online list.
    fn drop_styled_member(&mut self, community_id: &str, user_id: &str) {
        self.patch_styles(community_id, |dto| {
            let mut changed = false;
            for role in &mut dto.roles {
                let before = role.user_ids.len();
                role.user_ids.retain(|id| id != user_id);
                changed |= role.user_ids.len() != before;
            }
            changed
        });
        let key = online_key(community_id);
        self.note_direct_update(&key);
        self.drop_online(&key, user_id);
        self.want_online(community_id);
    }

    fn drop_online(&mut self, key: &QueryKey, user_id: &str) {
        let Some(Some(online)) = self.cache.online_members_mut(key) else {
            return;
        };
        let before = online.members.len();
        online.members.retain(|member| member.user_id != user_id);
        if online.members.len() != before {
            online.total = (online.total - 1).max(0);
            if let Some(community_id) = key.segments.get(1).cloned() {
                self.view_changed(ViewKey::Members { community_id });
            }
        }
    }

    /// Whether this community's online list is in use: cached, or on its way.
    fn has_online_list(&self, community_id: &str) -> bool {
        let key = online_key(community_id);
        matches!(self.cache.online_members(&key), Some(Some(_)))
            || (self.cache.get(&key).is_none() && self.fetching.contains_key(&key))
    }

    fn want_online(&mut self, community_id: &str) {
        if self.has_online_list(community_id) {
            self.online_refetch_entry()
                .wanted
                .insert(community_id.to_owned());
            self.schedule_online_refetch();
        }
    }

    /// Someone who may be of this community, and whom its cached list lacks.
    fn online_candidate(&mut self, community_id: &str, user_id: &str) {
        if self.has_online_list(community_id) && !self.online_lists(community_id, user_id) {
            self.online_refetch_entry()
                .candidates
                .entry(community_id.to_owned())
                .or_default()
                .insert(user_id.to_owned());
            self.schedule_online_refetch();
        }
    }

    /// Whether the list has this person. A cut list without them is asked again like any other:
    /// they may be in the next one.
    fn online_lists(&self, community_id: &str, user_id: &str) -> bool {
        matches!(self.cache.online_members(&online_key(community_id)), Some(Some(online))
            if online.members.iter().any(|m| m.user_id == user_id))
    }

    fn online_refetch_entry(&mut self) -> &mut OnlineRefetch {
        if self.online_refetch.epoch != self.session_epoch {
            self.online_refetch = OnlineRefetch {
                epoch: self.session_epoch,
                ..OnlineRefetch::default()
            };
        }
        &mut self.online_refetch
    }

    /// Puts back people whose presence check failed, for another turn.
    fn requeue_online(&mut self, epoch: u64, community_id: &str, users: Vec<String>) {
        if self.session_epoch != epoch {
            return;
        }
        let pending = self.online_refetch_entry();
        pending
            .candidates
            .entry(community_id.to_owned())
            .or_default()
            .extend(users);
        pending.failures = pending.failures.saturating_add(1);
        if pending.failures < PRESENCE_CHECK_TRIES {
            self.schedule_online_refetch();
        }
    }

    fn schedule_online_refetch(&mut self) {
        let pending = self.online_refetch_entry();
        if !pending.scheduled {
            pending.scheduled = true;
            self.push_effect(Effect::RefetchOnline);
        }
    }

    fn online_presence(&mut self, user_id: &str, online: bool, idle: bool) {
        if !online {
            // A read on its way may still list them: it is repeated.
            for (key, dirty) in &mut self.fetching {
                *dirty |= key.op() == keys::ONLINE_MEMBERS;
            }
        }
        for key in self.cache.keys_with_op(keys::ONLINE_MEMBERS) {
            let community_id = key.segments.get(1).cloned().unwrap_or_default();
            if !online {
                self.drop_online(&key, user_id);
                continue;
            }
            if let Some(Some(list)) = self.cache.online_members_mut(&key)
                && let Some(member) = list.members.iter_mut().find(|m| m.user_id == user_id)
            {
                if member.idle != idle {
                    member.idle = idle;
                    self.view_changed(ViewKey::Members { community_id });
                }
                continue;
            }
            self.online_candidate(&community_id, user_id);
        }
        if !online {
            return;
        }
        // A list still on its way for the first time may not have them: look when it has landed.
        let loading: Vec<String> = self
            .fetching
            .keys()
            .filter(|key| key.op() == keys::ONLINE_MEMBERS && self.cache.get(key).is_none())
            .filter_map(|key| key.segments.get(1).cloned())
            .collect();
        for community_id in loading {
            self.online_candidate(&community_id, user_id);
        }
    }

    /// The role styles' and online list's share of a socket event.
    pub(crate) fn role_styles_event(&mut self, event: &ServerEvent) {
        let me = self.me_id().to_owned();
        match event {
            ServerEvent::RoleAssigned(e) => {
                self.set_role_holder(&e.community_id, &e.role_id, &e.user_id, true);
                if e.user_id == me {
                    // What this user may read changed, so both are asked again.
                    self.invalidate(&styles_key(&e.community_id));
                    self.invalidate(&online_key(&e.community_id));
                } else {
                    // A new member gets the default role: maybe someone the list lacks.
                    self.online_candidate(&e.community_id, &e.user_id);
                }
            }
            ServerEvent::RoleUnassigned(e) => {
                self.set_role_holder(&e.community_id, &e.role_id, &e.user_id, false);
                if e.user_id == me {
                    self.invalidate(&styles_key(&e.community_id));
                    self.invalidate(&online_key(&e.community_id));
                }
            }
            ServerEvent::RoleCreated(e) => {
                self.invalidate(&styles_key(&e.community_id));
            }
            // An edit can give or take the right to read the online list, and a role without a
            // style doesn't say who holds it: both are asked again.
            ServerEvent::RoleUpdated(e) => {
                self.invalidate(&styles_key(&e.community_id));
                self.invalidate(&online_key(&e.community_id));
            }
            ServerEvent::RoleDeleted(e) => {
                self.invalidate(&styles_key(&e.community_id));
                self.invalidate(&online_key(&e.community_id));
            }
            ServerEvent::MemberAddedToCommunity(e) => {
                if e.user_id == me {
                    self.invalidate(&styles_key(&e.community_id));
                    self.invalidate(&online_key(&e.community_id));
                } else {
                    self.want_online(&e.community_id);
                }
            }
            // This user's own removal drops the whole community (`w5b_removed`).
            ServerEvent::MemberLeftCommunity(e) if e.user_id != me => {
                self.drop_styled_member(&e.community_id, &e.user_id);
            }
            ServerEvent::UserKicked(e) if e.user_id != me => {
                self.drop_styled_member(&e.community_id, &e.user_id);
            }
            ServerEvent::UserBanned(e) if e.user_id != me => {
                self.drop_styled_member(&e.community_id, &e.user_id);
            }
            ServerEvent::UserOnline(e) => {
                let status = e.status.as_ref().map(|status| status.as_str().into_owned());
                let offline = status.as_deref() == Some("offline");
                self.online_presence(&e.user_id, !offline, status.as_deref() == Some("idle"));
            }
            ServerEvent::UserOffline(e) => self.online_presence(&e.user_id, false, false),
            _ => {}
        }
    }
}

impl Core {
    /// `None` until the first page has loaded (and the first styles and online list, or their
    /// failure). `ViewKey::Members` says when to read again. The loaded pages come first, with
    /// online members beyond them added, nobody twice.
    pub fn members(&self, community_id: String) -> Option<MemberList> {
        self.write(|state, _| {
            let key = keys::scoped(keys::MEMBERS, &community_id);
            let presence_key = keys::op(keys::PRESENCE);
            state.ensure_query(key.clone());
            state.ensure_query(presence_key.clone());
            state.ensure_query(styles_key(&community_id));
            state.ensure_query(online_key(&community_id));
            if state.member_extras_pending(&community_id) {
                return None;
            }
            let me_id = state.me_id().to_owned();
            let styles = state.style_index(&community_id);
            let pages = state.cache.members(&key)?;
            let presence = state.cache.presence(&presence_key);
            let online = state
                .cache
                .online_members(&online_key(&community_id))
                .and_then(Option::as_ref);
            let listed: HashMap<&str, bool> = online
                .into_iter()
                .flat_map(|online| &online.members)
                .map(|member| (member.user_id.as_str(), member.idle))
                .collect();
            let view = |user_id: &str,
                        row: Option<&wire::UserEntity>,
                        held: &[wire::RoleDto],
                        joined_at_ms: i64| {
                state.member_view(
                    user_id,
                    row,
                    held,
                    joined_at_ms,
                    &MemberContext {
                        me_id: &me_id,
                        presence,
                        styles: styles.as_deref(),
                        listed_idle: listed.get(user_id).copied(),
                    },
                )
            };
            let paged: HashSet<&str> = pages
                .members
                .iter()
                .map(|member| member.user_id.as_str())
                .collect();
            let mut members: Vec<MemberView> = pages
                .members
                .iter()
                .map(|member| {
                    view(
                        &member.user_id,
                        member.user.as_ref(),
                        &member.roles,
                        member.joined_at.as_millisecond(),
                    )
                })
                .collect();
            members.extend(
                online
                    .into_iter()
                    .flat_map(|online| &online.members)
                    .filter(|member| !paged.contains(member.user_id.as_str()))
                    .map(|member| {
                        view(
                            &member.user_id,
                            Some(&member.user),
                            &[],
                            member.joined_at.as_millisecond(),
                        )
                    }),
            );
            Some(MemberList {
                members,
                truncated: pages.truncated,
                online_total: online.map(|online| online.total.clamp(0, u32::MAX.into()) as u32),
                online_truncated: online.is_some_and(|online| online.truncated),
            })
        })
    }

    /// The stored colour (`#rrggbb`) of each person in the community who has one, by user id, for
    /// message rows: a UI reads it once per `ViewKey::RoleStyles` event (it copies the whole map),
    /// keeps it, and passes a colour through `role_colour` when it draws a name. Empty until the styles load, on an older server, and
    /// without the right to read them.
    pub fn author_colours(&self, community_id: String) -> HashMap<String, String> {
        self.write(|state, _| state.colours_of(&community_id))
            .to_map()
    }

    /// Waits for this turn, then asks again for the online lists that need it.
    pub(crate) async fn refetch_online(&self) {
        let now = self.now_ms();
        let (epoch, last, seed) = self.read(|state| {
            let pending = &state.online_refetch;
            (pending.epoch, pending.last_ms, state.retry_seed)
        });
        let wait = last.map_or(0, |last| {
            (last + ONLINE_REFETCH_INTERVAL_MS).saturating_sub(now)
        });
        // A spread, not a secret: the client's start time and the moment, mixed.
        let jitter = (seed ^ now).wrapping_mul(0x9E37_79B9_7F4A_7C15) % ONLINE_REFETCH_JITTER_MS;
        tokio::time::sleep(Duration::from_millis(wait + jitter)).await;

        let Some((mut wanted, candidates)) = self.write(|state, now| {
            if state.session_epoch != epoch || state.online_refetch.epoch != epoch {
                return None;
            }
            let pending = &mut state.online_refetch;
            pending.scheduled = false;
            pending.last_ms = Some(now);
            let wanted = std::mem::take(&mut pending.wanted);
            let candidates = std::mem::take(&mut pending.candidates);
            Some((wanted, candidates))
        }) else {
            return;
        };
        for (community_id, users) in candidates {
            if wanted.contains(&community_id) {
                continue;
            }
            // Who of them the list still lacks, and whether the loaded members settle it.
            let (missing, of_it) = self.read(|state| {
                let missing: Vec<String> = users
                    .iter()
                    .filter(|user| !state.online_lists(&community_id, user))
                    .cloned()
                    .collect();
                let pages = state
                    .cache
                    .members(&keys::scoped(keys::MEMBERS, &community_id));
                let of_it = pages.and_then(|pages| {
                    let paged = missing
                        .iter()
                        .any(|user| pages.members.iter().any(|m| m.user_id == *user));
                    (paged || !pages.truncated).then_some(paged)
                });
                (missing, of_it)
            });
            if missing.is_empty() {
                continue;
            }
            let of_it = match of_it {
                Some(of_it) => of_it,
                // Too many members to have them all: the ids of who is online are far smaller
                // than the list itself.
                None => {
                    let Some(services) = self.services() else {
                        return;
                    };
                    match services
                        .backend
                        .presence_controller_get_community_presence(community_id.clone())
                        .await
                    {
                        Ok(presence) => {
                            self.write(|state, _| state.online_refetch.failures = 0);
                            missing
                                .iter()
                                .any(|user| presence.online_user_ids.contains(user))
                        }
                        // A refusal stays one; anything else leaves them waiting.
                        Err(error) => {
                            if !matches!(error.status, 403 | 404) {
                                self.write(|state, _| {
                                    state.requeue_online(epoch, &community_id, missing);
                                });
                            }
                            false
                        }
                    }
                }
            };
            if of_it {
                wanted.insert(community_id);
            }
        }
        self.write(|state, _| {
            if state.session_epoch == epoch {
                for community_id in &wanted {
                    state.invalidate(&online_key(community_id));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{CacheValue, MemberPages};

    /// The table the web's test reads too.
    #[test]
    fn the_shared_winner_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../../fixtures/cache/role-winner.json"))
                .expect("the table parses");
        let cases = table["cases"].as_array().expect("cases");
        assert!(!cases.is_empty());
        for case in cases {
            let name = &case["name"];
            let dto: wire::CommunityRoleStylesDto =
                serde_json::from_value(serde_json::json!({ "roles": case["roles"] }))
                    .expect("roles are the wire's");
            let styles = StyleIndex::of(&dto);
            for (user, expected) in case["expect"].as_object().expect("expect") {
                let (_, group, colour) = display(user, &[], Some(&styles));
                assert_eq!(
                    colour.as_deref(),
                    expected["colour"].as_str(),
                    "{name}: {user}"
                );
                assert_eq!(
                    group.map(|role| role.id).as_deref(),
                    expected["group"].as_str(),
                    "{name}: {user}"
                );
                assert_eq!(
                    styles.colours.get(user).map(String::as_str),
                    expected["colour"].as_str(),
                    "{name}: {user}"
                );
            }
        }
    }

    struct Still;

    impl crate::platform::Clock for Still {
        fn now_ms(&self) -> u64 {
            0
        }
    }

    impl crate::platform::EventSink for Still {
        fn on_event(&self, _: crate::platform::CoreEvent) {}
    }

    #[test]
    fn reading_does_not_rebuild_the_index() {
        let core = Core::new(std::sync::Arc::new(Still), std::sync::Arc::new(Still));
        let dto: wire::CommunityRoleStylesDto = serde_json::from_value(serde_json::json!({
            "roles": [{ "id": "r", "name": "r", "position": 1, "colour": "#111111",
                        "hoist": true, "userIds": ["ann"] }]
        }))
        .expect("styles");
        core.write(|state, _| {
            state.cache.set(
                keys::scoped(keys::MEMBERS, "c"),
                CacheValue::Members(MemberPages {
                    members: Vec::new(),
                    truncated: false,
                }),
                0,
            );
            state
                .cache
                .set(styles_key("c"), CacheValue::RoleStyles(Some(dto)), 0);
        });
        INDEX_BUILDS.with(|builds| builds.set(0));
        for _ in 0..3 {
            assert!(core.members("c".into()).is_some());
            assert_eq!(core.author_colours("c".into()).len(), 1);
        }
        assert_eq!(INDEX_BUILDS.with(std::cell::Cell::get), 1);
    }
}

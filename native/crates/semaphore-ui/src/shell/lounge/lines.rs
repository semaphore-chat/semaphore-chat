//! The words the Lounge shell's pieces put together from data, pure so tests and stories share
//! them: the web's `communitiesModel.ts`, `community/lines.ts` and `memberLines.ts`.

use super::{MemberSummary, RoomPerson};
use crate::shell::{MemberRow, OnlineCount};
use semaphore_core::model::{ChannelKind, ChannelRow, CommunityRow};
use semaphore_design::LoungeIcon;
use std::collections::{BTreeMap, HashSet};

/// The dock's name, and its "All communities" button's and the sheet's title.
pub const DOCK_LABEL: &str = "Communities";
pub const ALL_LABEL: &str = "All communities";
/// More communities than this and the sheet shows its filter field.
pub const FILTER_THRESHOLD: usize = 8;

/// A count as the web's `toLocaleString()` writes it in English: 1,234.
pub fn grouped(count: u32) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// "1 mention", "3 mentions".
pub fn mention_text(count: u32) -> String {
    if count == 1 {
        "1 mention".into()
    } else {
        format!("{} mentions", grouped(count))
    }
}

/// The foot's Notifications row's count as words: "3 unread"; none at 0.
pub fn notification_count_text(count: u32) -> Option<String> {
    (count > 0).then(|| format!("{} unread", grouped(count)))
}

/// What a sheet row says about a community, besides its name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommunityState {
    pub mentions: u32,
    pub new_messages: bool,
    pub in_your_call: bool,
}

/// A sheet row's second line: the call first, then mentions, new messages, or quiet.
pub fn state_line(state: &CommunityState) -> String {
    if state.in_your_call {
        "You're in a call here".into()
    } else if state.mentions > 0 {
        mention_text(state.mentions)
    } else if state.new_messages {
        "New messages".into()
    } else {
        "Quiet".into()
    }
}

/// The filter: a case-insensitive part of the name; blank matches everything.
pub fn matches_filter(name: &str, filter: &str) -> bool {
    let query = filter.trim().to_lowercase();
    query.is_empty() || name.to_lowercase().contains(&query)
}

/// How long typing must pause before the filter's result is announced.
pub const FILTER_ANNOUNCE_DELAY_MS: u64 = 600;

/// What the filter's result says to a screen reader: the count, or that nothing matches.
pub fn filter_announcement(query: &str, count: usize) -> String {
    match count {
        0 => format!("No community called “{}”", query.trim()),
        1 => "1 community".into(),
        n => format!("{} communities", grouped(n as u32)),
    }
}

/// The Inbox's count (design PA-6): DM unread plus the mentions in every community's channels.
pub fn inbox_count(dm_unread: u32, communities: &[CommunityRow]) -> u32 {
    super::inbox::unread_total(dm_unread, community_mentions(communities))
}

/// Every community's mentions, summed: the dock's mentions when a source has no count of its own
/// ([`super::super::source::ShellSource::inbox_mentions`]).
pub fn community_mentions(communities: &[CommunityRow]) -> u32 {
    communities.iter().fold(0u32, |sum, community| {
        sum.saturating_add(community.mention_count)
    })
}

/// "9 online" (the people online, shown under "Who's around"); none when no source knows the number.
pub fn around_line(count: Option<u32>) -> Option<String> {
    count.map(|count| format!("{} online", grouped(count)))
}

/// The header's members button (while the members are not beside the list): its visible words
/// and its name. "12 online" / "12 online, show members"; with no count "Members" for both.
pub fn members_button_text(count: Option<u32>) -> (String, String) {
    match around_line(count) {
        Some(line) => (line.clone(), format!("{line}, show members")),
        None => ("Members".into(), "Members".into()),
    }
}

/// The words a channel row adds to its name: its kind, privacy and mention count.
pub fn channel_trailing_label(announcement: bool, private: bool, mentions: u32) -> String {
    let mut parts = Vec::new();
    if announcement {
        parts.push("announcement channel".to_owned());
    }
    if private {
        parts.push("private".to_owned());
    }
    if mentions > 0 {
        parts.push(mention_text(mentions));
    }
    parts.join(", ")
}

const SHOWN_NAMES: usize = 3;

fn person_name(person: &RoomPerson) -> &str {
    if person.name.is_empty() {
        "Unknown user"
    } else {
        &person.name
    }
}

/// "You, dropbear and pri", "dropbear and 9 more": you first, then the room's order. Listed in a
/// room this device is not in, you are "You on another device".
pub fn people_line(people: &[RoomPerson], you: Option<&str>, you_are_here: bool) -> String {
    let is_you = |person: &RoomPerson| you.is_some_and(|you| person.id == you);
    let mut names: Vec<String> = people
        .iter()
        .filter(|person| is_you(person))
        .map(|_| {
            if you_are_here {
                "You".to_owned()
            } else {
                "You on another device".to_owned()
            }
        })
        .collect();
    names.extend(
        people
            .iter()
            .filter(|person| !is_you(person))
            .map(|person| person_name(person).to_owned()),
    );
    match names.len() {
        0 => String::new(),
        1 => names.remove(0),
        n if n <= SHOWN_NAMES => {
            let last = names.pop().unwrap_or_default();
            format!("{} and {last}", names.join(", "))
        }
        n => {
            let shown = &names[..SHOWN_NAMES - 1];
            format!("{} and {} more", shown.join(", "), n - shown.len())
        }
    }
}

/// "dropbear is talking", "dropbear and pri are talking"; you are left out (you know).
pub fn talking_line(
    people: &[RoomPerson],
    speaking: &HashSet<String>,
    you: Option<&str>,
) -> Option<String> {
    let names: Vec<&str> = people
        .iter()
        .filter(|person| you != Some(person.id.as_str()) && speaking.contains(&person.id))
        .map(person_name)
        .collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("{one} is talking")),
        [a, b] => Some(format!("{a} and {b} are talking")),
        [a, b, rest @ ..] => Some(format!("{a}, {b} and {} more are talking", rest.len())),
    }
}

/// Your mic in the call, as the user card shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mic {
    On,
    Muted,
    /// A moderator muted you.
    ServerMuted,
    /// No SPEAK permission here: listening only.
    Blocked,
    PushToTalk,
}

/// In a call: how your mic and sound are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStatus {
    pub mic: Mic,
    pub deafened: bool,
    /// The push-to-talk key ("V"), with `Mic::PushToTalk`.
    pub key_label: Option<String>,
}

/// What the card says about the call: deafened wins (you hear nothing), then the mic.
pub fn call_state(call: &CallStatus) -> (LoungeIcon, String) {
    if call.deafened {
        return (LoungeIcon::HeadphoneOff, "Deafened".into());
    }
    match call.mic {
        Mic::ServerMuted => (LoungeIcon::MicOff, "Muted by a moderator".into()),
        Mic::Blocked => (LoungeIcon::MicOff, "Listening only".into()),
        Mic::PushToTalk => (
            LoungeIcon::Mic,
            match &call.key_label {
                Some(key) => format!("Push to talk ({key})"),
                None => "Push to talk".into(),
            },
        ),
        Mic::Muted => (LoungeIcon::MicOff, "Muted".into()),
        Mic::On => (LoungeIcon::Mic, "Mic on".into()),
    }
}

/// The line under a member's name: their status text, else the voice room they are in. (Core
/// has no last-seen time, so an away member's "Seen 2h ago" is not shown.)
pub fn member_line(member: &MemberSummary) -> Option<String> {
    if let Some(status) = member
        .status
        .as_ref()
        .filter(|status| !status.trim().is_empty())
    {
        return Some(status.clone());
    }
    member.in_room.as_ref().map(|room| format!("In {room}"))
}

/// One group of the members island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberGroup {
    /// The role's id, or `online` / `offline`.
    pub key: String,
    /// A role's name as written, or "Online" / "Offline". The island adds the count.
    pub title: String,
    /// The count to head the group with, when the server left some of it out.
    pub total: Option<u32>,
    pub members: Vec<MemberSummary>,
}

/// The members island's groups, Discord's way, empty ones left out: one per role (its online
/// members, in the roles' order), then Online (online, no role), then Offline (everyone offline,
/// role or not).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberGroups {
    pub groups: Vec<MemberGroup>,
}

impl MemberGroups {
    /// Online members, in every group.
    pub fn online(&self) -> u32 {
        self.groups
            .iter()
            .flat_map(|group| &group.members)
            .filter(|member| member.online)
            .count() as u32
    }

    /// The server left online members out: "Online" counts everyone online (`total`) who has no
    /// role group of their own.
    pub fn count_left_out(&mut self, total: u32) {
        let in_roles: u32 = self
            .groups
            .iter()
            .filter(|group| group.key != ONLINE_GROUP && group.key != OFFLINE_GROUP)
            .map(|group| group.members.len() as u32)
            .sum();
        if let Some(online) = self
            .groups
            .iter_mut()
            .find(|group| group.key == ONLINE_GROUP)
        {
            online.total = Some(
                total
                    .saturating_sub(in_roles)
                    .max(online.members.len() as u32),
            );
        }
    }

    /// Every member listed, in order.
    pub fn members(&self) -> impl Iterator<Item = &MemberSummary> {
        self.groups.iter().flat_map(|group| &group.members)
    }
}

/// The web's `displayName || username`: an empty display name is no name.
fn shown_name(row: &MemberRow) -> String {
    row.user
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(&row.user.username)
        .to_owned()
}

/// Groups the shell's member rows for the island: `group_summaries` over each row's display role.
/// "In <room>" comes from the community's voice channels.
pub fn group_members(rows: &[MemberRow], channels: &[ChannelRow]) -> MemberGroups {
    let room_of = |user_id: &str| {
        channels
            .iter()
            .filter(|channel| channel.kind == ChannelKind::Voice)
            .find(|channel| channel.voice_users.iter().any(|user| user.id == user_id))
            .map(|channel| channel.name.clone())
    };
    group_summaries(rows.iter().map(|row| {
        let summary = MemberSummary {
            id: row.user.id.clone(),
            name: shown_name(row),
            file: row.user.avatar_file_id.clone(),
            role: row.display_role.as_ref().map(|role| role.name.clone()),
            colour: row.colour.clone(),
            online: row.online,
            idle: row.online && row.idle,
            status: row.status.clone(),
            in_room: room_of(&row.user.id),
        };
        let rank = row
            .display_role
            .as_ref()
            .map(|role| (role.position, role.id.clone()));
        (summary, rank)
    }))
}

const ONLINE_GROUP: &str = "online";
const OFFLINE_GROUP: &str = "offline";

/// The server's groups from members and their display role's rank, `(position, id)` (`summary.role`
/// is its name): a group per role, lower position first and then by id, holding its **online**
/// members; "Online" for the online members without a role; "Offline" for every offline member,
/// role or not. Each group by name, case-insensitively, then user id; empty ones are left out.
pub fn group_summaries(
    members: impl IntoIterator<Item = (MemberSummary, Option<(i32, String)>)>,
) -> MemberGroups {
    // (position, role id) -> the role's name and its online members.
    let mut roles: BTreeMap<(i32, String), (String, Vec<MemberSummary>)> = BTreeMap::new();
    let (mut online, mut offline) = (Vec::new(), Vec::new());
    for (summary, rank) in members {
        match (summary.role.clone(), rank) {
            _ if !summary.online => offline.push(summary),
            (Some(name), Some(rank)) => roles
                .entry(rank)
                .or_insert_with(|| (name, Vec::new()))
                .1
                .push(summary),
            _ => online.push(summary),
        }
    }
    let group = |key: String, title: String, mut members: Vec<MemberSummary>| {
        members.sort_by_cached_key(|member| (member.name.to_lowercase(), member.id.clone()));
        MemberGroup {
            key,
            title,
            total: None,
            members,
        }
    };
    let mut groups: Vec<MemberGroup> = roles
        .into_iter()
        .map(|((_, id), (title, members))| group(id, title, members))
        .collect();
    groups.push(group(ONLINE_GROUP.into(), "Online".into(), online));
    groups.push(group(OFFLINE_GROUP.into(), "Offline".into(), offline));
    groups.retain(|group| !group.members.is_empty());
    MemberGroups { groups }
}

/// The community's "N online": the rows' own count, which follows presence at once. When the
/// server cut its online list, its `total` (never less than the rows). None when no source knows:
/// a paged list from a server without a count.
pub fn around_count(groups: &MemberGroups, truncated: bool, online: OnlineCount) -> Option<u32> {
    let listed = groups.online();
    if online.truncated {
        online.total.map(|total| total.max(listed))
    } else {
        (online.total.is_some() || !truncated).then_some(listed)
    }
}

/// What a list that isn't the whole says under the heading. A cut online list wins: one notice.
pub fn listed_notice(
    truncated: bool,
    online_truncated: bool,
    groups: &MemberGroups,
) -> Option<String> {
    if online_truncated {
        Some(format!(
            "Showing {} online members",
            grouped(groups.online())
        ))
    } else {
        truncated.then(|| {
            format!(
                "Showing {} members",
                grouped(groups.members().count() as u32)
            )
        })
    }
}

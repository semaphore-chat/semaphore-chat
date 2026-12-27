//! W5-A's state: what community administration has changed in the fake world. Communities and
//! their channels are copied from the scenario (or W3's created ones) on their first change, and
//! read through [`community`] from then on; a deleted one reads as gone.
//!
//! The scenario's `privateMembersByChannel` (`{ channelId: [userId] }`) seeds private channel
//! members. As `ChannelAccessService.canViewChannel` (`backend/src/roles/channel-access.service.ts`),
//! a private channel is visible only to its community's members on that list, and to the instance
//! owner; a private channel with no list is visible only to the owner.
//!
//! Permission checks go through `crate::rbac::allows`, which W5-B owns, and are made before this
//! lock is taken: `admin` is never held with `data` or `rbac`.

use crate::scenario::{Community, entity_uuid};
use crate::{Inner, lock};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use semaphore_wire::enums::{ChannelPreset, ChannelType};
use semaphore_wire::types::{
    AliasGroupMemberDto, ChannelDto, ChannelMembershipResponseDto, CustomEmojiDto,
    InviteResponseDto, MembershipResponseDto, SoundboardSoundDto, WebhookDto,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub(crate) struct AliasGroup {
    pub id: String,
    pub community_id: String,
    pub name: String,
    pub created_at: jiff::Timestamp,
    pub members: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Admin {
    seeded: bool,
    next: u64,
    /// Communities changed here, with their channels.
    pub communities: HashMap<String, Community>,
    pub deleted: HashSet<String>,
    /// Members added over the API, by community.
    pub members: HashMap<String, Vec<MembershipResponseDto>>,
    /// Private channels' members, by channel. A channel without an entry has no list.
    pub private_members: HashMap<String, Vec<ChannelMembershipResponseDto>>,
    pub alias_groups: Vec<AliasGroup>,
    /// Emoji and sounds added here, by community; and the ids deleted (the scenario's too).
    pub emojis: HashMap<String, Vec<CustomEmojiDto>>,
    pub sounds: HashMap<String, Vec<SoundboardSoundDto>>,
    pub removed_assets: HashSet<String>,
    /// Each member's entrance sound choice in a community, by (community, user).
    pub entrance_sounds: HashMap<(String, String), String>,
    /// Webhooks and the token each was made with.
    pub webhooks: Vec<(WebhookDto, String)>,
    pub invites: Vec<InviteResponseDto>,
    /// Custom links, by community.
    pub custom_links: HashMap<String, CustomLink>,
}

/// A community's readable invite link.
#[derive(Debug, Clone)]
pub(crate) struct CustomLink {
    pub name: String,
    pub uses: i64,
}

const RESERVED_CUSTOM_LINK_NAMES: &[&str] = &[
    "admin",
    "administrator",
    "announcement",
    "announcements",
    "api",
    "custom",
    "help",
    "invite",
    "join",
    "login",
    "mod",
    "moderator",
    "new",
    "null",
    "official",
    "owner",
    "public",
    "register",
    "security",
    "semaphore",
    "semaphore-chat",
    "server",
    "staff",
    "support",
    "system",
    "undefined",
];

/// The lower-cased name when it follows the shared rule (`shared/src/customLink.ts`).
pub(crate) fn custom_link_name(text: &str) -> Option<String> {
    let name = text.trim().to_lowercase();
    let length = name.chars().count();
    let allowed = name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    let hyphens = name.starts_with('-') || name.ends_with('-') || name.contains("--");
    ((3..=32).contains(&length) && allowed && !hyphens).then_some(name)
}

pub(crate) fn custom_link_reserved(name: &str) -> bool {
    RESERVED_CUSTOM_LINK_NAMES.contains(&name)
}

/// The custom link a code opens, by its lower-cased name.
pub(crate) fn find_custom_link(inner: &Inner, text: &str) -> Option<(String, CustomLink)> {
    let name = custom_link_name(text)?;
    lock(&inner.admin)
        .custom_links
        .iter()
        .find(|(_, link)| link.name == name)
        .map(|(community_id, link)| (community_id.clone(), link.clone()))
}

impl Admin {
    pub fn next_id(&mut self, kind: &str) -> String {
        self.next += 1;
        entity_uuid(&format!("w5a-{kind}-{:06}", self.next))
    }

    /// The scenario's `extra` keys W5-A reads, once.
    pub fn seed(&mut self, inner: &Inner) {
        if std::mem::replace(&mut self.seeded, true) {
            return;
        }
        let Some(Value::Object(channels)) = inner.scenario.extra.get("privateMembersByChannel")
        else {
            return;
        };
        let at = inner.now();
        for (channel, users) in channels {
            let channel = uuid_or(channel);
            let rows = users
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|user| {
                    let user = uuid_or(user);
                    ChannelMembershipResponseDto {
                        added_by: None,
                        channel_id: channel.clone(),
                        id: entity_uuid(&format!("w5a-seed-cm:{channel}:{user}")),
                        joined_at: at,
                        user: inner.user_entity(&user),
                        user_id: user,
                    }
                })
                .collect();
            self.private_members.insert(channel, rows);
        }
    }

    /// The community as it is now, copied here to be changed.
    pub fn community_mut(&mut self, inner: &Inner, id: &str) -> Option<&mut Community> {
        if self.deleted.contains(id) {
            return None;
        }
        if !self.communities.contains_key(id) {
            let community = inner.find_community(id)?;
            self.communities.insert(id.to_owned(), community);
        }
        self.communities.get_mut(id)
    }

    pub fn group(&self, id: &str) -> Option<&AliasGroup> {
        self.alias_groups.iter().find(|group| group.id == id)
    }
}

/// The community as it is now: changed here, deleted, or the scenario's.
pub(crate) fn community(inner: &Inner, id: &str) -> Option<Community> {
    {
        let admin = lock(&inner.admin);
        if admin.deleted.contains(id) {
            return None;
        }
        if let Some(community) = admin.communities.get(id) {
            return Some(community.clone());
        }
    }
    inner.find_community(id)
}

/// The changed copy of a community, for `communities/mine`.
pub(crate) fn changed(inner: &Inner, community: Community) -> Option<Community> {
    let admin = lock(&inner.admin);
    if admin.deleted.contains(&community.id) {
        return None;
    }
    Some(
        admin
            .communities
            .get(&community.id)
            .cloned()
            .unwrap_or(community),
    )
}

/// The community and channel a channel id names.
pub(crate) fn channel_of(
    inner: &Inner,
    channel_id: &str,
) -> Option<(Community, semaphore_wire::types::ChannelDto)> {
    let mut ids: Vec<String> = inner
        .scenario
        .communities
        .iter()
        .map(|community| community.id.clone())
        .collect();
    ids.extend(lock(&inner.admin).communities.keys().cloned());
    ids.extend(
        lock(&inner.accounts)
            .communities
            .iter()
            .map(|created| created.community.id.clone()),
    );
    ids.into_iter().find_map(|id| {
        let community = community(inner, &id)?;
        let channel = community
            .channels
            .iter()
            .find(|channel| channel.id == channel_id)?
            .clone();
        Some((community, channel))
    })
}

/// The community's members now: the scenario's (or a created community's) and those added here,
/// less those W5-B's model no longer counts (kicked, banned, left), each with the roles they hold
/// there now (`rbac::roles_of`), so bans and role changes show.
pub(crate) fn members(inner: &Inner, community_id: &str) -> Vec<MembershipResponseDto> {
    let mut members = inner
        .created_members(community_id)
        .or_else(|| inner.scenario.memberships.get(community_id).cloned())
        .unwrap_or_default();
    if let Some(added) = lock(&inner.admin).members.get(community_id) {
        members.extend(added.iter().cloned());
    }
    // One row per user: someone kicked and added back has the scenario's row and the one the add
    // made, and the newer (last) row is the one that counts.
    let mut seen = HashSet::new();
    members.reverse();
    members.retain(|member| seen.insert(member.user_id.clone()));
    members.reverse();
    members.retain(|member| crate::rbac::is_member(inner, community_id, &member.user_id));
    for member in &mut members {
        member.roles = crate::rbac::roles_of(inner, community_id, &member.user_id);
    }
    members
}

/// Takes [user_id]'s row out of the members added over the API: off the community (kicked,
/// banned or left), a later add starts a row again rather than leaving a stale one behind.
pub(crate) fn remove_added_member(inner: &Inner, community_id: &str, user_id: &str) {
    let mut admin = lock(&inner.admin);
    if let Some(rows) = admin.members.get_mut(community_id) {
        rows.retain(|row| row.user_id != user_id);
    }
}

pub(crate) fn member_ids(inner: &Inner, community_id: &str) -> Vec<String> {
    members(inner, community_id)
        .into_iter()
        .map(|member| member.user_id)
        .collect()
}

pub(crate) fn is_member(inner: &Inner, community_id: &str, user_id: &str) -> bool {
    members(inner, community_id)
        .iter()
        .any(|member| member.user_id == user_id)
}

/// Whether `user_id` sees the channel, as `canViewChannel`: the instance owner sees every channel;
/// anyone else must be a member of its community. A channel that isn't private starts visible;
/// among the person's role rows any View allow shows it, else any View deny hides it; being on a
/// private channel's member list shows it.
pub(crate) fn sees(
    inner: &Inner,
    channel: &semaphore_wire::types::ChannelDto,
    user_id: &str,
) -> bool {
    let rows = crate::lock(&inner.rbac)
        .overwrites
        .get(&channel.id)
        .map(|stored| stored.rows.clone())
        .unwrap_or_default();
    sees_as(inner, channel, channel.is_private, &rows, user_id)
}

/// Whether the person is on the channel's member list.
pub(crate) fn on_list(inner: &Inner, channel_id: &str, user_id: &str) -> bool {
    let mut admin = lock(&inner.admin);
    admin.seed(inner);
    admin
        .private_members
        .get(channel_id)
        .is_some_and(|members| members.iter().any(|member| member.user_id == user_id))
}

/// `sees` with the channel's privacy and rows as given: how a change is judged before it is saved.
pub(crate) fn sees_as(
    inner: &Inner,
    channel: &semaphore_wire::types::ChannelDto,
    private: bool,
    rows: &[semaphore_wire::types::ChannelOverwriteDto],
    user_id: &str,
) -> bool {
    use semaphore_wire::enums::{OverwriteTarget, RbacAction};
    if crate::rbac::is_owner(inner, user_id) {
        return true;
    }
    if !crate::rbac::is_member(inner, &channel.community_id, user_id) {
        return false;
    }
    let roles: Vec<String> = crate::rbac::roles_of(inner, &channel.community_id, user_id)
        .into_iter()
        .map(|role| role.id)
        .collect();
    let mine = || {
        rows.iter().filter(|row| {
            row.target_type == OverwriteTarget::Role
                && row.role_id.as_ref().is_some_and(|id| roles.contains(id))
        })
    };
    let everyone_denies = rows.iter().any(|row| {
        row.target_type == OverwriteTarget::Everyone && row.deny.contains(&RbacAction::ReadChannel)
    });
    let allowed = mine().any(|row| row.allow.contains(&RbacAction::ReadChannel));
    let denied = !allowed && mine().any(|row| row.deny.contains(&RbacAction::ReadChannel));
    let visible = if allowed {
        true
    } else {
        !denied && !private && !everyone_denies
    };
    visible || (private && on_list(inner, &channel.id, user_id))
}

/// `sees` for a channel id: false when the fake has no such channel, as the backend's
/// `canViewChannel` answers for a missing one.
pub(crate) fn can_view(inner: &Inner, channel_id: &str, user_id: &str) -> bool {
    channel_of(inner, channel_id).is_some_and(|(_, channel)| sees(inner, &channel, user_id))
}

/// Who hears about a channel: its community members who can see it.
pub(crate) fn audience(inner: &Inner, channel: &semaphore_wire::types::ChannelDto) -> Vec<String> {
    member_ids(inner, &channel.community_id)
        .into_iter()
        .filter(|user| sees(inner, channel, user))
        .collect()
}

/// `audience` for a channel id, as the backend's `sendToRoom(channelId, ...)` reaches a channel's
/// room: nobody when the fake has no such channel.
pub(crate) fn audience_of(inner: &Inner, channel_id: &str) -> Vec<String> {
    channel_of(inner, channel_id).map_or_else(Vec::new, |(_, channel)| audience(inner, &channel))
}

/// Custom emoji added and removed here, over those in use (`list` is the scenario's).
pub(crate) fn emojis(inner: &Inner, community_id: &str, list: Vec<Value>) -> Vec<Value> {
    let admin = lock(&inner.admin);
    let mut list: Vec<Value> = list
        .into_iter()
        .filter(|emoji| {
            emoji["id"]
                .as_str()
                .is_none_or(|id| !admin.removed_assets.contains(id))
        })
        .collect();
    for emoji in admin.emojis.get(community_id).into_iter().flatten() {
        list.push(serde_json::to_value(emoji).expect("an emoji serializes"));
    }
    list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    list
}

/// Sounds added and removed here, over the fixture ones.
pub(crate) fn sounds(
    inner: &Inner,
    community_id: &str,
    list: Vec<SoundboardSoundDto>,
) -> Vec<SoundboardSoundDto> {
    let admin = lock(&inner.admin);
    let mut list: Vec<SoundboardSoundDto> = list
        .into_iter()
        .filter(|sound| !admin.removed_assets.contains(&sound.id))
        .chain(
            admin
                .sounds
                .get(community_id)
                .into_iter()
                .flatten()
                .cloned(),
        )
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

pub(crate) fn alias_member(inner: &Inner, user_id: &str) -> AliasGroupMemberDto {
    let user = inner.user_entity(user_id);
    AliasGroupMemberDto {
        avatar_url: user.as_ref().and_then(|user| user.avatar_url.clone()),
        display_name: user.as_ref().and_then(|user| user.display_name.clone()),
        id: user_id.to_owned(),
        username: user.map(|user| user.username).unwrap_or_default(),
    }
}

/// A W5-A control (`POST /__control/{name}`), or `None` when the name isn't W5-A's.
///
/// `w5a_state`: what the fake holds now (counts per kind), for tests.
/// `seed_private_channel { communityId, id, name, memberIds }`: a private text channel in a
/// scenario community, with its member list, as a script's setup needs one.
pub(crate) fn control(inner: &Inner, name: &str, request: &Value) -> Option<Response> {
    match name {
        "seed_private_channel" => Some(seed_private_channel(inner, request)),
        "w5a_state" => {
            let admin = lock(&inner.admin);
            let counts: BTreeMap<&str, usize> = [
                ("communitiesChanged", admin.communities.len()),
                ("communitiesDeleted", admin.deleted.len()),
                ("aliasGroups", admin.alias_groups.len()),
                ("webhooks", admin.webhooks.len()),
                ("invites", admin.invites.len()),
            ]
            .into_iter()
            .collect();
            Some(
                (
                    axum::http::StatusCode::OK,
                    axum::Json(serde_json::to_value(counts).expect("counts serialize")),
                )
                    .into_response(),
            )
        }
        _ => None,
    }
}

fn seed_private_channel(inner: &Inner, request: &Value) -> Response {
    let field = |key: &str| request.get(key).and_then(Value::as_str);
    let invalid = |message: &str| inner.error(400, "VALIDATION_FAILED", message, false);
    let (Some(community_id), Some(channel_id), Some(name)) =
        (field("communityId"), field("id"), field("name"))
    else {
        return invalid("communityId, id and name are required");
    };
    let (community_id, channel_id, name) = (
        community_id.to_owned(),
        channel_id.to_owned(),
        name.to_owned(),
    );
    let Some(entries) = request.get("memberIds").and_then(Value::as_array) else {
        return invalid("memberIds must be a list of user ids");
    };
    let Some(member_ids) = entries
        .iter()
        .map(Value::as_str)
        .map(|entry| entry.map(str::to_owned))
        .collect::<Option<Vec<_>>>()
    else {
        return invalid("memberIds must be a list of user ids");
    };
    for user_id in &member_ids {
        if inner.user_entity(user_id).is_none() {
            return invalid(&format!("{user_id} is not a user of the scenario"));
        }
    }
    let now = inner.now();
    let channel = {
        let mut admin = lock(&inner.admin);
        let Some(community) = admin.community_mut(inner, &community_id) else {
            return inner.error(404, "NOT_FOUND", "Community not found", false);
        };
        if community
            .channels
            .iter()
            .any(|channel| channel.id == channel_id)
        {
            return inner.error(409, "CONFLICT", "Channel already exists", false);
        }
        if community
            .channels
            .iter()
            .any(|channel| channel.name == name)
        {
            return inner.error(
                409,
                "CONFLICT",
                "Channel with this name already exists in the community",
                false,
            );
        }
        let position = community
            .channels
            .iter()
            .filter(|channel| channel.type_ == ChannelType::Text)
            .map(|channel| channel.position)
            .max()
            .unwrap_or(-1)
            + 1;
        let channel = ChannelDto {
            community_id: community_id.clone(),
            created_at: now,
            id: channel_id.clone(),
            is_private: true,
            name,
            position,
            preset: ChannelPreset::Normal,
            slowmode_seconds: 0,
            type_: ChannelType::Text,
            voice_bitrate_kbps: None,
        };
        community.channels.push(channel.clone());
        let rows = member_ids
            .into_iter()
            .map(|user_id| ChannelMembershipResponseDto {
                added_by: None,
                channel_id: channel_id.clone(),
                id: entity_uuid(&format!("w29-seed-cm:{channel_id}:{user_id}")),
                joined_at: now,
                user: inner.user_entity(&user_id),
                user_id,
            })
            .collect();
        admin.private_members.insert(channel_id.clone(), rows);
        channel
    };
    (
        StatusCode::OK,
        axum::Json(serde_json::to_value(channel).expect("a channel serializes")),
    )
        .into_response()
}

/// A scenario id: already a UUID once loaded, or a readable one to convert.
fn uuid_or(id: &str) -> String {
    if uuid::Uuid::parse_str(id).is_ok() {
        id.to_owned()
    } else {
        entity_uuid(id)
    }
}

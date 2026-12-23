//! Communities, channels, permissions, members, presence, counters and custom emoji.

use super::{bearer_token, invalid, json_response};
use crate::messages;
use crate::{Inner, lock};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::get;
use semaphore_wire::enums::ChannelType;
use semaphore_wire::types::{
    ChannelCapabilitiesDto, CommunityChannelCapabilitiesDto, CommunityResponseDto,
    MembershipResponseDto, PaginatedMembershipsResponseDto,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route("/api/community/mine", get(communities_mine))
        .route(
            "/api/channels/community/{communityId}",
            get(channels_for_community),
        )
        .route(
            "/api/channels/community/{communityId}/mentionable",
            get(mentionable_channels),
        )
        .route(
            "/api/channels/community/{communityId}/permissions/me",
            get(channel_permissions),
        )
        .route("/api/read-receipts/unread-counts", get(unread_counts))
        .route(
            "/api/membership/community/{communityId}",
            get(members_of_community),
        )
        .route(
            "/api/membership/community/{communityId}/online",
            get(online_members),
        )
        .route(
            "/api/presence/community/{communityId}",
            get(community_presence),
        )
        .route(
            "/api/membership/channel/{channelId}/viewers",
            get(viewers_of_channel),
        )
        .route("/api/presence/users/bulk", get(bulk_presence))
        .route("/api/notifications/unread-count", get(notification_count))
        .route(
            "/api/membership/community/{communityId}/search",
            get(search_members),
        )
        .route(
            "/api/custom-emoji/community/{communityId}",
            get(list_emojis).post(super::community_admin::create_emoji),
        )
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("GET", "/api/community/mine") => "CommunityController_findAllMine",
        ("GET", "/api/channels/community/{communityId}") => {
            "ChannelsController_findAllForCommunity"
        }
        ("GET", "/api/membership/channel/{channelId}/viewers") => {
            "MembershipController_findViewersForChannel"
        }
        ("GET", "/api/channels/community/{communityId}/mentionable") => {
            "ChannelsController_getMentionableChannels"
        }
        ("GET", "/api/channels/community/{communityId}/permissions/me") => {
            "ChannelPermissionsController_getMyCommunityChannelPermissions"
        }
        ("GET", "/api/read-receipts/unread-counts") => "ReadReceiptsController_getUnreadCounts",
        ("GET", "/api/membership/community/{communityId}") => {
            "MembershipController_findAllForCommunity"
        }
        ("GET", "/api/membership/community/{communityId}/online") => {
            "MembershipController_findOnline"
        }
        ("GET", "/api/presence/community/{communityId}") => {
            "PresenceController_getCommunityPresence"
        }
        ("GET", "/api/presence/users/bulk") => "PresenceController_getBulkPresence",
        ("GET", "/api/notifications/unread-count") => "NotificationsController_getUnreadCount",
        ("GET", "/api/membership/community/{communityId}/search") => {
            "MembershipController_searchCommunityMembers"
        }
        ("GET", "/api/custom-emoji/community/{communityId}") => {
            "CustomEmojiController_listCommunityEmojis"
        }
        _ => return None,
    })
}

async fn communities_mine(State(inner): State<Arc<Inner>>, headers: HeaderMap) -> Response {
    let user = inner.user_of(bearer_token(&headers));
    // A registered account has none of the scenario's: only what it made.
    let scenario: &[crate::scenario::Community] = if inner.is_registered(&user) {
        &[]
    } else {
        &inner.scenario.communities
    };
    let communities: Vec<Value> = scenario
        .iter()
        .cloned()
        .chain(inner.created_communities_of(&user))
        // W5: not one they were kicked or banned from since.
        .filter(|community| !crate::calls::is_kicked(&inner, &community.id, &user))
        // W5-A: as changed or deleted since.
        .filter_map(|community| crate::admin::changed(&inner, community))
        .map(|community| {
            serde_json::to_value(CommunityResponseDto {
                avatar: community.avatar,
                banner: community.banner,
                created_at: community.created_at,
                description: community.description,
                id: community.id,
                name: community.name,
            })
            .expect("a community serializes")
        })
        .collect();
    json_response(StatusCode::OK, Value::Array(communities))
}

async fn channels_for_community(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(community_id): Path<String>,
) -> Response {
    let Some(community) = crate::admin::community(&inner, &community_id) else {
        return inner.error(404, "NOT_FOUND", "Community not found", false);
    };
    let user = inner.user_of(bearer_token(&headers));
    // W5-A: a private channel only for its members (or, with no list, everyone).
    let channels: Vec<Value> = community
        .channels
        .iter()
        .filter(|channel| crate::admin::sees(&inner, channel, &user))
        .map(|channel| serde_json::to_value(channel).expect("a channel serializes"))
        .collect();
    json_response(StatusCode::OK, Value::Array(channels))
}

async fn mentionable_channels(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(community_id): Path<String>,
) -> Response {
    let Some(community) = crate::admin::community(&inner, &community_id) else {
        return inner.error(404, "NOT_FOUND", "Community not found", false);
    };
    let user = inner.user_of(bearer_token(&headers));
    let channels: Vec<Value> = community
        .channels
        .iter()
        .filter(|channel| channel.type_ == ChannelType::Text)
        .filter(|channel| crate::admin::sees(&inner, channel, &user))
        .map(|channel| serde_json::to_value(channel).expect("a channel serializes"))
        .collect();
    json_response(StatusCode::OK, Value::Array(channels))
}

async fn channel_permissions(
    State(inner): State<Arc<Inner>>,
    headers: axum::http::HeaderMap,
    Path(community_id): Path<String>,
) -> Response {
    let Some(community) = crate::admin::community(&inner, &community_id) else {
        return inner.error(404, "NOT_FOUND", "Community not found", false);
    };
    // W5: the caller's active timeout, as `getMyCommunityChannelPermissions` reports it.
    let user = inner.user_of(super::bearer_token(&headers));
    let timed_out_until = crate::rbac::timed_out_until(&inner, &community_id, &user);
    // The three flags the backend derives from the caller's roles (`toCapabilities`):
    // `seeRemoved` is the same action as `canSeeRemovedMessages`.
    let allows = |action: &str| crate::rbac::allows(&inner, &user, &community_id, action);
    // As the backend's `TIMEOUT_BLOCKED_ACTIONS`: a timeout keeps connecting and listening, but
    // takes speaking, the camera and screen sharing (WP: the pre-join's listen-only join).
    let voice_out = timed_out_until.is_none();
    let pin = allows("PIN_MESSAGE");
    let delete_any = allows("DELETE_ANY_MESSAGE");
    let caps_overrides = lock(&inner.faults).channel_caps.clone();
    let legacy = lock(&inner.faults).legacy_channel_permissions;
    let channels: Vec<ChannelCapabilitiesDto> = community
        .channels
        .iter()
        // As the backend: a channel the caller can't view isn't listed.
        .filter(|channel| crate::admin::sees(&inner, channel, &user))
        .map(|channel| {
            let restricted = channel.is_private
                || crate::lock(&inner.rbac)
                    .overwrites
                    .get(&channel.id)
                    .is_some_and(|stored| {
                        stored.rows.iter().any(|row| {
                            row.deny
                                .contains(&semaphore_wire::enums::RbacAction::ReadChannel)
                        })
                    });
            let mut caps = ChannelCapabilitiesDto {
                restricted: (!legacy).then_some(restricted),
                attach: true,
                channel_id: channel.id.clone(),
                connect: true,
                delete_any: Some(delete_any),
                manage_permissions: true,
                pin: Some(pin),
                post: true,
                posting_role_names: Vec::new(),
                react: true,
                see_removed: Some(delete_any),
                share: voice_out,
                speak: voice_out,
                thread_reply: true,
                timed_out_until,
                video: voice_out,
                view: true,
            };
            if let Some(over) = caps_overrides.get(&channel.id) {
                if let Some(post) = over.post {
                    caps.post = post;
                }
                if let Some(thread_reply) = over.thread_reply {
                    caps.thread_reply = thread_reply;
                }
            }
            caps
        })
        .collect();
    json_response(
        StatusCode::OK,
        serde_json::to_value(CommunityChannelCapabilitiesDto {
            channels,
            community_id,
        })
        .expect("capabilities serialize"),
    )
}

async fn unread_counts(State(inner): State<Arc<Inner>>) -> Response {
    json_response(StatusCode::OK, messages::unread_counts(&inner))
}

/// As the backend pages them: the token is the last row's id, sent only after a full page.
async fn members_of_community(
    State(inner): State<Arc<Inner>>,
    Path(community_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let limit = match query.get("limit") {
        Some(raw) => match raw.parse::<usize>() {
            Ok(limit) => limit.clamp(1, 500),
            Err(_) => return invalid("limit must be an integer"),
        },
        None => 100,
    };
    // W5-A: with the members added since.
    let all = crate::admin::members(&inner, &community_id);
    member_page(&inner, &community_id, &all, limit, &query)
}

/// One page of `all`, as both member lists page: by the last row's id.
fn member_page(
    inner: &Inner,
    community_id: &str,
    all: &[semaphore_wire::types::MembershipResponseDto],
    limit: usize,
    query: &std::collections::HashMap<String, String>,
) -> Response {
    let invalid = |message: &str| inner.error(400, "BAD_REQUEST", message, false);
    let start = match query.get("continuationToken") {
        Some(token) => match all.iter().position(|member| member.id == *token) {
            Some(index) => index + 1,
            None => return invalid("unknown continuationToken"),
        },
        None => 0,
    };
    // W4: a kicked member is no longer listed.
    let members: Vec<_> = all
        .iter()
        .skip(start)
        .filter(|member| !crate::calls::is_kicked(inner, community_id, &member.user_id))
        .take(limit)
        .cloned()
        .collect();
    let continuation_token = (members.len() == limit)
        .then(|| members.last().map(|member| member.id.clone()))
        .flatten();
    json_response(
        StatusCode::OK,
        serde_json::to_value(PaginatedMembershipsResponseDto {
            continuation_token,
            members,
        })
        .expect("a members page serializes"),
    )
}

/// The members online now (and not kicked), with the ids of the idle ones.
fn online_of(inner: &Inner, community_id: &str) -> (Vec<MembershipResponseDto>, Vec<String>) {
    let (presence, idle) = lock(&inner.presence).bulk();
    let online = crate::admin::members(inner, community_id)
        .into_iter()
        .filter(|member| presence.get(&member.user_id) == Some(&true))
        .filter(|member| !crate::calls::is_kicked(inner, community_id, &member.user_id))
        .collect();
    (online, idle)
}

/// The most the server sends.
const MAX_ONLINE: usize = 1000;

async fn online_members(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(community_id): Path<String>,
) -> Response {
    if crate::rbac::old_role_server(&inner) {
        return inner.error(404, "NOT_FOUND", "Cannot GET", false);
    }
    let me = inner.user_of(bearer_token(&headers));
    if let Err(refusal) = crate::rbac::guard(&inner, &me, &community_id, &["READ_MEMBER"]) {
        return crate::rbac::respond(&inner, refusal);
    }
    let (members, idle) = online_of(&inner, &community_id);
    // Holders of a separately shown role first, by rank and role id; then by name and id.
    let order = |member: &MembershipResponseDto| {
        let group = member
            .roles
            .iter()
            .filter(|role| role.hoist == Some(true))
            .map(|role| (role.position, role.id.clone()))
            .min()
            .unwrap_or((i64::MAX, String::new()));
        let name = member.user.as_ref().map_or_else(String::new, |user| {
            user.display_name
                .clone()
                .unwrap_or_else(|| user.username.clone())
                .to_lowercase()
        });
        (group, name, member.user_id.clone())
    };
    let mut members = members;
    members.sort_by_cached_key(order);
    let total = members.len();
    let rows: Vec<Value> = members
        .into_iter()
        .take(MAX_ONLINE)
        .filter_map(|member| {
            Some(json!({
                "userId": member.user_id,
                "joinedAt": member.joined_at,
                "idle": idle.contains(&member.user_id),
                "user": member.user?,
            }))
        })
        .collect();
    json_response(
        StatusCode::OK,
        json!({ "members": rows, "total": total, "truncated": total > MAX_ONLINE }),
    )
}

async fn community_presence(
    State(inner): State<Arc<Inner>>,
    Path(community_id): Path<String>,
) -> Response {
    let (members, idle) = online_of(&inner, &community_id);
    let online: Vec<String> = members.into_iter().map(|member| member.user_id).collect();
    let idle: Vec<String> = idle.into_iter().filter(|id| online.contains(id)).collect();
    json_response(
        StatusCode::OK,
        json!({
            "communityId": community_id,
            "onlineCount": online.len(),
            "memberCount": crate::admin::members(&inner, &community_id).len(),
            "onlineUserIds": online,
            "idleUserIds": idle,
        }),
    )
}

/// `GET /membership/channel/:channelId/viewers`: who sees the channel, for someone who does and
/// may read members.
async fn viewers_of_channel(
    State(inner): State<Arc<Inner>>,
    headers: axum::http::HeaderMap,
    Path(channel_id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let me = inner.user_of(super::bearer_token(&headers));
    let found = crate::admin::channel_of(&inner, &channel_id);
    let Some((community, channel)) = found else {
        return inner.error(404, "NOT_FOUND", "Channel not found", false);
    };
    // A server older than the route.
    if lock(&inner.faults).legacy_channel_permissions {
        return inner.error(404, "NOT_FOUND", "Cannot GET", false);
    }
    if !crate::rbac::allows(&inner, &me, &community.id, "READ_MEMBER")
        || !crate::admin::sees(&inner, &channel, &me)
    {
        return inner.error(403, "FORBIDDEN", "Forbidden resource", false);
    }
    let limit = query
        .get("limit")
        .and_then(|raw| raw.parse::<usize>().ok())
        .map_or(100, |limit| limit.clamp(1, 500));
    let viewers: Vec<_> = crate::admin::members(&inner, &community.id)
        .into_iter()
        .filter(|member| crate::admin::sees(&inner, &channel, &member.user_id))
        .collect();
    member_page(&inner, &community.id, &viewers, limit, &query)
}

/// Only the online are listed; the idle ones are a subset of them.
async fn bulk_presence(State(inner): State<Arc<Inner>>) -> Response {
    let (presence, idle_user_ids) = lock(&inner.presence).bulk();
    json_response(
        StatusCode::OK,
        json!({ "presence": presence, "idleUserIds": idle_user_ids }),
    )
}

async fn notification_count(State(inner): State<Arc<Inner>>) -> Response {
    json_response(
        StatusCode::OK,
        json!({ "count": crate::social::unread_count(&lock(&inner.data), &inner.scenario.me.id) }),
    )
}

async fn search_members(
    State(inner): State<Arc<Inner>>,
    Path(community_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some(search) = query.get("query") else {
        return invalid("query is required");
    };
    let limit = match query.get("limit") {
        Some(raw) => match raw.parse::<usize>() {
            Ok(limit) => limit.min(100),
            Err(_) => return invalid("limit must be an integer"),
        },
        None => 20,
    };
    let needle = search.to_lowercase();
    let members: Vec<Value> = inner
        .scenario
        .memberships
        .get(&community_id)
        .into_iter()
        .flatten()
        .filter(|membership| {
            let Some(user) = membership.user.as_ref() else {
                return false;
            };
            user.username.to_lowercase().contains(&needle)
                || user
                    .display_name
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&needle)
        })
        .take(limit)
        .map(|membership| serde_json::to_value(membership).expect("a membership serializes"))
        .collect();
    json_response(StatusCode::OK, Value::Array(members))
}

/// The custom emoji any message in the community uses, so a scenario needs no list of its own.
/// Each one's image is its id's generated file.
async fn list_emojis(
    State(inner): State<Arc<Inner>>,
    Path(community_id): Path<String>,
) -> Response {
    let emojis = messages::emojis_in_use(&inner, &community_id);
    // W5-A: with those added and without those deleted since.
    let emojis = crate::admin::emojis(&inner, &community_id, emojis);
    json_response(StatusCode::OK, Value::Array(emojis))
}

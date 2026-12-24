//! The one list of permissions both native apps show: each action's editor group, label and
//! description. The server's `RbacAction` enum is the truth (`tests/permission_catalog.rs` holds
//! this list to it). Android reads a generated copy (`PermissionText.kt`, written by that test).
//! The words are the web's (`frontend/src/constants/rbacActions.ts`).

/// One permission.
pub struct PermissionInfo {
    /// The server's name.
    pub action: &'static str,
    /// The community role editor's group (an id of [`PERMISSION_GROUP_LABELS`]); `None` for an
    /// instance-wide action, which that editor doesn't show.
    pub group: Option<&'static str>,
    pub label: &'static str,
    pub description: &'static str,
}

const fn info(
    action: &'static str,
    group: Option<&'static str>,
    label: &'static str,
    description: &'static str,
) -> PermissionInfo {
    PermissionInfo {
        action,
        group,
        label,
        description,
    }
}

/// The community role editor's groups, in its order: id and heading.
pub const PERMISSION_GROUP_LABELS: &[(&str, &str)] = &[
    ("messages", "Messages"),
    ("channels", "Channels"),
    ("voice", "Voice"),
    ("community", "Community"),
    ("members", "Members"),
    ("roles", "Roles"),
    ("users", "Users"),
    ("invites", "Invites"),
    ("content", "Content"),
    ("alias_groups", "Mention groups"),
    ("moderation", "Moderation"),
    ("soundboard", "Soundboard"),
];

/// Every action the server has, in editor order.
pub const PERMISSIONS: &[PermissionInfo] = &[
    info(
        "CREATE_MESSAGE",
        Some("messages"),
        "Send messages",
        "Send messages in channels.",
    ),
    info(
        "DELETE_MESSAGE",
        Some("messages"),
        "Delete messages",
        "Delete their own messages.",
    ),
    info(
        "READ_MESSAGE",
        Some("messages"),
        "Read messages",
        "Read the messages in channels.",
    ),
    info(
        "CREATE_CHANNEL",
        Some("channels"),
        "Create channels",
        "Create new channels.",
    ),
    info(
        "UPDATE_CHANNEL",
        Some("channels"),
        "Edit channels",
        "Change a channel's name, order and privacy.",
    ),
    info(
        "DELETE_CHANNEL",
        Some("channels"),
        "Delete channels",
        "Delete channels and what is in them.",
    ),
    info(
        "READ_CHANNEL",
        Some("channels"),
        "View channels",
        "See channels.",
    ),
    info(
        "JOIN_CHANNEL",
        Some("channels"),
        "Join channels",
        "Join voice channels.",
    ),
    info(
        "MANAGE_CHANNEL_PERMISSIONS",
        Some("channels"),
        "Manage channel permissions",
        "Change who can see and post in a channel.",
    ),
    info(
        "MANAGE_WEBHOOKS",
        Some("channels"),
        "Manage webhooks",
        "Add and remove a channel's webhooks.",
    ),
    info(
        "SPEAK",
        Some("voice"),
        "Speak in voice",
        "Talk in voice channels.",
    ),
    info("VIDEO", Some("voice"), "Use video", "Turn their camera on."),
    info(
        "SCREEN_SHARE",
        Some("voice"),
        "Share screen",
        "Share their screen in a call.",
    ),
    info(
        "CAPTURE_REPLAY",
        Some("voice"),
        "Capture voice replays",
        "Capture voice replays.",
    ),
    info(
        "UPDATE_COMMUNITY",
        Some("community"),
        "Edit community",
        "Change the community's name, picture and description.",
    ),
    info(
        "DELETE_COMMUNITY",
        Some("community"),
        "Delete community",
        "Delete the community.",
    ),
    info(
        "READ_COMMUNITY",
        Some("community"),
        "View community",
        "See the community.",
    ),
    info(
        "READ_ALL_COMMUNITIES",
        Some("community"),
        "View all communities",
        "See every community on the instance.",
    ),
    info(
        "CREATE_MEMBER",
        Some("members"),
        "Add members",
        "Add people to the community.",
    ),
    info(
        "UPDATE_MEMBER",
        Some("members"),
        "Edit members",
        "Change what roles a member has.",
    ),
    info(
        "DELETE_MEMBER",
        Some("members"),
        "Remove members",
        "Remove people from the community.",
    ),
    info(
        "READ_MEMBER",
        Some("members"),
        "View members",
        "See who is in the community.",
    ),
    info(
        "CREATE_ROLE",
        Some("roles"),
        "Create roles",
        "Create roles.",
    ),
    info(
        "UPDATE_ROLE",
        Some("roles"),
        "Edit roles",
        "Change roles and their permissions.",
    ),
    info(
        "DELETE_ROLE",
        Some("roles"),
        "Delete roles",
        "Delete custom roles.",
    ),
    info(
        "READ_ROLE",
        Some("roles"),
        "View roles",
        "See the roles and their permissions.",
    ),
    info(
        "UPDATE_USER",
        Some("users"),
        "Edit users",
        "Change other people's profiles.",
    ),
    info(
        "DELETE_USER",
        Some("users"),
        "Delete users",
        "Delete other people's accounts.",
    ),
    info(
        "READ_USER",
        Some("users"),
        "View users",
        "See every account on the instance.",
    ),
    info(
        "CREATE_INVITE",
        Some("invites"),
        "Create invites",
        "Create invite links to this community.",
    ),
    info(
        "DELETE_INVITE",
        Some("invites"),
        "Delete invites",
        "Delete this community's invite links.",
    ),
    info(
        "CREATE_INSTANCE_INVITE",
        Some("invites"),
        "Create instance invites",
        "Create invites that join the instance.",
    ),
    info(
        "DELETE_INSTANCE_INVITE",
        Some("invites"),
        "Delete instance invites",
        "Delete instance invites.",
    ),
    info(
        "READ_INSTANCE_INVITE",
        Some("invites"),
        "View invites",
        "See the instance's invites.",
    ),
    info(
        "UPDATE_INSTANCE_INVITE",
        Some("invites"),
        "Update invites",
        "Change instance invites.",
    ),
    info(
        "CREATE_REACTION",
        Some("content"),
        "Add reactions",
        "Add reactions to messages.",
    ),
    info(
        "DELETE_REACTION",
        Some("content"),
        "Remove reactions",
        "Remove reactions from messages.",
    ),
    info(
        "ATTACH_FILES",
        Some("content"),
        "Attach files",
        "Attach files to messages.",
    ),
    info(
        "MANAGE_EMOJIS",
        Some("content"),
        "Manage custom emojis",
        "Add and remove custom emoji.",
    ),
    info(
        "CREATE_ALIAS_GROUP",
        Some("alias_groups"),
        "Create mention groups",
        "Create mention groups.",
    ),
    info(
        "UPDATE_ALIAS_GROUP",
        Some("alias_groups"),
        "Edit mention groups",
        "Change mention groups.",
    ),
    info(
        "DELETE_ALIAS_GROUP",
        Some("alias_groups"),
        "Delete mention groups",
        "Delete mention groups.",
    ),
    info(
        "READ_ALIAS_GROUP",
        Some("alias_groups"),
        "View mention groups",
        "See mention groups.",
    ),
    info(
        "CREATE_ALIAS_GROUP_MEMBER",
        Some("alias_groups"),
        "Add to mention groups",
        "Add people to mention groups.",
    ),
    info(
        "DELETE_ALIAS_GROUP_MEMBER",
        Some("alias_groups"),
        "Remove from mention groups",
        "Remove people from mention groups.",
    ),
    info(
        "READ_ALIAS_GROUP_MEMBER",
        Some("alias_groups"),
        "View mention group members",
        "See who is in each mention group.",
    ),
    info(
        "UPDATE_ALIAS_GROUP_MEMBER",
        Some("alias_groups"),
        "Edit mention group members",
        "Change who is in mention groups.",
    ),
    info(
        "BAN_USER",
        Some("moderation"),
        "Ban users",
        "Ban people from the community.",
    ),
    info(
        "UNBAN_USER",
        Some("moderation"),
        "Unban users",
        "Lift bans.",
    ),
    info(
        "KICK_USER",
        Some("moderation"),
        "Kick users",
        "Kick people from the community.",
    ),
    info(
        "TIMEOUT_USER",
        Some("moderation"),
        "Timeout users",
        "Stop people sending messages for a while.",
    ),
    info(
        "PIN_MESSAGE",
        Some("moderation"),
        "Pin messages",
        "Pin messages in a channel.",
    ),
    info(
        "UNPIN_MESSAGE",
        Some("moderation"),
        "Unpin messages",
        "Unpin messages.",
    ),
    info(
        "DELETE_ANY_MESSAGE",
        Some("moderation"),
        "Delete any message",
        "Delete anyone's messages.",
    ),
    info(
        "VIEW_BAN_LIST",
        Some("moderation"),
        "View ban list",
        "See who is banned.",
    ),
    info(
        "VIEW_MODERATION_LOGS",
        Some("moderation"),
        "View moderation logs",
        "See the moderation history.",
    ),
    info(
        "MUTE_PARTICIPANT",
        Some("moderation"),
        "Mute voice participants",
        "Mute people in a voice call.",
    ),
    info(
        "READ_SOUNDBOARD_SOUND",
        Some("soundboard"),
        "Use soundboard",
        "Play soundboard sounds in voice calls.",
    ),
    info(
        "CREATE_SOUNDBOARD_SOUND",
        Some("soundboard"),
        "Add soundboard sounds",
        "Add sounds to the soundboard.",
    ),
    info(
        "DELETE_SOUNDBOARD_SOUND",
        Some("soundboard"),
        "Delete soundboard sounds",
        "Remove soundboard sounds.",
    ),
    // Instance-wide, so no community role grants them: creating communities and running the
    // instance. The instance role editor has its own groups (`instance_action_groups`).
    info(
        "CREATE_COMMUNITY",
        None,
        "Create communities",
        "Create communities.",
    ),
    info(
        "READ_INSTANCE_SETTINGS",
        None,
        "View instance settings",
        "See the instance settings.",
    ),
    info(
        "UPDATE_INSTANCE_SETTINGS",
        None,
        "Edit instance settings",
        "Change the instance settings.",
    ),
    info(
        "READ_INSTANCE_STATS",
        None,
        "View instance stats",
        "See the instance's usage.",
    ),
    info(
        "MANAGE_USER_STORAGE",
        None,
        "Manage user storage",
        "Manage how much storage people use.",
    ),
];

/// The action's entry; `None` for one this build doesn't know.
pub fn permission(action: &str) -> Option<&'static PermissionInfo> {
    PERMISSIONS.iter().find(|info| info.action == action)
}

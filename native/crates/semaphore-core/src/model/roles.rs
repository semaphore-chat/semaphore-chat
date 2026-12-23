//! W5: roles, assigning them, and a channel's permission overrides. Unit W5-B.
//!
//! An action is its wire name (`"MANAGE_EMOJIS"`): the server's list grows, and a role saved by
//! this build must keep the actions it doesn't know. `Core::permission_catalog` groups the ones it
//! does, for the matrix; a UI labels them.
//!
//! The flags on each row are the server's rank rules, worked out by core (lower position ranks
//! higher; holders of the top position act as the community's owners): a UI shows what they allow
//! and never re-derives them.

use super::{AdminOp, LoadState, NotAllowed, UserView};

/// A community role.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleRow {
    pub id: String,
    pub name: String,
    /// Lower ranks higher.
    pub position: i32,
    /// One of the community's default roles. The "Member" one is always last and can't move.
    pub is_default: bool,
    /// Wire names, unknown ones included.
    pub actions: Vec<String>,
    /// The stored `#rrggbb`, if the role has a colour.
    pub colour: Option<String>,
    /// Shown as its own group in the member list. `None`: the server has no such fields, so a UI
    /// offers neither the colour nor this.
    pub hoist: Option<bool>,
    /// This user may rename it and change its actions (within `RolesView::grantable`).
    pub editable: bool,
    pub deletable: bool,
    /// This user may give it to, or take it from, members they outrank.
    pub assignable: bool,
    /// The Member role: always last, never moved, renamed or deleted.
    pub fixed: bool,
    /// One place up or down is a reorder the server takes from this user (`reorder_roles` with
    /// the two swapped): neither neighbour is at or above their rank, and `fixed` never moves.
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub created_at_ms: Option<i64>,
    /// Why `editable`, `deletable` or `assignable` is false, when it is.
    pub edit_blocked: Option<RoleBlock>,
    pub delete_blocked: Option<RoleBlock>,
    pub assign_blocked: Option<RoleBlock>,
}

/// Why a role can't be edited, deleted or assigned by this user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleBlock {
    /// They lack UPDATE_ROLE, DELETE_ROLE or UPDATE_MEMBER.
    Missing,
    /// The role is at or above their own best one.
    Rank,
    /// It holds an action they lack, and the server refuses a role like that whole (#690).
    HoldsUngrantable,
    /// A default role can't be deleted.
    DefaultRole,
}

/// What `Core::update_role` changes: `None` is left as it is and isn't sent. A default role's name
/// is never sent (the server refuses a rename). `actions` replaces the whole list, unknown ones
/// included.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolePatch {
    pub name: Option<String>,
    pub actions: Option<Vec<String>>,
    /// The actions the editor opened with, sent with `actions`: the server then applies only the
    /// difference, keeping changes made meanwhile. Servers before the field replace the list.
    pub base_actions: Option<Vec<String>>,
    /// The role's colour, when the editor changes it.
    pub colour: ColourChange,
    /// The colour the editor opened with (`Clear`: it had none), sent with `colour`: the server
    /// refuses the save if someone else changed it meanwhile (`CoreError::RoleChanged`). `Keep`:
    /// the role core last read.
    pub base_colour: ColourChange,
    pub hoist: Option<bool>,
    /// The `hoist` the editor opened with, as `base_colour`.
    pub base_hoist: Option<bool>,
}

/// A role colour in an edit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ColourChange {
    /// Not said: left as it is.
    #[default]
    Keep,
    /// No colour.
    Clear,
    /// `#rrggbb`.
    Set { value: String },
}

/// `Core::roles`. `ViewKey::Roles { community_id }` says when to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolesView {
    pub state: LoadState,
    pub community_id: String,
    /// Highest rank first.
    pub roles: Vec<RoleRow>,
    /// The actions this user may put on a role: those they hold (all, for the instance owner).
    pub grantable: Vec<String>,
    pub can_create: bool,
    pub can_reorder: bool,
    pub can_reset_defaults: bool,
    /// READ_ROLE (or the instance owner): false means the list is not allowed, not that it failed.
    pub can_read: bool,
    pub op: AdminOp,
}

/// A new role (`Core::create_role`): a name of 1 to 50 characters once trimmed, and its actions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleDraft {
    pub name: String,
    pub actions: Vec<String>,
    /// `#rrggbb`.
    pub colour: Option<String>,
    pub hoist: bool,
}

/// One group of the permission matrix, in the web's order (`frontend/src/constants/rbacActions.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionGroup {
    /// Stable id for a UI's label (`"community"`, `"channels"`, `"messages"`, ...).
    pub id: String,
    pub actions: Vec<String>,
}

/// `Core::role_members`: who holds a role. `ViewKey::RoleMembers { community_id, role_id }`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleMembersView {
    pub state: LoadState,
    pub role_id: String,
    pub users: Vec<UserView>,
}

/// `Core::member_roles`: one member's roles, for the assignment dialog.
/// `ViewKey::MemberRoles { community_id, user_id }` says when to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberRolesView {
    pub state: LoadState,
    pub user_id: String,
    /// Role ids they hold.
    pub held: Vec<String>,
    /// Role ids this user may give or take here: assignable roles, if they outrank the member (or
    /// it's themselves, or they hold the top rank).
    pub changeable: Vec<String>,
    /// Why this user can't change this member's roles at all (lacks UPDATE_MEMBER, doesn't
    /// outrank them), when they can't.
    pub not_allowed: Option<NotAllowed>,
    pub op: AdminOp,
}

/// What an override applies to. Per-member overrides exist in the server's data model only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverwriteTarget {
    Everyone,
    Role { role_id: String, name: String },
}

/// The channel's permission preset, a label the web shows (the overrides are what's enforced).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChannelPreset {
    #[default]
    Normal,
    ReadOnly,
    Announcement,
    ModsOnly,
    Custom,
    Unknown,
}

/// One override: actions it allows and denies, as wire names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwriteRow {
    pub target: OverwriteTarget,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    /// Its role is no longer one of the community's (read only; ignored when sent).
    pub role_missing: bool,
}

/// A community role as the overrides editor offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverwriteRoleOption {
    pub id: String,
    pub name: String,
    pub position: i32,
    /// Strictly below this user's best role (any, for the instance owner): one they may pick.
    pub below_me: bool,
}

/// Which preset a stored set of overrides is (`detectPreset`): `Custom` when none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectedPreset {
    pub preset: ChannelPreset,
    /// Roles allowed every action the preset denies.
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
}

/// The actions this user lacks to apply a preset (the server refuses overrides of actions you
/// don't hold); empty means they may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetAccess {
    pub preset: ChannelPreset,
    pub missing: Vec<String>,
}

/// `Core::build_preset`: the overrides a preset is (`buildPresetOverwrites`), ready for
/// `replace_channel_overwrites`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltPreset {
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    /// Roles at or above this user's rank that got an allow so the preset doesn't silence them.
    pub auto_allowed_role_ids: Vec<String>,
}

/// `Core::channel_overwrites`. `ViewKey::ChannelOverwrites { channel_id }` says when to read
/// again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelOverwritesView {
    pub state: LoadState,
    pub channel_id: String,
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    /// MANAGE_CHANNEL_PERMISSIONS here.
    pub editable: bool,
    /// The community's roles, highest first.
    pub roles: Vec<OverwriteRoleOption>,
    /// What the stored overrides are as a preset.
    pub detected: DetectedPreset,
    /// For Normal, ReadOnly and Announcement: what this user lacks to apply each.
    pub preset_access: Vec<PresetAccess>,
    /// Who posts when a read-only or announcement preset is first picked: the roles below this
    /// user that hold MANAGE_CHANNEL_PERMISSIONS (the web's default).
    pub default_post_role_ids: Vec<String>,
    /// Changes whenever the stored set does (`OverwritesDraft::expected_revision`). `None` from a
    /// server that doesn't send it, or before the set is read.
    pub revision: Option<String>,
    pub op: AdminOp,
    /// A read of the set is on its way: what is here may be from before the last change (after
    /// a refused save, say).
    pub rereading: bool,
    /// The actions this server accepts in an override. `None` from a server that doesn't say (one
    /// too old for View entries): offer no View controls and tell the user to update it.
    pub overridable_actions: Option<Vec<String>>,
    /// Whether the channel is private, as stored (the channel list's when the server doesn't
    /// say).
    pub is_private: bool,
    /// Whether this user sees the channel now.
    pub can_view: bool,
    /// The channel is a voice channel, so the voice actions apply.
    pub voice: bool,
}

/// One action of one target: allowed, denied, or left to what the person's roles give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverrideState {
    Allow,
    #[default]
    Inherit,
    Deny,
}

/// Why some states of a control can't be chosen. These say what the server would refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockReason {
    /// "You need {action} to change this."
    MissingAction,
    /// "Only people who can see this channel can change who sees it."
    CannotView,
    /// "Only someone above this role can change it."
    HigherRoleHasDeny,
    /// "You can't deny this to a role at or above yours."
    HigherRoleDeny,
    /// "Only someone above this role can take this away."
    OnlySourceAbove,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlLock {
    pub disabled: bool,
    /// Never `Inherit`.
    pub blocked: Vec<OverrideState>,
    pub reason: Option<LockReason>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatrixRow {
    pub action: String,
    pub state: OverrideState,
    pub lock: ControlLock,
    /// For a role: what leaving this to inherit comes to. `None` for @everyone.
    pub inherited_allowed: Option<bool>,
    /// Roles at or above this user that would need an allow for this drafted deny to be saved
    /// (`Core::allow_above`); empty when none.
    pub needs_allow_for: Vec<String>,
}

/// "general", "chat" or "voice".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatrixGroup {
    pub id: String,
    pub rows: Vec<MatrixRow>,
}

/// `Core::access_matrix`: the advanced editor for one target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessMatrix {
    /// `None`: @everyone.
    pub role_id: Option<String>,
    pub groups: Vec<MatrixGroup>,
    /// The target also has settings the groups don't list; they are kept.
    pub hidden_settings: bool,
    /// Something "Clear changes" would set back to inherit.
    pub clearable: bool,
}

/// The stored state a draft started from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessBase {
    pub revision: Option<String>,
    /// The stored privacy the server told us; `None` from an older server.
    pub server_private: Option<bool>,
    pub is_private: bool,
    pub rows: Vec<OverwriteRow>,
    /// What the stored rows are to this editor.
    pub detected: DetectedPreset,
    /// The preset value the server has stored.
    pub saved: ChannelPreset,
}

/// A channel's permissions being edited: a preset choice (or the advanced editor's rows), who
/// may see it, and the privacy. Start with `Core::access_draft`; what it amounts to is
/// `Core::access_preview`; save it with `Core::save_channel_access`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessDraft {
    pub channel_id: String,
    pub preset: ChannelPreset,
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
    /// Role View allows and denies.
    pub view: Vec<OverwriteRow>,
    /// Set by the advanced editor: the whole drafted set, in place of the preset choice.
    pub rows: Option<Vec<OverwriteRow>>,
    /// `None` while the Private switch is untouched.
    pub is_private: Option<bool>,
    pub base: AccessBase,
}

/// A role's place in "Roles that can see this channel".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewRole {
    pub role_id: String,
    pub name: String,
    pub checked: bool,
    /// Can't be changed to the other state.
    pub locked: bool,
    pub reason: Option<LockReason>,
}

/// `Core::access_preview`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessPreview {
    /// The set a save writes.
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    /// Roles given an allow so they lose nothing.
    pub kept_role_ids: Vec<String>,
    pub dirty: bool,
    pub is_private: bool,
    pub privacy_changed: bool,
    pub view_changed: bool,
    /// The server can take View entries (`ChannelOverwritesView::overridable_actions`).
    pub view_supported: bool,
    /// Role names allowed and denied View by the set.
    pub view_allowed: Vec<String>,
    pub view_denied: Vec<String>,
    /// Roles newly allowed View by this draft.
    pub newly_allowed: Vec<String>,
    /// The save would hide the channel from this user: the server refuses it.
    pub hides_me: bool,
    pub view_roles: Vec<ViewRole>,
    /// Making a public channel private: how many on its list keep seeing it.
    pub kept_on_list: Option<u32>,
}

/// What `Core::replace_channel_overwrites` sends: the whole set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverwritesDraft {
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    /// The `ChannelOverwritesView::revision` the edit started from: the server refuses the save
    /// if the stored set has changed since. `None` sends no precondition.
    pub expected_revision: Option<String>,
}

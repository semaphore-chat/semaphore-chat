//! W5-B's roles, channel overrides, the community permission set and moderation.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::channel_presets::{self, PresetChoice};
use semaphore_core::channel_slowmode;
use semaphore_core::commands::overwrites::{ACCESS_CONFLICT_NOTHING_LEFT, ROLE_LOADING};
use semaphore_core::invites::{InviteFacts, InviteStatus};
use semaphore_core::model::{
    AccessBase, AccessDraft, AccessMatrix, AccessPreview, AdminOp, BanDuration, BanListView,
    BanRequest, BanRow, ChannelOverwritesView, ChannelPreset, ColourChange, CommunityCaps,
    CommunityPermissionsView, ControlLock, DetectedPreset, LoadState, LockReason, MatrixGroup,
    MatrixRow, MemberRolesView, ModerationActionKind, ModerationLogRow, ModerationLogView,
    ModerationTargetView, NotAllowed, OverrideState, OverwriteRoleOption, OverwriteRow,
    OverwriteTarget, PermissionGroup, PresetAccess, RemovalCause, RoleBlock, RoleDraft,
    RoleMembersView, RolePatch, RoleRow, RolesView, TimeoutListView, TimeoutRequest, TimeoutRow,
    UserView, ViewRole,
};
use semaphore_core::moderation::{self, MemberAction};
use semaphore_core::voice_bitrate;

#[derive(uniffi::Record)]
pub struct AccessTexts {
    pub conflict_nothing_left: String,
    pub role_loading: String,
}

#[uniffi::remote(Record)]
pub struct RoleRow {
    pub id: String,
    pub name: String,
    pub position: i32,
    pub is_default: bool,
    pub actions: Vec<String>,
    pub colour: Option<String>,
    pub hoist: bool,
    pub editable: bool,
    pub deletable: bool,
    pub assignable: bool,
    pub fixed: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub created_at_ms: Option<i64>,
    pub edit_blocked: Option<RoleBlock>,
    pub delete_blocked: Option<RoleBlock>,
    pub assign_blocked: Option<RoleBlock>,
}

#[uniffi::remote(Enum)]
pub enum RoleBlock {
    Missing,
    Rank,
    HoldsUngrantable,
    DefaultRole,
}

#[uniffi::remote(Record)]
pub struct RolePatch {
    pub name: Option<String>,
    pub actions: Option<Vec<String>>,
    pub base_actions: Option<Vec<String>>,
    pub colour: ColourChange,
    pub base_colour: ColourChange,
    pub hoist: Option<bool>,
    pub base_hoist: Option<bool>,
}

#[uniffi::remote(Enum)]
pub enum ColourChange {
    Keep,
    Clear,
    Set { value: String },
}

#[uniffi::remote(Record)]
pub struct RolesView {
    pub state: LoadState,
    pub community_id: String,
    pub roles: Vec<RoleRow>,
    pub grantable: Vec<String>,
    pub can_create: bool,
    pub can_reorder: bool,
    pub can_reset_defaults: bool,
    pub can_read: bool,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct RoleDraft {
    pub name: String,
    pub actions: Vec<String>,
    pub colour: Option<String>,
    pub hoist: bool,
}

#[uniffi::remote(Record)]
pub struct PermissionGroup {
    pub id: String,
    pub actions: Vec<String>,
}

#[uniffi::remote(Record)]
pub struct RoleMembersView {
    pub state: LoadState,
    pub role_id: String,
    pub users: Vec<UserView>,
}

#[uniffi::remote(Record)]
pub struct MemberRolesView {
    pub state: LoadState,
    pub user_id: String,
    pub held: Vec<String>,
    pub changeable: Vec<String>,
    pub not_allowed: Option<NotAllowed>,
    pub op: AdminOp,
}

#[uniffi::remote(Enum)]
pub enum OverwriteTarget {
    Everyone,
    Role { role_id: String, name: String },
}

#[uniffi::remote(Enum)]
pub enum ChannelPreset {
    Normal,
    ReadOnly,
    Announcement,
    ModsOnly,
    Custom,
    Unknown,
}

#[uniffi::remote(Record)]
pub struct OverwriteRow {
    pub target: OverwriteTarget,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub role_missing: bool,
}

#[uniffi::remote(Record)]
pub struct OverwriteRoleOption {
    pub id: String,
    pub name: String,
    pub position: i32,
    pub below_me: bool,
}

#[uniffi::remote(Record)]
pub struct DetectedPreset {
    pub preset: ChannelPreset,
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
}

#[uniffi::remote(Record)]
pub struct PresetAccess {
    pub preset: ChannelPreset,
    pub missing: Vec<String>,
}

#[uniffi::remote(Record)]
pub struct ChannelOverwritesView {
    pub state: LoadState,
    pub channel_id: String,
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    pub editable: bool,
    pub roles: Vec<OverwriteRoleOption>,
    pub detected: DetectedPreset,
    pub preset_access: Vec<PresetAccess>,
    pub default_post_role_ids: Vec<String>,
    pub revision: Option<String>,
    pub op: AdminOp,
    pub rereading: bool,
    pub overridable_actions: Option<Vec<String>>,
    pub is_private: bool,
    pub can_view: bool,
    pub voice: bool,
}

#[uniffi::remote(Enum)]
pub enum OverrideState {
    Allow,
    Inherit,
    Deny,
}

#[uniffi::remote(Enum)]
pub enum LockReason {
    MissingAction,
    CannotView,
    HigherRoleHasDeny,
    HigherRoleDeny,
    OnlySourceAbove,
}

#[uniffi::remote(Record)]
pub struct ControlLock {
    pub disabled: bool,
    pub blocked: Vec<OverrideState>,
    pub reason: Option<LockReason>,
}

#[uniffi::remote(Record)]
pub struct MatrixRow {
    pub action: String,
    pub state: OverrideState,
    pub lock: ControlLock,
    pub inherited_allowed: Option<bool>,
    pub needs_allow_for: Vec<String>,
}

#[uniffi::remote(Record)]
pub struct MatrixGroup {
    pub id: String,
    pub rows: Vec<MatrixRow>,
}

#[uniffi::remote(Record)]
pub struct AccessMatrix {
    pub role_id: Option<String>,
    pub groups: Vec<MatrixGroup>,
    pub hidden_settings: bool,
    pub clearable: bool,
}

#[uniffi::remote(Record)]
pub struct AccessBase {
    pub revision: Option<String>,
    pub server_private: Option<bool>,
    pub is_private: bool,
    pub rows: Vec<OverwriteRow>,
    pub detected: DetectedPreset,
    pub saved: ChannelPreset,
}

#[uniffi::remote(Record)]
pub struct AccessDraft {
    pub channel_id: String,
    pub preset: ChannelPreset,
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
    pub view: Vec<OverwriteRow>,
    pub rows: Option<Vec<OverwriteRow>>,
    pub is_private: Option<bool>,
    pub base: AccessBase,
}

#[uniffi::remote(Record)]
pub struct ViewRole {
    pub role_id: String,
    pub name: String,
    pub checked: bool,
    pub locked: bool,
    pub reason: Option<LockReason>,
}

#[uniffi::remote(Record)]
pub struct AccessPreview {
    pub preset: ChannelPreset,
    pub overwrites: Vec<OverwriteRow>,
    pub kept_role_ids: Vec<String>,
    pub dirty: bool,
    pub is_private: bool,
    pub privacy_changed: bool,
    pub view_changed: bool,
    pub view_allowed: Vec<String>,
    pub view_denied: Vec<String>,
    pub newly_allowed: Vec<String>,
    pub hides_me: bool,
    pub view_roles: Vec<ViewRole>,
    pub kept_on_list: Option<u32>,
}

#[uniffi::remote(Record)]
pub struct CommunityCaps {
    pub update_community: bool,
    pub delete_community: bool,
    pub create_channel: bool,
    pub update_channel: bool,
    pub delete_channel: bool,
    pub manage_channel_permissions: bool,
    pub read_roles: bool,
    pub create_role: bool,
    pub update_role: bool,
    pub delete_role: bool,
    pub assign_roles: bool,
    pub read_members: bool,
    pub add_members: bool,
    pub remove_members: bool,
    pub read_alias_groups: bool,
    pub create_alias_group: bool,
    pub update_alias_group: bool,
    pub delete_alias_group: bool,
    pub manage_alias_members: bool,
    pub manage_emoji: bool,
    pub read_sounds: bool,
    pub create_sound: bool,
    pub delete_sound: bool,
    pub manage_webhooks: bool,
    pub create_invite: bool,
    pub delete_invite: bool,
    pub ban: bool,
    pub unban: bool,
    pub kick: bool,
    pub timeout: bool,
    pub view_bans: bool,
    pub view_moderation_log: bool,
}

#[uniffi::remote(Record)]
pub struct CommunityPermissionsView {
    pub state: LoadState,
    pub community_id: String,
    pub caps: CommunityCaps,
    pub is_instance_owner: bool,
    pub best_position: Option<i32>,
    pub is_top: bool,
}

#[uniffi::remote(Enum)]
pub enum NotAllowed {
    Missing,
    Rank,
    SelfTarget,
}

#[uniffi::remote(Record)]
pub struct ModerationTargetView {
    pub state: LoadState,
    pub user_id: String,
    pub can_ban: bool,
    pub can_kick: bool,
    pub can_timeout: bool,
    pub can_remove_timeout: bool,
    pub can_change_roles: bool,
    pub not_allowed: Option<NotAllowed>,
    pub ban_not_allowed: Option<NotAllowed>,
    pub kick_not_allowed: Option<NotAllowed>,
    pub timeout_not_allowed: Option<NotAllowed>,
    pub roles_not_allowed: Option<NotAllowed>,
    pub op: AdminOp,
    pub timed_out_until_ms: Option<i64>,
}

#[uniffi::remote(Enum)]
pub enum BanDuration {
    Permanent,
    Seconds { seconds: u32 },
}

#[uniffi::remote(Record)]
pub struct BanRequest {
    pub reason: Option<String>,
    pub duration: BanDuration,
}

#[uniffi::remote(Record)]
pub struct TimeoutRequest {
    pub seconds: u32,
    pub reason: Option<String>,
}

#[uniffi::remote(Record)]
pub struct BanRow {
    pub user: UserView,
    pub moderator: UserView,
    pub reason: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: Option<i64>,
    pub can_lift: bool,
}

#[uniffi::remote(Record)]
pub struct BanListView {
    pub state: LoadState,
    pub community_id: String,
    pub bans: Vec<BanRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct TimeoutRow {
    pub user: UserView,
    pub moderator: UserView,
    pub reason: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub can_lift: bool,
}

#[uniffi::remote(Record)]
pub struct TimeoutListView {
    pub state: LoadState,
    pub community_id: String,
    pub timeouts: Vec<TimeoutRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Enum)]
pub enum ModerationActionKind {
    Ban,
    Unban,
    Kick,
    Timeout,
    RemoveTimeout,
    DeleteMessage,
    PinMessage,
    UnpinMessage,
    Unknown,
}

#[uniffi::remote(Record)]
pub struct ModerationLogRow {
    pub id: String,
    pub action: ModerationActionKind,
    pub moderator: Option<UserView>,
    pub target: Option<UserView>,
    pub reason: Option<String>,
    pub created_at_ms: i64,
    pub duration_seconds: Option<u32>,
    pub target_message_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct ModerationLogView {
    pub state: LoadState,
    pub community_id: String,
    pub rows: Vec<ModerationLogRow>,
    pub filter: Option<ModerationActionKind>,
    pub total: u32,
    pub loading_more: bool,
}

#[uniffi::remote(Enum)]
pub enum RemovalCause {
    Kicked {
        reason: Option<String>,
    },
    Banned {
        reason: Option<String>,
        until_ms: Option<i64>,
    },
    Deleted,
    Left,
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn roles(&self, community_id: String) -> RolesView {
        self.sync(move |core| core.roles(community_id))
    }

    pub fn permission_catalog(&self) -> Vec<PermissionGroup> {
        self.sync(move |core| core.permission_catalog())
    }

    pub async fn create_role(
        &self,
        community_id: String,
        draft: RoleDraft,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move { core.create_role(community_id, draft).await })
            .await
    }

    pub async fn update_role(
        &self,
        community_id: String,
        role_id: String,
        patch: RolePatch,
    ) -> Result<bool, CoreError> {
        self.run(move |core| async move { core.update_role(community_id, role_id, patch).await })
            .await
    }

    pub async fn delete_role(
        &self,
        community_id: String,
        role_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_role(community_id, role_id).await })
            .await
    }

    pub async fn reorder_roles(
        &self,
        community_id: String,
        role_ids: Vec<String>,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.reorder_roles(community_id, role_ids).await })
            .await
    }

    pub async fn reset_default_roles(&self, community_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.reset_default_roles(community_id).await })
            .await
    }

    pub fn role_members(&self, community_id: String, role_id: String) -> RoleMembersView {
        self.sync(move |core| core.role_members(community_id, role_id))
    }

    pub fn member_roles(&self, community_id: String, user_id: String) -> MemberRolesView {
        self.sync(move |core| core.member_roles(community_id, user_id))
    }

    pub async fn assign_role(
        &self,
        community_id: String,
        user_id: String,
        role_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.assign_role(community_id, user_id, role_id).await })
            .await
    }

    pub async fn unassign_role(
        &self,
        community_id: String,
        user_id: String,
        role_id: String,
    ) -> Result<(), CoreError> {
        self.run(
            move |core| async move { core.unassign_role(community_id, user_id, role_id).await },
        )
        .await
    }

    pub fn channel_overwrites(&self, channel_id: String) -> ChannelOverwritesView {
        self.sync(move |core| core.channel_overwrites(channel_id))
    }

    pub fn access_draft(&self, channel_id: String) -> Option<AccessDraft> {
        self.sync(move |core| core.access_draft(channel_id))
    }

    pub fn access_role_loading(&self, channel_id: String) -> bool {
        self.sync(move |core| core.access_role_loading(channel_id))
    }

    /// "Try again" on the channel permissions editor.
    pub fn retry_access(&self, channel_id: String) {
        self.sync(move |core| core.retry_access(channel_id))
    }

    /// Core's sentences for the channel permissions editor.
    pub fn access_texts(&self) -> AccessTexts {
        AccessTexts {
            conflict_nothing_left: ACCESS_CONFLICT_NOTHING_LEFT.into(),
            role_loading: ROLE_LOADING.into(),
        }
    }

    pub fn rebase_access_draft(&self, draft: AccessDraft) -> AccessDraft {
        self.sync(move |core| core.rebase_access_draft(draft))
    }

    pub fn access_preview(&self, draft: AccessDraft) -> Option<AccessPreview> {
        self.sync(move |core| core.access_preview(draft))
    }

    pub fn access_matrix(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
    ) -> Option<AccessMatrix> {
        self.sync(move |core| core.access_matrix(draft, role_id))
    }

    pub fn set_access_override(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
        action: String,
        state: OverrideState,
    ) -> AccessDraft {
        self.sync(move |core| core.set_access_override(draft, role_id, action, state))
    }

    pub fn clear_access_overrides(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
    ) -> AccessDraft {
        self.sync(move |core| core.clear_access_overrides(draft, role_id))
    }

    pub fn allow_above(&self, draft: AccessDraft, role_id: String, action: String) -> AccessDraft {
        self.sync(move |core| core.allow_above(draft, role_id, action))
    }

    pub fn set_access_view(&self, draft: AccessDraft, role_id: String, on: bool) -> AccessDraft {
        self.sync(move |core| core.set_access_view(draft, role_id, on))
    }

    pub async fn save_channel_access(&self, draft: AccessDraft) -> Result<(), CoreError> {
        self.run(move |core| async move { core.save_channel_access(draft).await })
            .await
    }

    pub fn community_permissions(&self, community_id: String) -> CommunityPermissionsView {
        self.sync(move |core| core.community_permissions(community_id))
    }

    pub fn moderation_target(&self, community_id: String, user_id: String) -> ModerationTargetView {
        self.sync(move |core| core.moderation_target(community_id, user_id))
    }

    pub async fn ban_member(
        &self,
        community_id: String,
        user_id: String,
        request: BanRequest,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.ban_member(community_id, user_id, request).await })
            .await
    }

    pub async fn unban_member(
        &self,
        community_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.unban_member(community_id, user_id, reason).await })
            .await
    }

    pub async fn timeout_member(
        &self,
        community_id: String,
        user_id: String,
        request: TimeoutRequest,
    ) -> Result<(), CoreError> {
        self.run(
            move |core| async move { core.timeout_member(community_id, user_id, request).await },
        )
        .await
    }

    pub async fn remove_timeout(
        &self,
        community_id: String,
        user_id: String,
        reason: Option<String>,
    ) -> Result<(), CoreError> {
        self.run(
            move |core| async move { core.remove_timeout(community_id, user_id, reason).await },
        )
        .await
    }

    pub fn bans(&self, community_id: String) -> BanListView {
        self.sync(move |core| core.bans(community_id))
    }

    pub fn timeouts(&self, community_id: String) -> TimeoutListView {
        self.sync(move |core| core.timeouts(community_id))
    }

    pub fn moderation_log(&self, community_id: String) -> ModerationLogView {
        self.sync(move |core| core.moderation_log(community_id))
    }

    pub fn set_moderation_log_filter(
        &self,
        community_id: String,
        filter: Option<ModerationActionKind>,
    ) {
        self.sync(move |core| core.set_moderation_log_filter(community_id, filter))
    }

    pub async fn more_moderation_log(&self, community_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.more_moderation_log(community_id).await })
            .await
    }

    pub fn timeout_elapsed(&self, community_id: String) {
        self.sync(move |core| core.timeout_elapsed(community_id))
    }

    pub fn timeout_presets_seconds(&self) -> Vec<u32> {
        semaphore_core::model::TIMEOUT_PRESETS_SECONDS.to_vec()
    }

    pub fn ban_presets_seconds(&self) -> Vec<u32> {
        semaphore_core::model::BAN_PRESETS_SECONDS.to_vec()
    }
}

// ---- Rules the apps share (`channel_presets`, `channel_slowmode`, `moderation`, `invites`). ----

#[derive(uniffi::Record)]
pub struct SlowmodeOption {
    pub seconds: u32,
    pub label: String,
}

#[uniffi::export]
pub fn slowmode_options(current: u32) -> Vec<SlowmodeOption> {
    channel_slowmode::slowmode_options(current)
        .into_iter()
        .map(|(seconds, label)| SlowmodeOption { seconds, label })
        .collect()
}

#[uniffi::export]
pub fn slowmode_label(seconds: u32) -> String {
    channel_slowmode::slowmode_label(seconds)
}

#[derive(uniffi::Record)]
pub struct VoiceBitrateOption {
    pub kbps: Option<u32>,
    pub label: String,
}

/// What a microphone is sent at, in bits a second.
#[uniffi::export]
pub fn voice_bitrate_bps(channel_kbps: Option<u32>, preset_bps: u64) -> u64 {
    voice_bitrate::voice_bitrate_bps(channel_kbps, preset_bps)
}

#[uniffi::export]
pub fn voice_bitrate_label() -> String {
    voice_bitrate::VOICE_BITRATE_LABEL.to_owned()
}

#[uniffi::export]
pub fn voice_bitrate_options(others: Vec<Option<u32>>) -> Vec<VoiceBitrateOption> {
    voice_bitrate::voice_bitrate_options(&others)
        .into_iter()
        .map(|(kbps, label)| VoiceBitrateOption { kbps, label })
        .collect()
}

#[uniffi::export]
pub fn voice_bitrate_help(kbps: Option<u32>) -> String {
    voice_bitrate::voice_bitrate_help(kbps)
}

#[uniffi::export]
pub fn slowmode_helper() -> String {
    channel_slowmode::SLOWMODE_HELPER.to_owned()
}

#[uniffi::remote(Record)]
pub struct PresetChoice {
    pub preset: ChannelPreset,
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
}

#[uniffi::export]
pub fn presets_offered(stored: ChannelPreset, chosen: ChannelPreset) -> Vec<ChannelPreset> {
    channel_presets::presets_offered(stored, chosen)
}

#[uniffi::export]
pub fn preset_block(
    preset: ChannelPreset,
    chosen: ChannelPreset,
    missing: Vec<String>,
) -> Option<String> {
    channel_presets::preset_block(preset, chosen, &missing)
}

#[uniffi::export]
pub fn preset_builds(preset: ChannelPreset) -> bool {
    channel_presets::preset_builds(preset)
}

#[uniffi::export]
pub fn preset_has_posters(preset: ChannelPreset) -> bool {
    channel_presets::preset_has_posters(preset)
}

#[uniffi::export]
pub fn can_turn_off_attach(access: Vec<PresetAccess>) -> bool {
    channel_presets::can_turn_off_attach(&access)
}

#[uniffi::export]
pub fn choose_preset(
    choice: PresetChoice,
    preset: ChannelPreset,
    default_posters: Vec<String>,
) -> PresetChoice {
    channel_presets::choose_preset(&choice, preset, &default_posters)
}

#[uniffi::export]
pub fn toggle_poster(choice: PresetChoice, role_id: String) -> PresetChoice {
    channel_presets::toggle_poster(&choice, &role_id)
}

#[uniffi::export]
pub fn lock_text(reason: LockReason, action: String) -> String {
    channel_presets::lock_text(reason, &action)
}

#[uniffi::export]
pub fn summarize_overwrites(overwrites: Vec<OverwriteRow>) -> Vec<String> {
    channel_presets::summarize(&overwrites)
}

#[uniffi::export]
pub fn stored_set_lines(
    summary: Vec<String>,
    preset_name: Option<String>,
    private: bool,
) -> Vec<String> {
    channel_presets::stored_set_lines(summary, preset_name.as_deref(), private)
}

#[uniffi::export]
pub fn audience_warning(preview: AccessPreview) -> Option<String> {
    channel_presets::audience_warning(&preview)
}

#[uniffi::export]
pub fn audience_now(preview: AccessPreview) -> Option<String> {
    channel_presets::audience_now(&preview)
}

#[uniffi::export]
pub fn kept_for(names: Vec<String>) -> String {
    channel_presets::kept_for(&names)
}

#[uniffi::export]
pub fn allow_above_warning(role: String, names: Vec<String>) -> String {
    channel_presets::allow_above_warning(&role, &names)
}

#[uniffi::remote(Enum)]
pub enum MemberAction {
    Kick,
    Timeout,
    RemoveTimeout,
    Ban,
    ChangeRoles,
}

#[uniffi::export]
pub fn member_blocked(target: ModerationTargetView, action: MemberAction) -> Option<NotAllowed> {
    moderation::member_blocked(&target, action)
}

#[uniffi::remote(Enum)]
pub enum InviteStatus {
    Active,
    Expired,
    MaxedOut,
    Disabled,
}

#[uniffi::export]
pub fn invite_status(
    uses: u32,
    max_uses: Option<u32>,
    valid_until_ms: Option<i64>,
    disabled: bool,
    now_ms: i64,
) -> InviteStatus {
    InviteFacts {
        uses,
        max_uses,
        valid_until_ms,
        disabled,
    }
    .status(now_ms)
}

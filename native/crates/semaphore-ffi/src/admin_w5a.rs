//! W5-A's community administration: settings, channels, private members, mention groups, custom
//! emoji, soundboard sounds, webhooks and invites.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::custom_links::CustomLinkProblem;
use semaphore_core::model::{
    AdminAction, AdminActionKind, AdminActionOutcome, AdminActionState, AdminOp, AliasGroupRow,
    AliasGroupView, AliasGroupsView, ChannelDraft, ChannelKind, ChannelMembersView, ChannelMove,
    CommunityPatch, CommunitySettingsView, CreatedWebhook, CustomEmojiRow, CustomEmojiView,
    CustomLinkView, DraftFile, ErrorView, ImageChange, InviteDraft, InviteRow, InvitesView,
    LoadState, MemberSource, MemberView, PrivateMemberRow, PrivateMembersView, RegistrationMode,
    SoundDraft, UploadView, UserView, WebhookRow, WebhooksView,
};

#[uniffi::remote(Record)]
pub struct AdminOp {
    pub busy: bool,
    pub upload: Option<UploadView>,
    pub error: Option<ErrorView>,
    pub action: Option<AdminAction>,
    pub actions: Vec<AdminActionState>,
    pub finished: Vec<AdminActionOutcome>,
}

#[uniffi::remote(Record)]
pub struct AdminActionOutcome {
    pub action: AdminAction,
    pub seq: u64,
    pub error: Option<ErrorView>,
    pub merged: bool,
}

#[uniffi::remote(Enum)]
pub enum AdminActionKind {
    UpdateCommunity,
    DeleteCommunity,
    CreateChannel,
    UpdateChannel,
    DeleteChannel,
    MoveChannel,
    AddMember,
    AddSound,
    DeleteSound,
    AddPrivateMember,
    RemovePrivateMember,
    CreateAliasGroup,
    RenameAliasGroup,
    DeleteAliasGroup,
    SetAliasGroupMembers,
    AddAliasGroupMember,
    RemoveAliasGroupMember,
    AddCustomEmoji,
    DeleteCustomEmoji,
    CreateWebhook,
    DeleteWebhook,
    CreateInvite,
    DeleteInvite,
    SetCustomLink,
    RemoveCustomLink,
    CreateRole,
    UpdateRole,
    DeleteRole,
    ReorderRoles,
    ResetDefaults,
    AssignRole,
    UnassignRole,
    ReplaceOverwrites,
    Ban,
    Unban,
    Kick,
    Timeout,
    RemoveTimeout,
    UpdateInstanceSettings,
    SetOwner,
    BanUser,
    UnbanUser,
    SetUserPassword,
    DeleteUser,
    AssignInstanceRole,
    UnassignInstanceRole,
    SetUserQuota,
    RecalculateStorage,
    ForceDeleteCommunity,
    CreateInstanceInvite,
    DeleteInstanceInvite,
    CreateInstanceRole,
    UpdateInstanceRole,
    DeleteInstanceRole,
    RemoveProviderLink,
}

#[uniffi::remote(Record)]
pub struct AdminAction {
    pub kind: AdminActionKind,
    pub target_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct AdminActionState {
    pub action: AdminAction,
    pub busy: bool,
    pub upload: Option<UploadView>,
    pub error: Option<ErrorView>,
}

#[uniffi::remote(Record)]
pub struct CommunitySettingsView {
    pub state: LoadState,
    pub community_id: String,
    pub name: String,
    pub description: Option<String>,
    pub avatar_file_id: Option<String>,
    pub banner_file_id: Option<String>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct CommunityPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub avatar: Option<ImageChange>,
    pub banner: Option<ImageChange>,
}

#[uniffi::remote(Record)]
pub struct ChannelDraft {
    pub name: String,
    pub kind: ChannelKind,
    pub is_private: bool,
    pub slowmode_seconds: u32,
    #[uniffi(default = None)]
    pub voice_bitrate_kbps: Option<u32>,
}

#[uniffi::remote(Enum)]
pub enum ChannelMove {
    Up,
    Down,
}

#[uniffi::remote(Record)]
pub struct PrivateMemberRow {
    pub user: UserView,
    pub joined_at_ms: i64,
    pub added_by: Option<String>,
}

#[uniffi::remote(Record)]
pub struct PrivateMembersView {
    pub state: LoadState,
    pub channel_id: String,
    pub members: Vec<PrivateMemberRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct ChannelMembersView {
    pub state: LoadState,
    pub members: Vec<MemberView>,
    pub truncated: bool,
}

#[uniffi::remote(Enum)]
pub enum MemberSource {
    Pending,
    Community,
    Channel,
}

#[uniffi::remote(Record)]
pub struct AliasGroupRow {
    pub id: String,
    pub name: String,
    pub member_count: u32,
}

#[uniffi::remote(Record)]
pub struct AliasGroupsView {
    pub state: LoadState,
    pub community_id: String,
    pub groups: Vec<AliasGroupRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct AliasGroupView {
    pub state: LoadState,
    pub group_id: String,
    pub name: String,
    pub members: Vec<UserView>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct CustomEmojiRow {
    pub id: String,
    pub name: String,
    pub file_id: String,
    pub created_by: Option<UserView>,
}

#[uniffi::remote(Record)]
pub struct CustomEmojiView {
    pub state: LoadState,
    pub community_id: String,
    pub emojis: Vec<CustomEmojiRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct SoundDraft {
    pub name: String,
    pub emoji: Option<String>,
    pub file: DraftFile,
}

#[uniffi::remote(Record)]
pub struct WebhookRow {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
    pub created_at_ms: i64,
}

#[uniffi::remote(Record)]
pub struct WebhooksView {
    pub state: LoadState,
    pub channel_id: String,
    pub webhooks: Vec<WebhookRow>,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct CreatedWebhook {
    pub id: String,
    pub url: String,
}

#[uniffi::remote(Record)]
pub struct InviteRow {
    pub code: String,
    pub uses: u32,
    pub max_uses: Option<u32>,
    pub valid_until_ms: Option<i64>,
    pub disabled: bool,
    pub created_at_ms: i64,
    pub created_by: Option<String>,
    pub mine: bool,
    pub deletable: bool,
}

#[uniffi::remote(Record)]
pub struct CustomLinkView {
    pub state: LoadState,
    pub supported: bool,
    pub name: Option<String>,
    pub link: Option<String>,
    pub uses: u32,
    pub allows_sign_up: bool,
}

#[uniffi::remote(Record)]
pub struct InvitesView {
    pub state: LoadState,
    pub community_id: String,
    pub invites: Vec<InviteRow>,
    pub custom: CustomLinkView,
    pub op: AdminOp,
}

#[uniffi::remote(Record)]
pub struct InviteDraft {
    pub max_uses: Option<u32>,
    pub valid_until_ms: Option<i64>,
}

/// Why a custom link name is refused: `semaphore_core::custom_links::CustomLinkProblem`.
#[uniffi::remote(Enum)]
pub enum CustomLinkProblem {
    Characters,
    Short,
    Long,
    Hyphens,
}

/// The first thing wrong with a lower-case custom link name.
#[uniffi::export]
pub fn custom_link_problem(name: String) -> Option<CustomLinkProblem> {
    semaphore_core::custom_links::custom_link_problem(&name)
}

/// The sentence under a custom link name's field.
#[uniffi::export]
pub fn custom_link_problem_text(problem: CustomLinkProblem) -> String {
    semaphore_core::custom_links::custom_link_problem_text(problem)
}

/// The note under a community's custom link, by the server's registration mode and whether it has
/// a sign-in provider.
#[uniffi::export]
pub fn custom_link_note(mode: RegistrationMode, has_provider: bool) -> String {
    semaphore_core::custom_links::custom_link_note(mode, has_provider)
}

/// The settings card's note: what the link's own `allows_sign_up` says wins over the mode this app
/// last read.
#[uniffi::export]
pub fn custom_link_card_note(
    allows_sign_up: bool,
    mode: RegistrationMode,
    has_provider: bool,
) -> String {
    semaphore_core::custom_links::custom_link_card_note(allows_sign_up, mode, has_provider)
}

/// The warning while a custom link is about to be renamed.
#[uniffi::export]
pub fn custom_link_change_warning(old: String) -> String {
    semaphore_core::custom_links::custom_link_change_warning(&old)
}

/// What turning off a custom link does, naming the link.
#[uniffi::export]
pub fn custom_link_turn_off_text(name: String) -> String {
    semaphore_core::custom_links::custom_link_turn_off_text(&name)
}

/// How many people joined with a custom link.
#[uniffi::export]
pub fn custom_link_joined(uses: u32) -> String {
    semaphore_core::custom_links::custom_link_joined(uses)
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn community_settings(&self, community_id: String) -> CommunitySettingsView {
        self.sync(move |core| core.community_settings(community_id))
    }

    pub async fn update_community(
        &self,
        community_id: String,
        patch: CommunityPatch,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.update_community(community_id, patch).await })
            .await
    }

    pub async fn delete_community(&self, community_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_community(community_id).await })
            .await
    }

    pub async fn create_channel(
        &self,
        community_id: String,
        draft: ChannelDraft,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move { core.create_channel(community_id, draft).await })
            .await
    }

    pub async fn update_channel(
        &self,
        channel_id: String,
        draft: ChannelDraft,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.update_channel(channel_id, draft).await })
            .await
    }

    pub async fn delete_channel(&self, channel_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_channel(channel_id).await })
            .await
    }

    pub async fn move_channel(
        &self,
        channel_id: String,
        step: ChannelMove,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.move_channel(channel_id, step).await })
            .await
    }

    pub fn private_members(&self, channel_id: String) -> PrivateMembersView {
        self.sync(move |core| core.private_members(channel_id))
    }

    pub fn member_source(&self, channel_id: String) -> MemberSource {
        self.sync(move |core| core.member_source(channel_id))
    }

    pub fn channel_members(&self, channel_id: String) -> ChannelMembersView {
        self.sync(move |core| core.channel_members(channel_id))
    }

    pub async fn add_private_member(
        &self,
        channel_id: String,
        user_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.add_private_member(channel_id, user_id).await })
            .await
    }

    pub async fn remove_private_member(
        &self,
        channel_id: String,
        user_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.remove_private_member(channel_id, user_id).await })
            .await
    }

    pub async fn search_users_to_add(
        &self,
        community_id: String,
        query: String,
    ) -> Result<Vec<UserView>, CoreError> {
        self.run(move |core| async move { core.search_users_to_add(community_id, query).await })
            .await
    }

    pub async fn add_member(&self, community_id: String, user_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.add_member(community_id, user_id).await })
            .await
    }

    pub fn alias_groups(&self, community_id: String) -> AliasGroupsView {
        self.sync(move |core| core.alias_groups(community_id))
    }

    pub fn alias_group(&self, group_id: String) -> AliasGroupView {
        self.sync(move |core| core.alias_group(group_id))
    }

    pub async fn create_alias_group(
        &self,
        community_id: String,
        name: String,
        member_ids: Vec<String>,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move {
            core.create_alias_group(community_id, name, member_ids)
                .await
        })
        .await
    }

    pub async fn rename_alias_group(
        &self,
        group_id: String,
        name: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.rename_alias_group(group_id, name).await })
            .await
    }

    pub async fn delete_alias_group(&self, group_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_alias_group(group_id).await })
            .await
    }

    pub async fn set_alias_group_members(
        &self,
        group_id: String,
        member_ids: Vec<String>,
    ) -> Result<(), CoreError> {
        self.run(
            move |core| async move { core.set_alias_group_members(group_id, member_ids).await },
        )
        .await
    }

    pub async fn add_alias_group_member(
        &self,
        group_id: String,
        user_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.add_alias_group_member(group_id, user_id).await })
            .await
    }

    pub async fn remove_alias_group_member(
        &self,
        group_id: String,
        user_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.remove_alias_group_member(group_id, user_id).await })
            .await
    }

    pub fn custom_emoji(&self, community_id: String) -> CustomEmojiView {
        self.sync(move |core| core.custom_emoji(community_id))
    }

    pub async fn add_custom_emoji(
        &self,
        community_id: String,
        name: String,
        file: DraftFile,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.add_custom_emoji(community_id, name, file).await })
            .await
    }

    pub async fn delete_custom_emoji(
        &self,
        community_id: String,
        emoji_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_custom_emoji(community_id, emoji_id).await })
            .await
    }

    pub async fn add_sound(
        &self,
        community_id: String,
        draft: SoundDraft,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.add_sound(community_id, draft).await })
            .await
    }

    pub async fn delete_sound(
        &self,
        community_id: String,
        sound_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_sound(community_id, sound_id).await })
            .await
    }

    pub fn webhooks(&self, channel_id: String) -> WebhooksView {
        self.sync(move |core| core.webhooks(channel_id))
    }

    pub async fn create_webhook(
        &self,
        channel_id: String,
        name: String,
        avatar_url: Option<String>,
    ) -> Result<CreatedWebhook, CoreError> {
        self.run(move |core| async move { core.create_webhook(channel_id, name, avatar_url).await })
            .await
    }

    pub async fn delete_webhook(
        &self,
        channel_id: String,
        webhook_id: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_webhook(channel_id, webhook_id).await })
            .await
    }

    pub fn community_invites(&self, community_id: String) -> InvitesView {
        self.sync(move |core| core.community_invites(community_id))
    }

    pub async fn create_invite(
        &self,
        community_id: String,
        draft: InviteDraft,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move { core.create_invite(community_id, draft).await })
            .await
    }

    pub async fn delete_invite(&self, community_id: String, code: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.delete_invite(community_id, code).await })
            .await
    }

    pub async fn set_custom_link(
        &self,
        community_id: String,
        name: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.set_custom_link(community_id, name).await })
            .await
    }

    pub async fn remove_custom_link(&self, community_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.remove_custom_link(community_id).await })
            .await
    }

    /// The link to share for an invite on this server: `https://host/#/join/CODE`.
    pub fn invite_link(&self, code: String) -> Option<String> {
        self.sync(move |core| core.invite_link(code))
    }
}

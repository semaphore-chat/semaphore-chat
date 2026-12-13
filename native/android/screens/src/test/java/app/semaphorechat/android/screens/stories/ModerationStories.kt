// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberActionsSheet
import app.semaphorechat.android.screens.MemberItem
import app.semaphorechat.android.screens.MemberModerationModel
import app.semaphorechat.android.screens.MessagePhase
import app.semaphorechat.android.screens.ModAction
import app.semaphorechat.android.screens.ModerationDialog
import app.semaphorechat.android.screens.ModerationDialogActions
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationDialogModel
import app.semaphorechat.android.screens.ModerationRow
import app.semaphorechat.android.screens.ModerationTarget
import app.semaphorechat.android.screens.ProfileCard
import app.semaphorechat.android.screens.ProfileFriendActions
import app.semaphorechat.android.screens.ProfileFriendButtons
import app.semaphorechat.android.screens.ProfileFriendModel
import app.semaphorechat.android.screens.ProfileModeration
import app.semaphorechat.android.screens.ProfileSheet
import app.semaphorechat.android.screens.ProfileSheetActions
import app.semaphorechat.android.screens.ProfileState
import app.semaphorechat.android.screens.REASON_MAX
import app.semaphorechat.android.screens.Relation
import app.semaphorechat.android.screens.memberModeration
import app.semaphorechat.android.screens.profileModel

/** Friday 18 September 2026, 20:30 UTC. */
private const val NOW = 1_789_763_400_000L
private val FORMAT = ChatFormat.fixed(NOW)

private val KAI = ProfileCard(id = "u-kai", name = "Kai Okafor", username = "kai", status = "Lurking", bio = "Night shift. Mostly here for the photo walks.")
private val KAI_MEMBER = MemberItem("u-kai", "Kai Okafor", roles = listOf("Members"), online = true, joinedAtMs = 1_741_780_800_000L)
private const val LONG_NAME = "Someone With A Display Name Long Enough To Never Fit On One Phone Row"

private val TIMEOUT_PRESETS = listOf(60, 300, 600, 3_600, 86_400, 604_800)
private val BAN_PRESETS = listOf(3_600, 86_400, 604_800, 2_592_000)

private val ALL = ModerationTarget(canKick = true, canTimeout = true, canRemoveTimeout = true, canBan = true)

private fun group(target: ModerationTarget) = memberModeration(Load.Ready(target), FORMAT)

/** As someone with UPDATE_MEMBER sees it: Manage roles too (#1188). */
private fun withRoles(target: ModerationTarget) = memberModeration(Load.Ready(target), FORMAT, assignRoles = true)

private val ALL_ROLES = ALL.copy(canChangeRoles = true)

@Composable
private fun UnderChannel() = ChatScreen(
    ChatHeaderModel("general", community = "Lumen Studio", members = true),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

@Composable
private fun Profile(moderation: MemberModerationModel, card: ProfileCard = KAI) {
    UnderChannel()
    ProfileSheet(
        open = true,
        model = profileModel(ProfileState.Ready(card), KAI_MEMBER, null, MessagePhase.Idle, FORMAT),
        actions = ProfileSheetActions(),
        moreActions = {
            ProfileFriendButtons(ProfileFriendModel(Relation.None), ProfileFriendActions())
            ProfileModeration(moderation) {}
        },
    )
}

/**
 * The profile's group on its own, as it reads once the profile is scrolled to its foot (on a
 * phone it starts below the fold, so the profile stories show only its top).
 */
@Composable
private fun Group(moderation: MemberModerationModel) {
    Island(padding = SurfacePadding.Lg) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) { ProfileModeration(moderation) {} }
    }
}

@Composable
private fun Menu(moderation: MemberModerationModel, name: String = KAI.name) {
    UnderChannel()
    MemberActionsSheet(open = true, name = name, model = moderation, onProfile = {}, onAction = {}, onClose = {})
}

@Composable
private fun Dialog(model: ModerationDialogModel) {
    UnderChannel()
    ModerationDialog(model, ModerationDialogActions())
}

private fun ban(permanent: Boolean = true) =
    ModerationDialogModel.open(ModerationDialogKind.Ban, KAI.name, BAN_PRESETS).copy(permanent = permanent)

private fun timeout() = ModerationDialogModel.open(ModerationDialogKind.Timeout, KAI.name, TIMEOUT_PRESETS)

/** Moderating a member (#1190): the profile's group, the long-press sheet and each dialog's states. */
val MODERATION_STORIES: List<Story> = listOf(
    // The profile's group.
    Story("moderation-profile") { Profile(group(ALL)) },
    Story("moderation-profile-timed-out") { Profile(group(ALL.copy(timedOutUntilMs = NOW + 60 * 60_000))) },
    Story("moderation-profile-timed-out-days") { Profile(group(ALL.copy(timedOutUntilMs = NOW + 3 * 86_400_000L))) },
    Story("moderation-profile-outranked") { Profile(group(ModerationTarget(notAllowed = Blocked.Rank))) },
    Story("moderation-profile-timeout-only") {
        Profile(group(ModerationTarget(canTimeout = true, kickNotAllowed = Blocked.Missing, banNotAllowed = Blocked.Missing)))
    },
    Story("moderation-profile-long-name") { Profile(group(ALL), KAI.copy(name = LONG_NAME)) },
    Story("moderation-group") { Group(group(ALL)) },
    Story("moderation-group-timed-out") { Group(group(ALL.copy(timedOutUntilMs = NOW + 3 * 86_400_000L))) },
    Story("moderation-group-outranked") { Group(group(ModerationTarget(notAllowed = Blocked.Rank))) },
    Story("moderation-group-outranked-timed-out") {
        Group(group(ModerationTarget(notAllowed = Blocked.Rank, canRemoveTimeout = true, timedOutUntilMs = NOW + 600_000)))
    },
    // Manage roles (#1188): with every action, alone, off for a higher rank, and on yourself.
    Story("moderation-profile-manage-roles") { Profile(withRoles(ALL_ROLES)) },
    Story("moderation-group-manage-roles") { Group(withRoles(ALL_ROLES)) },
    Story("moderation-group-roles-only") { Group(withRoles(ModerationTarget(canChangeRoles = true, notAllowed = Blocked.Missing))) },
    Story("moderation-group-roles-outranked") {
        Group(withRoles(ModerationTarget(notAllowed = Blocked.Rank, rolesNotAllowed = Blocked.Rank)))
    },
    Story("moderation-member-sheet-manage-roles") { Menu(withRoles(ALL_ROLES)) },
    Story("moderation-member-sheet-roles-outranked") {
        Menu(withRoles(ModerationTarget(notAllowed = Blocked.Rank, rolesNotAllowed = Blocked.Rank)))
    },
    Story("moderation-member-sheet-yourself") {
        Menu(withRoles(ModerationTarget(notAllowed = Blocked.SelfTarget, rolesNotAllowed = Blocked.SelfTarget)), name = "Mira Chen")
    },
    // The long press on a member row.
    Story("moderation-member-sheet") { Menu(group(ALL)) },
    Story("moderation-member-sheet-checking") { Menu(MemberModerationModel(null)) },
    Story("moderation-member-sheet-failed") {
        Menu(memberModeration(Load.Failed("Couldn't reach the server. Check your connection."), FORMAT))
    },
    Story("moderation-member-sheet-outranked") {
        Menu(MemberModerationModel(listOf(ModerationRow(ModAction.Kick, Blocked.Rank), ModerationRow(ModAction.Timeout, Blocked.Rank), ModerationRow(ModAction.Ban, Blocked.Rank))))
    },
    Story("moderation-member-sheet-long-name") { Menu(group(ALL.copy(timedOutUntilMs = NOW + 600_000)), LONG_NAME) },
    // Kick.
    Story("moderation-kick") { Dialog(ModerationDialogModel(ModerationDialogKind.Kick, KAI.name)) },
    Story("moderation-kick-reason") { Dialog(ModerationDialogModel(ModerationDialogKind.Kick, KAI.name, reason = "Spamming invite links in #general")) },
    Story("moderation-kick-busy") { Dialog(ModerationDialogModel(ModerationDialogKind.Kick, KAI.name, reason = "Spam", busy = true)) },
    Story("moderation-kick-failed") {
        Dialog(ModerationDialogModel(ModerationDialogKind.Kick, KAI.name, error = "FORBIDDEN (403): You can't moderate someone of equal or higher rank"))
    },
    Story("moderation-kick-reason-too-long") {
        Dialog(ModerationDialogModel(ModerationDialogKind.Kick, KAI.name, reason = "Too long. ".repeat(REASON_MAX / 9)))
    },
    // Timeout and its removal.
    Story("moderation-timeout") { Dialog(timeout()) },
    Story("moderation-timeout-busy") { Dialog(timeout().copy(seconds = 3_600, reason = "Cool off", busy = true)) },
    Story("moderation-timeout-failed") { Dialog(timeout().copy(error = "Service Unavailable (503)")) },
    Story("moderation-remove-timeout") { Dialog(ModerationDialogModel(ModerationDialogKind.RemoveTimeout, KAI.name)) },
    // Unban, from Settings > Moderation (#1190, part 2).
    Story("moderation-unban") { Dialog(ModerationDialogModel(ModerationDialogKind.Unban, KAI.name, reason = "Served their time")) },
    Story("moderation-unban-busy") { Dialog(ModerationDialogModel(ModerationDialogKind.Unban, KAI.name, busy = true)) },
    Story("moderation-unban-failed") {
        Dialog(ModerationDialogModel(ModerationDialogKind.Unban, KAI.name, error = "You can't lift a ban set by a higher role."))
    },
    // Ban.
    Story("moderation-ban") { Dialog(ban()) },
    Story("moderation-ban-temporary") { Dialog(ban(permanent = false).copy(reason = "Raid from another server")) },
    Story("moderation-ban-busy") { Dialog(ban(permanent = false).copy(busy = true)) },
    Story("moderation-ban-failed") { Dialog(ban().copy(error = "FORBIDDEN (403): Missing permissions")) },
    Story("moderation-ban-long-name") { Dialog(ban().copy(name = LONG_NAME)) },
)

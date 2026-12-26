// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.TriStateValue
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.AccessModel
import app.semaphorechat.android.screens.AdvancedPermissionsScreen
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditActions
import app.semaphorechat.android.screens.ChannelEditForm
import app.semaphorechat.android.screens.ChannelEditScreen
import app.semaphorechat.android.screens.ChannelPermissionsActions
import app.semaphorechat.android.screens.ChannelPermissionsInfo
import app.semaphorechat.android.screens.ChannelPermissionsModel
import app.semaphorechat.android.screens.ChannelPermissionsScreen
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageActions
import app.semaphorechat.android.screens.ChannelsPageModel
import app.semaphorechat.android.screens.ChannelsScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MatrixActionGroup
import app.semaphorechat.android.screens.MatrixActionRow
import app.semaphorechat.android.screens.MatrixModel
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetCardState
import app.semaphorechat.android.screens.PresetChoice
import app.semaphorechat.android.screens.PresetRole
import app.semaphorechat.android.screens.ViewRoleRow

private val GENERAL = ChannelAdminItem("c-general", "general", managePermissions = true)
private val NEWS = ChannelAdminItem("c-news", "announcements", managePermissions = true)
private val LOUNGE = ChannelAdminItem("v-lounge", "Lounge", ChannelType.Voice, managePermissions = true)

private val ROLES = listOf(
    PresetRole("r-owner", "Owner", belowMe = false),
    PresetRole("r-admin", "Admin", belowMe = false),
    PresetRole("r-mods", "Moderators", belowMe = true),
    PresetRole("r-crew", "Event crew", belowMe = true),
    PresetRole("r-member", "Member", belowMe = true),
)

private const val HIGHER_HAS_DENY = "Only someone above this role can change it."

private const val LONG_NAME = "A role with a name long enough to wrap on any phone screen at all"

private val INFO = ChannelPermissionsInfo(editable = true, roles = ROLES, defaultPosters = listOf("r-mods"))

private val MANY = INFO.copy(
    roles = listOf(PresetRole("r-owner", "Owner", false), PresetRole("r-admin", "Admin", false)) +
        (1..48).map { PresetRole("r-$it", if (it == 2) LONG_NAME else "Role $it", belowMe = true) },
)

// The sentences are core's (`channel_presets`), written out here.
private val READ_ONLY_SUMMARY = listOf(
    "@everyone: can't send messages, attach files, add reactions",
    "Admin: can send messages, attach files, add reactions",
    "Moderators: can send messages, attach files, add reactions",
)

private val CUSTOM_SUMMARY = listOf(
    "@everyone: can't add reactions, pin messages",
    "Event crew: can pin messages, unpin messages; can't attach files",
    "Deleted role: can send messages",
)

private const val SEEN_BY_MODS = "Only people added in Private channels and people with Moderators can see this channel."
private const val AFTER_PRIVATE = "3 people already on its list keep seeing it. The instance owner always sees it."

private val NORMAL = AccessModel(PresetChoice(PresetCard.Normal), PresetCard.Normal)

private val READ_ONLY = AccessModel(
    PresetChoice(PresetCard.ReadOnly, listOf("r-admin", "r-mods")),
    PresetCard.ReadOnly,
    keptRoleIds = listOf("r-admin"),
    keptNote = "Kept for Admin, which ranks at or above yours.",
    summary = READ_ONLY_SUMMARY,
)

private val DRAFT = AccessModel(PresetChoice(PresetCard.ReadOnly, listOf("r-mods")), PresetCard.Normal, dirty = true)

private fun viewRoles(vararg checked: String) = ROLES.map {
    ViewRoleRow(it.id, it.name, it.id in checked, !it.belowMe, if (it.belowMe) null else HIGHER_HAS_DENY)
}

private val PRIVATE = NORMAL.copy(
    storedPrivate = true,
    isPrivate = true,
    audienceNow = SEEN_BY_MODS,
    viewRoles = viewRoles("r-mods"),
)

private val MADE_PRIVATE = PRIVATE.copy(
    storedPrivate = false,
    dirty = true,
    privacyChanged = true,
    audienceWarning = "After you save: $SEEN_BY_MODS $AFTER_PRIVATE People with Moderators can read everything already posted.",
    audienceNow = null,
)

private val INFO_STORED = INFO.copy(storedSummary = READ_ONLY_SUMMARY)

private val ALL_ACTIONS = listOf(
    "general" to listOf("READ_CHANNEL"),
    "chat" to listOf("CREATE_MESSAGE", "ATTACH_FILES", "CREATE_REACTION", "PIN_MESSAGE", "UNPIN_MESSAGE", "DELETE_ANY_MESSAGE"),
    "voice" to listOf("JOIN_CHANNEL", "SPEAK", "VIDEO", "SCREEN_SHARE", "MUTE_PARTICIPANT", "CAPTURE_REPLAY"),
)

private fun matrix(role: String?, voice: Boolean = false, change: (MatrixActionRow) -> MatrixActionRow = { it }) = MatrixModel(
    roleId = role,
    groups = ALL_ACTIONS.filter { voice || it.first != "voice" }.map { (id, actions) ->
        MatrixActionGroup(
            id,
            actions.filter { role != null || it != "READ_CHANNEL" }.map {
                change(MatrixActionRow(it, TriStateValue.Inherit, inheritedAllowed = if (role == null) null else it != "DELETE_ANY_MESSAGE"))
            },
        )
    }.filter { it.rows.isNotEmpty() },
    clearable = true,
    customTargets = setOf(null, "r-mods"),
)

private val MIXED = matrix("r-mods") {
    when (it.action) {
        "CREATE_MESSAGE" -> it.copy(state = TriStateValue.Allow)
        "CREATE_REACTION" -> it.copy(state = TriStateValue.Deny)
        else -> it
    }
}

private val LOCKED = matrix("r-admin") {
    when (it.action) {
        "READ_CHANNEL" -> it.copy(disabled = true, reason = "Only people who can see this channel can change who sees it.")
        "CREATE_MESSAGE" -> it.copy(blocked = setOf(TriStateValue.Deny), reason = "You can't deny this to a role at or above yours.")
        "ATTACH_FILES" -> it.copy(disabled = true, reason = "You need the \"Attach files\" permission to change this.")
        "CREATE_REACTION" -> it.copy(disabled = true, state = TriStateValue.Deny, reason = HIGHER_HAS_DENY)
        "PIN_MESSAGE" -> it.copy(disabled = true, state = TriStateValue.Allow, reason = "Only someone above this role can take this away.")
        else -> it
    }
}

@Composable
private fun Page(model: ChannelPermissionsModel) = ChannelPermissionsScreen(model, ChannelPermissionsActions(), onBack = {})

@Composable
private fun Advanced(model: ChannelPermissionsModel) = AdvancedPermissionsScreen(model, ChannelPermissionsActions(), onBack = {})

/** The presets offered, those in [blocked] with why. */
private fun cards(access: AccessModel, blocked: Map<PresetCard, String>): List<PresetCardState> =
    PresetCard.entries
        .filter { it != PresetCard.Custom || access.choice.card == PresetCard.Custom || access.storedCard == PresetCard.Custom }
        .map { PresetCardState(it, blocked[it] ?: "Coming soon".takeIf { _ -> it == PresetCard.ModsOnly }) }

private fun storedLines(access: AccessModel, info: ChannelPermissionsInfo): List<String> =
    if (info.storedSummary.isEmpty()) listOf("Normal: everyone can talk") else listOf(access.storedCard.title) + info.storedSummary

private fun page(
    access: AccessModel = NORMAL,
    info: ChannelPermissionsInfo = INFO,
    channel: ChannelAdminItem = GENERAL,
    blocked: Map<PresetCard, String> = emptyMap(),
) = ChannelPermissionsModel(channel, Load.Ready(info), access.copy(cards = cards(access, blocked), storedLines = storedLines(access, info)))

private fun advanced(matrix: MatrixModel, access: AccessModel = NORMAL, info: ChannelPermissionsInfo = INFO) =
    page(access, info).copy(matrix = matrix)

private const val REFUSED = "Someone else changed this channel's permissions. Your changes are now on top of theirs: check them, then save again."

/** A channel's Permissions, simple and advanced, and the rows that open them (#1188, #1306). */
val CHANNEL_PERMISSIONS_STORIES: List<Story> = listOf(
    Story("channel-permissions") { Page(page()) },
    Story("channel-permissions-loading") { Page(ChannelPermissionsModel(GENERAL)) },
    Story("channel-permissions-failed") {
        Page(ChannelPermissionsModel(GENERAL, Load.Failed("The server didn't answer. Check your connection.")))
    },
    Story("channel-permissions-failed-draft") {
        Page(ChannelPermissionsModel(GENERAL, Load.Failed("The server didn't answer. Check your connection."), unsaved = true))
    },
    Story("channel-permissions-loading-draft") { Page(ChannelPermissionsModel(GENERAL, unsaved = true)) },
    Story("channel-permissions-role-loading") { Page(page().copy(roleLoading = "A new role is still loading.")) },
    Story("channel-permissions-read-only-preset") { Page(page(READ_ONLY, INFO_STORED, NEWS)) },
    Story("channel-permissions-announcement-draft") {
        Page(
            page(
                AccessModel(
                    PresetChoice(PresetCard.Announcement, listOf("r-crew", "r-mods")),
                    PresetCard.Normal,
                    dirty = true,
                    keptRoleIds = listOf("r-owner", "r-admin"),
                ),
            ),
        )
    },
    Story("channel-permissions-private") { Page(page(PRIVATE, channel = NEWS)) },
    Story("channel-permissions-made-private") { Page(page(MADE_PRIVATE)) },
    Story("channel-permissions-hides-me") {
        val warning = "After you save: Only people added in Private channels can see this channel. $AFTER_PRIVATE"
        Page(page(MADE_PRIVATE.copy(hidesMe = true, viewRoles = viewRoles(), audienceWarning = warning)))
    },
    Story("channel-permissions-attach-off") {
        Page(page(NORMAL.copy(choice = PresetChoice(PresetCard.Normal, membersCanAttach = false), dirty = true)))
    },
    Story("channel-permissions-custom") {
        Page(page(AccessModel(PresetChoice(PresetCard.Custom), PresetCard.Custom, summary = CUSTOM_SUMMARY)))
    },
    // A moderator without the actions Read-only takes away, nor Attach files.
    Story("channel-permissions-missing-actions") {
        Page(
            page(
                info = INFO.copy(canTurnOffAttach = false),
                blocked = mapOf(PresetCard.ReadOnly to "You need add reactions to use this"),
            ),
        )
    },
    Story("channel-permissions-many-roles") {
        Page(page(DRAFT.copy(choice = PresetChoice(PresetCard.ReadOnly, listOf("r-2", "r-3"))), MANY))
    },
    Story("channel-permissions-not-editable") { Page(page(READ_ONLY, INFO.copy(editable = false), NEWS)) },
    Story("channel-permissions-saving") { Page(page(DRAFT).copy(saving = true)) },
    Story("channel-permissions-save-failed") {
        Page(page(DRAFT).copy(saveError = "You can only change overwrites for roles below your highest role: Admin"))
    },
    Story("channel-permissions-conflict") {
        Page(page(DRAFT, INFO_STORED).copy(saveError = ChannelPermissionsText.NOT_SAVED, conflict = REFUSED))
    },
    Story("channel-permissions-conflict-reading") {
        Page(page(DRAFT).copy(saveError = ChannelPermissionsText.NOT_SAVED, conflict = REFUSED, readingAgain = true))
    },
    Story("channel-permissions-conflict-nothing-left") {
        Page(
            page(READ_ONLY, INFO_STORED).copy(
                conflict = "Someone else changed this channel's permissions. Theirs already has all your changes: there is nothing left to save.",
            ),
        )
    },
    Story("channel-permissions-changed-elsewhere") { Page(page(DRAFT, INFO_STORED).copy(changedElsewhere = true)) },
    Story("channel-permissions-flagged") { Page(page(DRAFT).copy(flagged = true)) },
    Story("channel-permissions-saved") { Page(page(READ_ONLY, INFO_STORED, NEWS).copy(notice = ChannelPermissionsText.SAVED)) },
    Story("channel-permissions-long-name") {
        Page(page(channel = GENERAL.copy(name = "a-channel-name-that-goes-on-well-past-the-phone-width")))
    },
    Story("channel-permissions-advanced-everyone") { Advanced(advanced(matrix(null), NORMAL.copy(isPrivate = false))) },
    Story("channel-permissions-advanced-role") {
        val kept = "Kept for Admin, which ranks at or above yours."
        Advanced(advanced(MIXED, PRIVATE.copy(dirty = true, keptRoleIds = listOf("r-admin"), keptNote = kept)))
    },
    Story("channel-permissions-advanced-voice") { Advanced(advanced(matrix("r-crew", voice = true))) },
    Story("channel-permissions-advanced-locked") {
        Advanced(advanced(LOCKED.copy(hiddenSettings = true, clearable = false)))
    },
    Story("channel-permissions-advanced-kept-above") {
        Advanced(
            advanced(
                matrix("r-crew") {
                    if (it.action == "CREATE_MESSAGE") {
                        val warning = "People ranked at or above you who also have Event crew would lose this, so the save would be refused. " +
                            "It can be allowed for Admin too."
                        it.copy(state = TriStateValue.Deny, allowAboveWarning = warning)
                    } else {
                        it
                    }
                },
                DRAFT,
            ),
        )
    },
    Story("channel-permissions-advanced-long-role") { Advanced(advanced(matrix("r-2"), info = MANY)) },
    Story("channel-permissions-advanced-not-editable") { Advanced(advanced(MIXED, info = INFO.copy(editable = false))) },
    Story("channel-permissions-advanced-conflict") {
        Advanced(advanced(MIXED, DRAFT, INFO_STORED).copy(saveError = ChannelPermissionsText.NOT_SAVED, conflict = REFUSED))
    },
    Story("channel-permissions-advanced-loading") { Advanced(ChannelPermissionsModel(GENERAL)) },
    // The rows to it: Edit channel and Settings > Channels' sheet.
    Story("channel-edit-permissions") {
        ChannelEditScreen(
            Load.Ready(
                ChannelEditForm(
                    GENERAL,
                    canEdit = true,
                    canPermissions = true,
                    slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
                    slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
                ),
            ),
            ChannelEditActions(),
            onBack = {},
        )
    },
    Story("channel-settings-row-permissions") {
        ChannelsScreen(
            ChannelsPageModel(Load.Ready(listOf(GENERAL, NEWS, LOUNGE)), ChannelRights(update = true), open = "c-general"),
            ChannelsPageActions(),
            onBack = {},
        )
    },
)

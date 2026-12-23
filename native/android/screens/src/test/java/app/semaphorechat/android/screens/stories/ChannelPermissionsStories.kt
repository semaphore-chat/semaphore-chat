// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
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
import app.semaphorechat.android.screens.OverrideRow
import app.semaphorechat.android.screens.OverrideTarget
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetChoice
import app.semaphorechat.android.screens.PresetRole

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

private val INFO = ChannelPermissionsInfo(
    stored = PresetChoice(PresetCard.Normal),
    editable = true,
    roles = ROLES,
    defaultPosters = listOf("r-mods"),
)

private val READ_ONLY = INFO.copy(
    stored = PresetChoice(PresetCard.ReadOnly, listOf("r-admin", "r-mods")),
    overrides = listOf(
        OverrideRow(OverrideTarget.Everyone, deny = listOf("CREATE_MESSAGE", "ATTACH_FILES", "CREATE_REACTION")),
        OverrideRow(OverrideTarget.Role("r-admin", "Admin"), allow = listOf("CREATE_MESSAGE", "ATTACH_FILES", "CREATE_REACTION")),
        OverrideRow(OverrideTarget.Role("r-mods", "Moderators"), allow = listOf("CREATE_MESSAGE", "ATTACH_FILES", "CREATE_REACTION")),
    ),
)

private val CUSTOM = INFO.copy(
    stored = PresetChoice(PresetCard.Custom),
    overrides = listOf(
        OverrideRow(OverrideTarget.Everyone, deny = listOf("CREATE_REACTION", "PIN_MESSAGE")),
        OverrideRow(OverrideTarget.Role("r-crew", "Event crew"), allow = listOf("PIN_MESSAGE", "UNPIN_MESSAGE"), deny = listOf("ATTACH_FILES")),
        OverrideRow(OverrideTarget.Role("r-gone", "r-gone", missing = true), allow = listOf("CREATE_MESSAGE")),
    ),
)

@Composable
private fun Page(model: ChannelPermissionsModel) = ChannelPermissionsScreen(model, ChannelPermissionsActions(), onBack = {})

private fun page(info: ChannelPermissionsInfo, channel: ChannelAdminItem = GENERAL) = ChannelPermissionsModel(channel, Load.Ready(info))

private val MANY = INFO.copy(
    roles = listOf(PresetRole("r-owner", "Owner", false), PresetRole("r-admin", "Admin", false)) +
        (1..40).map { PresetRole("r-$it", if (it == 7) "A role with a name long enough to wrap on any phone screen at all" else "Role $it", belowMe = true) },
)

/** #1188 part C: a channel's Permissions (the presets), and the rows that open it. */
val CHANNEL_PERMISSIONS_STORIES: List<Story> = listOf(
    Story("channel-permissions") { Page(page(INFO)) },
    Story("channel-permissions-loading") { Page(ChannelPermissionsModel(GENERAL)) },
    Story("channel-permissions-failed") {
        Page(ChannelPermissionsModel(GENERAL, Load.Failed("The server didn't answer. Check your connection.")))
    },
    Story("channel-permissions-read-only-preset") { Page(page(READ_ONLY, NEWS)) },
    // Choosing Announcement: the default posters, Admin kept by core's preview, the bar up.
    Story("channel-permissions-announcement-draft") {
        Page(page(INFO).copy(draft = PresetChoice(PresetCard.Announcement, listOf("r-crew", "r-mods")), autoAllowed = listOf("r-owner", "r-admin")))
    },
    Story("channel-permissions-attach-off") { Page(page(INFO).copy(draft = PresetChoice(PresetCard.Normal, membersCanAttach = false))) },
    Story("channel-permissions-custom") { Page(page(CUSTOM)) },
    Story("channel-permissions-custom-empty") { Page(page(INFO.copy(stored = PresetChoice(PresetCard.Custom)))) },
    // A moderator without the actions Read-only takes away, nor Attach files.
    Story("channel-permissions-missing-actions") {
        Page(
            page(
                INFO.copy(
                    missing = mapOf(
                        PresetCard.Normal to listOf("ATTACH_FILES"),
                        PresetCard.ReadOnly to listOf("CREATE_REACTION"),
                        PresetCard.Announcement to emptyList(),
                    ),
                ),
            ),
        )
    },
    Story("channel-permissions-no-roles-below") {
        Page(page(INFO.copy(roles = ROLES.take(2))).copy(draft = PresetChoice(PresetCard.ReadOnly)))
    },
    Story("channel-permissions-many-roles") {
        Page(page(MANY).copy(draft = PresetChoice(PresetCard.ReadOnly, listOf("r-3", "r-7"))))
    },
    Story("channel-permissions-not-editable") { Page(page(READ_ONLY.copy(editable = false), NEWS)) },
    Story("channel-permissions-voice") { Page(page(INFO, LOUNGE)) },
    Story("channel-permissions-saving") {
        Page(page(INFO).copy(draft = PresetChoice(PresetCard.ReadOnly, listOf("r-mods")), saving = true))
    },
    Story("channel-permissions-save-failed") {
        Page(
            page(INFO).copy(
                draft = PresetChoice(PresetCard.ReadOnly, listOf("r-mods")),
                saveError = "You can only change overwrites for roles below your highest role: Admin",
            ),
        )
    },
    Story("channel-permissions-conflict") {
        Page(
            page(READ_ONLY).copy(
                draft = PresetChoice(PresetCard.Announcement, listOf("r-mods")),
                saveError = ChannelPermissionsText.NOT_SAVED,
                conflict = "Someone else changed this channel's permissions. Saving again replaces their changes with yours.",
            ),
        )
    },
    // Refused, and the set not read again yet: no "Now saved", Save off.
    Story("channel-permissions-conflict-reading") {
        Page(
            page(READ_ONLY).copy(
                draft = PresetChoice(PresetCard.Announcement, listOf("r-mods")),
                saveError = ChannelPermissionsText.NOT_SAVED,
                conflict = "Someone else changed this channel's permissions. Saving again replaces their changes with yours.",
                readingAgain = true,
            ),
        )
    },
    Story("channel-permissions-changed-elsewhere") {
        Page(page(READ_ONLY).copy(draft = PresetChoice(PresetCard.Announcement, listOf("r-mods")), changedElsewhere = true))
    },
    Story("channel-permissions-flagged") {
        Page(page(INFO).copy(draft = PresetChoice(PresetCard.ReadOnly, listOf("r-mods")), flagged = true))
    },
    Story("channel-permissions-saved") { Page(page(READ_ONLY, NEWS).copy(notice = ChannelPermissionsText.SAVED)) },
    Story("channel-permissions-long-name") {
        Page(page(INFO, GENERAL.copy(name = "a-channel-name-that-goes-on-well-past-the-phone-width")))
    },
    // The rows to it: Edit channel and Settings > Channels' sheet.
    Story("channel-edit-permissions") {
        ChannelEditScreen(Load.Ready(ChannelEditForm(GENERAL, canEdit = true, canPermissions = true)), ChannelEditActions(), onBack = {})
    },
    Story("channel-settings-row-permissions") {
        ChannelsScreen(
            ChannelsPageModel(Load.Ready(listOf(GENERAL, NEWS, LOUNGE)), ChannelRights(update = true), open = "c-general"),
            ChannelsPageActions(),
            onBack = {},
        )
    },
)

// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditActions
import app.semaphorechat.android.screens.ChannelEditForm
import app.semaphorechat.android.screens.ChannelEditScreen
import app.semaphorechat.android.screens.ChannelEdits
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelText
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageActions
import app.semaphorechat.android.screens.ChannelsPageModel
import app.semaphorechat.android.screens.ChannelsScreen
import app.semaphorechat.android.screens.CreateChannelActions
import app.semaphorechat.android.screens.CreateChannelModel
import app.semaphorechat.android.screens.CreateChannelSheet
import app.semaphorechat.android.screens.Load

/** Slowmode's options and helper as the app hands them to the screen. */
internal val SAMPLE_SLOWMODE_OPTIONS = listOf(
    0 to "Off",
    5 to "5 seconds",
    10 to "10 seconds",
    15 to "15 seconds",
    30 to "30 seconds",
    60 to "1 minute",
    120 to "2 minutes",
    300 to "5 minutes",
    600 to "10 minutes",
    900 to "15 minutes",
    1_800 to "30 minutes",
    3_600 to "1 hour",
    7_200 to "2 hours",
    21_600 to "6 hours",
)
internal const val SAMPLE_SLOWMODE_HELPER = "How long members wait between messages."

private val CHANNELS = listOf(
    ChannelAdminItem("c-general", "general", managePermissions = true),
    ChannelAdminItem("c-walks", "photo-walks", slowmodeSeconds = 30, slowmodeLabel = "30 seconds", managePermissions = true),
    ChannelAdminItem("c-gear", "gear-talk", managePermissions = true),
    ChannelAdminItem("c-mods", "mods-only", isPrivate = true, managePermissions = true),
    ChannelAdminItem("v-lounge", "Lounge", ChannelType.Voice),
    ChannelAdminItem("v-studio", "Studio session", ChannelType.Voice, isPrivate = true),
)

private val LONG_CHANNELS = CHANNELS + listOf(
    ChannelAdminItem(
        "c-long",
        "a-channel-name-that-goes-on-and-on-well-past-the-width-of-any-phone-screen",
        slowmodeSeconds = 21_600,
        slowmodeLabel = "6 hours",
    ),
    ChannelAdminItem("c-odd", "odd-slowmode", slowmodeSeconds = 45, slowmodeLabel = "45 seconds"),
) + (1..8).map { ChannelAdminItem("c-extra-$it", "extra-$it") }

private val ALL = ChannelRights(create = true, update = true, delete = true)

private fun page(channels: Load<List<ChannelAdminItem>> = Load.Ready(CHANNELS), rights: ChannelRights = ALL) =
    ChannelsPageModel(channels, rights)

@Composable
private fun Channels(model: ChannelsPageModel) = ChannelsScreen(model, ChannelsPageActions(), onBack = {})

@Composable
private fun Create(model: CreateChannelModel) = CreateChannelSheet(model, CreateChannelActions())

private val WALKS = CHANNELS[1]

/** A voice room on a server with the field; the choices and words are core's, typed out. */
private fun bitrateForm(kbps: Int?, canEdit: Boolean = true) = ChannelEditForm(
    CHANNELS[4].copy(voiceBitrateKbps = kbps),
    canEdit = canEdit,
    canDelete = canEdit,
    bitrateOptions = listOf<Pair<Int?, String>>(null to "Default") +
        listOf(8, 16, 32, 48, 64, 96, 128, 192, 256, 384).map { it to "$it kbps" },
    bitrateHelper = when (kbps) {
        null -> "Everyone sends their voice at the quality picked in their own Voice & video settings."
        else -> "Everyone in this channel sends their voice at this rate. Higher sounds better: each listener uses " +
            "up to about ${if (kbps > 256) 182 else 67} MB an hour for each person talking." +
            (if (kbps > 256) " At most about 256 kbps of voice is sent." else "") + " Changes apply right away."
    },
    bitrateLabel = "Bitrate",
)

private val EDIT = ChannelEditForm(
    WALKS,
    canEdit = true,
    canDelete = true,
    slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
    slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
)

@Composable
private fun Edit(form: ChannelEditForm?) = ChannelEditScreen(form?.let { Load.Ready(it) } ?: Load.Loading, ChannelEditActions(), onBack = {})

/** #1187: Settings > Channels, its row sheet, Create channel and Edit channel. */
val CHANNEL_SETTINGS_STORIES: List<Story> = listOf(
    Story("channel-settings") { Channels(page()) },
    Story("channel-settings-loading") { Channels(page(Load.Loading)) },
    Story("channel-settings-failed") { Channels(page(Load.Failed("The server didn't answer. Check your connection."))) },
    Story("channel-settings-empty") { Channels(page(Load.Ready(emptyList()))) },
    Story("channel-settings-long") { Channels(page(Load.Ready(LONG_CHANNELS))) },
    // Only DELETE_CHANNEL: no Create channel; general's row has no sheet.
    Story("channel-settings-delete-only") { Channels(page(rights = ChannelRights(delete = true))) },
    Story("channel-settings-row") { Channels(page().copy(open = "c-walks")) },
    Story("channel-settings-row-first") { Channels(page().copy(open = "c-general")) },
    Story("channel-settings-row-moving") { Channels(page().copy(open = "c-walks", moving = "c-walks")) },
    Story("channel-settings-row-move-failed") {
        Channels(page().copy(open = "c-walks", moveError = ChannelText.moveFailed("#photo-walks")))
    },
    Story("channel-settings-row-delete-only") { Channels(page(rights = ChannelRights(delete = true)).copy(open = "c-walks")) },
    Story("channel-settings-confirm") { Channels(page().copy(confirmDelete = WALKS)) },
    Story("channel-settings-deleting") { Channels(page().copy(confirmDelete = WALKS, deleting = true)) },
    Story("channel-settings-delete-failed") {
        Channels(page().copy(confirmDelete = WALKS, deleteError = ChannelText.DELETE_FAILED))
    },

    Story("channel-create") { Create(CreateChannelModel()) },
    Story("channel-create-voice-private") { Create(CreateChannelModel(name = "Late night", type = ChannelType.Voice, isPrivate = true)) },
    Story("channel-create-invalid") { Create(CreateChannelModel(name = " ", tried = true)) },
    Story("channel-create-busy") { Create(CreateChannelModel(name = "photo-walks", busy = true)) },
    Story("channel-create-failed") {
        Create(CreateChannelModel(name = "general", tried = true, error = "A channel with that name already exists. Pick another name."))
    },

    Story("channel-edit") { Edit(EDIT) },
    Story("channel-edit-loading") { Edit(null) },
    Story("channel-edit-edited") {
        Edit(EDIT.copy(draft = ChannelEdits("photo-walks-2027", 300), changes = 3))
    },
    Story("channel-edit-invalid") { Edit(EDIT.copy(draft = ChannelEdits("", 30), changes = 1, nameError = ChannelText.NAME_EMPTY)) },
    Story("channel-edit-saving") { Edit(EDIT.copy(draft = ChannelEdits("walks", 30), changes = 1, saving = true)) },
    Story("channel-edit-save-failed") {
        Edit(EDIT.copy(draft = ChannelEdits("walks", 30), changes = 1, saveError = ChannelText.SAVE_FAILED))
    },
    Story("channel-edit-flagged") { Edit(EDIT.copy(draft = ChannelEdits("walks", 30), changes = 1, flagged = true)) },
    Story("channel-edit-saved") { Edit(EDIT.copy(notice = ChannelText.SAVED)) },
    Story("channel-edit-voice") { Edit(ChannelEditForm(CHANNELS[4], canEdit = true, canDelete = true)) },
    Story("channel-edit-voice-bitrate-default") { Edit(bitrateForm(null)) },
    Story("channel-edit-voice-bitrate-set") { Edit(bitrateForm(64)) },
    Story("channel-edit-voice-bitrate-above-limit") { Edit(bitrateForm(384)) },
    Story("channel-edit-voice-bitrate-locked") { Edit(bitrateForm(64, canEdit = false)) },
    Story("channel-edit-delete-only") { Edit(EDIT.copy(canEdit = false)) },
    Story("channel-edit-general") {
        Edit(
            ChannelEditForm(
                CHANNELS[0],
                canEdit = true,
                canDelete = false,
                slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
                slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
            ),
        )
    },
    Story("channel-edit-long") {
        Edit(
            ChannelEditForm(
                LONG_CHANNELS[6],
                canEdit = true,
                canDelete = true,
                slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
                slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
            ),
        )
    },
    Story("channel-edit-delete") { Edit(EDIT.copy(confirmDelete = true)) },
    Story("channel-edit-deleting") { Edit(EDIT.copy(confirmDelete = true, deleting = true)) },
)

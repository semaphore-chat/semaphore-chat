// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditActions
import app.semaphorechat.android.screens.ChannelEditForm
import app.semaphorechat.android.screens.ChannelEditScreen
import app.semaphorechat.android.screens.ChannelMembersActions
import app.semaphorechat.android.screens.ChannelMembersModel
import app.semaphorechat.android.screens.ChannelMembersScreen
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageActions
import app.semaphorechat.android.screens.ChannelsPageModel
import app.semaphorechat.android.screens.ChannelsScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PrivateMembersText
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.PrivateChannelsModel
import app.semaphorechat.android.screens.PrivateChannelsScreen
import app.semaphorechat.android.screens.WebhookDraft
import app.semaphorechat.android.screens.WebhookItem
import app.semaphorechat.android.screens.WebhookSecret
import app.semaphorechat.android.screens.WebhookText
import app.semaphorechat.android.screens.WebhooksActions
import app.semaphorechat.android.screens.WebhooksModel
import app.semaphorechat.android.screens.WebhooksScreen

private val CHANNELS = listOf(
    ChannelAdminItem("c-general", "general", managePermissions = true),
    ChannelAdminItem("c-walks", "photo-walks", slowmodeSeconds = 30, slowmodeLabel = "30 seconds", managePermissions = true),
    ChannelAdminItem("c-mods", "mods-only", isPrivate = true, managePermissions = true),
    ChannelAdminItem("v-lounge", "Lounge", ChannelType.Voice),
    ChannelAdminItem("v-studio", "Studio session", ChannelType.Voice, isPrivate = true),
)

private val MODS = CHANNELS[2]
private val WALKS = CHANNELS[1]

private val PEOPLE = listOf(
    PersonRow("u-ada", "Ada Lovelace", "@ada"),
    PersonRow("u-grace", "Grace Hopper", "@grace"),
    PersonRow("u-linus", "linus"),
    PersonRow("u-margaret", "Margaret Hamilton", "@mham"),
    PersonRow("u-long", "Someone with a display name far too long for one line of any phone", "@a_very_long_username_indeed"),
)

private val MEMBERS = PEOPLE.take(2)
private val CANDIDATES = PEOPLE.drop(2)

@Composable
private fun Private(model: PrivateChannelsModel) = PrivateChannelsScreen(model, onOpen = {}, onRetry = {}, onBack = {})

private val MEMBERS_PAGE = ChannelMembersModel(MODS, Load.Ready(MEMBERS), Load.Ready(CANDIDATES))

@Composable
private fun Members(model: ChannelMembersModel) = ChannelMembersScreen(model, ChannelMembersActions(), onBack = {})

private val HOOKS = listOf(
    WebhookItem("w-ci", "CI builds", "Created Nov 10, 2026"),
    WebhookItem("w-rss", "Photo feed", "Created Oct 2, 2026"),
)

private val SECRET = WebhookSecret("w-new", "Deploys", "https://chat.example.org/api/webhooks/0b5c7c1e-4b0e-4a50-9a43-1f8e0c2d9a77/Zp3xQ9vR2mK8sT1wY6uB4nC7")

private val HOOKS_PAGE = WebhooksModel(WALKS, Load.Ready(HOOKS))

@Composable
private fun Webhooks(model: WebhooksModel) = WebhooksScreen(model, WebhooksActions(), onBack = {})

/** #1187, part 2: Settings > Private channels, a channel's Members and Webhooks, and the editor's rows to them. */
val CHANNEL_ACCESS_STORIES: List<Story> = listOf(
    Story("private-channels") { Private(PrivateChannelsModel(Load.Ready(CHANNELS))) },
    Story("private-channels-loading") { Private(PrivateChannelsModel()) },
    Story("private-channels-failed") { Private(PrivateChannelsModel(Load.Failed("The server didn't answer. Check your connection."))) },
    Story("private-channels-none") { Private(PrivateChannelsModel(Load.Ready(CHANNELS.filterNot { it.isPrivate }))) },
    Story("channel-members") { Members(MEMBERS_PAGE) },
    Story("channel-members-loading") { Members(ChannelMembersModel(MODS)) },
    Story("channel-members-failed") { Members(ChannelMembersModel(MODS, Load.Failed("The server didn't answer. Check your connection."))) },
    Story("channel-members-empty") { Members(ChannelMembersModel(MODS, Load.Ready(emptyList()), Load.Ready(PEOPLE))) },
    Story("channel-members-search") { Members(MEMBERS_PAGE.copy(query = "lin", candidates = Load.Ready(CANDIDATES.take(1)))) },
    Story("channel-members-no-match") { Members(MEMBERS_PAGE.copy(query = "zed", candidates = Load.Ready(emptyList()))) },
    Story("channel-members-all-in") { Members(MEMBERS_PAGE.copy(members = Load.Ready(PEOPLE), candidates = Load.Ready(emptyList()))) },
    Story("channel-members-community-loading") { Members(MEMBERS_PAGE.copy(candidates = Load.Loading)) },
    Story("channel-members-adding") { Members(MEMBERS_PAGE.copy(adding = setOf("u-linus"))) },
    Story("channel-members-add-failed") { Members(MEMBERS_PAGE.copy(addError = "User is not a member of this community")) },
    Story("channel-members-truncated") { Members(MEMBERS_PAGE.copy(truncated = true)) },
    Story("channel-members-truncated-no-match") {
        Members(MEMBERS_PAGE.copy(truncated = true, query = "zed", candidates = Load.Ready(emptyList())))
    },
    Story("channel-members-many") {
        Members(MEMBERS_PAGE.copy(candidates = Load.Ready((1..30).map { PersonRow("u-$it", "Member $it", "@member$it") })))
    },
    Story("channel-members-remove") { Members(MEMBERS_PAGE.copy(confirmRemove = MEMBERS[0])) },
    Story("channel-members-removing") { Members(MEMBERS_PAGE.copy(confirmRemove = MEMBERS[0], removing = true)) },
    Story("channel-members-remove-failed") { Members(MEMBERS_PAGE.copy(confirmRemove = MEMBERS[0], removeError = PrivateMembersText.REMOVE_FAILED)) },
    Story("channel-members-long") { Members(MEMBERS_PAGE.copy(channel = MODS.copy(name = "a-private-channel-name-that-goes-on-well-past-the-phone"), members = Load.Ready(PEOPLE))) },
    Story("community-settings-private-add-only") { Members(MEMBERS_PAGE.copy(canAdd = true, canRemove = false)) },
    Story("community-settings-private-remove-only") { Members(MEMBERS_PAGE.copy(canAdd = false, canRemove = true)) },
    Story("channel-webhooks") { Webhooks(HOOKS_PAGE) },
    Story("channel-webhooks-loading") { Webhooks(WebhooksModel(WALKS)) },
    Story("channel-webhooks-failed") { Webhooks(WebhooksModel(WALKS, Load.Failed("The server didn't answer. Check your connection."))) },
    Story("channel-webhooks-empty") { Webhooks(WebhooksModel(WALKS, Load.Ready(emptyList()))) },
    Story("channel-webhooks-name-error") { Webhooks(HOOKS_PAGE.copy(draft = WebhookDraft("", tried = true))) },
    Story("channel-webhooks-creating") { Webhooks(HOOKS_PAGE.copy(draft = WebhookDraft("Deploys", "https://example.com/bot.png"), creating = true)) },
    Story("channel-webhooks-create-failed") { Webhooks(HOOKS_PAGE.copy(draft = WebhookDraft("Deploys"), createError = WebhookText.CREATE_FAILED)) },
    Story("channel-webhooks-secret") { Webhooks(HOOKS_PAGE.copy(secret = SECRET)) },
    Story("channel-webhooks-secret-copied") { Webhooks(HOOKS_PAGE.copy(secret = SECRET.copy(copied = true))) },
    Story("channel-webhooks-close-unsaved") { Webhooks(HOOKS_PAGE.copy(secret = SECRET, confirmClose = true)) },
    Story("channel-webhooks-delete") { Webhooks(HOOKS_PAGE.copy(confirmDelete = HOOKS[0])) },
    Story("channel-webhooks-deleting") { Webhooks(HOOKS_PAGE.copy(confirmDelete = HOOKS[0], deleting = true)) },
    Story("channel-webhooks-delete-failed") { Webhooks(HOOKS_PAGE.copy(confirmDelete = HOOKS[0], deleteError = "Webhook not found")) },
    Story("channel-webhooks-long") {
        Webhooks(
            WebhooksModel(
                WALKS.copy(name = "a-channel-name-that-goes-on-well-past-the-phone"),
                Load.Ready(HOOKS + WebhookItem("w-long", "A webhook with a name that runs right up to the eighty character limit, yes", "Created Jan 1, 2026")),
            ),
        )
    },
    // The editor's rows: a private text channel shows both.
    Story("channel-edit-members-webhooks") {
        ChannelEditScreen(
            Load.Ready(
                ChannelEditForm(
                    MODS,
                    canEdit = true,
                    canDelete = true,
                    canMembers = true,
                    canWebhooks = true,
                    slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
                    slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
                ),
            ),
            ChannelEditActions(),
            onBack = {},
        )
    },
    // MANAGE_WEBHOOKS only: the fields locked, Webhooks open.
    Story("channel-edit-webhooks-only") {
        ChannelEditScreen(
            Load.Ready(
                ChannelEditForm(
                    WALKS,
                    canWebhooks = true,
                    slowmodeOptions = SAMPLE_SLOWMODE_OPTIONS,
                    slowmodeHelper = SAMPLE_SLOWMODE_HELPER,
                ),
            ),
            ChannelEditActions(),
            onBack = {},
        )
    },
    Story("channel-settings-webhooks-only") {
        ChannelsScreen(ChannelsPageModel(Load.Ready(CHANNELS), ChannelRights(webhooks = true)), ChannelsPageActions(), onBack = {})
    },
    Story("channel-settings-row-webhooks-only") {
        ChannelsScreen(ChannelsPageModel(Load.Ready(CHANNELS), ChannelRights(webhooks = true), open = "c-walks"), ChannelsPageActions(), onBack = {})
    },
    Story("channel-settings-row-all") {
        ChannelsScreen(
            ChannelsPageModel(Load.Ready(CHANNELS), ChannelRights(create = true, update = true, delete = true, addMembers = true, removeMembers = true, webhooks = true), open = "c-mods"),
            ChannelsPageActions(),
            onBack = {},
        )
    },
)

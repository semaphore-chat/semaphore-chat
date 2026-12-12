// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySettingsListScreen
import app.semaphorechat.android.screens.InviteExpiry
import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.InviteLinkState
import app.semaphorechat.android.screens.InviteMaxUses
import app.semaphorechat.android.screens.InviteOptions
import app.semaphorechat.android.screens.InviteSheet
import app.semaphorechat.android.screens.InviteSheetActions
import app.semaphorechat.android.screens.InviteSheetModel
import app.semaphorechat.android.screens.InvitesPageActions
import app.semaphorechat.android.screens.InvitesPageModel
import app.semaphorechat.android.screens.InvitesScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.inviteRow
import java.time.ZoneOffset

private const val LUMEN = "Lumen Studio"
private const val LONG = "The Extremely Long Community Name That Never Ends, Really"
private const val LINK = "https://chat.lumen.example/#/join/aB3x9Q"

/** Friday 15 January 2027, 08:00 UTC. */
private const val NOW = 1_800_000_000_000L
private const val DAY = 24 * 60 * 60 * 1000L

private fun item(
    code: String,
    uses: Int = 0,
    maxUses: Int? = 10,
    createdDaysAgo: Int = 1,
    lifetimeDays: Int? = 7,
    disabled: Boolean = false,
    by: String? = "Ada Moreno",
    deletable: Boolean = true,
): InviteItem {
    val created = NOW - createdDaysAgo * DAY
    return InviteItem(code, uses, maxUses, lifetimeDays?.let { created + it * DAY }, disabled, created, by, deletable = deletable)
}

private val ITEMS = listOf(
    item("aB3x9Q", uses = 2),
    item("fr33Pass", uses = 14, maxUses = null, lifetimeDays = null, by = "Kai"),
    item("oldLink", uses = 1, maxUses = 5, createdDaysAgo = 12, lifetimeDays = 1, by = null),
    item("fullUp", uses = 3, maxUses = 3, deletable = false, by = "Kai"),
    item("paused", disabled = true, lifetimeDays = 30),
)

private fun rows(items: List<InviteItem> = ITEMS) = items.map { inviteRow(it, "https://chat.lumen.example/#/join/${it.code}", NOW, ZoneOffset.UTC) }

private val READY = InviteLinkState.Ready("aB3x9Q", LINK, InviteOptions())

@Composable
private fun Sheet(model: InviteSheetModel) = InviteSheet(open = true, model = model, actions = InviteSheetActions(), onClose = {})

@Composable
private fun Invites(model: InvitesPageModel) = InvitesScreen(model, InvitesPageActions(), onBack = {})

val COMMUNITY_SETTINGS_STORIES: List<Story> = listOf(
    // Invite people.
    Story("invite-sheet-making") { Sheet(InviteSheetModel(LUMEN)) },
    Story("invite-sheet") { Sheet(InviteSheetModel(LUMEN, link = READY)) },
    Story("invite-sheet-changed") {
        Sheet(InviteSheetModel(LUMEN, options = InviteOptions(InviteExpiry.Never, InviteMaxUses.NoLimit), link = READY))
    },
    Story("invite-sheet-making-new") {
        Sheet(InviteSheetModel(LUMEN, options = InviteOptions(InviteExpiry.Day), link = READY, making = true))
    },
    Story("invite-sheet-new-failed") {
        Sheet(InviteSheetModel(LUMEN, options = InviteOptions(InviteExpiry.Day), link = READY, error = "You need the Create invites permission."))
    },
    Story("invite-sheet-failed") {
        Sheet(InviteSheetModel(LUMEN, link = InviteLinkState.Failed("You need the Create invites permission.")))
    },
    Story("invite-sheet-no-link") { Sheet(InviteSheetModel(LUMEN, link = READY.copy(link = null))) },
    Story("invite-sheet-long-name") {
        Sheet(InviteSheetModel(LONG, link = READY.copy(link = "https://a-very-long-server-name.chat.example.org/#/join/aB3x9QzzK")))
    },
    // The settings list.
    Story("community-settings-list") { CommunitySettingsListScreen(LUMEN, listOf(CommunitySection.Invites), onOpen = {}, onBack = {}) },
    Story("community-settings-list-loading") { CommunitySettingsListScreen(LUMEN, null, onOpen = {}, onBack = {}) },
    Story("community-settings-list-long-name") { CommunitySettingsListScreen(LONG, listOf(CommunitySection.Invites), onOpen = {}, onBack = {}) },
    // Invites.
    Story("community-invites") { Invites(InvitesPageModel(Load.Ready(rows()))) },
    Story("community-invites-loading") { Invites(InvitesPageModel()) },
    Story("community-invites-empty") { Invites(InvitesPageModel(Load.Ready(emptyList()))) },
    Story("community-invites-failed") { Invites(InvitesPageModel(Load.Failed("The server didn't answer. Check your connection."))) },
    Story("community-invites-row") { Invites(InvitesPageModel(Load.Ready(rows()), open = rows()[0])) },
    Story("community-invites-row-not-deletable") { Invites(InvitesPageModel(Load.Ready(rows()), open = rows()[3])) },
    Story("community-invites-confirm") { Invites(InvitesPageModel(Load.Ready(rows()), confirmDelete = rows()[0])) },
    Story("community-invites-deleting") { Invites(InvitesPageModel(Load.Ready(rows()), confirmDelete = rows()[0], deleting = true)) },
    Story("community-invites-delete-failed") {
        Invites(InvitesPageModel(Load.Ready(rows()), confirmDelete = rows()[0], deleteError = "Couldn't delete the invite: Service Unavailable"))
    },
    Story("community-invites-long") {
        Invites(
            InvitesPageModel(
                Load.Ready(
                    rows(
                        List(12) { i ->
                            item(
                                "code${i}xYzQQwithAVeryLongCodeIndeed",
                                uses = i,
                                maxUses = 50,
                                by = "Someone With A Very Long Display Name $i",
                            )
                        },
                    ),
                ),
            ),
        )
    },
)

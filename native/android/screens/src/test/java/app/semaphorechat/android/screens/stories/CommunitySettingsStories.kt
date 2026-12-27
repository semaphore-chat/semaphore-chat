// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import app.semaphorechat.android.kit.stories.STORY_SIZES
import app.semaphorechat.android.kit.stories.WIDE_STORY_SIZES
import app.semaphorechat.android.screens.CustomLinkCardState
import app.semaphorechat.android.screens.CustomLinkModel
import app.semaphorechat.android.screens.CustomLinkWords
import app.semaphorechat.android.screens.LinkNameSheet
import app.semaphorechat.android.screens.LinkTurnOffQuestion
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySettingsListScreen
import app.semaphorechat.android.screens.DeleteCommunityModel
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
import app.semaphorechat.android.screens.OverviewActions
import app.semaphorechat.android.screens.OverviewDraft
import app.semaphorechat.android.screens.OverviewField
import app.semaphorechat.android.screens.OverviewForm
import app.semaphorechat.android.screens.OverviewScreen
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.PictureState
import app.semaphorechat.android.screens.InviteStatus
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

private val STATUSES = mapOf("oldLink" to InviteStatus.Expired, "fullUp" to InviteStatus.UsedUp, "paused" to InviteStatus.Disabled)

private fun rows(items: List<InviteItem> = ITEMS) = items.map {
    inviteRow(it, STATUSES[it.code] ?: InviteStatus.Active, "https://chat.lumen.example/#/join/${it.code}", NOW, ZoneOffset.UTC)
}

private val READY = InviteLinkState.Ready("aB3x9Q", LINK, InviteOptions())

private val OVERVIEW = OverviewForm(
    id = "c-lumen",
    name = LUMEN,
    draft = OverviewDraft(LUMEN, "Photographers, lens nerds and light chasers. Weekly photo walks."),
    canEdit = true,
    canDelete = true,
    icon = PictureState(saved = true),
    banner = PictureState(saved = true),
    iconFileId = "f-icon",
    bannerFileId = "f-banner",
)

@Composable
private fun Overview(form: OverviewForm?) = OverviewScreen(form?.let { Load.Ready(it) } ?: Load.Loading, OverviewActions(), onBack = {})

@Composable
private fun Sheet(model: InviteSheetModel) = InviteSheet(open = true, model = model, actions = InviteSheetActions(), onClose = {})

@Composable
private fun Invites(model: InvitesPageModel) = InvitesScreen(model, InvitesPageActions(), onBack = {})

// ----- the custom link ---------------------------------------------------------------------------

/** Core's words (`custom_link_words` and the sentences beside it), as a story needs them. */
private val LINK_WORDS = CustomLinkWords(
    title = "Custom link",
    loading = "Loading the custom link",
    loadFailed = "Couldn't load the custom link.",
    set = "Set a custom link",
    changeTitle = "Change the custom link",
    field = "Link name",
    example = "our-name",
    helper = "3 to 32 characters: letters, numbers and hyphens.",
    save = "Save link",
    copy = "Copy link",
    turnOffTitle = "Turn off the custom link?",
    turnOff = "Turn off link",
)

private const val NOTE_OPEN = "Anyone who knows or guesses this link can join this community, including people new to this server."
private const val NOTE_INVITE_ONLY = "Anyone with an account on this server who knows or guesses this link can join this community. People without an account still need an invite link."
private const val BASE = "https://chat.lumen.example/#/join/"

private fun linkOn(name: String = "lumen", canEdit: Boolean = true, note: String = NOTE_OPEN) =
    CustomLinkCardState.Shown(name, BASE + name, "1,204 joined with this link", note, canEdit)

private val LINK_OFF = CustomLinkCardState.Shown(null, null, "", NOTE_INVITE_ONLY, true)

private fun nameSheet(name: String, changing: Boolean = false, error: String? = null, failed: String? = null, saving: Boolean = false) =
    LinkNameSheet(
        changing = changing,
        name = name,
        preview = BASE + name.ifEmpty { "our-name" },
        error = error,
        warning = if (changing) "\u201clumen\u201d stops working at once, and another community can take it." else null,
        failed = failed,
        saving = saving,
        sending = saving,
        canSave = name.isNotEmpty() && name != "lumen",
    )

private val TURN_OFF_TEXT = "\u201clumen\u201d stops working at once, and another community can take the name. People who joined with it stay."

/** A phone and a tablet. */
private val LINK_SIZES = STORY_SIZES.take(1) + WIDE_STORY_SIZES.filter { it.name == "tablet" }

private fun linkStory(id: String, card: CustomLinkCardState, sheet: LinkNameSheet? = null, turnOff: LinkTurnOffQuestion? = null) =
    Story("community-custom-link-$id", LINK_SIZES) {
        Invites(InvitesPageModel(Load.Ready(rows()), custom = CustomLinkModel(LINK_WORDS, card, sheet, turnOff)))
    }

/** Android's largest font size. */
@Composable
private fun LargestFont(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
}

private val CUSTOM_LINK_STORIES = listOf(
    linkStory("loading", CustomLinkCardState.Loading),
    linkStory("failed", CustomLinkCardState.Failed),
    linkStory("off", LINK_OFF),
    linkStory("on", linkOn()),
    linkStory("on-invite-only", linkOn(canEdit = false, note = NOTE_INVITE_ONLY)),
    linkStory("on-long", linkOn("a-thirty-two-character-link-name")),
    // Removed by an admin, or a server without it, for someone who can't set one: no card.
    linkStory("hidden", CustomLinkCardState.Hidden),
    linkStory("set", LINK_OFF, nameSheet("")),
    linkStory("set-saving", LINK_OFF, nameSheet("lumen-lab", saving = true)),
    linkStory("set-taken", LINK_OFF, nameSheet("gaming", error = "That name is taken. Try another.")),
    linkStory("set-characters", LINK_OFF, nameSheet("lumen lab", error = "Use only letters, numbers and hyphens.")),
    linkStory("set-server-error", LINK_OFF, nameSheet("lumen-lab", failed = "Couldn't save the link. Try again.")),
    linkStory("change", linkOn(), nameSheet("lumen", changing = true)),
    linkStory("turn-off", linkOn(), turnOff = LinkTurnOffQuestion(TURN_OFF_TEXT)),
    linkStory("turn-off-busy", linkOn(), turnOff = LinkTurnOffQuestion(TURN_OFF_TEXT, busy = true)),
    linkStory("turn-off-failed", linkOn(), turnOff = LinkTurnOffQuestion(TURN_OFF_TEXT, error = "Couldn't turn off the link. Try again.")),
    Story("community-custom-link-large-text") {
        LargestFont { Invites(InvitesPageModel(Load.Ready(rows()), custom = CustomLinkModel(LINK_WORDS, linkOn()))) }
    },
    Story("community-custom-link-change-large-text") {
        LargestFont {
            Invites(InvitesPageModel(Load.Ready(rows()), custom = CustomLinkModel(LINK_WORDS, linkOn(), nameSheet("lumen", changing = true))))
        }
    },
)

val COMMUNITY_SETTINGS_STORIES: List<Story> = listOf<Story>(
    Story("screen-community-settings-wide", ALL_STORY_SIZES) {
        WideSettings(
            list = { CommunitySettingsListScreen(LUMEN, CommunitySection.entries, onOpen = {}, onBack = {}, selected = CommunitySection.Overview) },
            content = { Overview(OVERVIEW) },
        )
    },
    // A row's sheet over the whole window, not inside the page's pane.
    Story("screen-community-settings-wide-sheet", ALL_STORY_SIZES) {
        WideSettings(
            list = { CommunitySettingsListScreen(LUMEN, CommunitySection.entries, onOpen = {}, onBack = {}, selected = CommunitySection.Invites) },
            content = { Invites(InvitesPageModel(Load.Ready(rows()), open = rows()[0])) },
        )
    },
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
    Story("community-settings-list") { CommunitySettingsListScreen(LUMEN, CommunitySection.entries, onOpen = {}, onBack = {}) },
    Story("community-settings-list-invites-only") { CommunitySettingsListScreen(LUMEN, listOf(CommunitySection.Invites), onOpen = {}, onBack = {}) },
    Story("community-settings-list-loading") { CommunitySettingsListScreen(LUMEN, null, onOpen = {}, onBack = {}) },
    Story("community-settings-list-long-name") { CommunitySettingsListScreen(LONG, CommunitySection.entries, onOpen = {}, onBack = {}) },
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
    Story("community-overview") { Overview(OVERVIEW) },
    Story("community-overview-loading") { Overview(null) },
    Story("community-overview-failed") { OverviewScreen(Load.Failed("The server didn't answer. Check your connection."), OverviewActions(), onBack = {}) },
    Story("community-overview-no-pictures") { Overview(OVERVIEW.copy(iconFileId = null, bannerFileId = null, icon = PictureState(), banner = PictureState())) },
    Story("community-overview-edited") {
        Overview(
            OVERVIEW.copy(
                draft = OverviewDraft("Lumen Lab", OVERVIEW.draft.description),
                icon = PictureState(PictureKind.Replace, saved = true, fileName = "lumen-lab-icon.png"),
                banner = PictureState(PictureKind.Remove, saved = true),
                dirty = true,
                changes = 3,
            ),
        )
    },
    Story("community-overview-invalid") {
        Overview(OVERVIEW.copy(draft = OverviewDraft("", ""), errors = mapOf(OverviewField.Name to "Community name is required"), dirty = true, changes = 1))
    },
    Story("community-overview-uploading") {
        Overview(OVERVIEW.copy(icon = PictureState(PictureKind.Replace, saved = true, fileName = "icon.png"), dirty = true, changes = 1, saving = true, uploading = OverviewText.uploading("icon.png", 420_000, 1_000_000)))
    },
    Story("community-overview-save-failed") {
        Overview(OVERVIEW.copy(draft = OverviewDraft("Lumen Lab", ""), dirty = true, changes = 2, saveError = "Couldn't save the changes. Try again."))
    },
    Story("community-overview-flagged") { Overview(OVERVIEW.copy(draft = OverviewDraft("Lumen Lab", ""), dirty = true, changes = 2, flagged = true)) },
    Story("community-overview-saved") { Overview(OVERVIEW.copy(notice = OverviewText.SAVED)) },
    Story("community-overview-picture-refused") { Overview(OVERVIEW.copy(bannerProblem = "Pick an image of 10 MB or less.")) },
    Story("community-overview-delete-only") { Overview(OVERVIEW.copy(canEdit = false)) },
    Story("community-overview-edit-only") { Overview(OVERVIEW.copy(canDelete = false)) },
    Story("community-overview-long") {
        Overview(OVERVIEW.copy(name = LONG, draft = OverviewDraft(LONG, "A".repeat(120) + " " + "words ".repeat(60))))
    },
    Story("community-overview-delete") { Overview(OVERVIEW.copy(delete = DeleteCommunityModel())) },
    Story("community-overview-delete-typed") { Overview(OVERVIEW.copy(delete = DeleteCommunityModel(typed = LUMEN))) },
    Story("community-overview-deleting") { Overview(OVERVIEW.copy(delete = DeleteCommunityModel(typed = LUMEN, busy = true))) },
    Story("community-overview-delete-failed") {
        Overview(OVERVIEW.copy(delete = DeleteCommunityModel(typed = LUMEN, error = "Couldn't delete the community. Try again.")))
    },
) + CUSTOM_LINK_STORIES

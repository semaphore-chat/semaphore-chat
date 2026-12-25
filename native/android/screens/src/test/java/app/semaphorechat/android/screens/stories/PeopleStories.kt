// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.DmDetailsActions
import app.semaphorechat.android.screens.DmDetailsModel
import app.semaphorechat.android.screens.DmDetailsSheet
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.DmItem
import app.semaphorechat.android.screens.DmMember
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.InboxActions
import app.semaphorechat.android.screens.InboxCounts
import app.semaphorechat.android.screens.InboxModel
import app.semaphorechat.android.screens.InboxScreen
import app.semaphorechat.android.screens.LeaveGroupDialog
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PeoplePickerActions
import app.semaphorechat.android.screens.PeoplePickerModel
import app.semaphorechat.android.screens.PeoplePickerSheet
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.PickPerson
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.SearchStatus

/** Friday 18 September 2026, 20:30 UTC. */
private const val NOW = 1_789_763_400_000L
private const val MINUTE = 60_000L

private val FORMAT = ChatFormat.fixed(NOW)
private val none: () -> Unit = {}
private val ignore: (String) -> Unit = {}

private val COMMUNITIES = Load.Ready(
    listOf(CommunitySummary("c-couch", "Couch Co-op", unread = true), CommunitySummary("c-lumen", "Lumen Studio")),
)

private val PRIYA = DmPerson("u-priya", "Priya Raman")
private val SAM = DmPerson("u-sam", "Sam")
private val NOOR = DmPerson("u-noor", "Noor")
private val DIEGO = DmPerson("u-diego", "Diego")

private val INBOX = InboxModel(
    counts = InboxCounts(directMessages = 2),
    dms = Load.Ready(
        listOf(
            DmItem("dm-priya", "Priya Raman", false, listOf(PRIYA), "See you at the shoot tomorrow!", NOW - 3 * MINUTE, unread = 2, online = true),
            DmItem("dm-launch", "Launch crew 🚀", true, listOf(SAM, NOOR, DIEGO), "Sam: Signed off. Ship it.", NOW - 70 * MINUTE),
        ),
    ),
    mentions = Load.Ready(emptyList()),
)

@Composable
private fun Under() = InboxScreen(COMMUNITIES, INBOX, FORMAT, InboxActions(), false, "", ignore, ignore, none, none)

@Composable
private fun UnderGroupChat() = ChatScreen(
    ChatHeaderModel("Launch crew 🚀", dm = DmHeaderModel(isGroup = true, people = listOf(SAM, NOOR, DIEGO))),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

private fun pick(id: String, name: String, username: String = name.lowercase().replace(' ', '.')) = PickPerson(id, name, username)

private val FOUND = listOf(
    pick("u-priya", "Priya Raman", "priya"),
    pick("u-sam", "Sam", "sam"),
    pick("u-noor", "Noor", "noor"),
    pick("u-diego", "Diego", "diego"),
    pick("u-grace", "gracie", "gracie"),
)

private const val LONG = "Someone With A Name Long Enough To Never Fit On One Phone Row"
private val LONG_FOUND = listOf(pick("u-long", LONG, "someone.with.a.very.long.username.indeed")) + FOUND

private val MANY = listOf(
    pick("u-1", "Priya Raman"), pick("u-2", "Sam"), pick("u-3", "Noor"), pick("u-4", "Diego"),
    pick("u-5", "gracie"), pick("u-6", LONG), pick("u-7", "Mae"), pick("u-8", "Ivan"),
)

private fun ready(query: String, people: List<PickPerson> = FOUND, selected: List<PickPerson> = emptyList()) =
    PeoplePickerModel(query = query, status = SearchStatus.Ready, people = people, selected = selected)

@Composable
private fun Picker(model: PeoplePickerModel, mode: PickerMode = PickerMode.NewMessage) {
    Under()
    PeoplePickerSheet(open = true, mode = mode, model = model, actions = PeoplePickerActions())
}

private val MEMBERS = listOf(
    DmMember("u-sam", "Sam", "sam"),
    DmMember("u-noor", "Noor", "noor"),
    DmMember("u-diego", "Diego", "diego"),
    DmMember("u-me", "Alex", "alex", you = true),
)

private val GROUP = DmDetailsModel("Launch crew 🚀", isGroup = true, members = MEMBERS)

@Composable
private fun Details(model: DmDetailsModel, phase: LeavePhase = LeavePhase.Idle) {
    UnderGroupChat()
    // As the app opens it: with Search messages (#1171).
    DmDetailsSheet(open = true, model = model, actions = DmDetailsActions(onSearch = {}))
    LeaveGroupDialog(phase, model.name, onConfirm = none, onCancel = none)
}

val PEOPLE_STORIES: List<Story> = listOf(
    Story("screen-newmsg-idle") { Picker(PeoplePickerModel()) },
    Story("screen-newmsg-loading") { Picker(PeoplePickerModel(query = "pri", status = SearchStatus.Loading)) },
    Story("screen-newmsg-results") { Picker(ready("a")) },
    Story("screen-newmsg-one-picked") { Picker(ready("a", selected = listOf(FOUND[0]))) },
    Story("screen-newmsg-group-picked") { Picker(ready("a", selected = listOf(FOUND[0], FOUND[1]))) },
    Story("screen-newmsg-group-named") {
        Picker(ready("a", selected = listOf(FOUND[0], FOUND[1])).copy(groupName = "Launch crew for the Friday shoot and everything after it"))
    },
    Story("screen-newmsg-many-picked") { Picker(ready("a", people = LONG_FOUND, selected = LONG_FOUND.take(3) + MANY)) },
    Story("screen-newmsg-long") { Picker(ready("some", people = LONG_FOUND, selected = listOf(LONG_FOUND[0]))) },
    Story("screen-newmsg-empty") { Picker(PeoplePickerModel(query = "zzz", status = SearchStatus.Ready)) },
    Story("screen-newmsg-error") { Picker(PeoplePickerModel(query = "pri", status = SearchStatus.Error)) },
    Story("screen-newmsg-creating") { Picker(ready("a", selected = listOf(FOUND[0], FOUND[1])).copy(submitting = true)) },
    Story("screen-newmsg-create-failed") {
        Picker(ready("a", selected = listOf(FOUND[0], FOUND[1])).copy(error = PeopleText.CREATE_FAILED))
    },
    Story("screen-addpeople-idle") { Picker(PeoplePickerModel(), PickerMode.AddPeople) },
    Story("screen-addpeople-picked") { Picker(ready("a", selected = listOf(FOUND[3])), PickerMode.AddPeople) },
    // Priya and Sam have pictures, Noor's is loading and Diego's fails: both keep their initials.
    Story("screen-addpeople-pictures") {
        val pictures = mapOf("u-priya" to "avatar-warm-priya", "u-sam" to "avatar-sam", "u-noor" to "slow-noor", "u-diego" to "broken-diego")
        WithImages { Picker(ready("a", people = FOUND.map { it.copy(avatarFileId = pictures[it.id]) }), PickerMode.AddPeople) }
    },
    Story("screen-dm-details-group") { Details(GROUP) },
    // H3: online (one of them idle) and offline, each headed.
    Story("screen-dm-details-group-presence") {
        Details(
            GROUP.copy(
                members = MEMBERS.map { it.copy(online = it.id != "u-diego" && it.id != "u-noor", idle = it.id == "u-sam") },
            ),
        )
    },
    Story("screen-dm-details-group-long") {
        Details(
            DmDetailsModel(
                "Launch crew 🚀",
                isGroup = true,
                members = listOf(DmMember("u-long", LONG, "someone.with.a.very.long.username.indeed")) + MANY.map { DmMember(it.id, it.name, it.username) } +
                    DmMember("u-me", "Alex", "alex", you = true),
            ),
        )
    },
    Story("screen-dm-details-online") {
        Details(DmDetailsModel("Priya Raman", isGroup = false, members = listOf(DmMember("u-priya", "Priya Raman", "priya", online = true), DmMember("u-me", "Alex", "alex", you = true, online = true)), online = true))
    },
    Story("screen-dm-details-offline") {
        Details(DmDetailsModel("Priya Raman", isGroup = false, members = listOf(DmMember("u-priya", "Priya Raman", "priya", online = false), DmMember("u-me", "Alex", "alex", you = true, online = true)), online = false))
    },
    Story("screen-dm-leave-confirm") { Details(GROUP, LeavePhase.Confirming) },
    Story("screen-dm-leave-working") { Details(GROUP, LeavePhase.Working) },
    Story("screen-dm-leave-failed") { Details(GROUP, LeavePhase.Failed(PeopleText.LEAVE_FAILED)) },
)

/** A group's members beside its chat at Wide, and the details sheet below. */
internal val PANEL_DM_STORIES: List<Story> = listOf(
    Story("screen-panel-dm-group", ALL_STORY_SIZES) {
        val wide = LocalWidthRange.current == WidthRange.Wide
        WideInbox(selectedDmId = WIDE_DM, phonePane = PhonePane.Centre, right = if (wide) ({ PanelDetails(true) }) else null, rightLabel = PeopleText.DETAILS) {
            UnderGroupChat()
        }
        if (!wide) PanelDetails(false)
    },
)

@Composable
private fun PanelDetails(inPanel: Boolean) =
    DmDetailsSheet(open = true, model = GROUP, actions = DmDetailsActions(onSearch = {}), inPanel = inPanel)

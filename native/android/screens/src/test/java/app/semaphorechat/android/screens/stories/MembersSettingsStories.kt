// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberAdminRow
import app.semaphorechat.android.screens.MemberSearch
import app.semaphorechat.android.screens.MembersPageActions
import app.semaphorechat.android.screens.MembersPageModel
import app.semaphorechat.android.screens.MembersSettingsScreen
import app.semaphorechat.android.screens.MentionGroupActions
import app.semaphorechat.android.screens.MentionGroupForm
import app.semaphorechat.android.screens.MentionGroupItem
import app.semaphorechat.android.screens.MentionGroupRights
import app.semaphorechat.android.screens.MentionGroupScreen
import app.semaphorechat.android.screens.MentionGroupText
import app.semaphorechat.android.screens.MentionGroupsPageActions
import app.semaphorechat.android.screens.MentionGroupsPageModel
import app.semaphorechat.android.screens.MentionGroupsScreen
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.groupCandidates
import java.time.ZoneOffset

/** Friday 15 January 2027, 08:00 UTC. */
private const val JOINED = 1_800_000_000_000L
private const val DAY = 24 * 60 * 60 * 1000L
private const val OFFLINE = "The server didn't answer. Check your connection."

private val ME = PersonRow("me", "Mara Lind", "@mara")
private val ADA = PersonRow("ada", "Ada Moreno", "@ada")
private val KAI = PersonRow("kai", "kai")
private val PRI = PersonRow("pri", "Priya Raman", "@priya")
private val MARCUS = PersonRow("marcus", "Marcus Chen", "@marcus")
private val LONG = PersonRow("long", "Someone With A Very Long Display Name Indeed", "@someone_with_a_very_long_username")

private val MEMBERS = listOf(
    MemberAdminRow(ME, "Owner", JOINED - 400 * DAY, me = true),
    MemberAdminRow(ADA, "Moderator", JOINED - 120 * DAY),
    MemberAdminRow(MARCUS, "Moderator", JOINED - 90 * DAY),
    MemberAdminRow(PRI, null, JOINED - 30 * DAY),
    MemberAdminRow(KAI, null, JOINED - DAY),
    MemberAdminRow(LONG, "A Role With A Rather Long Name", JOINED),
)

private val MANY = List(40) { i -> MemberAdminRow(PersonRow("m$i", "Member $i", "@member$i"), if (i % 5 == 0) "Regular" else null, JOINED - i * DAY) }

private val FULL = MembersPageModel(Load.Ready(MEMBERS), canAdd = true, canModerate = true)
private val FOUND = MemberSearch("pri", Load.Ready(listOf(PersonRow("prim", "Prim Rose", "@prim"), PRI, PersonRow("prius", "prius"))))

@Composable
private fun Members(model: MembersPageModel) = MembersSettingsScreen(model, MembersPageActions(), onBack = {}, zone = ZoneOffset.UTC)

private val GROUPS = listOf(
    MentionGroupItem("g1", "designers", 4),
    MentionGroupItem("g2", "mods", 2),
    MentionGroupItem("g3", "photo-walk_crew", 1),
    MentionGroupItem("g4", "new", 0),
)

private val ALL_RIGHTS = MentionGroupRights(create = true, rename = true, members = true, delete = true)

@Composable
private fun Groups(model: MentionGroupsPageModel) = MentionGroupsScreen(model, MentionGroupsPageActions(), onBack = {})

private val COMMUNITY = MEMBERS.map { it.person }

private fun form(
    groupId: String? = "g1",
    name: String = "designers",
    selected: Set<String> = setOf("ada", "pri"),
    query: String = "",
    community: List<PersonRow> = COMMUNITY,
    rights: MentionGroupRights = ALL_RIGHTS,
    changes: Int = 0,
) = MentionGroupForm(
    groupId = groupId,
    savedName = if (groupId == null) "" else "designers",
    name = name,
    selected = selected,
    query = query,
    people = Load.Ready(groupCandidates(community, emptyList(), query)),
    noMembers = community.isEmpty(),
    canRename = if (groupId == null) rights.create else rights.rename,
    canPick = if (groupId == null) rights.create else rights.members,
    canDelete = groupId != null && rights.delete,
    changes = changes,
)

@Composable
private fun Group(form: MentionGroupForm) = MentionGroupScreen(Load.Ready(form), MentionGroupActions(), onBack = {})

val MEMBERS_SETTINGS_STORIES: List<Story> = listOf(
    // Settings > Members.
    Story("members-settings") { Members(FULL) },
    Story("members-settings-loading") { Members(MembersPageModel(canAdd = true, canModerate = true)) },
    Story("members-settings-failed") { Members(MembersPageModel(Load.Failed(OFFLINE), canAdd = true)) },
    Story("members-settings-empty") { Members(MembersPageModel(Load.Ready(emptyList()), canAdd = true)) },
    Story("members-settings-moderate-only") { Members(FULL.copy(canAdd = false)) },
    Story("members-settings-add-only") { Members(FULL.copy(canModerate = false)) },
    Story("members-settings-roles-only") { Members(FULL.copy(canAdd = false, canModerate = false, canAssignRoles = true)) },
    Story("members-settings-long") { Members(FULL.copy(members = Load.Ready(MEMBERS + MANY), truncated = true)) },
    Story("members-settings-filtered") { Members(FULL.copy(filter = "ma")) },
    Story("members-settings-filter-no-match") { Members(FULL.copy(filter = "zed")) },
    Story("members-settings-searching") { Members(FULL.copy(search = MemberSearch("pri", Load.Loading))) },
    Story("members-settings-found") { Members(FULL.copy(search = FOUND)) },
    Story("members-settings-adding") { Members(FULL.copy(search = FOUND, adding = setOf("prim"))) },
    Story("members-settings-added") { Members(FULL.copy(search = FOUND, added = setOf("prim"))) },
    Story("members-settings-no-users") { Members(FULL.copy(search = MemberSearch("zzz", Load.Ready(emptyList())))) },
    Story("members-settings-search-failed") {
        Members(FULL.copy(search = MemberSearch("pri", Load.Failed("You can only search within your own communities"))))
    },
    Story("members-settings-add-failed") {
        Members(FULL.copy(search = FOUND, addError = "User is already a member of this community"))
    },
    // Settings > Mention groups.
    Story("mention-groups") { Groups(MentionGroupsPageModel(Load.Ready(GROUPS), ALL_RIGHTS)) },
    Story("mention-groups-loading") { Groups(MentionGroupsPageModel(rights = ALL_RIGHTS)) },
    Story("mention-groups-failed") { Groups(MentionGroupsPageModel(Load.Failed(OFFLINE), ALL_RIGHTS)) },
    Story("mention-groups-empty") { Groups(MentionGroupsPageModel(Load.Ready(emptyList()), ALL_RIGHTS)) },
    Story("mention-groups-no-create") { Groups(MentionGroupsPageModel(Load.Ready(GROUPS), MentionGroupRights(members = true))) },
    Story("mention-groups-long") {
        Groups(
            MentionGroupsPageModel(
                Load.Ready(GROUPS + List(15) { i -> MentionGroupItem("x$i", "a_rather_long_group_name_number_$i", i * 7) }),
                ALL_RIGHTS,
            ),
        )
    },
    // A group's editor.
    Story("mention-group-edit") { Group(form()) },
    Story("mention-group-edit-loading") { MentionGroupScreen(Load.Loading, MentionGroupActions(), onBack = {}) },
    Story("mention-group-edit-failed") { MentionGroupScreen(Load.Failed("Alias group not found"), MentionGroupActions(), onBack = {}) },
    Story("mention-group-edit-edited") { Group(form(name = "design-team", selected = setOf("ada", "pri", "kai"), changes = 2)) },
    Story("mention-group-edit-invalid") {
        Group(form(name = "design team", changes = 1).copy(nameError = MentionGroupText.NAME_CHARACTERS))
    },
    Story("mention-group-edit-saving") { Group(form(selected = setOf("ada"), changes = 1).copy(saving = true)) },
    Story("mention-group-edit-save-failed") {
        Group(form(selected = setOf("ada"), changes = 1).copy(saveError = "Forbidden resource"))
    },
    Story("mention-group-edit-flagged") { Group(form(selected = setOf("ada"), changes = 1).copy(flagged = true)) },
    Story("mention-group-edit-members-only") { Group(form(rights = MentionGroupRights(members = true))) },
    Story("mention-group-edit-read-only") { Group(form(rights = MentionGroupRights(delete = true))) },
    Story("mention-group-edit-search") { Group(form(query = "mo")) },
    Story("mention-group-edit-no-match") { Group(form(query = "zed")) },
    Story("mention-group-edit-long") {
        Group(form(community = COMMUNITY + MANY.map { it.person }, selected = MANY.take(12).map { it.person.id }.toSet()).copy(truncated = true))
    },
    Story("mention-group-delete") { Group(form().copy(confirmDelete = true)) },
    Story("mention-group-deleting") { Group(form().copy(confirmDelete = true, deleting = true)) },
    Story("mention-group-delete-failed") { Group(form().copy(confirmDelete = true, deleteError = "Forbidden resource")) },
    // New mention group.
    Story("mention-group-create") { Group(form(groupId = null, name = "", selected = emptySet())) },
    Story("mention-group-create-typed") { Group(form(groupId = null, name = "photo-walk", selected = setOf("ada", "kai"))) },
    Story("mention-group-create-invalid") {
        Group(form(groupId = null, name = "", selected = emptySet()).copy(nameError = MentionGroupText.NAME_REQUIRED))
    },
    Story("mention-group-create-busy") { Group(form(groupId = null, name = "photo-walk", selected = setOf("ada")).copy(saving = true)) },
    Story("mention-group-create-failed") {
        Group(form(groupId = null, name = "designers", selected = setOf("ada")).copy(saveError = "An alias group with this name already exists"))
    },
    Story("mention-group-create-no-members") { Group(form(groupId = null, name = "", selected = emptySet(), community = emptyList())) },
)

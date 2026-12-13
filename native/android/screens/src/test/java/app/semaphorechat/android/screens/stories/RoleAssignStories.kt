// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberRolesActions
import app.semaphorechat.android.screens.MemberRolesInfo
import app.semaphorechat.android.screens.MemberRolesModel
import app.semaphorechat.android.screens.MemberRolesScreen
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.RoleAssignText
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleChange
import app.semaphorechat.android.screens.RoleHolderRow
import app.semaphorechat.android.screens.RoleItem
import app.semaphorechat.android.screens.RoleMembersActions
import app.semaphorechat.android.screens.RoleMembersModel
import app.semaphorechat.android.screens.RoleMembersScreen
import app.semaphorechat.android.screens.matchPeople
import app.semaphorechat.android.screens.memberRoleRows
import app.semaphorechat.android.screens.roleBlockReason

private val MEMBER_ACTIONS = listOf("CREATE_MESSAGE", "READ_MESSAGE", "READ_CHANNEL", "JOIN_CHANNEL", "SPEAK", "VIDEO", "SCREEN_SHARE")

/** As a moderator with UPDATE_MEMBER sees them: Admin and their own rank locked, the rest open. */
private val ROLES = listOf(
    RoleItem("admin", "Community Admin", MEMBER_ACTIONS + "UPDATE_ROLE", isDefault = true, assignBlocked = RoleBlock.Rank),
    RoleItem("mods", "Moderator", MEMBER_ACTIONS + "KICK_USER", isDefault = true, assignBlocked = RoleBlock.Rank),
    RoleItem("bots", "Webhook bots", MEMBER_ACTIONS + "MANAGE_WEBHOOKS", assignBlocked = RoleBlock.HoldsUngrantable),
    RoleItem("crew", "Photo walk crew", MEMBER_ACTIONS, assignable = true),
    RoleItem("guests", "Guests", listOf("READ_MESSAGE"), assignable = true),
    RoleItem("member", "Member", MEMBER_ACTIONS, isDefault = true, fixed = true, assignable = true),
)

private val CHANGEABLE = setOf("crew", "guests", "member")

private val KAI = PersonRow("u-kai", "Kai Okafor", "@kai")
private const val LONG_NAME = "Someone With A Display Name Long Enough To Never Fit On One Phone Row"

private fun member(
    held: Set<String> = setOf("crew", "member"),
    pending: Map<String, Boolean> = emptyMap(),
    errors: Map<String, String> = emptyMap(),
    roles: List<RoleItem> = ROLES,
    info: MemberRolesInfo = MemberRolesInfo(held, CHANGEABLE),
    person: PersonRow = KAI,
) = MemberRolesModel(
    person = person,
    rows = Load.Ready(memberRoleRows(roles, info, pending, errors)),
    locked = info.notAllowed?.let(RoleAssignText::memberBlock),
)

@Composable
private fun Member(model: MemberRolesModel) = MemberRolesScreen(model, MemberRolesActions(), onBack = {})

private val PEOPLE = listOf(
    PersonRow("u-ada", "Ada Lovelace", "@ada"),
    PersonRow("u-bo", "bo"),
    PersonRow("u-cy", "Cy Twombly", "@cy"),
    PersonRow("u-dee", "Dee", "@deedee"),
    KAI,
    PersonRow("u-mira", "Mira Chen", "@mira"),
)

private val CREW = ROLES[3]

private fun role(
    role: RoleItem? = CREW,
    held: List<PersonRow> = PEOPLE.take(3),
    community: List<PersonRow> = PEOPLE,
    query: String = "",
    removing: Set<String> = emptySet(),
    errors: Map<String, String> = emptyMap(),
    adding: Set<String> = emptySet(),
    addErrors: Map<String, String> = emptyMap(),
    locked: String? = null,
    truncated: Boolean = false,
) = RoleMembersModel(
    role = role,
    holders = Load.Ready(matchPeople(held, query).map { RoleHolderRow(it, removing = it.id in removing, error = errors[it.id]) }),
    total = held.size,
    candidates = Load.Ready(matchPeople(community.filter { person -> held.none { it.id == person.id } }, query)),
    truncated = truncated,
    query = query,
    adding = adding,
    addErrors = addErrors,
    locked = locked,
)

@Composable
private fun Holders(model: RoleMembersModel) = RoleMembersScreen(model, RoleMembersActions(), onBack = {})

private val MANY = (1..40).map { PersonRow("u-$it", "Walker $it", "@walker$it") }

/** Giving and taking roles (#1188, part B): a member's Manage roles and a role's Members, in each state. */
val ROLE_ASSIGN_STORIES: List<Story> = listOf(
    // Manage roles.
    Story("member-roles") { Member(member()) },
    Story("member-roles-loading") { Member(MemberRolesModel(KAI)) },
    Story("member-roles-failed") { Member(MemberRolesModel(KAI, Load.Failed("The server didn't answer. Check your connection."))) },
    Story("member-roles-giving") { Member(member(pending = mapOf("guests" to true))) },
    Story("member-roles-taking") { Member(member(pending = mapOf("crew" to false))) },
    Story("member-roles-refused") {
        Member(member(errors = mapOf("guests" to "You can only change the roles of members ranked below you")))
    },
    Story("member-roles-outranked") {
        Member(member(info = MemberRolesInfo(setOf("mods", "member"), notAllowed = Blocked.Rank)))
    },
    Story("member-roles-owner") {
        Member(member(info = MemberRolesInfo(setOf("member"), ROLES.map { it.id }.toSet())))
    },
    Story("member-roles-only-member") { Member(member(held = setOf("member"), roles = ROLES.takeLast(1))) },
    Story("member-roles-long") {
        val many = ROLES.take(5) + (1..12).map { RoleItem("team-$it", "Team $it with a longer name to wrap", MEMBER_ACTIONS, assignable = true) } + ROLES.last()
        Member(member(roles = many, info = MemberRolesInfo(setOf("team-2", "member"), many.filter { it.assignable }.map { it.id }.toSet()), person = KAI.copy(name = LONG_NAME)))
    },
    // A role's Members.
    Story("role-members") { Holders(role()) },
    Story("role-members-loading") { Holders(RoleMembersModel(CREW)) },
    Story("role-members-failed") {
        Holders(RoleMembersModel(CREW, holders = Load.Failed("The server didn't answer. Check your connection.")))
    },
    Story("role-members-community-loading") { Holders(role().copy(candidates = Load.Loading)) },
    Story("role-members-empty") { Holders(role(held = emptyList())) },
    Story("role-members-everyone") { Holders(role(held = PEOPLE)) },
    Story("role-members-search") { Holders(role(query = "dee")) },
    Story("role-members-no-match") { Holders(role(query = "zz")) },
    Story("role-members-busy") { Holders(role(removing = setOf("u-bo"), adding = setOf("u-dee"))) },
    Story("role-members-refused") {
        Holders(
            role(
                errors = mapOf("u-ada" to "You can only change the roles of members ranked below you"),
                addErrors = mapOf("u-dee" to "User is banned from this community"),
            ),
        )
    },
    Story("role-members-locked") { Holders(role(ROLES[0], locked = roleBlockReason(RoleBlock.Rank, RoleChange.Assign))) },
    Story("role-members-no-right") { Holders(role(locked = roleBlockReason(RoleBlock.Missing, RoleChange.Assign))) },
    Story("role-members-member") { Holders(role(ROLES.last(), held = PEOPLE)) },
    Story("role-members-long") { Holders(role(held = MANY.take(25), community = MANY + PEOPLE, truncated = true)) },
    Story("role-members-long-name") {
        Holders(role(CREW.copy(name = LONG_NAME), held = listOf(KAI.copy(name = LONG_NAME))))
    },
)

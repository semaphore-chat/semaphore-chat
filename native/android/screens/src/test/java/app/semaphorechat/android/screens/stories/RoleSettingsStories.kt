// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.StoredDisplay
import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_PURPLE
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_ORANGE
import app.semaphorechat.android.kit.stories.STORY_GREEN
import app.semaphorechat.android.kit.stories.STORY_BLUE
import app.semaphorechat.android.screens.PermissionGroupItem
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleDraft
import app.semaphorechat.android.screens.RoleEditActions
import app.semaphorechat.android.screens.RoleEditForm
import app.semaphorechat.android.screens.RoleEditScreen
import app.semaphorechat.android.screens.RoleItem
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.RolesInfo
import app.semaphorechat.android.screens.RolesPageActions
import app.semaphorechat.android.screens.RolesPageModel
import app.semaphorechat.android.screens.RolesScreen
import app.semaphorechat.android.screens.permissionGroups
import app.semaphorechat.android.screens.roleBlockReason
import app.semaphorechat.android.screens.RoleChange

/** Core's catalog (`commands/roles.rs`), the groups a phone scrolls through. */
private val CATALOG = listOf(
    PermissionGroupItem("messages", listOf("CREATE_MESSAGE", "DELETE_MESSAGE", "READ_MESSAGE")),
    PermissionGroupItem("channels", listOf("CREATE_CHANNEL", "UPDATE_CHANNEL", "DELETE_CHANNEL", "READ_CHANNEL", "JOIN_CHANNEL", "MANAGE_CHANNEL_PERMISSIONS", "MANAGE_WEBHOOKS")),
    PermissionGroupItem("voice", listOf("SPEAK", "VIDEO", "SCREEN_SHARE", "CAPTURE_REPLAY")),
    PermissionGroupItem("roles", listOf("CREATE_ROLE", "UPDATE_ROLE", "DELETE_ROLE", "READ_ROLE")),
    PermissionGroupItem("moderation", listOf("BAN_USER", "UNBAN_USER", "KICK_USER", "TIMEOUT_USER", "PIN_MESSAGE", "UNPIN_MESSAGE", "DELETE_ANY_MESSAGE", "VIEW_BAN_LIST", "VIEW_MODERATION_LOGS", "MUTE_PARTICIPANT")),
)

private val MEMBER_ACTIONS = listOf("CREATE_MESSAGE", "READ_MESSAGE", "READ_CHANNEL", "JOIN_CHANNEL", "SPEAK", "VIDEO", "SCREEN_SHARE")
private val MOD_ACTIONS = MEMBER_ACTIONS + listOf("KICK_USER", "TIMEOUT_USER", "PIN_MESSAGE", "UNPIN_MESSAGE", "DELETE_ANY_MESSAGE", "MUTE_PARTICIPANT")

/** As the owner sees them: everything open but Member's delete. */
private val ROLES = listOf(
    RoleItem("admin", "Community Admin", CATALOG.flatMap { it.actions }, isDefault = true, editable = true, canMoveDown = true, deleteBlocked = RoleBlock.DefaultRole),
    RoleItem("mods", "Moderator", MOD_ACTIONS, isDefault = true, editable = true, canMoveUp = true, canMoveDown = true, deleteBlocked = RoleBlock.DefaultRole),
    RoleItem("crew", "Photo walk crew", MEMBER_ACTIONS + "MANAGE_WEBHOOKS", editable = true, deletable = true, canMoveUp = true, canMoveDown = true),
    RoleItem("guests", "Guests", listOf("READ_MESSAGE"), editable = true, deletable = true, canMoveUp = true),
    RoleItem("member", "Member", MEMBER_ACTIONS, isDefault = true, fixed = true, editable = true, deleteBlocked = RoleBlock.DefaultRole),
)

private val OWNER = RolesInfo(ROLES, CATALOG.flatMap { it.actions }.toSet(), canCreate = true, canReorder = true, canResetDefaults = true)

/** As a moderator with UPDATE_ROLE sees them: the roles at or above theirs are locked. */
private val MOD = RolesInfo(
    ROLES.map {
        when (it.id) {
            "admin", "mods" -> it.copy(editable = false, canMoveUp = false, canMoveDown = false, editBlocked = RoleBlock.Rank, deleteBlocked = RoleBlock.Missing)
            "crew" -> it.copy(canMoveUp = false, deletable = false, deleteBlocked = RoleBlock.Missing)
            else -> it.copy(deletable = false, deleteBlocked = RoleBlock.Missing)
        }
    },
    MOD_ACTIONS.toSet() + "UPDATE_ROLE",
    canReorder = true,
)

private val LONG = OWNER.copy(
    roles = ROLES.take(4) + RoleItem(
        "long",
        "A role name that goes on and on past any phone",
        listOf("READ_MESSAGE"),
        editable = true,
        deletable = true,
        canMoveUp = true,
    ) + (1..8).map { RoleItem("extra-$it", "Team $it", MEMBER_ACTIONS, editable = true, deletable = true, canMoveUp = true, canMoveDown = true) } + ROLES.last(),
)

private val COLOURED = OWNER.copy(
    roles = ROLES.map {
        when (it.id) {
            // Locked: one with a colour, one without.
            "admin" -> it.copy(colour = STORY_PINK, hoist = true, editable = false, editBlocked = RoleBlock.Rank)
            "mods" -> it.copy(colour = STORY_GREEN, hoist = true)
            "crew" -> it.copy(colour = STORY_BLUE, hoist = false)
            "guests" -> it.copy(hoist = false, editable = false, editBlocked = RoleBlock.Rank)
            else -> it.copy(hoist = false)
        }
    },
)

private fun page(roles: Load<RolesInfo> = Load.Ready(OWNER)) = RolesPageModel(roles)

@Composable
private fun Roles(model: RolesPageModel) = RolesScreen(model, RolesPageActions(), onBack = {})

private val CREW = ROLES[2]

private fun form(role: RoleItem? = CREW, info: RolesInfo = OWNER, draft: RoleDraft = role?.let(RoleDraft::of) ?: RoleDraft()) = RoleEditForm(
    role = role,
    draft = draft,
    groups = permissionGroups(CATALOG, draft.actions),
    grantable = info.grantable,
    readOnly = role?.takeIf { !it.editable }?.let { roleBlockReason(it.editBlocked, RoleChange.Edit) },
    canDelete = role?.deletable == true,
    deleteBlocked = role?.takeIf { !it.deletable && it.deleteBlocked != null && it.deleteBlocked != RoleBlock.Missing }
        ?.let { roleBlockReason(it.deleteBlocked, RoleChange.Delete) },
)

@Composable
private fun Edit(form: RoleEditForm?) = RoleEditScreen(form?.let { Load.Ready(it) } ?: Load.Loading, RoleEditActions(), onBack = {})

/** #1188: Settings > Roles, its row sheet, Reset default roles, the role editor and Create role. */
val ROLE_SETTINGS_STORIES: List<Story> = listOf(
    Story("role-settings") { Roles(page()) },
    Story("role-settings-loading") { Roles(page(Load.Loading)) },
    Story("role-settings-failed") { Roles(page(Load.Failed("The server didn't answer. Check your connection."))) },
    Story("role-settings-long") { Roles(page(Load.Ready(LONG))) },
    // A moderator: no Create, no Reset; the roles above them locked.
    Story("role-settings-mod") { Roles(page(Load.Ready(MOD))) },
    Story("role-settings-row") { Roles(page().copy(open = "crew")) },
    Story("role-settings-row-first") { Roles(page().copy(open = "admin")) },
    Story("role-settings-row-member") { Roles(page().copy(open = "member")) },
    Story("role-settings-row-moving") { Roles(page().copy(open = "crew", moving = "crew")) },
    Story("role-settings-row-move-failed") { Roles(page().copy(open = "crew", moveError = RoleText.moveFailed("Photo walk crew"))) },
    Story("role-settings-row-mod-locked") { Roles(page(Load.Ready(MOD)).copy(open = "mods")) },
    Story("role-settings-row-mod-below") { Roles(page(Load.Ready(MOD)).copy(open = "crew")) },
    Story("role-settings-confirm") { Roles(page().copy(confirmDelete = CREW)) },
    Story("role-settings-deleting") { Roles(page().copy(confirmDelete = CREW, deleting = true)) },
    Story("role-settings-delete-failed") { Roles(page().copy(confirmDelete = CREW, deleteError = "This role ranks at or above yours")) },
    Story("role-settings-reset") { Roles(page().copy(confirmReset = true)) },
    Story("role-settings-resetting") { Roles(page().copy(confirmReset = true, resetting = true)) },

    Story("role-edit") { Edit(form()) },
    Story("role-edit-loading") { Edit(null) },
    Story("role-edit-edited") {
        Edit(form(draft = RoleDraft("Night walk crew", CREW.actions.toSet() + "PIN_MESSAGE")).copy(changes = 2))
    },
    Story("role-edit-invalid") {
        Edit(form(draft = RoleDraft("", emptySet())).copy(changes = 2, nameError = RoleText.NAME_EMPTY, actionsError = RoleText.NO_ACTIONS))
    },
    Story("role-edit-saving") { Edit(form(draft = RoleDraft("Walkers", CREW.actions.toSet())).copy(changes = 1, saving = true)) },
    Story("role-edit-save-failed") {
        Edit(form(draft = RoleDraft("Walkers", CREW.actions.toSet())).copy(changes = 1, saveError = "A role with this name already exists"))
    },
    Story("role-edit-flagged") { Edit(form(draft = RoleDraft("Walkers", CREW.actions.toSet())).copy(changes = 1, flagged = true)) },
    Story("role-edit-saved") { Edit(form().copy(notice = RoleText.SAVED)) },
    Story("role-edit-merged") { Edit(form().copy(notice = RoleText.MERGED)) },
    // A default role: the name locked, no Delete (with why).
    Story("role-edit-default") { Edit(form(ROLES[4])) },
    // As a moderator: a role above them, read-only with why; one below, with what they can't grant off.
    Story("role-edit-read-only") { Edit(form(MOD.roles[0], MOD)) },
    Story("role-edit-mod") { Edit(form(MOD.roles[2], MOD)) },
    // An action this app doesn't know: under Other, read-only.
    Story("role-edit-unknown") { Edit(form(CREW.copy(actions = CREW.actions + "MANAGE_FUTURE_THING"))) },
    Story("role-edit-long") { Edit(form(LONG.roles[4])) },
    Story("role-edit-delete") { Edit(form().copy(confirmDelete = true)) },
    Story("role-edit-deleting") { Edit(form().copy(confirmDelete = true, deleting = true)) },

    // Colour and grouping: the roles list's dots; the editor with, without, refused and invalid.
    Story("role-settings-colours") { WithRoleColours { Roles(page(Load.Ready(COLOURED))) } },
    Story("role-edit-colour") {
        WithRoleColours { Edit(form(CREW.copy(colour = STORY_GREEN, hoist = true)).copy(showDisplay = true)) }
    },
    Story("role-edit-colour-none") { WithRoleColours { Edit(form(CREW.copy(hoist = false)).copy(showDisplay = true)) } },
    Story("role-edit-colour-edited") {
        WithRoleColours {
            Edit(form(CREW.copy(hoist = false), draft = RoleDraft.of(CREW).copy(colour = STORY_PINK, hoist = true)).copy(showDisplay = true, changes = 2))
        }
    },
    Story("role-edit-colour-stale") {
        WithRoleColours {
            Edit(
                form(CREW.copy(colour = STORY_BLUE, hoist = true), draft = RoleDraft.of(CREW).copy(colour = STORY_PINK, hoist = true))
                    .copy(showDisplay = true, changes = 1, stale = StoredDisplay(STORY_BLUE, true)),
            )
        }
    },
    Story("role-edit-colour-read-only") {
        WithRoleColours { Edit(form(MOD.roles[0].copy(colour = STORY_ORANGE, hoist = true), MOD).copy(showDisplay = true)) }
    },
    Story("role-edit-colour-long") {
        WithRoleColours { Edit(form(LONG.roles[4].copy(colour = STORY_PURPLE, hoist = true)).copy(showDisplay = true)) }
    },

    Story("role-create") { Edit(form(null)) },
    Story("role-create-typed") { Edit(form(null, draft = RoleDraft("Event hosts", setOf("CREATE_MESSAGE", "PIN_MESSAGE")))) },
    Story("role-create-invalid") {
        Edit(form(null, draft = RoleDraft(" ", emptySet())).copy(nameError = RoleText.NAME_EMPTY, actionsError = RoleText.NO_ACTIONS))
    },
    Story("role-create-busy") { Edit(form(null, draft = RoleDraft("Event hosts", setOf("PIN_MESSAGE"))).copy(saving = true)) },
    Story("role-create-failed") {
        Edit(form(null, draft = RoleDraft("Moderator", setOf("PIN_MESSAGE"))).copy(saveError = "A role with this name already exists"))
    },
)

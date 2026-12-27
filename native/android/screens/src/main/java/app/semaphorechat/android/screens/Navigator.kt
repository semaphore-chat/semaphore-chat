// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.WidthRange
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update

/** Where the app is. The session decides the first entry; the rest are pushed by taps. */
sealed interface Route {
    /** Starting the core, restoring the session, or showing why that failed. */
    data object Start : Route
    data object Connect : Route
    data object SignIn : Route
    /** Create an account, over sign-in. */
    data object Register : Route
    /** Forgot password: send a reset link, or paste one. Over sign-in. */
    data object ForgotPassword : Route
    /** A new password for a pasted reset token, over forgot password. */
    data object ResetPassword : Route
    /** A community's home, or, with no id, the no-communities state. */
    data class Community(val id: String?) : Route
    data class Channel(val communityId: String, val channelId: String) : Route
    /** A voice channel's call, while you are in it (or joining it). Back leaves the screen, not the call. */
    data class Voice(val communityId: String, val channelId: String) : Route
    /** The inbox: direct messages and mentions (the web's `/direct-messages`), a place like a community. */
    data object Inbox : Route
    /** Friends: the list, requests and blocked people, over the inbox (Back returns there). */
    data object Friends : Route
    /** A direct message or group conversation, over the inbox (Back returns there). */
    data class Dm(val id: String) : Route
    /**
     * A thread: the parent message and its replies, over the channel [channelId] of the community
     * [communityId], or over the DM [dmId]. Back returns to what it is in.
     */
    data class Thread(
        val parentMessageId: String,
        val communityId: String? = null,
        val channelId: String? = null,
        val dmId: String? = null,
    ) : Route
    /**
     * Message search, over the channel [channelId] of the community [communityId] (which "All
     * channels" searches) or over the DM [dmId]. Back returns to the conversation.
     */
    data class Search(
        val communityId: String? = null,
        val channelId: String? = null,
        val dmId: String? = null,
    ) : Route
    /** A DM's call, while you are in it (or joining it): full screen on a phone, as the web opens it. Back returns to the DM. */
    data class DmCall(val dmGroupId: String) : Route
    /** Settings: the list ([section] null), or a section pushed over it. Over wherever it was opened from. */
    data class Settings(val section: SettingsSection? = null) : Route
    /** Settings > About > Third-party licences: the short list, then the bundled licences' full texts. */
    data object Licences : Route
    /**
     * A community's settings: the list ([section] null), or a section pushed over it. Over the
     * community's home.
     */
    data class CommunitySettings(val communityId: String, val section: CommunitySection? = null) : Route
    /** A channel's page: Edit channel, its Members (private), its Webhooks (text) or its Permissions. */
    data class ChannelSettings(val communityId: String, val channelId: String, val page: ChannelPage = ChannelPage.Edit) : Route
    /** A mention group's editor over Settings > Mention groups: [groupId] null makes a new group. */
    data class MentionGroupSettings(val communityId: String, val groupId: String?) : Route
    /** The role editor over Settings > Roles: [roleId] null makes a new role. */
    data class RoleSettings(val communityId: String, val roleId: String?) : Route
    /** A role's Members over Settings > Roles or its editor (#1188): who holds it, add and remove. */
    data class RoleMembers(val communityId: String, val roleId: String) : Route
    /** A member's Manage roles (#1188), over their profile, the members sheet or Settings > Members. */
    data class MemberRoles(val communityId: String, val userId: String) : Route
    /**
     * The instance admin (#1191): the section list ([section] null), a section's page, a user's
     * page ([userId] with the Users section), a community's page ([communityId]), or a role's
     * editor ([roleId], or a new role with [newRole]). Over Settings, so Back returns there.
     */
    data class InstanceAdmin(
        val section: InstanceAdminSection? = null,
        val userId: String? = null,
        val communityId: String? = null,
        val roleId: String? = null,
        val newRole: Boolean = false,
    ) : Route
    /** Settings > Notifications > Set up push notifications. */
    data object PushSetup : Route
    /** Settings > Notifications > Troubleshoot notifications. */
    data object PushTroubleshoot : Route
}

/**
 * The app's screen stack: a hand-rolled state machine, no navigation library. The session
 * replaces the whole stack ([reset]); taps push onto it; the system Back pops it when no overlay
 * took the Back first, and at the root goes to the platform (the activity finishes, as on
 * Discord).
 *
 * Thread-safe: core's session changes arrive on a background coroutine.
 */
class Navigator(
    initial: Route = Route.Start,
    /**
     * These routes left the stack (popped, replaced, reset): nothing Back returns to shows them any
     * more, so the caller tells core their conversations are left (#1415).
     */
    private val onGone: ((List<Route>) -> Unit)? = null,
) {
    private val routes = MutableStateFlow(listOf(initial))

    val stack: StateFlow<List<Route>> = routes

    private val changes = MutableStateFlow(0L)

    /**
     * One more after each change of the stack. For collectors that act on [stack]'s value as it is
     * when they run: [stack] itself skips a value equal to the last one a collector got, so
     * settings opened and closed again before it ran once (the stack back to the same list) would
     * never reach it, and what it drops for a closed page would stay.
     */
    val revisions: StateFlow<Long> = changes

    val top: Route get() = routes.value.last()

    /** Back has somewhere to go inside the app. */
    val canPop: Boolean get() = routes.value.size > 1

    /**
     * The one place the stack changes, atomically: [next] gets the stack as it is when the change
     * lands (it runs again if another thread changed it in between), so two changes at once never
     * lose one. AppModel's collectors run on several threads at once: a kick's notice closing the
     * community's settings and the list moving on from the community land together. Reports the
     * routes that left the stack, after the change.
     */
    private inline fun change(next: (List<Route>) -> List<Route>) {
        while (true) {
            val before = routes.value
            val after = next(before)
            if (routes.compareAndSet(before, after)) {
                // After the stack, so a collector woken by this reads the stack with the change.
                if (after != before) changes.update { it + 1 }
                val gone = before.filterNot { it in after }
                if (gone.isNotEmpty()) onGone?.invoke(gone)
                return
            }
        }
    }

    fun push(route: Route) = change { stack -> if (stack.last() == route) stack else stack + route }

    /**
     * Pushes [route] only while the stack is still [expected], in one step: a settle never lands on
     * a page opened while it was waiting to run. `true` if it pushed.
     */
    fun pushIf(expected: List<Route>, route: Route): Boolean {
        var pushed = false
        change { stack ->
            pushed = stack == expected && stack.last() != route
            if (pushed) stack + route else stack
        }
        return pushed
    }

    /**
     * [pushIf] for a caller that read [seen] from [stack] itself: pushes only while no change at all
     * has come since, not even one that led back to an equal stack.
     */
    fun pushOver(seen: List<Route>, route: Route): Boolean {
        var pushed = false
        change { stack ->
            pushed = stack === seen && stack.last() != route
            if (pushed) stack + route else stack
        }
        return pushed
    }

    /** Replaces the stack with [place] and [target] (or more) in one step: nothing can settle between them. */
    fun replace(vararg routes: Route) {
        require(routes.isNotEmpty()) { "a stack needs at least one route" }
        change { routes.toList() }
    }

    /** One step back: `false`, and nothing changes, at the root. */
    fun pop(): Boolean = popIf { true }

    /**
     * Back has somewhere to go inside the app in [range]. On a phone that is any push. At
     * Compact and Wide it is false when Back would pop past the bottom root (the platform takes
     * it, as on a phone at its root).
     */
    fun canBack(range: WidthRange): Boolean = when (range) {
        WidthRange.Phone -> canPop
        WidthRange.Compact, WidthRange.Wide -> twoPaneBack(routes.value) != routes.value
    }

    /**
     * One step back in [range]. On a phone the same as [pop]. At Compact and Wide a page directly
     * over its own list root (which is already showing beside it) takes that root with it when
     * something is under the root; when the root is the bottom of the stack, nothing is popped and
     * the platform gets Back. `false` when nothing changed.
     */
    fun back(range: WidthRange): Boolean = when (range) {
        WidthRange.Phone -> pop()
        WidthRange.Compact, WidthRange.Wide -> {
            var popped = false
            change { stack ->
                val next = twoPaneBack(stack)
                popped = next != stack
                next
            }
            popped
        }
    }

    private fun twoPaneBack(stack: List<Route>): List<Route> {
        if (stack.size <= 1) return stack
        val top = stack.last()
        val rest = stack.dropLast(1)
        // Only the page's own list: settings over a community with no channel open return to that
        // community, though it is a bare root too.
        if (rest.last() != listRootOf(frameOf(stack))) return rest
        // A thread or search directly over its list root leaves the root in place: settle fills the
        // centre with its default detail again.
        if (top is Route.Thread || top is Route.Search) return rest
        // Popping just the page would empty the centre: the bottom root stays (the platform takes
        // Back), and one above something is popped with the page over it.
        return if (rest.size == 1) stack else rest.dropLast(1)
    }

    /** Pops back to [route] (it becomes the top). Nothing changes if it is not on the stack. */
    fun popTo(route: Route) = change { stack ->
        val at = stack.lastIndexOf(route)
        if (at < 0) stack else stack.take(at + 1)
    }

    /** One step back if the top is [what]'s: `false`, and nothing changes, at the root or otherwise. */
    fun popIf(what: (Route) -> Boolean): Boolean {
        var popped = false
        change { stack ->
            popped = stack.size > 1 && what(stack.last())
            if (popped) stack.dropLast(1) else stack
        }
        return popped
    }

    /**
     * Shows a call's page [route]: back to it if it is on the stack, else pushed. Another call's
     * pages leave the stack with it (there is one call, so they would show this one).
     */
    fun openCall(route: Route) = change { stack ->
        val next = withoutCalls(stack, keep = route)
        val at = next.lastIndexOf(route)
        if (at < 0) next + route else next.take(at + 1)
    }

    /** The call is over: its pages leave the stack, from under other pages too. The top page stays put. */
    fun closeCalls() = change { stack -> withoutCalls(stack, keep = null).ifEmpty { stack } }

    private fun withoutCalls(stack: List<Route>, keep: Route?): List<Route> = stack
        .filterNot { it != keep && (it is Route.Voice || it is Route.DmCall) }
        // Never the same page twice in a row, where a call's page stood between the two.
        .fold(emptyList()) { kept, route -> if (kept.lastOrNull() == route) kept else kept + route }

    /**
     * A channel went away: its search and then its chat, when they are what's on top, leave the
     * stack (Back's place is what was under them).
     */
    fun closeChannel(channelId: String) = change { stack ->
        var next = stack
        val search = next.last()
        if (next.size > 1 && search is Route.Search && search.channelId == channelId) next = next.dropLast(1)
        val chat = next.last()
        if (next.size > 1 && chat is Route.Channel && chat.channelId == channelId) next = next.dropLast(1)
        next
    }

    /** Replaces the stack: the session changed, or another community was picked. */
    fun reset(route: Route) = change { listOf(route) }

    /**
     * Replaces the stack with [route] if [now] holds for its top, in one step: nothing can push or
     * close between the check and the reset. `true` if it did.
     */
    fun resetIf(route: Route, now: (top: Route) -> Boolean): Boolean {
        var did = false
        change { stack ->
            did = now(stack.last())
            if (did) listOf(route) else stack
        }
        return did
    }

    /**
     * Opens a community from the dock or the sheet. Switching starts that community's stack
     * afresh (Back then leaves the app, as on Discord); picking the one shown pops back to its
     * home.
     */
    fun openCommunity(id: String) {
        reset(Route.Community(id))
    }

    /** Opens the inbox from the dock: a place of its own, so its stack starts afresh, as a community's. */
    fun openInbox() {
        reset(Route.Inbox)
    }

    /**
     * A channel tapped in a community's list: over its community's home, replacing whatever
     * detail is over it; at two-pane the stack never grows channel after channel, and on a phone
     * the list is only shown at its home, so it matches a push. A detail opened without its
     * community's home under it (a thread from a notification) gets that home first.
     */
    fun openChannelFromList(communityId: String, channelId: String) =
        openOverList(Route.Community(communityId), Route.Channel(communityId, channelId))

    /** [detail] over the last [list] in the stack, replacing what is over it; [list] is added if missing. */
    private fun openOverList(list: Route, detail: Route) = change { stack ->
        val at = stack.indexOfLast { it == list }
        val base = if (at >= 0) stack.take(at + 1) else stack + list
        base + detail
    }

    /** Friends, from the inbox's entry: over the inbox, so Back goes there. Opened again it changes nothing. */
    fun openFriends() = change { stack -> if (stack.last() == Route.Friends) stack else listOf(Route.Inbox, Route.Friends) }

    /**
     * A conversation from the inbox, Friends (or a notification): over the inbox, and over Friends
     * when it was opened from there, so Back goes there.
     */
    fun openDm(id: String) = change { stack ->
        val base = if (stack.first() == Route.Inbox) stack.takeWhile { it == Route.Inbox || it == Route.Friends } else listOf(Route.Inbox)
        if (stack.last() == Route.Dm(id)) stack else base + Route.Dm(id)
    }

    /**
     * A conversation was left or is gone: it leaves the stack, wherever it is in it, and Back's
     * place is what was under it (the inbox). A conversation not in the stack changes nothing.
     */
    fun closeDm(id: String) = change { stack -> stack.filter { it != Route.Dm(id) }.ifEmpty { listOf(Route.Inbox) } }

    /**
     * Settings from the "All communities" sheet: the list, over wherever it was opened from (Back
     * returns there). Opened again (a double tap) it changes nothing.
     */
    fun openSettings() = push(Route.Settings())

    /** A section over the settings list: Back returns to the list. */
    fun openSettingsSection(section: SettingsSection) = push(Route.Settings(section))

    /**
     * A settings list row: replaces the section over its list, truncating to that list and
     * pushing [section]. On a phone the list is only shown when it is top, so it matches a push.
     */
    fun openSectionFromList(section: Route) {
        val list = (frameOf(listOf(section)) as? Frame.SettingsPages)?.list
        // Only a settings page has a list to replace over, and the list itself is not a page.
        if (list == null || list == section) push(section) else openOverList(list, section)
    }

    /** The instance admin's list, over Settings. */
    fun openInstanceAdmin() = push(Route.InstanceAdmin())

    /** A section of the instance admin, over its list. */
    fun openInstanceAdminSection(section: InstanceAdminSection) = push(Route.InstanceAdmin(section))

    /** One instance user's page, over the users list. */
    fun openInstanceAdminUser(userId: String) = push(Route.InstanceAdmin(InstanceAdminSection.Users, userId))

    /** One community's page, over the communities list. */
    fun openInstanceAdminCommunity(communityId: String) =
        push(Route.InstanceAdmin(InstanceAdminSection.Communities, communityId = communityId))

    /** The community is gone: its page leaves the stack, wherever it is. */
    fun closeInstanceAdminCommunity(communityId: String) = change { stack ->
        val page = Route.InstanceAdmin(InstanceAdminSection.Communities, communityId = communityId)
        if (page !in stack) stack else stack.filterNot { it == page }
    }

    /** An instance role's editor over the roles list ([roleId] null: a new role). */
    fun openInstanceAdminRole(roleId: String?) =
        push(Route.InstanceAdmin(InstanceAdminSection.Roles, roleId = roleId, newRole = roleId == null))

    /** The role's editor leaves the stack, wherever it is: it was saved, deleted, or Back was pressed. */
    fun closeInstanceAdminRole() = change { stack ->
        stack.filterNot { it is Route.InstanceAdmin && it.section == InstanceAdminSection.Roles && (it.roleId != null || it.newRole) }
    }

    /**
     * The instance admin left the user's reach (the owner role went, a role was taken): its pages
     * leave the stack; with [section], only that section's pages. Back's place is Settings.
     */
    fun closeInstanceAdmin(section: InstanceAdminSection? = null) = change { stack ->
        stack.filterNot { route ->
            route is Route.InstanceAdmin && (section == null || route.section == section)
        }
    }

    /** A community's settings list, over wherever it was opened from (the community's menu). */
    fun openCommunitySettings(communityId: String) = push(Route.CommunitySettings(communityId))

    /** A section over the community's settings list: Back returns to the list. */
    fun openCommunitySection(communityId: String, section: CommunitySection) =
        push(Route.CommunitySettings(communityId, section))

    /**
     * The user can't manage [communityId] any more, or it is gone: its settings leave the stack;
     * with [section], only that section's page (it was closed to them), and the channel pages it
     * opens: Channels takes Edit channel and Webhooks, Private channels takes Members.
     */
    fun closeCommunitySettings(communityId: String, section: CommunitySection? = null) = change { stack ->
        stack.filterNot {
            it is Route.CommunitySettings && it.communityId == communityId && (section == null || it.section == section) ||
                it is Route.ChannelSettings && it.communityId == communityId && (section == null || it.page.section == section) ||
                it is Route.MentionGroupSettings && it.communityId == communityId && (section == null || section == CommunitySection.MentionGroups) ||
                it is Route.RoleSettings && it.communityId == communityId && (section == null || section == CommunitySection.Roles) ||
                it is Route.RoleMembers && it.communityId == communityId && (section == null || section == CommunitySection.Roles) ||
                it is Route.MemberRoles && it.communityId == communityId && section == null
        }.ifEmpty { listOf(Route.Community(communityId)) }
    }

    /** A role's Members over where it was opened from (its row sheet or its editor): Back returns there. */
    fun openRoleMembers(communityId: String, roleId: String) = push(Route.RoleMembers(communityId, roleId))

    /** The role is gone: its Members page leaves the stack, wherever it is (with nothing under it, the community's home). */
    fun closeRoleMembers(communityId: String, roleId: String) = change { stack ->
        val page = Route.RoleMembers(communityId, roleId)
        if (page !in stack) stack else stack.filterNot { it == page }.ifEmpty { listOf(Route.Community(communityId)) }
    }

    /** A member's Manage roles over where it was opened from: Back returns there. */
    fun openMemberRoles(communityId: String, userId: String) = push(Route.MemberRoles(communityId, userId))

    /**
     * The user can't change roles here any more, or the member left ([userId] null: every
     * member's): those Manage roles pages leave the stack (with nothing under them, the community's home).
     */
    fun closeMemberRoles(communityId: String, userId: String? = null) = change { stack ->
        val closing = { route: Route -> route is Route.MemberRoles && route.communityId == communityId && (userId == null || route.userId == userId) }
        if (stack.none(closing)) stack else stack.filterNot(closing).ifEmpty { listOf(Route.Community(communityId)) }
    }

    /** The role editor over Settings > Roles ([roleId] null: Create role). Back returns to the list. */
    fun openRoleSettings(communityId: String, roleId: String?) = push(Route.RoleSettings(communityId, roleId))

    /**
     * The role's editor leaves the stack, wherever it is (with nothing under it, the community's
     * home): the role is gone, or (with [roleId] null) Create role made it.
     */
    fun closeRoleSettings(communityId: String, roleId: String?) = change { stack ->
        val page = Route.RoleSettings(communityId, roleId)
        if (page !in stack) stack else stack.filterNot { it == page }.ifEmpty { listOf(Route.Community(communityId)) }
    }

    /** A channel's page over where it was opened from: Back returns there. */
    fun openChannelSettings(communityId: String, channelId: String, page: ChannelPage = ChannelPage.Edit) =
        push(Route.ChannelSettings(communityId, channelId, page))

    /**
     * The channel is gone, or the user can no longer open its [page] (null: any of them): those
     * pages leave the stack, wherever they are (with nothing under them, the community's home).
     */
    fun closeChannelSettings(channelId: String, page: ChannelPage? = null) = change { stack ->
        val closing = { route: Route -> route is Route.ChannelSettings && route.channelId == channelId && (page == null || route.page == page) }
        val first = stack.firstOrNull(closing) as Route.ChannelSettings?
        if (first == null) stack else stack.filterNot(closing).ifEmpty { listOf(Route.Community(first.communityId)) }
    }

    /** A mention group's editor over Settings > Mention groups ([groupId] null: a new group). Back returns to the list. */
    fun openMentionGroupSettings(communityId: String, groupId: String?) = push(Route.MentionGroupSettings(communityId, groupId))

    /**
     * The group's editor leaves the stack, wherever it is (with nothing under it, the community's
     * home): it was saved or deleted, the group is gone, or the user may no longer change it.
     */
    fun closeMentionGroupSettings(communityId: String, groupId: String?) = change { stack ->
        val page = Route.MentionGroupSettings(communityId, groupId)
        if (page !in stack) stack else stack.filterNot { it == page }.ifEmpty { listOf(Route.Community(communityId)) }
    }

    /** The inbox, or a conversation over it, is on top: the dock's Inbox is the current place. */
    val inInbox: Boolean get() = routes.value.first() == Route.Inbox

    /** The community shown, if a community or one of its channels is on top. */
    val community: String? get() = communityOf(top)

    companion object {
        /** The community [route] is a screen of, if any (see [community]). */
        fun communityOf(route: Route): String? = when (route) {
            is Route.Community -> route.id
            is Route.Channel -> route.communityId
            is Route.Voice -> route.communityId
            // A thread in a channel is that community's screen; one in a DM is no community's.
            is Route.Thread -> route.communityId
            // A channel's search is its community's; a DM's is none.
            is Route.Search -> route.communityId
            // Its settings too: a community that goes away takes them with it (AppModel.onCommunities).
            is Route.CommunitySettings -> route.communityId
            is Route.ChannelSettings -> route.communityId
            is Route.MentionGroupSettings -> route.communityId
            is Route.RoleSettings -> route.communityId
            is Route.RoleMembers -> route.communityId
            is Route.MemberRoles -> route.communityId
            else -> null
        }
    }
}

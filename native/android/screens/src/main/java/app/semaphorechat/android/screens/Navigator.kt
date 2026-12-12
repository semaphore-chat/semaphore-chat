// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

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
    /**
     * A community's settings: the list ([section] null), or a section pushed over it. Over the
     * community's home.
     */
    data class CommunitySettings(val communityId: String, val section: CommunitySection? = null) : Route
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
     * A thread stopped being the screen: its route is no longer on top, and nothing else of the
     * thread's is either. The caller closes what the thread opened around it in core.
     */
    private val onLeftThread: ((Route.Thread) -> Unit)? = null,
) {
    private val routes = MutableStateFlow(listOf(initial))

    val stack: StateFlow<List<Route>> = routes

    val top: Route get() = routes.value.last()

    /** Back has somewhere to go inside the app. */
    val canPop: Boolean get() = routes.value.size > 1

    /** The one place the stack changes: reports a thread left by any route. */
    private fun setRoutes(next: List<Route>) {
        val previous = routes.value.lastOrNull()
        routes.value = next
        val top = next.lastOrNull()
        if (previous is Route.Thread && top != previous) onLeftThread?.invoke(previous)
    }

    fun push(route: Route) {
        val stack = routes.value
        setRoutes(if (stack.last() == route) stack else stack + route)
    }

    /** One step back: `false`, and nothing changes, at the root. */
    fun pop(): Boolean {
        val stack = routes.value
        if (stack.size <= 1) return false
        setRoutes(stack.dropLast(1))
        return true
    }

    /**
     * A channel went away: its search and then its chat, when they are what's on top, leave the
     * stack (Back's place is what was under them).
     */
    fun closeChannel(channelId: String) {
        val search = top
        if (search is Route.Search && search.channelId == channelId) pop()
        val chat = top
        if (chat is Route.Channel && chat.channelId == channelId) pop()
    }

    /** Replaces the stack: the session changed, or another community was picked. */
    fun reset(route: Route) {
        setRoutes(listOf(route))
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

    /** Friends, from the inbox's entry: over the inbox, so Back goes there. Opened again it changes nothing. */
    fun openFriends() {
        val stack = routes.value
        if (stack.last() == Route.Friends) return
        setRoutes(listOf(Route.Inbox, Route.Friends))
    }

    /**
     * A conversation from the inbox, Friends (or a notification): over the inbox, and over Friends
     * when it was opened from there, so Back goes there.
     */
    fun openDm(id: String) {
        val stack = routes.value
        val base = if (stack.first() == Route.Inbox) stack.takeWhile { it == Route.Inbox || it == Route.Friends } else listOf(Route.Inbox)
        setRoutes(if (stack.last() == Route.Dm(id)) stack else base + Route.Dm(id))
    }

    /**
     * A conversation was left or is gone: it leaves the stack, wherever it is in it, and Back's
     * place is what was under it (the inbox). A conversation not in the stack changes nothing.
     */
    fun closeDm(id: String) {
        setRoutes(routes.value.filter { it != Route.Dm(id) }.ifEmpty { listOf(Route.Inbox) })
    }

    /**
     * Settings from the "All communities" sheet: the list, over wherever it was opened from (Back
     * returns there). Opened again (a double tap) it changes nothing.
     */
    fun openSettings() = push(Route.Settings())

    /** A section over the settings list: Back returns to the list. */
    fun openSettingsSection(section: SettingsSection) = push(Route.Settings(section))

    /** A community's settings list, over wherever it was opened from (the community's menu). */
    fun openCommunitySettings(communityId: String) = push(Route.CommunitySettings(communityId))

    /** A section over the community's settings list: Back returns to the list. */
    fun openCommunitySection(communityId: String, section: CommunitySection) =
        push(Route.CommunitySettings(communityId, section))

    /**
     * The user can't manage [communityId] any more, or it is gone: its settings leave the stack;
     * with [section], only that section's page (it was closed to them).
     */
    fun closeCommunitySettings(communityId: String, section: CommunitySection? = null) {
        val next = routes.value.filterNot {
            it is Route.CommunitySettings && it.communityId == communityId && (section == null || it.section == section)
        }
        setRoutes(next.ifEmpty { listOf(Route.Community(communityId)) })
    }

    /** The inbox, or a conversation over it, is on top: the dock's Inbox is the current place. */
    val inInbox: Boolean get() = routes.value.first() == Route.Inbox

    /** The community shown, if a community or one of its channels is on top. */
    val community: String?
        get() = when (val route = top) {
            is Route.Community -> route.id
            is Route.Channel -> route.communityId
            is Route.Voice -> route.communityId
            // A thread in a channel is that community's screen; one in a DM is no community's.
            is Route.Thread -> route.communityId
            // A channel's search is its community's; a DM's is none.
            is Route.Search -> route.communityId
            // Its settings too: a community that goes away takes them with it (AppModel.onCommunities).
            is Route.CommunitySettings -> route.communityId
            else -> null
        }
}

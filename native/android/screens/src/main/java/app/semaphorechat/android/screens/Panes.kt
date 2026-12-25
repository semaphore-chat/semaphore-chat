// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange

/**
 * What the route stack shows, as the layout templates see it: which template, and which route
 * fills each pane. Plain Kotlin over [Route], so the rules are unit-tested without Compose.
 */
sealed interface Frame {
    /** Three islands: [place] is `Route.Community(id)` or `Route.Inbox`; [detail] the centre, or null. */
    data class Lounge(val place: Route, val detail: Route?) : Frame

    /**
     * Settings with side navigation: [list] is `Settings(null)`, `CommunitySettings(id, null)`
     * or `InstanceAdmin()`; [detail] is the section page or a page over it, or null.
     */
    data class SettingsPages(val list: Route, val detail: Route?) : Frame

    /** Start, Connect, SignIn, Register, ForgotPassword, ResetPassword: single column. */
    data class Single(val route: Route) : Frame
}

/** The navigation row a settings page belongs to, for the frame's selected row. */
sealed interface NavSection {
    data class Settings(val section: SettingsSection) : NavSection
    data class Community(val section: CommunitySection) : NavSection
    data class InstanceAdmin(val section: InstanceAdminSection) : NavSection
}

/**
 * The frame [stack] renders, read from its top route. Every [Route] kind is handled here, so a
 * new route cannot be added without deciding where it belongs.
 */
fun frameOf(stack: List<Route>): Frame {
    val top = stack.last()
    return when (top) {
        Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword ->
            Frame.Single(top)
        is Route.Community -> Frame.Lounge(Route.Community(top.id), null)
        is Route.Channel -> Frame.Lounge(Route.Community(top.communityId), top)
        is Route.Voice -> Frame.Lounge(Route.Community(top.communityId), top)
        Route.Inbox -> Frame.Lounge(Route.Inbox, null)
        Route.Friends -> Frame.Lounge(Route.Inbox, top)
        is Route.Dm -> Frame.Lounge(Route.Inbox, top)
        is Route.DmCall -> Frame.Lounge(Route.Inbox, top)
        is Route.Thread -> Frame.Lounge(placeOf(top) ?: placeBelow(stack), top)
        is Route.Search -> Frame.Lounge(placeOf(top) ?: placeBelow(stack), top)
        is Route.Settings -> Frame.SettingsPages(Route.Settings(), top.takeIf { it.section != null })
        Route.Licences -> Frame.SettingsPages(Route.Settings(), top)
        Route.PushSetup, Route.PushTroubleshoot -> Frame.SettingsPages(Route.Settings(), top)
        is Route.CommunitySettings ->
            Frame.SettingsPages(Route.CommunitySettings(top.communityId), top.takeIf { it.section != null })
        is Route.ChannelSettings -> Frame.SettingsPages(Route.CommunitySettings(top.communityId), top)
        is Route.MentionGroupSettings -> Frame.SettingsPages(Route.CommunitySettings(top.communityId), top)
        is Route.RoleSettings -> Frame.SettingsPages(Route.CommunitySettings(top.communityId), top)
        is Route.RoleMembers -> Frame.SettingsPages(Route.CommunitySettings(top.communityId), top)
        is Route.MemberRoles -> Frame.SettingsPages(Route.CommunitySettings(top.communityId), top)
        is Route.InstanceAdmin -> Frame.SettingsPages(Route.InstanceAdmin(), top.takeUnless { it == Route.InstanceAdmin() })
    }
}

/** Which pane a phone shows for [frame]: the list when it has no detail, else the centre. */
fun phonePaneOf(frame: Frame): PhonePane = when (frame) {
    is Frame.Lounge -> if (frame.detail == null) PhonePane.Left else PhonePane.Centre
    is Frame.SettingsPages -> if (frame.detail == null) PhonePane.Left else PhonePane.Centre
    is Frame.Single -> PhonePane.Centre
}

/** The settings navigation row [route] belongs to, or null for a list root or a non-settings route. */
fun sectionOf(route: Route): NavSection? = when (route) {
    is Route.Settings -> route.section?.let { NavSection.Settings(it) }
    Route.Licences -> NavSection.Settings(SettingsSection.About)
    Route.PushSetup, Route.PushTroubleshoot -> NavSection.Settings(SettingsSection.Notifications)
    is Route.CommunitySettings -> route.section?.let { NavSection.Community(it) }
    is Route.ChannelSettings -> NavSection.Community(route.page.section)
    is Route.MentionGroupSettings -> NavSection.Community(CommunitySection.MentionGroups)
    is Route.RoleSettings, is Route.RoleMembers -> NavSection.Community(CommunitySection.Roles)
    is Route.MemberRoles -> NavSection.Community(CommunitySection.Members)
    is Route.InstanceAdmin -> {
        val section = when {
            route.userId != null -> InstanceAdminSection.Users
            route.communityId != null -> InstanceAdminSection.Communities
            route.roleId != null || route.newRole -> InstanceAdminSection.Roles
            else -> route.section
        }
        section?.let { NavSection.InstanceAdmin(it) }
    }
    Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword,
    is Route.Community, is Route.Channel, is Route.Voice, Route.Inbox, Route.Friends,
    is Route.Dm, is Route.Thread, is Route.Search, is Route.DmCall -> null
}

/** The place [route] names, if it is a Lounge route (a thread or search only when it names one). */
private fun placeOf(route: Route): Route? = when (route) {
    is Route.Community -> Route.Community(route.id)
    is Route.Channel -> Route.Community(route.communityId)
    is Route.Voice -> Route.Community(route.communityId)
    Route.Inbox, Route.Friends -> Route.Inbox
    is Route.Dm -> Route.Inbox
    is Route.DmCall -> Route.Inbox
    is Route.Thread -> route.communityId?.let { Route.Community(it) } ?: route.dmId?.let { Route.Inbox }
    is Route.Search -> route.communityId?.let { Route.Community(it) } ?: route.dmId?.let { Route.Inbox }
    Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword,
    is Route.Settings, Route.Licences, Route.PushSetup, Route.PushTroubleshoot,
    is Route.CommunitySettings, is Route.ChannelSettings, is Route.MentionGroupSettings,
    is Route.RoleSettings, is Route.RoleMembers, is Route.MemberRoles, is Route.InstanceAdmin -> null
}

/** The nearest place under [stack]'s top route, else the inbox. */
private fun placeBelow(stack: List<Route>): Route {
    for (i in stack.size - 2 downTo 0) placeOf(stack[i])?.let { return it }
    return Route.Inbox
}

/** The list [frame] shows beside its detail, or null for a single-column screen. */
internal fun listRootOf(frame: Frame): Route? = when (frame) {
    is Frame.Lounge -> frame.place
    is Frame.SettingsPages -> frame.list
    is Frame.Single -> null
}

/**
 * Whether the Lounge's left pane is the inbox: the New message picker belongs to that list, so it
 * opens beside Friends or a DM too, not only when the inbox itself is the top route.
 */
fun isInboxPlace(frame: Frame): Boolean = (frame as? Frame.Lounge)?.place == Route.Inbox

/**
 * The community whose members and channel menu a Lounge frame shows, or null when none. At
 * Compact and Wide it comes from the frame's place (the list beside the detail, whatever detail is
 * open); on a phone it is still the top route's community only, as before.
 */
fun membersCommunityOf(frame: Frame, top: Route, range: WidthRange): String? {
    if (range != WidthRange.Phone) return ((frame as? Frame.Lounge)?.place as? Route.Community)?.id
    return when (top) {
        is Route.Community -> top.id
        is Route.Channel -> top.communityId
        else -> null
    }
}

/** What the Wide window's third island shows: one thing at a time. */
sealed interface SidePanel {
    data class Search(val route: Route.Search) : SidePanel
    data class Pins(val communityId: String, val channelId: String) : SidePanel
    /** A community's members, or with [channelId] that channel's. */
    data class Members(val communityId: String, val channelId: String?) : SidePanel
    /** A direct message's details: a group's members. */
    data class Details(val dmId: String) : SidePanel
}

/**
 * The page [stack]'s sheets and side panel belong to: the top, or the conversation a search is
 * over, so that opening, closing or moving the search does not close what was opened there.
 */
fun anchorOf(stack: List<Route>): Route {
    val top = stack.last()
    val under = stack.getOrNull(stack.lastIndex - 1)
    if (top !is Route.Search) return top
    return when {
        under is Route.Channel && under.channelId == top.channelId -> under
        under is Route.Dm && under.id == top.dmId -> under
        else -> top
    }
}

/**
 * The side panel at [range] over [stack], or null: only at Wide, and only beside a community's
 * channel or home, or a direct message (a thread, a call and Friends have none). A search of the
 * conversation under it comes first, then its pins ([pinsFor]), then the members or details,
 * which show while the device keeps the list open ([listOpen]) or it was asked for here ([asked]).
 */
fun sidePanelOf(range: WidthRange, stack: List<Route>, listOpen: Boolean, asked: Boolean, pinsFor: String?): SidePanel? {
    if (range != WidthRange.Wide) return null
    val top = stack.last()
    val anchor = anchorOf(stack)
    if (top is Route.Search && anchor != top) return SidePanel.Search(top)
    val list = listOpen || asked
    return when (anchor) {
        is Route.Channel -> pinsFor?.let { SidePanel.Pins(anchor.communityId, it) }
            ?: SidePanel.Members(anchor.communityId, anchor.channelId).takeIf { list }
        is Route.Community -> anchor.id?.let { id ->
            pinsFor?.let { SidePanel.Pins(id, it) } ?: SidePanel.Members(id, null).takeIf { list }
        }
        is Route.Dm -> SidePanel.Details(anchor.id).takeIf { list }
        else -> null
    }
}

/**
 * Whether the page on top of a Lounge frame is the first page over its list, so its header has no
 * Back arrow beside the list. A page over Friends counts as first-level only when it is a DM; a
 * channel opened from an inbox mention over Friends is deeper and keeps its arrow.
 */
fun isFirstLevelPage(stack: List<Route>, frame: Frame.Lounge): Boolean {
    val beneath = stack.getOrNull(stack.lastIndex - 1) ?: return false
    val detail = frame.detail ?: return false
    return beneath == frame.place || (beneath == Route.Friends && detail is Route.Dm)
}

/**
 * Whether the page on top of a settings frame is a first-level section: the first page over its
 * list, so its header has no Back arrow while the list is beside it. A role editor, a user's page
 * and the like sit deeper and keep theirs.
 */
fun isFirstLevelSection(stack: List<Route>, frame: Frame.SettingsPages): Boolean {
    if (frame.detail == null) return false
    return stack.getOrNull(stack.lastIndex - 1) == frame.list
}

/** The accessible names of a settings layout's two panes. */
object SettingsPaneText {
    const val SECTIONS = "Sections"
    const val PAGE = "Settings page"
}

/**
 * What [settle] reads to choose a list's default detail: each community's channels and settings
 * rights, the last channel opened there, and the user's instance rights.
 */
data class SettleDefaults(
    /** Channels by community; a community absent from the map has not loaded. */
    val channels: Map<String, Load<CommunityChannels>> = emptyMap(),
    /** The last channel opened in each community, by channel id. */
    val lastViewed: Map<String, String> = emptyMap(),
    /** Each community's rights (which sections its settings show); absent while unknown. */
    val communityRights: Map<String, CommunityRights> = emptyMap(),
    /** The user's instance rights; null while unknown or not an admin. */
    val instanceRights: InstanceRights? = null,
)

/**
 * The default detail to push when a bare list root is on top at [range], or null. Compact and
 * Wide open a community's last-viewed text channel (else its first; once its channels are Ready)
 * or the list's first page; a phone never settles, so it is unchanged.
 */
fun settle(stack: List<Route>, range: WidthRange, defaults: SettleDefaults): Route? = when (range) {
    WidthRange.Phone -> null
    WidthRange.Compact, WidthRange.Wide -> settleAtTwoPane(stack.last(), defaults)
}

private fun settleAtTwoPane(top: Route, defaults: SettleDefaults): Route? {
    return when (top) {
        is Route.Community -> {
            val id = top.id ?: return null
            val channels = when (val load = defaults.channels[id]) {
                is Load.Ready -> load.value
                null, Load.Loading, is Load.Failed -> return null
            }
            val last = defaults.lastViewed[id]
            val channel = channels.text.firstOrNull { it.id == last } ?: channels.text.firstOrNull() ?: return null
            Route.Channel(id, channel.id)
        }
        Route.Inbox -> Route.Friends
        is Route.Settings -> if (top.section == null) Route.Settings(SettingsSection.Profile) else null
        is Route.CommunitySettings -> {
            if (top.section != null) return null
            val section = defaults.communityRights[top.communityId]?.sections()?.firstOrNull() ?: return null
            Route.CommunitySettings(top.communityId, section)
        }
        is Route.InstanceAdmin -> {
            if (top != Route.InstanceAdmin()) return null
            val section = defaults.instanceRights?.sections()?.firstOrNull() ?: return null
            Route.InstanceAdmin(section)
        }
        Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword,
        is Route.Channel, is Route.Voice, Route.Friends, is Route.Dm, is Route.Thread, is Route.Search,
        is Route.DmCall, Route.Licences, Route.PushSetup, Route.PushTroubleshoot,
        is Route.ChannelSettings, is Route.MentionGroupSettings, is Route.RoleSettings,
        is Route.RoleMembers, is Route.MemberRoles -> null
    }
}

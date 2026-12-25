// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import app.semaphorechat.android.screens.sidePanelOf
import app.semaphorechat.android.screens.anchorOf
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.collectOnMain
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.screens.MembersText
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.PinsText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchText
import app.semaphorechat.android.screens.SidePanel

/** Whether this device keeps the members (or a DM's details) open beside the chat. Open at first. */
internal class SidePanelPrefs(context: Context) {
    private val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    private var state by mutableStateOf(prefs.getBoolean(LIST_OPEN, true))

    var listOpen: Boolean
        get() = state
        set(value) {
            state = value
            prefs.edit().putBoolean(LIST_OPEN, value).apply()
        }

    companion object {
        const val FILE = "side_panel"
        const val LIST_OPEN = "list_open"
    }
}

/**
 * What a sheet shows below Wide and the side panel at Wide. Each is movable content, drawn in one
 * of the two places: a fold or a rotation moves it, with its store, scroll place and typed text.
 */
internal class PanelContents(
    /** A community's members, or a channel's. */
    val members: @Composable (communityId: String, channelId: String?, inPanel: Boolean) -> Unit,
    val pins: @Composable (communityId: String, channelId: String, inPanel: Boolean) -> Unit,
    /** A DM's details with its Add people picker and leave confirm. */
    val dm: @Composable (dmId: String, inPanel: Boolean) -> Unit,
    /** A search: the centre page below Wide. */
    val search: @Composable (route: Route.Search, inPanel: Boolean) -> Unit,
)

/** [closeList] is the panel's Close for the members and details. */
@Composable
internal fun rememberPanelContents(
    model: AppModel,
    shown: OpenSheets,
    closeList: () -> Unit,
    openProfile: (String) -> Unit,
): PanelContents {
    val sheets by rememberUpdatedState(shown)
    val close by rememberUpdatedState(closeList)
    val profile by rememberUpdatedState(openProfile)
    return remember(model) {
        PanelContents(
            members = movableContentOf { communityId: String, channelId: String?, inPanel: Boolean ->
                // A host of its own for each channel: a collected flow shows its last value for a
                // frame after a change, which would be another channel's people.
                key(communityId, channelId) {
                    MembersSheetHost(model, communityId, channelId = channelId, onOpen = { profile(it) }, inPanel = inPanel) {
                        if (inPanel) close() else sheets.members = false
                    }
                }
            },
            pins = movableContentOf { communityId: String, channelId: String, inPanel: Boolean ->
                key(channelId) {
                    PinsHost(model, communityId, channelId, rememberChatFormat(LocalContext.current), inPanel = inPanel) {
                        sheets.pinsFor = null
                    }
                }
            },
            dm = movableContentOf { dmId: String, inPanel: Boolean ->
                key(dmId) {
                    DmSheetsHost(
                        model,
                        dmId,
                        sheets.dmSheet,
                        onSheet = { sheets.dmSheet = it },
                        onOpenPerson = { profile(it) },
                        inPanel = inPanel,
                        onClosePanel = { close() },
                    )
                }
            },
            search = movableContentOf { route: Route.Search, inPanel: Boolean ->
                key(route) { SearchHost(model, route, rememberChatFormat(LocalContext.current), inPanel) }
            },
        )
    }
}

@Composable
internal fun SidePanelContent(panel: SidePanel, contents: PanelContents) {
    when (panel) {
        is SidePanel.Search -> contents.search(panel.route, true)
        is SidePanel.Pins -> contents.pins(panel.communityId, panel.channelId, true)
        is SidePanel.Members -> contents.members(panel.communityId, panel.channelId, true)
        is SidePanel.Details -> contents.dm(panel.dmId, true)
    }
}

/** The side panel's landmark name. */
internal fun sidePanelLabel(panel: SidePanel): String = when (panel) {
    is SidePanel.Search -> SearchText.TITLE
    is SidePanel.Pins -> PinsText.TITLE
    is SidePanel.Members -> MembersText.TITLE
    is SidePanel.Details -> PeopleText.DETAILS
}

/**
 * The side panel as Screens wires it: what it shows, and what the header buttons that share its
 * place do. [membersOpen][OpenSheets.members] and the DM's Details are the same question asked for
 * here; below Wide they are sheets.
 */
internal class SidePanelWiring(
    private val model: AppModel,
    private val shown: OpenSheets,
    private val prefs: SidePanelPrefs,
    range: WidthRange,
    private val stack: List<Route>,
) {
    private val anchor = anchorOf(stack)

    val panel: SidePanel? = sidePanelOf(
        range,
        stack,
        listOpen = prefs.listOpen,
        asked = if (anchor is Route.Dm) shown.dmSheet != DmSheet.None else shown.members,
        pinsFor = shown.pinsFor,
    )

    /** The Members (or Details) button shows and hides the list beside the chat. */
    val listBeside: Boolean =
        range == WidthRange.Wide && (anchor is Route.Channel || anchor is Route.Community || anchor is Route.Dm)

    /** The page the in-app ring is judged by: beside a search, the conversation that has the prompt. */
    val ringRoute: Route = if (panel is SidePanel.Search) anchor else stack.last()

    fun closeList() {
        prefs.listOpen = false
        shown.members = false
        shown.dmSheet = DmSheet.None
    }

    private fun toggleList() {
        if (panel is SidePanel.Members || panel is SidePanel.Details) {
            closeList()
        } else {
            prefs.listOpen = true
            if (anchor is Route.Dm) shown.dmSheet = DmSheet.Details else shown.members = true
            shown.pinsFor = null
            if (stack.last() is Route.Search) model.back()
        }
    }

    fun openMembers() {
        if (listBeside && anchor !is Route.Dm) toggleList() else shown.members = true
    }

    fun openDmDetails() {
        if (listBeside && anchor is Route.Dm) toggleList() else shown.dmSheet = DmSheet.Details
    }
}

/**
 * The channel menu's "Pinned messages". The pins, the search and the members replace each other.
 * A search of the conversation under it leaves first. Another channel's search is a page of its
 * own: it stays, with the pins over it (popping it would drop the sheets' state with it).
 */
internal fun openPinsFromMenu(model: AppModel, shown: OpenSheets, channelId: String) {
    shown.members = false
    val stack = model.navigator.stack.value
    if (stack.last() is Route.Search && anchorOf(stack) !is Route.Search) model.back()
    shown.pinsFor = channelId
}

/** The channel menu's "Search messages". */
internal fun openSearchFromMenu(model: AppModel, shown: OpenSheets, communityId: String, channelId: String) {
    shown.members = false
    shown.pinsFor = null
    if (model.navigator.top is Route.Search) model.back()
    model.openSearch(communityId = communityId, channelId = channelId)
}

/**
 * The community whose long-pressed member's actions show over its listed members, or null. The
 * list going closes them. Opened in the side panel, the list counts as asked for, so a narrower
 * window keeps them.
 */
@Composable
internal fun memberMenuOver(model: AppModel, shown: OpenSheets, panel: SidePanel?, community: String?): String? {
    val menu by model.store.moderation.menu.collectOnMain()
    val listed = shown.members || panel is SidePanel.Members
    val over = menu?.key?.communityId?.takeIf { listed && it == community && shown.profileUser == null }
    val inPanel = over != null && panel is SidePanel.Members
    LaunchedEffect(inPanel) { if (inPanel) shown.members = true }
    // The members closed (or another screen's started closed): its member's actions go too.
    LaunchedEffect(listed) { if (!listed) model.store.moderation.closeMenu() }
    return over
}

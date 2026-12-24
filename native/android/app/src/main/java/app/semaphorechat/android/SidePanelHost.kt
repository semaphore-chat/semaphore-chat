// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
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

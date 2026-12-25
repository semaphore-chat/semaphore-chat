// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.screens

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.OverlayFrame
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.ThreeIslands
import app.semaphorechat.android.kit.layout.WidthRange

/** The accessible names of the Lounge's two panes. */
object LoungePaneText {
    const val CHANNELS = "Channels"
    const val CONVERSATIONS = "Direct messages"
    const val CENTRE = "Conversation"
    const val THREAD = "Thread"
    const val FRIENDS = "Friends"
    const val SEARCH = "Search"
    const val CALL = "Call"
}

/** The centre pane's accessible name for [detail]: what is open there, in the screens' own words. */
fun loungeCentreLabel(detail: Route?): String = when (detail) {
    is Route.Thread -> LoungePaneText.THREAD
    Route.Friends -> LoungePaneText.FRIENDS
    is Route.Search -> LoungePaneText.SEARCH
    is Route.DmCall, is Route.Voice -> LoungePaneText.CALL
    else -> LoungePaneText.CENTRE
}

/**
 * The Lounge frame (the guide's Three islands, in the Android kit's [ThreeIslands]): the dock, the
 * [left] list (a community's channels or the inbox), the [centre] and, at Compact and Wide, the
 * [callSlot] under the list; and the "All communities" sheet over it. A phone shows [phonePane]
 * only: the list above the dock bar, or the detail bare, as the screen alone would draw it (the
 * dock and the call slot then wait). The other pane stays composed.
 *
 * Sheets that belong to a pane (a community's menu, a mention's options) are drawn with
 * [Overlay][app.semaphorechat.android.kit.Overlay], over the whole frame and not inside their island.
 */
@Composable
fun LoungeLayout(
    communities: Load<List<CommunitySummary>>,
    current: String?,
    inboxCurrent: Boolean,
    inboxCount: Int,
    allOpen: Boolean,
    sheetQuery: String,
    onSheetQuery: (String) -> Unit,
    onOpenCommunity: (String) -> Unit,
    onOpenInbox: () -> Unit,
    onOpenAll: () -> Unit,
    onCloseAll: () -> Unit,
    leftLabel: String,
    left: @Composable () -> Unit,
    centre: @Composable () -> Unit,
    centreLabel: String = LoungePaneText.CENTRE,
    onOpenSettings: (() -> Unit)? = null,
    onSignOut: (() -> Unit)? = null,
    onAddCommunity: ((CommunityAddStart) -> Unit)? = null,
    /** The list failed to load: the sheet's Try again reads it again. */
    onRetry: () -> Unit,
    phonePane: PhonePane = PhonePane.Left,
    callSlot: (@Composable () -> Unit)? = null,
    /** The side panel at Wide ([SidePanel]), named [rightLabel]. */
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
) {
    val phone = LocalWidthRange.current == WidthRange.Phone
    // A phone's detail is its own whole screen: no dock bar, and the call bar stays at the top.
    val bare = phone && phonePane == PhonePane.Centre
    OverlayFrame {
        ThreeIslands(
            left = left,
            leftLabel = leftLabel,
            centre = centre,
            centreLabel = centreLabel,
            dock = if (bare) {
                null
            } else {
                {
                    CommunityDock(
                        communities,
                        current,
                        inboxCurrent,
                        inboxCount,
                        onOpenCommunity,
                        onOpenInbox,
                        onOpenAll,
                        onAdd = onAddCommunity?.let { add -> { add(CommunityAddStart.Choose) } },
                    )
                }
            },
            callSlot = if (phone) null else callSlot,
            phonePane = phonePane,
            phoneCentreBare = true,
            phonePaneTitles = false,
            right = right,
            rightLabel = rightLabel,
        )
        if (!bare) {
            AllCommunitiesSheet(
                open = allOpen,
                communities = communities,
                current = current,
                query = sheetQuery,
                onQuery = onSheetQuery,
                onOpenCommunity = onOpenCommunity,
                onClose = onCloseAll,
                onOpenSettings = onOpenSettings,
                onSignOut = onSignOut,
                onAdd = onAddCommunity?.let { add -> { add(CommunityAddStart.Choose) } },
                onRetry = onRetry,
            )
        }
    }
}

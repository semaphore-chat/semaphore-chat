// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ShareSheet
import app.semaphorechat.android.screens.ShareSheetActions
import app.semaphorechat.android.screens.ShareSheetModel
import app.semaphorechat.android.screens.ShareTarget
import app.semaphorechat.android.screens.ShareText

/** The routes of a signed-in session: a share's picker shows over these, and waits on the others. */
fun signedInRoute(route: Route): Boolean = when (route) {
    Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword -> false
    else -> true
}

/**
 * The "Share to" picker over the app while a share waits ([ShareStore.pending]) and the session
 * is signed in (#1178). A share sent while signed out waits for the sign-in. A direct-share
 * shortcut's conversation opens without the picker once the files are copied, if this account
 * still has it. A pick opens the conversation with the text and files in its composer, unsent.
 */
@Composable
fun ShareHost(model: AppModel, shares: ShareStore, route: Route, maxFileBytes: () -> Long?) {
    val pending by shares.pending.collectOnMain()
    val share = pending ?: return
    if (!signedInRoute(route)) return
    val context = LocalContext.current
    var query by rememberSaveable(share.id) { mutableStateOf("") }
    var notice by remember(share.id) { mutableStateOf<String?>(null) }
    // The lists the picker reads: the DMs (core reads them once watched) and each community's channels.
    LaunchedEffect(model) { model.store.watchInbox() }
    val inbox by model.store.inbox.state.collectOnMain()
    val communities by model.store.communities.collectOnMain()
    val recent by model.recents.keys.collectOnMain()
    val communityList = (communities as? Load.Ready)?.value.orEmpty()
    val channels = HashMap<String, CommunityChannels?>()
    communityList.forEach { community ->
        key(community.id) {
            val load by remember(community.id) { model.store.watch(community.id) }.collectOnMain()
            channels[community.id] = (load as? Load.Ready)?.value
        }
    }
    // The conversation picked, until the share is handed to it.
    var chosen by remember(share.id) { mutableStateOf<ShareTarget?>(null) }
    val deliver: (ShareTarget) -> Unit = deliver@{ target ->
        if (!model.canShareTo(target)) {
            notice = "You can't share there any more"
            return@deliver
        }
        if (!share.copying) chosen = target
    }
    LaunchedEffect(share.id, chosen) {
        val target = chosen ?: return@LaunchedEffect
        if (maxFileBytes() == null) notice = SHARE_CONNECTING
        // A cold start: a large share waits for the server's limit rather than meet the fallback.
        val limit = shareLimit(share.files, maxFileBytes)
        chosen = null
        if (limit == null) {
            notice = SHARE_NOT_CONNECTED
            return@LaunchedEffect
        }
        val taken = shares.take() ?: return@LaunchedEffect
        val outgoing = outgoingDir(context)
        model.openShared(target, taken.text, taken.files.map { it.picked(outgoing) }, limit, taken.problem)
    }
    val dms = (inbox.dms as? Load.Ready)?.value
    // Every list a shortcut's conversation can be in has loaded (on a cold start they come after the share).
    val listsReady = dms != null && communities is Load.Ready && communityList.all { channels[it.id] != null }
    // Direct share: straight to the conversation once the files are in and the lists have loaded,
    // when this account has it; else the picker stays.
    LaunchedEffect(share.id, share.copying, listsReady) {
        val shortcut = share.shortcutId ?: return@LaunchedEffect
        if (share.copying || !listsReady) return@LaunchedEffect
        model.shareTargetOf(shortcut)?.let(deliver)
    }
    val sections = shareSections(query, dms.orEmpty(), communityList, channels, recent)
    val sheet = ShareSheetModel(
        summary = ShareText.summary(share.text, share.names),
        copying = share.copying,
        copied = share.copied,
        total = share.total,
        problem = notice ?: share.problem,
        query = query,
        sections = sections,
        loading = sections.isEmpty() && (dms == null || communities !is Load.Ready),
    )
    ShareSheet(
        open = true,
        model = sheet,
        actions = ShareSheetActions(
            onQuery = { query = it },
            onPick = deliver,
            onClose = shares::cancel,
        ),
    )
}

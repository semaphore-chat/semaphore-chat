// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.PrejoinModel
import java.text.DateFormat
import java.util.Date
import uniffi.semaphore.LoadState
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoicePreJoinView

private fun joinMode(mode: VoiceJoinMode): JoinMode = when (mode) {
    VoiceJoinMode.NONE -> JoinMode.None
    VoiceJoinMode.LISTEN_ONLY -> JoinMode.ListenOnly
    VoiceJoinMode.FULL -> JoinMode.Full
}

/**
 * Core's pre-join as the sheet draws it. [people] is `null` until the presence read has come
 * back; `users` is what it holds meanwhile (the fake server and the server agree it is empty).
 */
fun prejoinModel(
    view: VoicePreJoinView,
    micDenied: Boolean,
    time: (Long) -> String = { DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it)) },
): PrejoinModel {
    val loaded = when (view.state) {
        LoadState.Ready, is LoadState.Failed -> true
        LoadState.Loading -> false
    }
    val people = if (loaded) view.users.map { PersonItem(it.id, personName(it.displayName, it.username), avatarFileId = it.avatarFileId) } else null
    return PrejoinModel(
        roomName = view.channelName,
        people = people,
        mode = joinMode(view.mode),
        micDenied = micDenied,
        timedOutUntil = view.timedOutUntilMs?.let(time),
        elsewhere = view.connectedElsewhere,
    )
}

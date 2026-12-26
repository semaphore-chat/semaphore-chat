// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.PrejoinPerson
import java.text.DateFormat
import java.util.Date
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.LoadState
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoicePreJoinView

private fun joinMode(mode: VoiceJoinMode): JoinMode = when (mode) {
    VoiceJoinMode.NONE -> JoinMode.None
    VoiceJoinMode.LISTEN_ONLY -> JoinMode.ListenOnly
    VoiceJoinMode.FULL -> JoinMode.Full
}

/**
 * What the sheet reads: core's pre-join, and who in the room is deafened or muted by a
 * moderator. Someone's own mute is not known before joining, so there is none here.
 */
data class PrejoinRead(
    val view: VoicePreJoinView,
    val deafened: List<String> = emptyList(),
    val serverMuted: List<String> = emptyList(),
    /** Core's sentence for each person whose replay keeps the room's voices, by user id. */
    val replays: Map<String, String> = emptyMap(),
)

/** [view] with the marks on its channel's row in [rows]. */
fun prejoinRead(view: VoicePreJoinView, rows: List<ChannelRow>): PrejoinRead {
    val row = rows.firstOrNull { it.id == view.channelId }
    return PrejoinRead(
        view,
        row?.voiceDeafened.orEmpty(),
        row?.voiceServerMuted.orEmpty(),
        row?.voiceReplays.orEmpty().associate { it.userId to it.text },
    )
}

/**
 * Core's pre-join as the sheet draws it. [people] is `null` until the presence read has come
 * back; `users` is what it holds meanwhile (the fake server and the server agree it is empty).
 */
fun prejoinModel(
    read: PrejoinRead,
    micDenied: Boolean,
    time: (Long) -> String = ::shortTime,
    /** The signed-in user's id, to mark their own row. */
    me: String? = null,
): PrejoinModel {
    val view = read.view
    val loaded = when (view.state) {
        LoadState.Ready, is LoadState.Failed -> true
        LoadState.Loading -> false
    }
    val people = if (loaded) view.users.map {
        PrejoinPerson(
            it.id,
            personName(it.displayName, it.username),
            avatarFileId = it.avatarFileId,
            deafened = it.id in read.deafened,
            serverMuted = it.id in read.serverMuted,
            replay = read.replays[it.id],
            you = it.id == me,
        )
    } else null
    return PrejoinModel(
        roomName = view.channelName,
        people = people,
        mode = joinMode(view.mode),
        micDenied = micDenied,
        timedOutUntil = view.timedOutUntilMs?.let(time),
        elsewhere = view.connectedElsewhere,
        elsewhereServer = view.elsewhereNote,
    )
}

/** A time of day as the call shows it (a timeout's end). */
internal fun shortTime(millis: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(millis))

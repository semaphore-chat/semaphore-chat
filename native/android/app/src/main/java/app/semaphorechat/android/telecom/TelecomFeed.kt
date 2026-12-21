// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring

/**
 * Turns the app's state into the controller's [TelecomInputs]: core's ring, the room the voice
 * store holds, its name and whether it was started with video, and whether Telecom may be used
 * ([enabled]: registered and the switch on, read at each push; [answerable]: a system answer could be joined). Plain
 * functions in and out, so the JVM test needs no Android.
 *
 * Both incoming rings and DM rooms we joined ourselves go through Telecom; channel calls do not
 * (the controller adds a room only when it is a [DmCallRef]).
 */
class TelecomFeed(
    private val send: (TelecomInputs) -> Unit,
    private val enabled: () -> Boolean,
    private val answerable: () -> Boolean,
    private val room: () -> CallRoomRef?,
    private val connected: () -> Boolean,
    private val others: () -> Int,
    private val dmName: () -> String = { "" },
    private val dmVideo: () -> Boolean = { false },
) {
    /** Called whenever the ring or the call changes ([app.semaphorechat.android.IncomingCalls.refresh]). */
    @Synchronized
    fun push(ring: Ring?) = send(
        TelecomInputs(
            ring = ring,
            room = room(),
            connected = connected(),
            othersInRoom = others(),
            dmVideo = dmVideo(),
            dmName = dmName(),
            enabled = enabled(),
            answerable = answerable(),
            outgoing = true,
        ),
    )
}

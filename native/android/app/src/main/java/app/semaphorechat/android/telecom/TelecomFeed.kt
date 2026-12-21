// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.Ring

/**
 * Turns the app's state into the controller's [TelecomInputs]: core's ring, the room the voice
 * store holds, and whether Telecom may be used ([enabled]: switched on and registered;
 * [answerable]: a system answer could be joined). Plain functions in and out, so the JVM test
 * needs no Android.
 *
 * Only incoming calls go through Telecom for now: [TelecomInputs.outgoing] is false.
 */
class TelecomFeed(
    private val send: (TelecomInputs) -> Unit,
    private val enabled: () -> Boolean,
    private val answerable: () -> Boolean,
    private val room: () -> CallRoomRef?,
    private val connected: () -> Boolean,
    private val others: () -> Int,
) {
    /** Called whenever the ring or the call changes ([app.semaphorechat.android.IncomingCalls.refresh]). */
    @Synchronized
    fun push(ring: Ring?) = send(
        TelecomInputs(
            ring = ring,
            room = room(),
            connected = connected(),
            othersInRoom = others(),
            enabled = enabled(),
            answerable = answerable(),
            outgoing = false,
        ),
    )
}

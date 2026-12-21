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
 * store holds, and whether Telecom may be used (registered, the microphone granted). It also
 * notices a DM call that is over (the room was that DM's and now is not) and says so through
 * [ended], so the Telecom call of an answered ring does not outlive the call. Plain functions in
 * and out, so the JVM test needs no Android.
 *
 * Only incoming calls go through Telecom for now: [TelecomInputs.outgoing] is false.
 */
class TelecomFeed(
    private val send: (TelecomInputs) -> Unit,
    private val ended: (dmGroupId: String) -> Unit,
    private val enabled: () -> Boolean,
    private val micAllowed: () -> Boolean,
    private val room: () -> CallRoomRef?,
    private val connected: () -> Boolean,
    private val others: () -> Int,
) {
    private var lastRoomDm: String? = null

    /** Called whenever the ring or the call changes ([app.semaphorechat.android.IncomingCalls.refresh]). */
    @Synchronized
    fun push(ring: Ring?) {
        val current = room()
        val roomDm = (current as? DmCallRef)?.dmGroupId
        val previous = lastRoomDm
        lastRoomDm = roomDm
        send(
            TelecomInputs(
                ring = ring,
                room = current,
                connected = connected(),
                othersInRoom = others(),
                enabled = enabled(),
                micAllowed = micAllowed(),
                outgoing = false,
            ),
        )
        if (previous != null && previous != roomDm) ended(previous)
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.ParcelFileDescriptor
import androidx.test.platform.app.InstrumentationRegistry

/**
 * A call's WebRTC connections as libwebrtc logged them: each signaling state change is a line
 * `Session: <id> Old state: <from> New state: <to>` under the tag `sdp_offer_answer.cc`.
 *
 * The SDK hides its peer connections, so this is how a device test tells what the sending
 * (publisher) connection is doing when a track does not reach LiveKit. A sending connection left
 * in `have-local-offer` sent an offer that was never answered, and every later publish waits
 * behind it (#1303).
 */
internal object PeerConnectionLog {
    /** One connection: [sending] when its first change was making a local offer (the publisher). */
    data class Connection(val session: String, val sending: Boolean, val state: String, val since: String)

    private val change = Regex("""^(\S+ \S+)\s.*Session: (\d+) Old state: (\S+) New state: (\S+)""")

    /** The connections in [logcat], in the order they first appear. */
    fun connections(logcat: String): List<Connection> {
        val found = LinkedHashMap<String, Connection>()
        logcat.lineSequence().forEach { line ->
            val match = change.find(line) ?: return@forEach
            val (time, session, from, to) = match.destructured
            val known = found[session]
            val sending = known?.sending ?: (from == "stable" && to == "have-local-offer")
            found[session] = Connection(session, sending, to, time)
        }
        return found.values.toList()
    }

    /** The open (not closed) sending connections in [logcat]. */
    fun openSending(logcat: String): List<Connection> =
        connections(logcat).filter { it.sending && it.state != "closed" }

    /** Whether [logcat] has an open sending connection still waiting for its answer. */
    fun publisherAwaitsAnswer(logcat: String): Boolean = openSending(logcat).any { it.state == "have-local-offer" }

    /** For a failure message: each open connection's role and its state since when. */
    fun describe(logcat: String): String {
        val open = connections(logcat).filter { it.state != "closed" }
        if (open.isEmpty()) return "no open peer connection logged"
        return open.joinToString("; ") { c ->
            val role = if (c.sending) "sending (publisher)" else "receiving (subscriber)"
            val note = if (c.sending && c.state == "have-local-offer") ", its offer unanswered" else ""
            "$role connection ${c.session}: ${c.state} since ${c.since}$note"
        }
    }

    /** The device's logcat buffer now; [connections] picks libwebrtc's lines out of it. */
    fun read(): String = shell("logcat -d -v time")

    /** Clears the device's logcat buffer. */
    fun clear() {
        shell("logcat -c")
    }

    private fun shell(command: String): String {
        val pfd: ParcelFileDescriptor = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
        return ParcelFileDescriptor.AutoCloseInputStream(pfd).bufferedReader().use { it.readText() }
    }
}

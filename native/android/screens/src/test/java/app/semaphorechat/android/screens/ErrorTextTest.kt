// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ErrorTextTest {
    @Test
    fun aRestoreFailureSaysWhy() {
        val server = "https://chat.lumen.studio"
        val offline = startUnreachableText(StartState.Unreachable(server, "CLIENT_UNREACHABLE", "x"))
        assertEquals("Can't reach chat.lumen.studio", offline.first)
        assertTrue(offline.second.startsWith("Check your connection"))
        val tls = startUnreachableText(StartState.Unreachable(server, "CLIENT_TLS", "x"))
        assertEquals("The connection isn't secure", tls.first)
        assertTrue(!tls.second.contains("Check your connection"))
        val storage = startUnreachableText(StartState.Unreachable(server, StartState.STORE_UNREADABLE, ""))
        assertTrue(storage.second.contains("doesn't sign you out"))
        val line = "The server answered with an error. Try again in a moment."
        val failed = startUnreachableText(StartState.Unreachable(server, "UNKNOWN", line))
        assertEquals("chat.lumen.studio had a problem" to line, failed)
    }
}

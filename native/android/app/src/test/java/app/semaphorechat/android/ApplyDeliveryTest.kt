// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.DistributorOption
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.ConnectionState

/** [applyDelivery]: what the delivery decision does with facts that took a network read. */
class ApplyDeliveryTest {
    private fun facts(signedIn: Boolean) = PushFacts(
        signedIn = signedIn,
        notificationsAllowed = true,
        canAskPermission = false,
        channels = emptyList(),
        ignoringBatteryOptimizations = true,
        installed = emptyList<DistributorOption>(),
        saved = null,
        pushEnabled = null,
        accepted = false,
    )

    private fun run(signsOutMeanwhile: Boolean): List<String> = runBlocking {
        var signedIn = true
        val log = mutableListOf<String>()
        applyDelivery(
            // The VAPID key read waits on the network; the session can end during it.
            gather = { facts(signedIn).also { if (signsOutMeanwhile) signedIn = false } },
            signedIn = { signedIn },
            start = { log += "start" },
            stop = { log += "stop" },
            register = { log += "register" },
        )
        log
    }

    @Test
    fun withTheSessionStillThereTheBackgroundConnectionStarts() {
        assertEquals(listOf("start"), run(signsOutMeanwhile = false))
    }

    @Test
    fun aSignOutDuringTheReadDoesNotStartItAgain() {
        assertEquals(listOf("stop"), run(signsOutMeanwhile = true))
    }

    @Test
    fun aServerThatCannotBeAskedStartsNoConnectionBesideAcceptedPush() = runBlocking {
        val log = mutableListOf<String>()
        val ntfy = DistributorOption("io.heckel.ntfy", "ntfy")
        applyDelivery(
            gather = { facts(signedIn = true).copy(installed = listOf(ntfy), saved = ntfy.packageName, accepted = true) },
            signedIn = { true },
            start = { log += "start" },
            stop = { log += "stop" },
            register = { log += "register" },
        )
        assertEquals(listOf("stop", "register"), log)
    }

    @Test
    fun pushIsTriedAgainEachTimeTheConnectionComesUp() = runBlocking {
        var tries = 0
        onEachConnect(
            flowOf(
                ConnectionState.DISCONNECTED, ConnectionState.CONNECTED, ConnectionState.CONNECTED,
                ConnectionState.OFFLINE, ConnectionState.CONNECTED,
            ),
        ) { tries++ }
        assertEquals(2, tries)
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.DistributorOption
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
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
            register = { log += "register"; true },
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
            register = { log += "register"; true },
        )
        assertEquals(listOf("stop", "register"), log)
    }

    @Test
    fun rightAfterARefusalTheConnectionStandsInAndNothingIsRegistered() = runBlocking {
        val ntfy = DistributorOption("io.heckel.ntfy", "ntfy")
        for (mayRegister in listOf(false, true)) {
            val log = mutableListOf<String>()
            applyDelivery(
                gather = { facts(signedIn = true).copy(installed = listOf(ntfy), saved = ntfy.packageName, pushEnabled = true) },
                signedIn = { true },
                start = { log += "start" },
                stop = { log += "stop" },
                register = { log += "register"; true },
                mayRegister = mayRegister,
            )
            assertEquals(if (mayRegister) listOf("start", "register") else listOf("start"), log)
        }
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

    private fun onReconnect(taken: Boolean): List<String> = runBlocking {
        val log = mutableListOf<String>()
        val ntfy = DistributorOption("io.heckel.ntfy", "ntfy")
        applyDelivery(
            gather = {
                facts(signedIn = true)
                    .copy(installed = listOf(ntfy), saved = ntfy.packageName, accepted = true, pushEnabled = true)
            },
            signedIn = { true },
            start = { log += "start" },
            stop = { log += "stop" },
            register = { log += "register"; taken },
            confirmFirst = true,
        )
        log
    }

    @Test
    fun aReconnectKeepsTheConnectionUntilTheServerTookThePushEndpointAgain() {
        assertEquals(listOf("register", "stop"), onReconnect(taken = true))
        assertEquals(listOf("register"), onReconnect(taken = false))
    }

    @Test
    fun aReconnectDuringARetryIsTriedToo() = runBlocking {
        val connection = MutableStateFlow(ConnectionState.CONNECTED)
        val tries = Channel<Unit>(Channel.UNLIMITED)
        val answer = Channel<Unit>()
        val watch = launch { onEachConnect(connection) { tries.send(Unit); answer.receive() } }
        withTimeout(10_000) {
            tries.receive()
            connection.value = ConnectionState.OFFLINE
            repeat(5) { yield() }
            connection.value = ConnectionState.CONNECTED
            repeat(5) { yield() }
            answer.send(Unit)
            tries.receive()
        }
        watch.cancel()
    }
}

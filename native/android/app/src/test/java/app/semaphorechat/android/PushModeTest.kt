// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * [PushMode.decide]: push only with a signed-in app, notifications allowed, a server that has
 * push configured, an installed distributor whose saved registration the server accepted. Every
 * other reachable state keeps the socket service, and nothing to show a notification with is Off.
 */
class PushModeTest {
    private fun decide(
        signedIn: Boolean = true,
        notificationsAllowed: Boolean = true,
        savedDistributorInstalled: Boolean = true,
        anyDistributorInstalled: Boolean = true,
        registrationAccepted: Boolean = true,
        pushEnabled: Boolean = true,
    ) = PushMode.decide(
        signedIn,
        notificationsAllowed,
        savedDistributorInstalled,
        anyDistributorInstalled,
        registrationAccepted,
        pushEnabled,
    )

    @Test
    fun pushNeedsEveryCondition() {
        assertEquals(PushMode.Push, decide())
        assertEquals(PushMode.Off, decide(signedIn = false))
        assertEquals(PushMode.Off, decide(notificationsAllowed = false))
        assertEquals(PushMode.Socket, decide(pushEnabled = false))
        assertEquals(PushMode.Socket, decide(anyDistributorInstalled = false))
        assertEquals(PushMode.Socket, decide(savedDistributorInstalled = false))
        assertEquals(PushMode.Socket, decide(registrationAccepted = false))
    }

    @Test
    fun onlyTheSixInputsMatter() {
        for (mask in 0 until 64) {
            fun bit(shift: Int) = (mask shr shift) and 1 == 1
            val signedIn = bit(0)
            val notifications = bit(1)
            val saved = bit(2)
            val any = bit(3)
            val accepted = bit(4)
            val enabled = bit(5)
            val expected = when {
                !signedIn || !notifications -> PushMode.Off
                !enabled || !any || !saved || !accepted -> PushMode.Socket
                else -> PushMode.Push
            }
            assertEquals(
                "mask $mask ($signedIn $notifications $saved $any $accepted $enabled)",
                expected,
                decide(signedIn, notifications, saved, any, accepted, enabled),
            )
        }
    }

    @Test
    fun aSavedDistributorThatWasUninstalledFallsBackToTheSocket() {
        // Another distributor is installed: the app can register again, but not before it has.
        assertEquals(PushMode.Socket, decide(savedDistributorInstalled = false, registrationAccepted = true))
        assertEquals(PushMode.Socket, decide(anyDistributorInstalled = false, registrationAccepted = true))
    }

    @Test
    fun pushDisabledOnTheServerKeepsTheSocketEvenAfterAnOldSubscription() {
        assertEquals(PushMode.Socket, decide(pushEnabled = false, registrationAccepted = true))
    }
}

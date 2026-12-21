// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NewNetworksTest {
    @Test
    fun theNetworkAlreadyThereIsNoNews() {
        val networks = NewNetworks("wifi")
        assertFalse(networks.cameUp("wifi"))
        assertTrue("it went away and came back", networks.cameUp("wifi"))
    }

    @Test
    fun anotherNetworkIs() {
        val networks = NewNetworks("wifi")
        assertTrue(networks.cameUp("mobile"))
        assertTrue(networks.cameUp("wifi"))
    }

    @Test
    fun withNoneAtTheStartTheFirstOneIs() {
        assertTrue(NewNetworks(null).cameUp("wifi"))
    }
}

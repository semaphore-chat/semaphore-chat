// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TopChromeTest {
    private val release = UpdateInfo("1.0.0", "https://example.test/app.apk", "0".repeat(64), 1, null)

    @Test
    fun theUpdateRowHidesDuringACall() {
        assertTrue(updateRowShown(UpdateState.Available(release), null, inCall = false))
        assertFalse(updateRowShown(UpdateState.Available(release), null, inCall = true))
        assertFalse(updateRowShown(UpdateState.Downloading(release, 0, 1), null, inCall = true))
    }

    @Test
    fun aClosedRowComesBackForADownloadUnderWay() {
        assertFalse(updateRowShown(UpdateState.NeedsPermission(release), "1.0.0", inCall = false))
        assertFalse(updateRowShown(UpdateState.Failed(release, "no"), "1.0.0", inCall = false))
        assertTrue(updateRowShown(UpdateState.Downloading(release, 0, 1), "1.0.0", inCall = false))
    }

    @Test
    fun theConnectionLineShowsOnEverySignedInScreenButChats() {
        val offline = ChatConnection.Offline
        listOf(Route.Community("c"), Route.Inbox, Route.Friends, Route.Settings(), Route.Voice("c", "v")).forEach {
            assertEquals("$it", offline, shellConnection(it, offline))
        }
        // These draw their own, or are before sign-in.
        listOf(Route.Channel("c", "h"), Route.Dm("d"), Route.Thread("m", "c", "h"), Route.SignIn, Route.Start).forEach {
            assertEquals("$it", ChatConnection.Live, shellConnection(it, offline))
        }
    }
}

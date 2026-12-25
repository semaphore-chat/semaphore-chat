// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The call details sheet's words and the failed-join alert's, without Compose. */
class CallDetailsTest {
    @Test
    fun anEventLineStopsBeforeTheErrorsOwnWords() {
        assertEquals("join failed (MediaUnreachable)", eventShown("join failed (MediaUnreachable): dial 10.0.0.7:7880: refused"))
        assertEquals("connected", eventShown("connected"))
        assertEquals("joining channel", eventShown("joining channel"))
    }

    @Test
    fun mediaRowsSayDashForWhatIsNotMeasured() {
        val empty = mediaRows(CallMediaDetails())
        assertEquals(
            listOf(
                "ICE candidates" to "—",
                "Round trip" to "—",
                "Packet loss" to "—",
                "Jitter" to "—",
                "Audio codec" to "—",
                "Bitrate" to "— in / — out",
            ),
            empty,
        )
        val full = mediaRows(CallMediaDetails(listOf("host", "relay"), 38, 0.44f, 6, Triple(1280, 720, 30), "opus", 142, 96)).toMap()
        assertEquals("host, relay", full["ICE candidates"])
        assertEquals("38 ms", full["Round trip"])
        assertEquals("0.4%", full["Packet loss"])
        assertEquals("1280x720 · 30 fps", full["Sending"])
        assertEquals("142 kbps in / 96 kbps out", full["Bitrate"])
    }

    @Test
    fun timesAndDurations() {
        assertEquals("09:34:56", detailsClock(1_765_532_096_000L, ZoneId.of("UTC")))
        assertEquals("15.2 s", durationText(15_200))
        assertEquals("0.8 s", durationText(812))
    }

    @Test
    fun theServerRowShowsAHostNameButNeverAnAddress() {
        assertEquals("livekit.example.org", serverHostShown("livekit.example.org"))
        assertEquals("<addr>", serverHostShown("172.20.0.5"))
        assertEquals("<addr>", serverHostShown("172.20.0.5:7880"))
        assertEquals("<addr>", serverHostShown("2001:db8::1"))
        assertEquals("<addr>", serverHostShown("[2001:db8::1]"))
        assertEquals("<addr>", serverHostShown("[2001:db8::1]:443"))
        assertNull(serverHostShown(null))
        assertEquals("", serverHostShown(""))
    }
}

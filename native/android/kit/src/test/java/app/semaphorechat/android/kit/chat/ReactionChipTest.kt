// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import org.junit.Assert.assertEquals
import org.junit.Test

class ReactionChipTest {
    @Test
    fun theNameCarriesTheLabelAndTheExactCount() {
        assertEquals("Laugh reaction, 4", ReactionText.name("Laugh", 4))
        assertEquals("partyparrot reaction, 15300", ReactionText.name("partyparrot", 15_300))
        assertEquals("heart reaction, 0", ReactionText.name("heart", -2))
    }

    @Test
    fun theCountIsDrawnWholeThenCompact() {
        assertEquals("0", ReactionText.drawn(0))
        assertEquals("0", ReactionText.drawn(-5))
        assertEquals("7", ReactionText.drawn(7))
        assertEquals("999", ReactionText.drawn(999))
        assertEquals("1K", ReactionText.drawn(1_000))
        assertEquals("1.2K", ReactionText.drawn(1_234))
        assertEquals("12K", ReactionText.drawn(12_345))
        assertEquals("15K", ReactionText.drawn(15_300))
        // A near-million rounds up to the next unit.
        assertEquals("1M", ReactionText.drawn(999_999))
        assertEquals("1.5M", ReactionText.drawn(1_500_000))
    }
}

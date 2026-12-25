// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import org.junit.Assert.assertEquals
import org.junit.Test

/** A long file name cut in the middle: the start and the extension stay. */
class ShortNameTest {
    @Test
    fun aNameThatFitsIsUntouched() {
        assertEquals("", shortName(""))
        assertEquals("a.txt", shortName("a.txt"))
        assertEquals("abcdefgh.tx", shortName("abcdefgh.tx", 11))
    }

    @Test
    fun aLongNameLosesItsMiddle() {
        assertEquals("abc\u2026yz.mp4", shortName("abcdefghijklmnopqrstuvwxyz.mp4", 10))
        assertEquals("abcde\u2026wxyz", shortName("abcdefghijklmnopqrstuvwxyz", 10))
        assertEquals(10, shortName("abcdefghijklmnopqrstuvwxyz.tar.gz", 10).length)
    }

    @Test
    fun aLongExtensionOrADotFileIsJustPartOfTheName() {
        assertEquals("v1.mi\u2026ails", shortName("v1.minutes and other details", 10))
        assertEquals(".abcd\u2026wxyz", shortName(".abcdefghijklmnopqrstuvwxyz", 10))
    }

    @Test
    fun aCharacterOutsideTheBasicPlaneIsNeverHalved() {
        val faces = "\uD83D\uDE00".repeat(20)
        for (max in 8..14) {
            val cut = shortName("$faces.png", max)
            assertEquals("$max: $cut", cut, String(cut.toByteArray(Charsets.UTF_8), Charsets.UTF_8))
            assert(cut.length <= max) { "$max: $cut" }
        }
    }
}

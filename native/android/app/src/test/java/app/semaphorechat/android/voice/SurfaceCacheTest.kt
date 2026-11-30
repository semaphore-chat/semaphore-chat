// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test

class SurfaceCacheTest {
    @Test
    fun oneValuePerKeyUntilItsTrackIsRemoved() {
        val cache = SurfaceCache<String, Any>()
        val first = cache.getOrPut("track-a") { Any() }
        assertSame("a report gets the same surface again", first, cache.getOrPut("track-a") { Any() })

        // TrackUnsubscribed or TrackUnpublished: the entry goes, not only on Disconnected.
        cache.remove("track-a")
        assertEquals(0, cache.size)
        assertNotSame(first, cache.getOrPut("track-a") { Any() })
    }

    @Test
    fun removingOneTrackKeepsTheOthersAndClearEmptiesAll() {
        val cache = SurfaceCache<String, Any>()
        val keep = cache.getOrPut("a") { Any() }
        cache.getOrPut("b") { Any() }
        cache.remove("b")
        assertEquals(1, cache.size)
        assertSame(keep, cache.getOrPut("a") { Any() })
        cache.clear()
        assertEquals(0, cache.size)
    }
}

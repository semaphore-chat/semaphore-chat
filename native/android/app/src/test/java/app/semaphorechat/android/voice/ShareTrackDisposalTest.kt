// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import java.util.Collections
import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A share's track is disposed exactly once whatever the order of the publish and the stop: the
 * stop may land while the room is still publishing (the SDK's notification comes first).
 */
class ShareTrackDisposalTest {
    private val disposed = Collections.synchronizedList(mutableListOf<String>())

    private fun disposal() = ShareTrackDisposal<String> { disposed += it }

    @Test
    fun aKeptTrackIsDisposedOnce() {
        val disposal = disposal()
        disposal.keep("screen")
        disposal.dispose()
        disposal.dispose()

        assertEquals(listOf("screen"), disposed)
    }

    @Test
    fun aStopBeforeThePublishDisposesTheTrackWhenItArrives() {
        val disposal = disposal()
        disposal.dispose()
        disposal.keep("screen")

        assertEquals("nothing ran when there was no track; the late one is released", listOf("screen"), disposed)
    }

    @Test
    fun aStopAndAPublishInFlightDisposeItOnce() {
        repeat(100) {
            disposed.clear()
            val disposal = disposal()
            val ready = CountDownLatch(2)
            val go = CountDownLatch(1)
            val publishing = thread {
                ready.countDown()
                go.await()
                disposal.keep("screen-$it")
            }
            val stopping = thread {
                ready.countDown()
                go.await()
                disposal.dispose()
            }
            ready.await()
            go.countDown()
            publishing.join()
            stopping.join()

            assertEquals("share $it", 1, disposed.size)
        }
    }
}

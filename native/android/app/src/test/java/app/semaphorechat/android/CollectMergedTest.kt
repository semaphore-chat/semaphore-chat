// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/** The voice and ring listeners, behind a flow that drops a slow collector's oldest events. */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class CollectMergedTest {
    @Test
    fun theLastEventOfABurstIsNotLostWhileTheActionWaits() = runTest {
        val events = MutableSharedFlow<String>(extraBufferCapacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)
        val gate = CompletableDeferred<Unit>()
        var runs = 0
        backgroundScope.launch {
            events.filter { it == "voice" }.collectMerged {
                runs++
                gate.await()
            }
        }
        runCurrent()
        events.tryEmit("voice")
        runCurrent()
        // The last voice change, then more than the buffer holds, while the first run waits.
        events.tryEmit("voice")
        repeat(100) { events.tryEmit("other") }
        gate.complete(Unit)
        runCurrent()
        assertEquals(2, runs)
    }
}

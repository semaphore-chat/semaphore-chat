// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import app.semaphorechat.android.telecom.Answer
import app.semaphorechat.android.telecom.AnswerActions
import app.semaphorechat.android.telecom.AnswerEvent
import app.semaphorechat.android.telecom.Answering
import app.semaphorechat.android.telecom.Answers
import app.semaphorechat.android.telecom.EndCause
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config

/**
 * The full-screen ring's part in an answer from the system: it only says that it is resumed. The
 * real [Answering] and [Answers] behind it, with a join that ends when the test says so.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class IncomingCallActivityRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val now = System.currentTimeMillis()
    private val ring = Ring("dm-act", "Priya", "u-priya", "Priya", false, now, now + RING_MS)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val log = mutableListOf<String>()
    private val result = CompletableDeferred<AnsweredJoin>()

    private val actions = object : AnswerActions {
        override suspend fun openScreen(ring: Ring): Boolean = log.add("open")
        override fun closeScreen(ring: Ring) { log += "close" }
        override suspend fun join(ring: Ring, video: Boolean): AnsweredJoin {
            log += "join"
            return result.await()
        }
        override fun leave(dmGroupId: String) { log += "leave" }
        override fun core(dmGroupId: String) = AnswerEvent.CoreChanged(ring, false, 1)
        override fun stopRing(dmGroupId: String) { log += "stopRing" }
        override suspend fun decline(ring: Ring) { log += "decline" }
        override fun missed(ring: Ring) { log += "missed" }
        override fun ringChanged() = Unit
        override fun ended(ring: Ring, cause: EndCause?) { log += "ended:$cause" }
    }
    private val answering = Answering(actions, scope, Dispatchers.Main)

    @Before
    fun fresh() {
        Answers.driver = answering
        ActiveRings.shown(ring.dmGroupId)
    }

    @After
    fun after() {
        answering.close()
        Answers.driver = null
        ActiveRings.gone(ring.dmGroupId)
        scope.cancel()
    }

    private fun idle() = shadowOf(android.os.Looper.getMainLooper()).idle()

    private fun open(): ActivityController<IncomingCallActivity> =
        Robolectric.buildActivity(IncomingCallActivity::class.java, IncomingCallNotification.answeringIntent(app, ring))
            .setup().also { idle() }

    private fun answered() {
        answering.send(AnswerEvent.Answered(ring, false))
        idle()
        // The ring stops showing as it is answered.
        ActiveRings.gone(ring.dmGroupId)
        idle()
    }

    private fun joins() = log.count { it == "join" }

    @Test
    fun aRingJoinsNothingAndClosesWhenItStops() {
        val screen = open()
        assertFalse(screen.get().isFinishing)
        ActiveRings.gone(ring.dmGroupId)
        idle()
        assertTrue(screen.get().isFinishing)
        assertEquals(emptyList<String>(), log)
    }

    @Test
    fun anAnswerOnTheOpenScreenJoinsAndItClosesOnceJoined() {
        val screen = open()
        answered()
        assertEquals("the screen is there: no notification", listOf("join"), log)
        assertFalse("open while it joins", screen.get().isFinishing)
        result.complete(AnsweredJoin.Joined)
        idle()
        assertNull(Answers.answer.value)
        assertTrue(screen.get().isFinishing)
    }

    @Test
    fun aRotationMidJoinNeitherStopsNorRepeatsIt() {
        val screen = open()
        answered()
        screen.recreate()
        idle()
        assertEquals(1, joins())
        assertFalse("the new one draws the same answer", screen.get().isFinishing)
        result.complete(AnsweredJoin.Joined)
        idle()
        assertEquals("ended:null", log.last())
        assertTrue(screen.get().isFinishing)
    }

    @Test
    fun backMidJoinLeavesTheJoinToFinish() {
        val screen = open()
        answered()
        screen.get().finish()
        screen.pause().stop().destroy()
        idle()
        assertEquals("on its way", ring, Answers.answer.value?.ring)
        result.complete(AnsweredJoin.Joined)
        idle()
        assertNull("the DM can be answered again", Answers.answer.value)
        assertEquals("ended:null", log.last())
    }

    @Test
    fun aStoppedScreenJoinsOnlyOnceItIsResumedAgain() {
        // The power key turned the screen off during the ring; then the headset answers.
        val screen = open()
        screen.pause().stop()
        idle()
        answered()
        assertEquals("the screen is asked for, nothing joins", listOf("open"), log)
        assertFalse(screen.get().isFinishing)
        screen.start()
        idle()
        assertEquals("visible is not enough", 0, joins())
        screen.resume()
        idle()
        assertEquals(1, joins())
    }

    /**
     * A headset answer while the screen is still opening: the answer and the ring's end arrive with
     * the main thread busy, so no `idle()` between them or since the screen was built (#1539).
     */
    private fun answeredWhileOpening(resumed: Boolean) {
        val screen = Robolectric.buildActivity(IncomingCallActivity::class.java, IncomingCallNotification.answeringIntent(app, ring)).create()
        if (resumed) screen.start().resume()
        try {
            Answers.state.value = Answer(ring, false)
            ActiveRings.gone(ring.dmGroupId)
            idle()
            assertFalse("closed itself under the answer", screen.get().isFinishing)
            Answers.state.value = null
            idle()
            assertTrue("it still closes when all is over", screen.get().isFinishing)
        } finally {
            Answers.state.value = null
            // A screen left resumed would count as one of ours in the next test.
            if (resumed) screen.pause().stop()
            screen.destroy()
        }
    }

    @Test
    fun anAnswerWhileTheScreenIsCreatedKeepsIt() = answeredWhileOpening(resumed = false)

    @Test
    fun anAnswerWhileTheScreenIsResumedKeepsIt() = answeredWhileOpening(resumed = true)
}

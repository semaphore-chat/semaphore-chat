// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.app.Application
import android.content.Intent
import app.semaphorechat.android.NativeSharingTestRunner
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.MediaException
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.ShareResolution

/**
 * A consent to share the screen never outlives the call it was given for, nor a start that never
 * reached the room: a stale one would start a projection the user did not ask for.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ScreenConsentTest {
    private val log = VoiceLog { _, _ -> }

    @Before
    fun setUp() = ScreenConsent.clear()

    @After
    fun tearDown() = ScreenConsent.clear()

    /** What the system's consent dialog hands back (nothing here reads it). */
    private fun consent() = Intent()

    private fun share() = ScreenShareRequest(null, ShareResolution.P1080, 30u, false)

    @Test
    fun joiningAndLeavingTheCallDropAWaitingConsent() = runTest {
        val engine = LiveKitMediaEngine(FakeRoomGateway(), FakeCore(), backgroundScope, log)
        runCurrent()

        ScreenConsent.offer(consent())
        engine.connect("wss://livekit.example", "token", 1u)
        assertFalse("a new call starts with no consent from the old one", ScreenConsent.waiting())

        ScreenConsent.offer(consent())
        engine.disconnect()
        assertFalse("a call that is left drops it too", ScreenConsent.waiting())
    }

    @Test
    fun aRejoinDropsAWaitingConsent() = runTest {
        val gateway = FakeRoomGateway()
        val engine = LiveKitMediaEngine(gateway, FakeCore(), backgroundScope, log)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        ScreenConsent.offer(consent())
        gateway.drop()
        runCurrent()

        assertFalse("the dropped room ended the share that consent allowed", ScreenConsent.waiting())
    }

    @Test
    fun aStartThatNeverReachesTheRoomDropsIt() = runTest {
        val idle = LiveKitMediaEngine(FakeRoomGateway(), FakeCore(), backgroundScope, log)
        runCurrent()
        ScreenConsent.offer(consent())
        try {
            idle.startScreenShare(share())
            fail("no call, no share")
        } catch (expected: MediaException.Unavailable) {
            // The share never started.
        }
        assertFalse("not in a call", ScreenConsent.waiting())

        val refused = FakeRoomGateway().apply { shareConsent = false }
        val engine = LiveKitMediaEngine(refused, FakeCore(), backgroundScope, log)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 2u)
        ScreenConsent.offer(consent())
        try {
            engine.startScreenShare(share())
            fail("the room would not take it")
        } catch (expected: MediaException.Unavailable) {
            // The room was never asked.
        }
        assertFalse("a refused start", ScreenConsent.waiting())
    }
}

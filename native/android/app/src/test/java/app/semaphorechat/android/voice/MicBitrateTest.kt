// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.events.RoomEvent
import io.livekit.android.room.participant.Participant
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.LocalTrackPublication
import io.livekit.android.room.track.Track
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.MockAudioStreamTrack
import io.livekit.android.test.mock.MockRtpSender
import io.livekit.android.test.mock.room.track.createMockLocalAudioTrack
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asCoroutineDispatcher
import livekit.org.webrtc.RtpParameters
import livekit.org.webrtc.RtpSender
import livekit.org.webrtc.RtpTransceiver
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.mockito.Mockito
import org.robolectric.annotation.Config

/** [MicBitrate] over a real SDK track whose sender is a fake. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class MicBitrateTest : MockE2ETest() {

    /** Puts LiveKit's RTC executor back on a real thread, as LocalParticipantPatchTest does. */
    @get:Rule(order = Int.MIN_VALUE)
    val restoreRtcThread = TestRule { base, _ ->
        object : Statement() {
            override fun evaluate() {
                try {
                    base.evaluate()
                } finally {
                    overrideExecutorAndDispatcher(restored, restored.asCoroutineDispatcher())
                }
            }
        }
    }

    private val failures = mutableListOf<Throwable>()
    private var sender: RtpSender? = null
    private var published: LocalAudioTrack? = null
    private val rate = MicBitrate(mic = { published }, presetBps = { PRESET }, failed = { failures += it })

    /** A published mic sending at [bps]; null [bps] is a track with no sender. */
    private fun publish(bps: Int? = PRESET): LocalAudioTrack {
        val track = createMockLocalAudioTrack(mediaTrack = MockAudioStreamTrack())
        if (bps != null) {
            val encoding = RtpParameters.Encoding(null, true, null).apply { maxBitrateBps = bps }
            val fake = MockRtpSender.create("mic", listOf(encoding))
            val transceiver = Mockito.mock(RtpTransceiver::class.java)
            Mockito.`when`(transceiver.sender).thenReturn(fake)
            track.transceiver = transceiver
            sender = fake
        }
        published = track
        return track
    }

    private fun sent(): Int? = sender!!.parameters.encodings.single().maxBitrateBps

    private fun sets(times: Int) {
        Mockito.verify(sender!!, Mockito.times(times)).setParameters(Mockito.any(RtpParameters::class.java))
    }

    @Test
    fun aChangedRateIsSetOnTheSender() {
        publish()
        rate.set(64u)
        assertEquals(64_000, sent())
        sets(1)
        rate.set(null)
        assertEquals("back to the preset", PRESET, sent())
        sets(2)
    }

    @Test
    fun aRateTheSenderHasIsNotSetAgain() {
        publish(64_000)
        rate.set(64u)
        sets(0)
    }

    @Test
    fun aCallThatNeverHadAChannelRateIsLeftAlone() {
        publish(32_000)
        rate.set(null)
        rate.newCall()
        rate.apply()
        Mockito.verifyNoInteractions(sender)
    }

    @Test
    fun aNewCallForgetsTheLastOnesRate() {
        rate.set(64u)
        rate.set(null)
        rate.newCall()
        publish(32_000)
        rate.apply()
        Mockito.verifyNoInteractions(sender)
    }

    @Test
    fun aTrackWithNoSenderIsLeftAlone() {
        publish(null)
        rate.set(64u)
        assertTrue(failures.isEmpty())
    }

    @Test
    fun aRefusalIsReported() {
        publish()
        Mockito.doReturn(false).`when`(sender!!).setParameters(Mockito.any(RtpParameters::class.java))
        rate.set(64u)
        assertEquals(1, failures.size)
    }

    @Test
    fun aDisposedTrackIsNotTouched() {
        publish().dispose()
        rate.set(64u)
        Mockito.verifyNoInteractions(sender)
        assertTrue(failures.isEmpty())
    }

    @Test
    fun theSenderIsReadAndSetOnTheRtcThreadWithoutTheCallerWaiting() {
        publish()
        val rtc = useRealRtcThread()
        val held = CountDownLatch(1)
        rtc.submit { held.await(WAIT_MS, TimeUnit.MILLISECONDS) }
        val threads = mutableListOf<String>()
        val parameters = sender!!.parameters
        Mockito.doAnswer { threads += Thread.currentThread().name; parameters }.`when`(sender!!).parameters
        Mockito.doAnswer { threads += Thread.currentThread().name; true }
            .`when`(sender!!).setParameters(Mockito.any(RtpParameters::class.java))

        val started = System.nanoTime()
        rate.set(64u)
        assertTrue("the caller waited", System.nanoTime() - started < TimeUnit.MILLISECONDS.toNanos(WAIT_MS / 2))
        assertTrue(threads.isEmpty())
        held.countDown()
        rtc.submit {}.get(WAIT_MS, TimeUnit.MILLISECONDS)

        assertEquals(listOf("LK_RTC_THREAD_test", "LK_RTC_THREAD_test"), threads)
    }

    @Test
    fun aTrackDisposedWhileTheChangeWaitsIsNotTouched() {
        val track = publish()
        val rtc = useRealRtcThread()
        val held = CountDownLatch(1)
        rtc.submit {
            held.await(WAIT_MS, TimeUnit.MILLISECONDS)
            track.dispose()
        }
        rate.set(64u)
        held.countDown()
        rtc.submit {}.get(WAIT_MS, TimeUnit.MILLISECONDS)

        Mockito.verifyNoInteractions(sender)
    }

    @Test
    fun theRateIsAppliedAgainAfterAPublish() {
        rate.set(64u)
        publish()
        val local = Mockito.mock(Participant::class.java)
        rate.onEvent(publishedEvent(Track.Source.MICROPHONE, local)) { local }
        assertEquals(64_000, sent())
    }

    @Test
    fun anotherPublishIsNotTheMics() {
        rate.set(64u)
        publish()
        val local = Mockito.mock(Participant::class.java)
        rate.onEvent(publishedEvent(Track.Source.CAMERA, local)) { local }
        rate.onEvent(publishedEvent(Track.Source.MICROPHONE, Mockito.mock(Participant::class.java))) { local }
        sets(0)
    }

    @Test
    fun theRateIsAppliedAgainAfterAReconnect() {
        publish()
        rate.set(64u)
        // The republish went by the options the mic was first published with.
        publish()
        rate.onEvent(Mockito.mock(RoomEvent.Reconnected::class.java)) { Mockito.mock(Participant::class.java) }
        assertEquals(64_000, sent())
    }

    private fun publishedEvent(source: Track.Source, participant: Participant): RoomEvent.TrackPublished {
        val publication = Mockito.mock(LocalTrackPublication::class.java)
        Mockito.`when`(publication.source).thenReturn(source)
        val event = Mockito.mock(RoomEvent.TrackPublished::class.java)
        Mockito.`when`(event.publication).thenReturn(publication)
        Mockito.`when`(event.participant).thenReturn(participant)
        return event
    }

    /** One thread named as the SDK checks. Never shut down: the room's release still runs on it. */
    private fun useRealRtcThread(): ExecutorService {
        val executor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "LK_RTC_THREAD_test").apply { isDaemon = true }
        }
        overrideExecutorAndDispatcher(executor, coroutineRule.dispatcher)
        return executor
    }

    private companion object {
        val restored: ExecutorService by lazy {
            Executors.newSingleThreadExecutor { runnable ->
                Thread(runnable, "LK_RTC_THREAD_restored").apply { isDaemon = true }
            }
        }
        const val PRESET = 48_000
        const val WAIT_MS = 5_000L
    }
}

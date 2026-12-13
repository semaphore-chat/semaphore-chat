// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room.participant

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.events.ParticipantEvent
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.events.EventCollector
import io.livekit.android.test.mock.TestData
import io.livekit.android.test.mock.room.track.createMockLocalAudioTrack
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.withTimeoutOrNull
import livekit.org.webrtc.AudioTrack
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.annotation.Config

/**
 * The LiveKit patch's LocalParticipant (native/android/livekit-patch, README.md "LiveKit patch"),
 * on the SDK class this module's build actually ships: a track's id is read on the RTC thread,
 * where its dispose runs too, so a room closing mid-publish cannot free the track under the read.
 * Unpatched (livekit-android 2.31.0), `publishTrackImpl` and `publishTracksInfo` call
 * `MediaStreamTrack.id()` on the caller's thread, and a dispose landing between its disposed check
 * and its native read reads a freed track: the SIGSEGV of #1296.
 *
 * Each case holds the fake track's `id()` open, disposes the track the way `Room.disconnect()`
 * does (`Track.dispose()`, on the RTC thread), and checks the dispose did not finish while the read
 * was still in it. Here the RTC thread is a real single thread, as in the app (the SDK's test base
 * runs RTC work on the caller's thread).
 *
 * `./gradlew :app:testDebugUnitTest -Psemaphore.livekitPatch=off --tests '*LocalParticipantPatchTest'`
 * runs them on the unpatched SDK, where the four race cases fail: the dispose lands inside both
 * held reads, a track disposed after the publish's early checks has its id read anyway, and the
 * report throws on a disposed track. The publish of an already disposed track and the JNA check
 * pass either way.
 */
@OptIn(ExperimentalCoroutinesApi::class)
// The SDK's test base runs Robolectric's own runner, whose sandbox would load a second copy of JNA
// and of LiveKit's `uniffi.*` bindings: then every later core test in this JVM fails with "Invalid
// handle" (NativeSharingTestRunner says why).
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class LocalParticipantPatchTest : MockE2ETest() {

    /**
     * An AudioTrack with no native side whose [id] can be held open, recording whether [dispose]
     * ran while a read was inside it: the use-after-free the native track would crash on.
     */
    private class HeldIdTrack : AudioTrack(1L) {
        @Volatile var holdId = false
        val idEntered = CountDownLatch(1)
        val idRelease = CountDownLatch(1)

        @Volatile private var idInFlight = false

        @Volatile var disposed = false
            private set

        @Volatile var disposedDuringIdRead = false
            private set

        override fun id(): String {
            check(!disposed) { "MediaStreamTrack has been disposed." }
            idInFlight = true
            try {
                if (holdId) {
                    idEntered.countDown()
                    idRelease.await(HOLD_MS, TimeUnit.MILLISECONDS)
                }
                return TestData.LOCAL_TRACK_PUBLISHED.trackPublished.cid
            } finally {
                idInFlight = false
            }
        }

        override fun kind(): String = AUDIO_TRACK_KIND

        override fun enabled(): Boolean = true

        override fun setEnabled(enable: Boolean): Boolean = true

        override fun dispose() {
            if (idInFlight) disposedDuringIdRead = true
            disposed = true
        }

        override fun isDisposed(): Boolean = disposed

        override fun setVolume(volume: Double) {}
    }

    /**
     * Puts LiveKit's RTC executor and dispatcher back to a real thread after each case, around the
     * SDK test base's own setup and teardown: the base points them at the case's test dispatcher
     * and leaves them there, and a later test in this JVM that reaches the RTC thread (the app's
     * LiveKit tests) would hang on a finished test's dispatcher.
     */
    @get:Rule(order = Int.MIN_VALUE)
    val restoreRtcThread = TestRule { base, _ ->
        object : Statement() {
            override fun evaluate() {
                try {
                    base.evaluate()
                } finally {
                    overrideExecutorAndDispatcher(defaultRtcThread, defaultRtcThread.asCoroutineDispatcher())
                }
            }
        }
    }

    /** Where a held publish runs: off the test's dispatcher, which the held read would block. */
    /**
     * An AudioTrack with no native side that, once armed, is disposed by the first call after
     * [checksBeforeDispose] calls of [isDisposed]: a dispose landing after the SDK's early checks,
     * just before the id read. It records an [id] read of a disposed track, the read that crashes
     * on a native one.
     */
    private class DisposedMidPublishTrack : AudioTrack(1L) {
        @Volatile private var checksBeforeDispose = Int.MAX_VALUE
        @Volatile private var checks = 0
        @Volatile private var disposed = false

        @Volatile var idReadAfterDispose = false
            private set

        fun disposeAfterChecks(count: Int) {
            checks = 0
            checksBeforeDispose = count
        }

        /** The dispose lands at the first call, of either kind, past the early checks. */
        private fun disposeIfDue() {
            if (checks >= checksBeforeDispose) disposed = true
        }

        override fun isDisposed(): Boolean {
            disposeIfDue()
            checks++
            return disposed
        }

        override fun id(): String {
            disposeIfDue()
            if (disposed) idReadAfterDispose = true
            check(!disposed) { "MediaStreamTrack has been disposed." }
            return TestData.LOCAL_TRACK_PUBLISHED.trackPublished.cid
        }

        override fun kind(): String = AUDIO_TRACK_KIND

        override fun enabled(): Boolean = true

        override fun setEnabled(enable: Boolean): Boolean = true

        override fun dispose() {
            disposed = true
        }

        override fun setVolume(volume: Double) {}
    }

    private val publishing = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * Ends a held publish before the next test: cancelled and waited for, so nothing of it (an
     * exception included, which coroutines-test would pin on a later test) outlives this one.
     */
    @After
    fun stopPublishing() {
        val jobs = publishing.coroutineContext[Job]!!.children.toList()
        publishing.cancel()
        runBlocking { withTimeoutOrNull(WAIT_MS) { jobs.joinAll() } }
    }

    /**
     * The RTC thread as the SDK runs it outside tests, for its blocking calls (`withRTCTrack`): one
     * thread, named as the SDK checks. The coroutine side stays on the test's dispatcher. The thread
     * is a daemon and is never shut down: the room's release after the test still runs on it.
     */
    private fun useRealRtcThread() {
        val executor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "LK_RTC_THREAD_test").apply { isDaemon = true }
        }
        overrideExecutorAndDispatcher(executor, coroutineRule.dispatcher)
    }

    /**
     * Disposes [track] (as `LocalParticipant.cleanup()` does on a disconnect) once [fake]'s id read
     * is held, lets the read go after a moment, and returns whether the dispose finished first.
     */
    private fun disposeDuringHeldRead(track: LocalAudioTrack, fake: HeldIdTrack): Boolean {
        assertTrue("the id read never started", fake.idEntered.await(WAIT_MS, TimeUnit.MILLISECONDS))
        val disposed = CountDownLatch(1)
        thread(name = "disconnect") {
            track.dispose()
            disposed.countDown()
        }
        val disposedDuringRead = disposed.await(DISPOSE_GRACE_MS, TimeUnit.MILLISECONDS)
        fake.idRelease.countDown()
        assertTrue("the dispose never finished", disposed.await(WAIT_MS, TimeUnit.MILLISECONDS))
        return disposedDuringRead
    }

    @Test
    fun aTrackDisposedWhilePublishingIsNotFreedUnderTheIdRead() = runTest {
        connect()
        useRealRtcThread()
        val fake = HeldIdTrack().apply { holdId = true }
        val track = createMockLocalAudioTrack(mediaTrack = fake)

        publishing.launch {
            // Its outcome is not the point here; only the read is.
            runCatching { room.localParticipant.publishAudioTrack(track) }
        }

        val finishedFirst = disposeDuringHeldRead(track, fake)
        assertFalse("the track was disposed while publishTrackImpl read its id", fake.disposedDuringIdRead)
        assertFalse("the dispose finished while publishTrackImpl read the id", finishedFirst)
    }

    @Test
    fun aPublishedTrackDisposedWhileItsIdIsReportedIsNotFreedUnderTheRead() = runTest {
        connect()
        val fake = HeldIdTrack()
        val track = createMockLocalAudioTrack(mediaTrack = fake)
        assertTrue(room.localParticipant.publishAudioTrack(track))
        useRealRtcThread()
        fake.holdId = true

        // Room.sendSyncState's report of the published tracks, on a resume.
        thread(name = "sync-state") { runCatching { room.localParticipant.publishTracksInfo() } }

        val finishedFirst = disposeDuringHeldRead(track, fake)
        assertFalse("the track was disposed while publishTracksInfo read its id", fake.disposedDuringIdRead)
        assertFalse("the dispose finished while publishTracksInfo read the id", finishedFirst)
    }

    @Test
    fun aTrackDisposedBeforeItsPublishFailsThePublishQuietly() = runTest {
        connect()
        val fake = HeldIdTrack()
        val track = createMockLocalAudioTrack(mediaTrack = fake)
        track.dispose()

        assertFalse(room.localParticipant.publishAudioTrack(track))
        assertEquals(0, room.localParticipant.trackPublications.size)
    }

    @Test
    fun aTrackDisposedAfterThePublishsEarlyChecksFailsThePublishWithoutReadingItsId() = runTest {
        connect()
        val fake = DisposedMidPublishTrack()
        val track = createMockLocalAudioTrack(mediaTrack = fake)
        val events = EventCollector(room.localParticipant.events, coroutineRule.scope)
        // publishAudioTrack's and publishTrackImpl's own isDisposed checks see it live.
        fake.disposeAfterChecks(2)

        val published = room.localParticipant.publishAudioTrack(track)
        advanceUntilIdle()

        assertFalse("the id of a disposed track was read", fake.idReadAfterDispose)
        assertFalse(published)
        assertEquals(0, room.localParticipant.trackPublications.size)
        assertTrue(
            "no LocalTrackPublicationFailed",
            events.stopCollecting().any { it is ParticipantEvent.LocalTrackPublicationFailed },
        )
    }

    @Test
    fun aDisposedPublishedTrackIsLeftOutOfTheReport() = runTest {
        connect()
        val fake = HeldIdTrack()
        val track = createMockLocalAudioTrack(mediaTrack = fake)
        assertTrue(room.localParticipant.publishAudioTrack(track))
        assertEquals(1, room.localParticipant.publishTracksInfo().size)

        track.dispose()

        assertEquals(emptyList<Any>(), room.localParticipant.publishTracksInfo())
    }

    @Test
    fun jnaIsTheJvmsOwnNotASandboxCopy() {
        // This class is the sandbox's; a JNA it loaded again would leave later core tests broken.
        assertNotSame(javaClass.classLoader, com.sun.jna.Native::class.java.classLoader)
    }

    private companion object {
        /** A stand-in for the SDK's own RTC thread, which the test base replaced for good. */
        val defaultRtcThread: ExecutorService by lazy {
            Executors.newSingleThreadExecutor { runnable ->
                Thread(runnable, "LK_RTC_THREAD_restored").apply { isDaemon = true }
            }
        }

        const val WAIT_MS = 5_000L

        /** How long a held read waits for the dispose: ample for an unordered one to finish. */
        const val DISPOSE_GRACE_MS = 500L

        /** The longest a read is held, so a broken test cannot hang. */
        const val HOLD_MS = 10_000L
    }
}

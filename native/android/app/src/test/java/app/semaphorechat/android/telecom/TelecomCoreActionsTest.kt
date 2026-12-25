// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.app.Application
import android.content.ComponentName
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import app.semaphorechat.android.AnsweredJoin
import app.semaphorechat.android.CallPlatform
import app.semaphorechat.android.NativeSharingTestRunner
import app.semaphorechat.android.Ring
import app.semaphorechat.android.VoiceCore
import app.semaphorechat.android.VoiceStore
import app.semaphorechat.android.screens.CallModeration
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ReplayState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.ShareVideoCodec
import app.semaphorechat.android.PrejoinRead
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.VoiceDiagnosticsView
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WallClock
import uniffi.semaphore.WatchedStream

/**
 * [TelecomCoreActions]: hold and resume return without waiting for the deafen request.
 * [SessionAnswerActions]: nothing Telecom waits for waits for the notification service.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomCoreActionsTest {
    private class FakeVoiceCore(view: VoiceView) : VoiceCore {
        var view: VoiceView = view
        val deafens = mutableListOf<Boolean>()

        /** The deafen request hangs after its local state is applied. */
        var deafenGate: CompletableDeferred<Unit>? = null

        override fun view(): VoiceView = view

        override suspend fun dmCallHasOthers(dmGroupId: String): Boolean = true

        override fun prejoin(communityId: String, channelId: String): PrejoinRead = error("unused")

        override suspend fun join(channelId: String, options: uniffi.semaphore.VoiceJoinOptions) = Unit

        override suspend fun joinDm(dmGroupId: String, options: uniffi.semaphore.VoiceJoinOptions) = Unit

        override suspend fun leave() = Unit

        override suspend fun setMuted(muted: Boolean) {
            view = view.copy(muted = muted)
        }

        override suspend fun pressMute(muted: Boolean) = setMuted(muted)

        override suspend fun setDeafened(deafened: Boolean) {
            deafens += deafened
            view = view.copy(deafened = deafened, muted = deafened || view.muted)
            deafenGate?.await()
        }

        override fun setVideoDemands(demands: List<VideoDemand>) = Unit

        override suspend fun setCamera(on: Boolean) = Unit

        override fun retryReplay() = Unit

        override suspend fun refreshPresence() = Unit

        override fun setWatchedStreams(watched: List<WatchedStream>) = Unit

        override fun setParticipantVolume(identity: String, percent: Int) = Unit

        override fun setScreenShareVolume(identity: String, percent: Int) = Unit

        override fun setSoundboardMuted(userId: String, muted: Boolean) = Unit

        override fun soundboardMuted(): Set<String> = emptySet()

        override fun moderation(channelId: String): CallModeration = CallModeration()

        override fun rereadPresence(channelId: String) = Unit

        override suspend fun serverMute(identity: String, mute: Boolean) = Unit

        override suspend fun removeFromCall(identity: String) = Unit

        override fun meId(): String? = null

        override fun diagnostics(): VoiceDiagnosticsView? = null

        override fun diagnosticsReport(): String = ""

        override suspend fun refreshDiagnostics() = Unit
    }

    private class NoAnswerActions : AnswerActions {
        override suspend fun openScreen(ring: Ring): Boolean = false
        override fun closeScreen(ring: Ring) = Unit
        override suspend fun join(ring: Ring, video: Boolean): AnsweredJoin = AnsweredJoin.Failed
        override fun leave(dmGroupId: String) = Unit
        override fun core(dmGroupId: String): AnswerEvent.CoreChanged = AnswerEvent.CoreChanged(null, false, 0)
        override fun stopRing(dmGroupId: String) = Unit
        override suspend fun decline(ring: Ring) = Unit
        override fun missed(ring: Ring) = Unit
        override fun ringChanged() = Unit
        override fun ended(ring: Ring, cause: EndCause?) = Unit
    }

    private fun TestScope.actions(core: FakeVoiceCore, platform: CallPlatform = CallPlatform.None): TelecomCoreActions {
        val voice = VoiceStore(
            platform = platform,
            core = core,
            events = emptyFlow(),
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val answering = Answering(NoAnswerActions(), backgroundScope, StandardTestDispatcher(testScheduler))
        return TelecomCoreActions(RuntimeEnvironment.getApplication(), core, voice, answering, backgroundScope)
    }

    @Test
    fun whileAndroidRefusesTheMicNoSystemUnmuteOpensIt() = runTest {
        val core = FakeVoiceCore(view(muted = true, deafened = false))
        val refused = object : CallPlatform by CallPlatform.None {
            override val micDowngraded = MutableStateFlow(true)
        }
        val actions = actions(core, refused)

        actions.setMuted(false)
        assertTrue(core.view.muted)
        actions.resume(MuteState(muted = false, deafened = false))
        assertTrue(core.view.muted)
    }

    @Test
    fun holdAndResumeReturnWhileTheDeafenRequestHangsAndApplyLocalState() = runTest {
        for ((mutedBefore, deafenedBefore) in listOf(
            true to false,
            false to true,
            true to true,
            false to false,
        )) {
            val core = FakeVoiceCore(view(mutedBefore, deafenedBefore))
            core.deafenGate = CompletableDeferred()
            val actions = actions(core)

            val before = checkNotNull(withTimeout(1_000) { actions.hold() })
            assertEquals(MuteState(mutedBefore, deafenedBefore), before)
            assertTrue("muted locally", core.view().muted)
            assertTrue("deafened locally at once", core.view().deafened)
            assertEquals(listOf(true), core.deafens)

            withTimeout(1_000) { actions.resume(before) }
            assertEquals("muted restored", mutedBefore, core.view().muted)
            assertEquals("deafened restored", deafenedBefore, core.view().deafened)
            assertEquals(listOf(true, deafenedBefore), core.deafens)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    /** The app's context, whose notification service replies only once [release] is counted down. */
    private class StuckNotifications(app: Context) : ContextWrapper(app) {
        val asked = CountDownLatch(1)
        val release = CountDownLatch(1)

        override fun getSystemService(name: String): Any? {
            if (name == NOTIFICATION_SERVICE) {
                asked.countDown()
                release.await(STUCK_MS, TimeUnit.MILLISECONDS)
            }
            return super.getSystemService(name)
        }
    }

    /**
     * #1634: Telecom keeps its lock until the answer returns, and the notification service can be
     * waiting for that lock: an answer that asked it anything came back after Telecom had given up.
     */
    @Test
    fun anAnswerAndAHangUpReturnWhileTheNotificationServiceDoesNotReply() = runBlocking {
        val context = StuckNotifications(RuntimeEnvironment.getApplication())
        val scope = CoroutineScope(Job() + Dispatchers.Default)
        try {
            val voice = VoiceStore(FakeVoiceCore(view(muted = false, deafened = false)), emptyFlow(), scope, dispatcher = Dispatchers.Default)
            val ring = Ring("dm-1", "Priya", "u", "Priya", false, 0, 30_000)
            val session = SessionAnswerActions(context, SemaphoreCore(Clock, Quiet), voice, micGranted = { true })
            // The caller still rings; the rest is the app's own.
            val actions = object : AnswerActions by session {
                override fun core(dmGroupId: String) = AnswerEvent.CoreChanged(ring, inRoom = false, others = 1)
            }
            val state = MutableStateFlow<Answer?>(null)
            val answering = Answering(actions, scope, Dispatchers.Default.limitedParallelism(1), state, screenUp = { false })

            val answer = scope.launch { answering.answer(ring, video = false) }
            assertTrue("the screen was asked for", context.asked.await(STUCK_MS, TimeUnit.MILLISECONDS))
            assertNotNull("the answer waited for the notification service", withTimeoutOrNull(RETURNS_MS) { answer.join() })
            assertEquals(ring, state.value?.ring)

            // The headset hangs up again: the same line, and the notification to take away.
            val hangUp = scope.launch { answering.hungUp("dm-1") }
            assertNotNull("the hang-up waited for the notification service", withTimeoutOrNull(RETURNS_MS) { hangUp.join() })
            assertEquals(null, state.value)
        } finally {
            context.release.countDown()
            scope.cancel()
        }
    }

    /** The app's context, whose service starts and stops reply only once [release] is counted down. */
    private class StuckServices(app: Context) : ContextWrapper(app) {
        val release = CountDownLatch(1)
        val stopped = CountDownLatch(1)
        val sent: MutableList<String> = Collections.synchronizedList(mutableListOf())

        override fun startForegroundService(service: Intent): ComponentName? {
            release.await(STUCK_MS, TimeUnit.MILLISECONDS)
            sent += "start"
            return null
        }

        override fun startService(service: Intent): ComponentName? {
            release.await(STUCK_MS, TimeUnit.MILLISECONDS)
            sent += "stop"
            stopped.countDown()
            return null
        }
    }

    /** Telecom's line keeps and releases the ring's service, and may wait for no system service. */
    @Test
    fun keepingAndReleasingTheRingServiceReturnAtOnceAndStayInOrder() {
        val context = StuckServices(RuntimeEnvironment.getApplication())
        val scope = CoroutineScope(Job() + Dispatchers.Default)
        try {
            val core = FakeVoiceCore(view(muted = false, deafened = false))
            val voice = VoiceStore(core, emptyFlow(), scope, dispatcher = Dispatchers.Default)
            val answering = Answering(NoAnswerActions(), scope, Dispatchers.Default)
            val actions = TelecomCoreActions(context, core, voice, answering, scope)
            val returned = CountDownLatch(1)
            thread {
                actions.keepAlive(Ring("dm-ring", "Priya", "u", "Priya", false, 0, 30_000)) {}
                actions.release("dm-ring")
                returned.countDown()
            }
            assertTrue("waited for the service", returned.await(RETURNS_MS, TimeUnit.MILLISECONDS))
            // Signed out meanwhile: the stop still goes.
            scope.cancel()
            context.release.countDown()
            assertTrue("never stopped", context.stopped.await(STUCK_MS, TimeUnit.MILLISECONDS))
            assertEquals(listOf("start", "stop"), context.sent.toList())
        } finally {
            context.release.countDown()
            scope.cancel()
        }
    }

    private companion object {
        /** Longer than Telecom waits, and an end for a run where the answer does wait. */
        const val STUCK_MS = 10_000L

        /** Well inside the 5 seconds Telecom waits. */
        const val RETURNS_MS = 2_000L
    }

    private fun view(muted: Boolean, deafened: Boolean) = VoiceView(
        status = VoiceStatus.DISCONNECTED,
        channelId = null,
        room = null,
        muted = muted,
        deafened = deafened,
        participants = emptyList(),
        reconnectAttempt = null,
        error = null,
        local = LocalMediaView(
            camera = LocalShare.Off,
            screen = LocalShare.Off,
            screenCodec = ShareVideoCodec.H264,
            screenVp8Reason = null,
            screenAudio = LocalShare.Off,
            mayCamera = false,
            mayShare = false,
            maySpeak = true,
            screenTracks = null,
            soundboard = null,
        ),
        serverMuted = false,
        replay = ReplayState.Off,
        replayAudioWaitUntilMs = null,
        replayRetryAtMs = null,
        ended = null,
    )
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.app.Application
import app.semaphorechat.android.AnsweredJoin
import app.semaphorechat.android.NativeSharingTestRunner
import app.semaphorechat.android.Ring
import app.semaphorechat.android.VoiceCore
import app.semaphorechat.android.VoiceStore
import app.semaphorechat.android.screens.CallModeration
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ReplayState
import uniffi.semaphore.ShareVideoCodec
import uniffi.semaphore.VoicePreJoinView
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.VoiceDiagnosticsView
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchedStream

/** [TelecomCoreActions]: hold and resume return without waiting for the deafen request. */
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

        override fun prejoin(communityId: String, channelId: String): VoicePreJoinView = error("unused")

        override suspend fun join(channelId: String, options: uniffi.semaphore.VoiceJoinOptions) = Unit

        override suspend fun joinDm(dmGroupId: String, options: uniffi.semaphore.VoiceJoinOptions) = Unit

        override suspend fun leave() = Unit

        override suspend fun setMuted(muted: Boolean) {
            view = view.copy(muted = muted)
        }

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
        override fun openScreen(ring: Ring): Boolean = false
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

    private fun TestScope.actions(core: FakeVoiceCore): TelecomCoreActions {
        val voice = VoiceStore(
            core = core,
            events = emptyFlow(),
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val answering = Answering(NoAnswerActions(), backgroundScope, StandardTestDispatcher(testScheduler))
        return TelecomCoreActions(RuntimeEnvironment.getApplication(), core, voice, answering, backgroundScope)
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

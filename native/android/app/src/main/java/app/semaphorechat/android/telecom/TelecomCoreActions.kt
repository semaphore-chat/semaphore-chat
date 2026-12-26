// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.telecom

import android.content.Context
import app.semaphorechat.android.AndroidVoiceCore
import app.semaphorechat.android.AnsweredJoin
import app.semaphorechat.android.AppModel
import app.semaphorechat.android.IncomingCallNotification
import app.semaphorechat.android.IncomingCalls
import app.semaphorechat.android.Ring
import app.semaphorechat.android.RingDecline
import app.semaphorechat.android.RingService
import app.semaphorechat.android.RingTokens
import app.semaphorechat.android.VoiceCore
import app.semaphorechat.android.VoiceStore
import app.semaphorechat.android.voice.CallAudioOwnership
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.VoiceRoom

/**
 * What a system answer needs of the app ([AnswerActions]): the "Answering" notification, the voice
 * store's join, and core's ring. [incoming] and [controller] are set once the session has them.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class SessionAnswerActions(
    private val context: Context,
    private val core: SemaphoreCore,
    private val voice: VoiceStore,
    private val micGranted: () -> Boolean,
    private val server: () -> String? = { null },
) : AnswerActions {
    @Volatile
    var incoming: IncomingCalls? = null

    @Volatile
    var controller: TelecomCallController? = null

    /**
     * Where the notification service is asked, one at a time and in order: it can keep us waiting
     * for as long as Telecom waits for the session's own line ([Answering.answer]).
     */
    private val notifications = Dispatchers.IO.limitedParallelism(1)

    override suspend fun openScreen(ring: Ring): Boolean =
        withContext(notifications) { IncomingCallNotification.showAnswering(context, ring) }

    // The process's scope: the notification must go after the session has.
    override fun closeScreen(ring: Ring) {
        TelecomRuntime.scope.launch(notifications) { IncomingCallNotification.withdrawAnswering(context, ring.dmGroupId, ring.server) }
    }

    override suspend fun join(ring: Ring, video: Boolean): AnsweredJoin =
        voice.joinAnsweredDm(
            ring.dmGroupId,
            ring.name,
            video,
            micAllowed = micGranted(),
            held = controller?.joinsHeld(ring) == true,
        )

    override fun leave(dmGroupId: String) = voice.leaveDm(dmGroupId)

    /** The ring first: core stops it in the same change that puts us in the room, never before. */
    override fun core(dmGroupId: String): AnswerEvent.CoreChanged {
        val ring = core.incomingCall()?.let { server().let { id -> Ring.of(it, RingTokens.get(it.dmGroupId, id), id) } }
        val view = core.voice()
        return AnswerEvent.CoreChanged(
            ring = ring,
            inRoom = (view.room as? VoiceRoom.Dm)?.dmGroupId == dmGroupId,
            others = view.participants.count { !it.isSelf },
        )
    }

    override fun stopRing(dmGroupId: String) = core.stopRingFor(dmGroupId)

    override suspend fun decline(ring: Ring) =
        RingDecline.decline(
            context,
            ring.dmGroupId,
            ring.declineToken ?: RingTokens.get(ring.dmGroupId, ring.server),
            ring.server,
        )

    override fun missed(ring: Ring) {
        TelecomRuntime.scope.launch(notifications) {
            IncomingCallNotification.showMissed(context, ring.dmGroupId, ring.callerName, ring.server)
        }
    }

    override fun ringChanged() {
        incoming?.refresh()
    }

    override fun ended(ring: Ring, cause: EndCause?) {
        controller?.answerEnded(ring, cause)
    }
}

/**
 * [CoreActions] over the running session: core, the voice store, the decline path the call
 * notification uses ([RingDecline]) and [Answering]. [model] is set once the session has it.
 */
class TelecomCoreActions(
    private val context: Context,
    private val core: VoiceCore,
    private val voice: VoiceStore,
    private val answering: Answering,
    private val scope: CoroutineScope,
    private val server: () -> String? = { null },
) : CoreActions {
    @Volatile
    var model: AppModel? = null

    override suspend fun answer(dm: String, video: Boolean, held: Boolean) {
        answering.answeredHere(dm)
        model?.requestAnswer(dm, video, held)
    }

    override suspend fun decline(dm: String, token: String?) =
        server().let { RingDecline.decline(context, dm, token ?: RingTokens.get(dm, it), it) }

    override suspend fun leave(dm: String) {
        if (!answering.hungUp(dm)) voice.leaveDm(dm)
    }

    override suspend fun hold(): MuteState? {
        val view = runCatching { core.view() }.getOrNull() ?: return null
        runCatching { core.setMuted(true) }
        setDeafened(true)
        return MuteState(view.muted, view.deafened)
    }

    override suspend fun resume(before: MuteState) {
        setDeafened(before.deafened)
        setMuted(before.muted)
    }

    /**
     * Deafens without waiting for the server to hear of it: core sets it here first, and Telecom
     * gives a hold only 5 seconds. The mute beside it is its own flag, so their order doesn't matter.
     */
    private fun setDeafened(deafened: Boolean) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            runCatching { core.setDeafened(deafened) }
        }
    }

    override fun resumeNotice(dm: String, shown: Boolean) = voice.resumeNotice(dm, shown)

    /**
     * A restore or the system's mute state, never a press: it doesn't undeafen, and it can't open
     * a mic Android refuses the call's service.
     */
    override suspend fun setMuted(muted: Boolean) {
        runCatching { core.setMuted(muted || voice.micDowngraded.value) }
    }

    override suspend fun systemAnswered(ring: Ring, video: Boolean) = answering.answer(ring, video)

    override fun keepAlive(ring: Ring, refused: () -> Unit) {
        // The process's scope: a stop must still be sent after the session has gone.
        TelecomRuntime.scope.launch(ringService) { RingService.start(context, ring.dmGroupId, ring.name, refused) }
    }

    override fun release(dm: String) {
        TelecomRuntime.scope.launch(ringService) { RingService.stop(context, dm) }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    private companion object {
        /**
         * Where [RingService] is started and stopped, one at a time and in order: both wait for a
         * system service, which nothing on Telecom's line may ([TelecomCallbacks]). The process's,
         * so one session's stop can't pass the next one's start.
         */
        val ringService = Dispatchers.IO.limitedParallelism(1)
    }
}

/**
 * Telecom in one session: the controller, the answer from the system, and what both ask of the
 * app. Made only while Telecom is on; without it a ring takes the path it took before.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomSession(
    platform: TelecomPlatform,
    private val context: Context,
    core: SemaphoreCore,
    private val voice: VoiceStore,
    scope: CoroutineScope,
    private val audioOwnership: CallAudioOwnership = CallAudioOwnership(),
    /** The id of the session's server. */
    private val server: () -> String?,
    private val micGranted: () -> Boolean,
) {
    // One line for both, so an answer and the ring it ends never cross.
    private val dispatcher = Dispatchers.Default.limitedParallelism(1)
    private val answerActions = SessionAnswerActions(context, core, voice, micGranted, server)
    val answering = Answering(answerActions, scope, dispatcher)
    private val coreActions = TelecomCoreActions(context, AndroidVoiceCore(core), voice, answering, scope, server)

    // The process's scope: what Telecom is told at the session's end must still be said.
    val controller = TelecomCallController(
        platform,
        coreActions,
        TelecomRuntime.scope,
        dispatcher,
        onAudio = audioOwnership::telecom,
    ).also { answerActions.controller = it }

    init {
        voice.telecom = controller
    }

    /** A system answer could be joined now: the microphone is ours, and its screen can open. */
    fun answerable(): Boolean = micGranted() && IncomingCallNotification.canShowAnswering(context)

    fun incomingCalls(incoming: IncomingCalls) {
        answerActions.incoming = incoming
    }

    /** The session is up: the app's own Answer and Decline go through [controller]. */
    fun started(model: AppModel) {
        coreActions.model = model
        model.telecom = controller
        Answers.driver = answering
        TelecomRuntime.controller = controller
        TelecomRuntime.serverOfController = server
    }

    fun signOut() {
        answering.send(AnswerEvent.SessionOver)
        controller.signOut()
    }

    /** The session is over: nothing of it is left for the process. */
    fun close() {
        controller.signOut()
        answering.close()
        if (Answers.driver === answering) Answers.driver = null
        if (TelecomRuntime.controller === controller) TelecomRuntime.controller = null
        if (voice.telecom === controller) voice.telecom = null
    }
}

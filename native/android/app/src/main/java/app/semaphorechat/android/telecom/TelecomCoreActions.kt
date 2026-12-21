// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.content.Context
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.IncomingCallNotification
import app.semaphorechat.android.RingDecline
import app.semaphorechat.android.RingScreens
import app.semaphorechat.android.RingTokens
import app.semaphorechat.android.Ring
import app.semaphorechat.android.SemaphoreHost
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Where a Telecom answer (headset, car, watch) goes, by whether the app is on screen. */
enum class AnsweringPlan {
    /** The app is visible: its own screen joins, as an Answer tap does. */
    JoinInApp,

    /**
     * The ring's own full-screen screen is already open (the usual case with the screen off: the
     * ring's full-screen intent opened it): it moves into "Answering" and joins from there.
     */
    MoveRingScreen,

    /** Not visible: the full-screen "Answering" screen opens over the lock screen and joins. */
    OpenScreen,
}

fun answeringPlan(appVisible: Boolean, ringScreenOpen: Boolean = false): AnsweringPlan = when {
    appVisible -> AnsweringPlan.JoinInApp
    ringScreenOpen -> AnsweringPlan.MoveRingScreen
    else -> AnsweringPlan.OpenScreen
}

/** What a hold took away, so a resume gives back exactly that (a mic muted before stays muted). */
class HoldMemory {
    private var saved: Pair<Boolean, Boolean>? = null

    /** Remembers [muted] and [deafened] unless already held (a second hold keeps the first). */
    fun hold(muted: Boolean, deafened: Boolean) {
        if (saved == null) saved = muted to deafened
    }

    /** The (muted, deafened) to restore, once; null when nothing is held. */
    fun release(): Pair<Boolean, Boolean>? = saved.also { saved = null }
}

/**
 * Calls whose answer came from the system and is being joined on the "Answering" screen. The
 * screen reads it ([IncomingCallActivity]), whether it was open already (the ring's own full-screen
 * screen) or is opened for the answer. [claim] gives the join to one screen only.
 */
object AnsweringCalls {
    data class Request(val ring: Ring, val video: Boolean, val claimed: Boolean = false)

    private val state = MutableStateFlow<Map<String, Request>>(emptyMap())
    val requests: StateFlow<Map<String, Request>> = state.asStateFlow()

    fun begin(ring: Ring, video: Boolean) = state.update { it + (ring.dmGroupId to (it[ring.dmGroupId] ?: Request(ring, video))) }

    /** True once per request: the caller does the join. */
    fun claim(dmGroupId: String): Boolean {
        var won = false
        state.update { map ->
            val request = map[dmGroupId]
            if (request == null || request.claimed) {
                won = false
                map
            } else {
                won = true
                map + (dmGroupId to request.copy(claimed = true))
            }
        }
        return won
    }

    fun end(dmGroupId: String) = state.update { it - dmGroupId }

    fun clear() = state.update { emptyMap() }
}

/**
 * [CoreActions] over the running session: core, [app.semaphorechat.android.VoiceStore], the
 * decline path the call notification uses ([RingDecline]) and the "Answering" screen.
 */
class TelecomCoreActions(
    private val context: Context,
    private val session: () -> SemaphoreHost.Session? = SemaphoreHost::current,
    private val appVisible: () -> Boolean = { SemaphoreHost.inForeground },
    private val ringScreenOpen: (String) -> Boolean = { RingScreens.isOpen(it) },
) : CoreActions {
    private val hold = HoldMemory()

    override suspend fun answer(dm: String, video: Boolean) {
        session()?.model?.requestAnswer(dm, video)
    }

    override suspend fun decline(dm: String, token: String?) {
        RingDecline.decline(context, dm, token ?: RingTokens.get(dm))
    }

    override suspend fun leave() {
        session()?.host?.core()?.let { runCatching { it.leaveVoice() } }
    }

    override suspend fun hold() {
        val core = session()?.host?.core() ?: return
        val view = runCatching { core.voice() }.getOrNull() ?: return
        hold.hold(view.muted, view.deafened)
        runCatching { core.setMuted(true) }
        runCatching { core.setDeafened(true) }
    }

    override suspend fun resume() {
        val core = session()?.host?.core() ?: return
        val (muted, deafened) = hold.release() ?: return
        runCatching { core.setDeafened(deafened) }
        runCatching { core.setMuted(muted) }
    }

    override suspend fun setMuted(muted: Boolean) {
        session()?.host?.core()?.let { runCatching { it.setMuted(muted) } }
    }

    override suspend fun openAnswering(dm: String, video: Boolean) {
        val started = checkNotNull(session()) { "no session" }
        val core = started.host.core()
        val view = checkNotNull(core.incomingCall()?.takeIf { it.dmGroupId == dm }) { "core holds no ring for $dm" }
        val ring = Ring.of(view, RingTokens.get(dm))
        val plan = answeringPlan(appVisible(), ringScreenOpen(dm))
        when (plan) {
            AnsweringPlan.JoinInApp -> {
                AppLog.i(TAG, "telecom answer: the app is visible, joining in it")
                started.model.requestAnswer(dm, video)
            }
            AnsweringPlan.MoveRingScreen, AnsweringPlan.OpenScreen -> {
                val move = plan == AnsweringPlan.MoveRingScreen
                AppLog.i(TAG, if (move) "telecom answer: the ring screen is open, answering in it" else "telecom answer: opening the answering screen")
                // First: the open screen watches this, and must not read the ring's end as its own.
                AnsweringCalls.begin(ring, video)
                // The ring is over: its sound and notification go, as an Answer tap's do.
                runCatching { core.stopRingFor(dm) }
                IncomingCallNotification.withdraw(context, dm)
                if (!move) check(IncomingCallNotification.showAnswering(context, ring, video)) { "the answering screen could not be posted" }
                // The screen may never open (the phone is in use and the system shows only a heads-up):
                // an answer nobody joins within the ring's time is given up on, so Telecom's call ends.
                TelecomRuntime.scope.launch {
                    delay(UNCLAIMED_ANSWER_MS)
                    if (AnsweringCalls.requests.value[dm]?.claimed == false) {
                        AppLog.w(TAG, "answering screen never opened")
                        AnsweringCalls.end(dm)
                        IncomingCallNotification.withdrawAnswering(context, dm)
                        TelecomRuntime.controller?.answerFailed(dm)
                    }
                }
            }
        }
    }

    private companion object {
        const val TAG = "SemaphoreTelecom"

        /** How long an answer may wait for its screen to open and take the join. */
        const val UNCLAIMED_ANSWER_MS = 30_000L
    }
}

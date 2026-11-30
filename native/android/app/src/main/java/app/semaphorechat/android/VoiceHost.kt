// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceStatus

/** How often the server hears this client is still in its call. Its presence TTL is 90 s. */
const val VOICE_HEARTBEAT_MS = 30_000L

/**
 * Whether the presence heartbeat runs for [status]: a connected call, or one that is reconnecting
 * (its presence still needs refreshing then). Pure, so the rule is tested without a clock.
 */
fun heartbeatDue(status: VoiceStatus): Boolean =
    status == VoiceStatus.CONNECTED || status == VoiceStatus.RECONNECTING

/** The wait between heartbeats. A test supplies its own, so time is the test's. */
fun interface VoiceClock {
    suspend fun wait(ms: Long)
}

/** [VoiceClock] over [delay], used by the app. */
object RealVoiceClock : VoiceClock {
    override suspend fun wait(ms: Long) = delay(ms)
}

/**
 * Core's voice status from its events: a `ViewChanged(Voice)` re-reads `core.voice()`. Until this,
 * the only event observer was [CoreStore], which drains events for the lists and never reads the
 * voice view; this is the minimal observer the heartbeat needs.
 */
fun voiceStatuses(core: SemaphoreCore, events: Flow<CoreEvent>): Flow<VoiceStatus> =
    events.filterIsInstance<CoreEvent.ViewChanged>()
        .filter { it.view == ViewKey.Voice }
        .map { core.voice().status }
        .distinctUntilChanged()

/**
 * Keeps this client on the call's roster: `refresh_voice_presence()` every [VOICE_HEARTBEAT_MS]
 * while [heartbeatDue] the voice status, and nothing otherwise. The loop runs on [scope] and
 * waits on [clock], so a test drives time instead of sleeping.
 */
class VoiceHost(
    private val scope: CoroutineScope,
    private val clock: VoiceClock = RealVoiceClock,
    private val intervalMs: Long = VOICE_HEARTBEAT_MS,
    private val beat: suspend () -> Unit,
) {
    private var job: Job? = null

    /**
     * Follows [events] and starts or stops beating with each voice status. The view is read once
     * now too, for a host built in the middle of a call.
     */
    fun follow(core: SemaphoreCore, events: Flow<CoreEvent>): Job {
        onStatus(core.voice().status)
        return voiceStatuses(core, events).onEach(::onStatus).launchIn(scope)
    }

    /** A fresh status: connected or reconnecting runs the heartbeat, anything else stops it. */
    fun onStatus(status: VoiceStatus) {
        if (heartbeatDue(status)) start() else stop()
    }

    private fun start() {
        if (job?.isActive == true) return
        job = scope.launch {
            while (isActive) {
                clock.wait(intervalMs)
                beat()
            }
        }
    }

    /** Stops the heartbeat (the call ended, or the service is going). */
    fun stop() {
        job?.cancel()
        job = null
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.telecom.DisconnectCause
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlResult
import androidx.core.telecom.CallControlScope
import androidx.core.telecom.CallsManager
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.RingService
import app.semaphorechat.android.voice.AudioOutput
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.launch

/**
 * [TelecomPlatform] over `androidx.core:core-telecom`'s [CallsManager]: on Android 14 and up the
 * platform's transactional Telecom API, below it a self-managed `ConnectionService` the library
 * ships. [scope] is the process's: `addCall` suspends for the life of the call, so it must outlive
 * every activity, the push service and a session restart.
 *
 * Only what an incoming call needs is here: audio endpoints and the system mute are not wired
 * yet (the handle's flows are empty), so a call keeps its audio on LiveKit's own handler.
 */
class CoreTelecomPlatform(context: Context, private val scope: CoroutineScope) : TelecomPlatform {
    private val app = context.applicationContext
    private var manager: CallsManager? = null

    @Volatile
    private var registered = false

    override fun register(): Boolean {
        if (registered) return true
        if (!app.packageManager.hasSystemFeature(PackageManager.FEATURE_TELECOM)) {
            AppLog.w(TAG, "telecom off: no telecom feature on this device")
            return false
        }
        return try {
            val calls = CallsManager(app)
            calls.registerAppWithTelecom(CallsManager.CAPABILITY_BASELINE)
            manager = calls
            registered = true
            AppLog.i(TAG, "registered with telecom")
            true
        } catch (refused: Exception) {
            AppLog.w(TAG, "telecom off: registration refused (${refused.javaClass.simpleName})")
            false
        }
    }

    override suspend fun add(call: TelecomCallSpec, callbacks: TelecomCallbacks): TelecomCallHandle? {
        val calls = manager?.takeIf { registered } ?: return null
        val ready = CompletableDeferred<TelecomCallHandle?>()
        val attributes = CallAttributesCompat(
            call.displayName,
            Uri.Builder().scheme(ADDRESS_SCHEME).authority("dm").appendPath(call.dmGroupId).build(),
            if (call.direction == Direction.INCOMING) CallAttributesCompat.DIRECTION_INCOMING else CallAttributesCompat.DIRECTION_OUTGOING,
            if (call.video) CallAttributesCompat.CALL_TYPE_VIDEO_CALL else CallAttributesCompat.CALL_TYPE_AUDIO_CALL,
        )
        val incoming = call.direction == Direction.INCOMING
        scope.launch {
            val scopeRef = CompletableDeferred<CallControlScope>()
            val control = suspend { scopeRef.await() }
            try {
                calls.addCall(
                    attributes,
                    { type ->
                        val video = type == CallAttributesCompat.CALL_TYPE_VIDEO_CALL
                        AppLog.i(TAG, "telecom asked to answer dm=${call.dmGroupId}")
                        val ok = try {
                            callbacks.onAnswer(video)
                        } catch (failed: CancellationException) {
                            throw failed
                        } catch (failed: Exception) {
                            false
                        }
                        if (!ok) runCatching { control().disconnect(DisconnectCause(DisconnectCause.ERROR)) }
                    },
                    { cause ->
                        AppLog.i(TAG, "telecom disconnected dm=${call.dmGroupId} cause=${cause.code}")
                        if (incoming) RingService.stop(app, call.dmGroupId)
                        callbacks.onDisconnect(endCause(cause.code))
                    },
                    { callbacks.onSetActive() },
                    { callbacks.onSetInactive() },
                ) {
                    scopeRef.complete(this)
                    ready.complete(Handle(call, this))
                    if (incoming) RingService.start(app, call.dmGroupId, call.displayName)
                }
            } catch (failed: CancellationException) {
                throw failed
            } catch (refused: Exception) {
                // CallException (the system refused the call), or anything the library throws.
                AppLog.w(TAG, "telecom refused dm=${call.dmGroupId}: ${refused.javaClass.simpleName}")
                ready.complete(null)
            } finally {
                ready.complete(null)
                if (incoming) RingService.stop(app, call.dmGroupId)
            }
        }
        return ready.await()
    }

    private inner class Handle(private val call: TelecomCallSpec, private val control: CallControlScope) : TelecomCallHandle {
        override suspend fun answer(video: Boolean): Boolean {
            val result = ok { control.answer(if (video) CallAttributesCompat.CALL_TYPE_VIDEO_CALL else CallAttributesCompat.CALL_TYPE_AUDIO_CALL) }
            // The ring's keep-alive service is done: the join takes over (CallService).
            RingService.stop(app, call.dmGroupId)
            return result
        }

        override suspend fun setActive(): Boolean = ok { control.setActive() }

        override suspend fun setInactive(): Boolean = ok { control.setInactive() }

        override suspend fun disconnect(cause: EndCause) {
            RingService.stop(app, call.dmGroupId)
            runCatching { control.disconnect(DisconnectCause(code(cause))) }
        }

        override val endpoints: StateFlow<List<AudioOutput>> = MutableStateFlow(emptyList())
        override val endpoint: StateFlow<AudioOutput?> = MutableStateFlow(null)

        override suspend fun selectEndpoint(output: AudioOutput): Boolean = false

        override val systemMuted: Flow<Boolean> = emptyFlow()

        private suspend fun ok(block: suspend () -> CallControlResult): Boolean = try {
            val result = block()
            if (result !is CallControlResult.Success) {
                AppLog.w(TAG, "telecom refused a call change dm=${call.dmGroupId}: $result")
            }
            result is CallControlResult.Success
        } catch (failed: CancellationException) {
            throw failed
        } catch (failed: Exception) {
            AppLog.w(TAG, "telecom call change failed dm=${call.dmGroupId}: ${failed.javaClass.simpleName}")
            false
        }
    }

    companion object {
        private const val TAG = "SemaphoreTelecom"

        /** The address scheme of a call: never a phone number, only the DM's id. */
        const val ADDRESS_SCHEME = "semaphore-call"

        /** [EndCause] as a `DisconnectCause` code. */
        fun code(cause: EndCause): Int = when (cause) {
            EndCause.LOCAL -> DisconnectCause.LOCAL
            EndCause.REMOTE -> DisconnectCause.REMOTE
            EndCause.REJECTED -> DisconnectCause.REJECTED
            EndCause.MISSED -> DisconnectCause.MISSED
            EndCause.ANSWERED_ELSEWHERE -> DisconnectCause.ANSWERED_ELSEWHERE
            EndCause.ERROR -> DisconnectCause.ERROR
            EndCause.BUSY -> DisconnectCause.BUSY
        }

        /** A `DisconnectCause` code as [EndCause]; the ones we never ask for read as a remote hang-up. */
        fun endCause(code: Int): EndCause = when (code) {
            DisconnectCause.LOCAL -> EndCause.LOCAL
            DisconnectCause.REJECTED -> EndCause.REJECTED
            DisconnectCause.MISSED -> EndCause.MISSED
            DisconnectCause.ANSWERED_ELSEWHERE -> EndCause.ANSWERED_ELSEWHERE
            DisconnectCause.ERROR -> EndCause.ERROR
            DisconnectCause.BUSY -> EndCause.BUSY
            else -> EndCause.REMOTE
        }
    }
}

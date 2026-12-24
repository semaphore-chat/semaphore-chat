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
import androidx.core.telecom.CallEndpointCompat
import androidx.core.telecom.CallException
import androidx.core.telecom.CallsManager
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.voice.AudioOutput
import app.semaphorechat.android.voice.AudioOutputKind
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicBoolean

/**
 * [TelecomPlatform] over `androidx.core:core-telecom`'s [CallsManager]: on Android 14 and up the
 * platform's transactional Telecom API, below it a self-managed `ConnectionService` the library
 * ships. [scope] is the process's: `addCall` suspends for the life of the call, so it must outlive
 * every activity, the push service and a session restart.
 *
 * Audio endpoints come from Telecom's call endpoint flows; the system mute is not wired yet.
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
        AppLog.d(TAG, "adding a call dm=${call.dmGroupId}")
        var adding: Job? = null
        // Cancels addCall, and with it what this process holds for the call. The system may still show it.
        val abandon: () -> Unit = {
            AppLog.w(TAG, "telecom kept refusing to end a call; letting go of it")
            adding?.cancel()
        }
        adding = scope.launch {
            val scopeRef = CompletableDeferred<CallControlScope>()
            // What follows the call's endpoints lives as long as the call.
            val during = CoroutineScope(coroutineContext + SupervisorJob(coroutineContext[Job]))
            val control = suspend { scopeRef.await() }
            try {
                var accepted = false
                val disconnected = AtomicBoolean(false)
                val pickedUp = MutableStateFlow(false)
                val failed = try {
                    calls.addCall(
                        attributes,
                        { type ->
                            val video = type == CallAttributesCompat.CALL_TYPE_VIDEO_CALL
                            AppLog.i(TAG, "telecom asked to answer")
                            val ok = try {
                                callbacks.onAnswer(video)
                            } catch (failed: CancellationException) {
                                throw failed
                            } catch (failed: Exception) {
                                false
                            }
                            if (ok) pickedUp.value = true
                            if (!ok) {
                                val call = control()
                                // Not awaited: Telecom runs it only after this callback has returned.
                                scope.launch { disconnectCall(code(EndCause.ERROR), { call.tryDisconnect(it) }, abandon) }
                            }
                        },
                        { cause ->
                            disconnected.set(true)
                            AppLog.i(TAG, "telecom disconnected cause=${cause.code}")
                            callbacks.onDisconnect(endCause(cause.code))
                        },
                        { callbacks.onSetActive() },
                        { callbacks.onSetInactive() },
                    ) {
                        accepted = true
                        scopeRef.complete(this)
                        ready.complete(Handle(this, during, pickedUp, abandon))
                    }
                    null
                } catch (stopped: Exception) {
                    // Our own cancellation goes on up; the library's own means its call is over.
                    coroutineContext.ensureActive()
                    stopped
                }
                if (accepted) {
                    // An accepted call can end by addCall returning or throwing without onDisconnect:
                    // the handle is gone, so the app must fall its audio back to LiveKit.
                    if (failed != null) AppLog.w(TAG, "telecom call ended with an error: ${failed.javaClass.simpleName}")
                    if (!disconnected.get()) callbacks.onGone()
                } else if (failed != null) {
                    // CallException (the system refused the call), or anything the library throws.
                    AppLog.w(TAG, "telecom refused a call: ${failed.javaClass.simpleName}")
                    ready.complete(null)
                }
            } finally {
                during.cancel()
                ready.complete(null)
            }
        }
        return ready.await()
    }

    private class Handle(
        private val control: CallControlScope,
        scope: CoroutineScope,
        override val pickedUp: MutableStateFlow<Boolean>,
        private val abandon: () -> Unit,
    ) : TelecomCallHandle {
        private val endpointsCompat: StateFlow<List<CallEndpointCompat>> =
            control.availableEndpoints.stateIn(scope, SharingStarted.Eagerly, emptyList())

        override suspend fun answer(video: Boolean): Boolean =
            ok { control.answer(if (video) CallAttributesCompat.CALL_TYPE_VIDEO_CALL else CallAttributesCompat.CALL_TYPE_AUDIO_CALL) }
                .also { if (it) pickedUp.value = true }

        override suspend fun setActive(): Boolean = ok { control.setActive() }.also { if (it) pickedUp.value = true }

        override suspend fun setInactive(): Boolean = ok { control.setInactive() }

        override suspend fun stillHeld(): Boolean = try {
            stillTracked { control.setActive() }
        } catch (failed: CancellationException) {
            throw failed
        } catch (failed: Exception) {
            AppLog.w(TAG, "telecom would not say whether it has a call: ${failed.javaClass.simpleName}")
            true
        }

        override suspend fun disconnect(cause: EndCause) {
            disconnectCall(code(cause), { control.tryDisconnect(it) }, abandon)
        }

        override val endpoints: StateFlow<List<AudioOutput>> = endpointsCompat
            .map { list -> list.mapNotNull { CoreTelecomPlatform.audioOutput(it) }.sortedBy { it.kind.ordinal } }
            .stateIn(scope, SharingStarted.Eagerly, emptyList())

        override val endpoint: StateFlow<AudioOutput?> = control.currentCallEndpoint
            .map { CoreTelecomPlatform.audioOutput(it) }
            .stateIn(scope, SharingStarted.Eagerly, null)

        override suspend fun selectEndpoint(output: AudioOutput): Boolean {
            val endpoint = endpointsCompat.value
                .firstOrNull { CoreTelecomPlatform.audioOutput(it)?.id == output.id }
                ?: return false
            return ok { control.requestEndpointChange(endpoint) }
        }

        override val systemMuted: Flow<Boolean> = emptyFlow()
    }

    companion object {
        private const val TAG = "SemaphoreTelecom"

        /** Whether Telecom did what [block] asked; a refusal or a throw is logged. */
        private suspend fun ok(block: suspend () -> CallControlResult): Boolean = try {
            val result = block()
            if (result !is CallControlResult.Success) {
                AppLog.w(TAG, "telecom refused a call change: $result")
            }
            result is CallControlResult.Success
        } catch (failed: CancellationException) {
            throw failed
        } catch (failed: Exception) {
            AppLog.w(TAG, "telecom call change failed: ${failed.javaClass.simpleName}")
            false
        }

        /**
         * Whether Telecom still has a call, by what it says to [setActive]. An active call refuses
         * that, or takes it as no change; only one Telecom lost is "not tracked". A question that
         * was waiting when Telecom dropped the call is refused with another error, though (1,
         * unknown, on Android 14): so a refusal is asked about once more, and that reply counts.
         */
        internal suspend fun stillTracked(setActive: suspend () -> CallControlResult): Boolean {
            fun lost(result: CallControlResult) =
                result is CallControlResult.Error && result.errorCode == CallException.ERROR_CALL_IS_NOT_BEING_TRACKED
            val first = setActive()
            if (first is CallControlResult.Success) return true
            return !lost(first) && !lost(setActive())
        }

        private suspend fun CallControlScope.tryDisconnect(code: Int): Boolean =
            ok { disconnect(DisconnectCause(code)) }

        /**
         * Ends a call in Telecom. A refused or failed [disconnect] is tried once more as LOCAL; if
         * that fails too there is nothing left to ask, and [abandon] frees what we hold.
         */
        internal suspend fun disconnectCall(code: Int, disconnect: suspend (Int) -> Boolean, abandon: () -> Unit) {
            if (disconnect(code)) return
            if (code != DisconnectCause.LOCAL && disconnect(DisconnectCause.LOCAL)) return
            abandon()
        }

        /** The address scheme of a call: never a phone number, only the DM's id. */
        const val ADDRESS_SCHEME = "semaphore-call"

        /**
         * [EndCause] as the `DisconnectCause` code to disconnect with. core-telecom takes LOCAL,
         * REMOTE, REJECTED and MISSED only, and the platform throws on any other.
         */
        fun code(cause: EndCause): Int = when (cause) {
            EndCause.LOCAL -> DisconnectCause.LOCAL
            EndCause.REMOTE -> DisconnectCause.REMOTE
            EndCause.REJECTED -> DisconnectCause.REJECTED
            EndCause.MISSED -> DisconnectCause.MISSED
            EndCause.ANSWERED_ELSEWHERE -> DisconnectCause.REMOTE
            EndCause.ERROR -> DisconnectCause.LOCAL
            EndCause.BUSY -> DisconnectCause.REJECTED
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

        /** A Telecom endpoint as an output; streaming and unknown endpoints are hidden. */
        fun audioOutput(endpoint: CallEndpointCompat): AudioOutput? {
            val kind = when (endpoint.type) {
                CallEndpointCompat.TYPE_BLUETOOTH -> AudioOutputKind.BLUETOOTH
                CallEndpointCompat.TYPE_WIRED_HEADSET -> AudioOutputKind.WIRED
                CallEndpointCompat.TYPE_SPEAKER -> AudioOutputKind.SPEAKER
                CallEndpointCompat.TYPE_EARPIECE -> AudioOutputKind.EARPIECE
                else -> return null
            }
            return AudioOutput(endpoint.identifier.toString(), kind, endpoint.name.toString())
        }
    }
}

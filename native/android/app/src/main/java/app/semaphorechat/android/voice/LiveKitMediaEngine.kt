// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.MediaEngineHost
import uniffi.semaphore.MediaException
import uniffi.semaphore.MediaLocal
import uniffi.semaphore.MediaParticipant
import uniffi.semaphore.MediaReport
import uniffi.semaphore.MediaStatus
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.ShareStarted
import uniffi.semaphore.VideoDemand

/** What the engine needs from core: the reports it reads, and the token a rejoin takes. */
interface MediaEngineCore {
    fun ingestMediaReport(call: ULong, report: MediaReport)
    suspend fun voiceToken(): String
}

/** [MediaEngineCore] over the generated [SemaphoreCore]. */
class SemaphoreMediaCore(private val core: SemaphoreCore) : MediaEngineCore {
    override fun ingestMediaReport(call: ULong, report: MediaReport) =
        core.ingestMediaReport(call, report)

    override suspend fun voiceToken(): String = core.voiceToken()
}

/**
 * Core's voice engine on Android: the LiveKit room behind [RoomGateway], and the rules core counts
 * on — mute and deafen that outlive a connection, a volume per participant, and the rejoin of a
 * dropped call.
 *
 * Every state change is a [MediaReport] handed to core with the call's number. The setters run on
 * [scope], never on the caller's thread: core calls them from the UI's.
 */
class LiveKitMediaEngine(
    private val gateway: RoomGateway,
    private val core: MediaEngineCore,
    private val scope: CoroutineScope,
) : MediaEngineHost {
    private sealed interface Link {
        object Idle : Link
        object Connecting : Link
        object Connected : Link
        data class Reconnecting(val attempt: UInt) : Link
        data class Disconnected(val reason: String?) : Link
    }

    private var link: Link = Link.Idle
    private var call: ULong? = null
    private var url: String? = null

    /** The mic as the user set it, across calls. */
    private var muted = false
    private var deafened = false

    private val volumes = mutableMapOf<String, UInt>()
    private val screenShareVolumes = mutableMapOf<String, UInt>()

    private var lastReport: MediaReport? = null
    private var rejoin: Job? = null

    /** Set while [disconnect] runs: a disconnect of our own is not one to rejoin. */
    private var leaving = false

    init {
        scope.launch {
            gateway.events.collect { onEvent(it) }
        }
    }

    override suspend fun connect(url: String, token: String, call: ULong) = onEngine {
        leaving = false
        rejoin?.cancel()
        rejoin = null
        this@LiveKitMediaEngine.call = call
        this@LiveKitMediaEngine.url = url
        link = Link.Connecting
        lastReport = null
        try {
            gateway.connect(url, token)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            rejoin?.cancel()
            rejoin = null
            link = Link.Disconnected(failed.message)
            runCatching { gateway.disconnect() }
            throw MediaException.Failed(reason = failed.message ?: failed.javaClass.simpleName)
        }
        link = Link.Connected
        restore()
        publish()
    }

    override suspend fun disconnect() = onEngine {
        leaving = true
        rejoin?.cancel()
        rejoin = null
        call = null
        url = null
        link = Link.Disconnected(null)
        lastReport = null
        gateway.disconnect()
    }

    /**
     * Runs [block] on the engine's dispatcher but as the caller's child, so a failure reaches
     * [connect]'s or [disconnect]'s caller instead of the engine's scope. The engine's state is
     * only touched from this one dispatcher: inject a single-threaded one.
     */
    private suspend fun <T> onEngine(block: suspend () -> T): T =
        withContext(scope.coroutineContext.minusKey(Job)) { block() }

    override fun setMuted(muted: Boolean) {
        scope.launch {
            this@LiveKitMediaEngine.muted = muted
            syncMic()
            publish()
        }
    }

    override fun setDeafened(deafened: Boolean) {
        scope.launch {
            this@LiveKitMediaEngine.deafened = deafened
            syncMic()
            applyAudio()
            publish()
        }
    }

    /** Video comes in a later PR; pausing a video tile costs nothing here. */
    override fun setVideoDemands(demands: List<VideoDemand>) = Unit

    override suspend fun setCamera(on: Boolean) {
        throw MediaException.Unavailable(what = "camera")
    }

    override suspend fun startScreenShare(request: ScreenShareRequest): ShareStarted {
        throw MediaException.Unavailable(what = "screen share")
    }

    override suspend fun stopScreenShare() = Unit

    override fun setParticipantVolume(identity: String, percent: UInt) {
        scope.launch {
            volumes[identity] = percent.coerceAtMost(200u)
            applyAudio()
        }
    }

    override fun setScreenShareVolume(identity: String, percent: UInt) {
        scope.launch {
            screenShareVolumes[identity] = percent.coerceAtMost(200u)
            applyAudio()
        }
    }

    private suspend fun onEvent(event: RoomGateway.Event) {
        when (event) {
            // Not cancelling a rejoin here: the SDK emits Connected from inside its connect, and
            // the rejoin still has the mic, the deafen and the volumes to put back.
            is RoomGateway.Event.Connected -> link = Link.Connected
            is RoomGateway.Event.Reconnecting ->
                link = Link.Reconnecting((link as? Link.Reconnecting)?.attempt ?: 1u)
            is RoomGateway.Event.Reconnected -> link = Link.Connected
            is RoomGateway.Event.Disconnected -> {
                if (leaving) {
                    link = Link.Disconnected(event.reason)
                } else if (call != null) {
                    startRejoin()
                    return
                }
            }
            is RoomGateway.Event.LocalPermissionsChanged -> syncMic()
            else -> {}
        }
        applyAudio()
        publish()
    }

    /**
     * Waits out [Rejoin.delayMs] before every attempt, asks core for a fresh token each time, and
     * puts back the mic, the deafen and the volumes once the room takes us. Unbounded: the call
     * stays wanted until core disconnects.
     */
    private fun startRejoin() {
        val url = url ?: return
        val joined = call ?: return
        rejoin?.cancel()
        rejoin = scope.launch {
            var attempt = 1u
            while (isActive && !leaving && call == joined) {
                link = Link.Reconnecting(attempt)
                publish()
                delay(Rejoin.delayMs(attempt))
                if (leaving || call != joined) return@launch
                val token = try {
                    core.voiceToken()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    null
                }
                val connected = token != null && try {
                    gateway.connect(url, token)
                    true
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    false
                }
                if (connected) {
                    link = Link.Connected
                    restore()
                    publish()
                    return@launch
                }
                if (attempt < UInt.MAX_VALUE) attempt++
            }
        }
    }

    /** What this call sends: on unless the user muted, deafened, or the room won't allow it. */
    private suspend fun syncMic() {
        if (call == null) return
        gateway.setMicrophoneEnabled(!muted && !deafened && gateway.snapshot().permissions.canPublish)
    }

    /**
     * Puts the deafen and the volumes on every remote track there is. Run for every event, so a
     * track that arrives late gets them too.
     */
    private fun applyAudio() {
        for (participant in gateway.snapshot().participants) {
            val micVolume = volume(volumes[participant.identity])
            val shareVolume = volume(screenShareVolumes[participant.identity])
            for (track in participant.audioTracks) {
                track.setEnabled(!deafened)
                track.setVolume(if (track.screenShareAudio) shareVolume else micVolume)
            }
        }
    }

    private fun volume(percent: UInt?): Double = (percent ?: 100u).coerceAtMost(200u).toDouble() / 100.0

    /** Puts the mic, the deafen and the volumes back after a join or a rejoin. */
    private suspend fun restore() {
        syncMic()
        applyAudio()
    }

    private fun publish() {
        val call = call ?: return
        val report = report()
        if (report == lastReport) return
        lastReport = report
        runCatching { core.ingestMediaReport(call, report) }
    }

    private fun report(): MediaReport {
        val snapshot = gateway.snapshot()
        val self = MediaParticipant(
            identity = snapshot.localIdentity,
            isSelf = true,
            name = snapshot.localName,
            speaking = snapshot.localSpeaking,
            muted = muted || deafened,
            deafened = deafened,
            camera = null,
            screenShare = null,
            screenShareAudio = false,
            quality = snapshot.localQuality,
            serverMuted = false,
        )
        val others = snapshot.participants.map { participant ->
            MediaParticipant(
                identity = participant.identity,
                isSelf = false,
                name = participant.name,
                speaking = participant.speaking,
                muted = participant.muted,
                deafened = false,
                camera = null,
                screenShare = null,
                screenShareAudio = participant.audioTracks.any { it.screenShareAudio },
                quality = participant.quality,
                serverMuted = false,
            )
        }
        return MediaReport(
            status = status(),
            muted = muted || deafened,
            deafened = deafened,
            participants = listOf(self) + others,
            local = MediaLocal(
                cameraOn = false,
                screenOn = false,
                screenAudioOn = false,
                screenAudioError = null,
                mayCamera = false,
                mayShare = false,
                maySpeak = snapshot.permissions.canPublish,
                screenTracks = null,
            ),
        )
    }

    private fun status(): MediaStatus = when (val link = link) {
        is Link.Connecting -> MediaStatus.Connecting
        is Link.Connected -> MediaStatus.Connected
        is Link.Reconnecting -> MediaStatus.Reconnecting(link.attempt)
        is Link.Disconnected -> MediaStatus.Disconnected(link.reason)
        is Link.Idle -> MediaStatus.Disconnected(null)
    }
}

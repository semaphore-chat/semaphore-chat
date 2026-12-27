// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.AppLog
import app.semaphorechat.android.screens.CallSoundboardText
import io.livekit.android.events.DisconnectReason
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.semaphore.MediaDiagnostics
import uniffi.semaphore.MediaEngineHost
import uniffi.semaphore.MediaException
import uniffi.semaphore.MediaLocal
import uniffi.semaphore.MediaParticipant
import uniffi.semaphore.MediaReport
import uniffi.semaphore.MediaStatus
import uniffi.semaphore.SemaphoreCallSlot
import uniffi.semaphore.Reception
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.MicStart
import uniffi.semaphore.VideoTrackView
import uniffi.semaphore.WatchedStream

/**
 * What the engine needs from core: the reports it reads, the token a rejoin takes, and whether
 * the call is a DM's. Each names its call by the number `connect` got.
 */
interface MediaEngineCore {
    fun ingestMediaReport(call: ULong, report: MediaReport)
    suspend fun voiceToken(call: ULong): String
    fun roomCloseEndsCall(call: ULong): Boolean
}

/**
 * Where the engine says what went wrong without taking its loop down. Android's [Log] by default;
 * a JVM test hands in its own, since the stub jar's `Log` is unimplemented off a device.
 */
fun interface VoiceLog {
    fun error(message: String, error: Throwable)
}

/** [MediaEngineCore] over the app's call slot: a report's call number is the slot's. */
class SlotMediaCore(private val slot: SemaphoreCallSlot) : MediaEngineCore {
    override fun ingestMediaReport(call: ULong, report: MediaReport) =
        slot.ingestMediaReport(call, report)

    override suspend fun voiceToken(call: ULong): String = slot.voiceToken(call)

    override fun roomCloseEndsCall(call: ULong): Boolean = slot.roomCloseEndsCall(call)
}

/**
 * Core's voice engine on Android: the LiveKit room behind [RoomGateway], and the rules core counts
 * on — mute and deafen that outlive a connection, a volume per participant, and the rejoin of a
 * dropped call.
 *
 * Every state change is a [MediaReport] handed to core with the call's number. The setters and the
 * room's events run one at a time on [scope]'s dispatcher, never on the caller's thread: core calls
 * them from the UI's.
 */
class LiveKitMediaEngine(
    private val gateway: RoomGateway,
    private val core: MediaEngineCore,
    scope: CoroutineScope,
    private val log: VoiceLog = VoiceLog { message, error -> AppLog.e(TAG, message, error) },
    /** Turns a soundboard file into samples; the platform's codecs, or a test's fake. */
    private val decoder: SoundboardDecoder = PlatformSoundboardDecoder(),
    /** Where [decoder] runs: never the engine's own one-at-a-time dispatcher. */
    private val decoding: CoroutineContext = Dispatchers.Default,
    /** Milliseconds on a monotonic clock, for the bitrates. */
    private val clock: () -> Long = { android.os.SystemClock.elapsedRealtime() },
) : MediaEngineHost, VoiceEngineControls {
    /**
     * Where the engine's state lives: [scope]'s dispatcher cut down to one task at a time. The
     * engine confines itself rather than trusting whoever built the scope to have done it.
     */
    private val dispatcher: CoroutineDispatcher =
        (scope.coroutineContext[ContinuationInterceptor] as? CoroutineDispatcher ?: Dispatchers.Default)
            .limitedParallelism(1)

    private val engineScope = CoroutineScope(scope.coroutineContext + dispatcher)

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

    /** The network as core last said ([connectivityChanged]). */
    private val network = MutableStateFlow(Rejoin.Network())

    /** The mic as the user set it, across calls. */
    private var muted = false
    private var deafened = false

    /**
     * [muted] is the room's doing (a moderator's mute, no right to speak, or a retry of a call
     * that ended so), not the user's: in push to talk the lift undoes it ([liftRoomMute]).
     */
    private var roomMuted = false

    /** What the call about to connect starts its mic as ([startWith]). */
    private var nextStart: Pair<ULong, MicStart>? = null

    /** The talk button is down, whether or not a mute lets the gate open. */
    private var talkHeld = false

    /** Guards [askedMuted], [askedDeafened] and [askedLeave] with the mic's gate ([applyMicGate]). */
    private val micGate = Any()

    /** The mute and deafen as last asked for, before the engine's turn to act on them comes. */
    private var askedMuted = false
    private var askedDeafened = false

    /** A leave was asked for: whatever is still queued opens nothing. The next connect clears it. */
    private var askedLeave = false

    /** Counts [syncMic]'s calls: one that fails late leaves the mic to a newer one. */
    private var micTurn = 0

    /** Publishes the mic again after a failed publish ([retryMic]). */
    private var micRetry: Job? = null

    /** The mic publishes the room has not answered. */
    private val micPublishes = mutableSetOf<Deferred<Unit>>()

    /** Our session with the server: a join or a full reconnect starts another. */
    private var micSession = Any()

    /**
     * The session a mic publish failed in, until one works there. The server may have got the
     * request and only its answer was lost: it then queues every later one for the same track, and
     * never answers. Only another session is sure to publish the mic then, once ([rejoinForMic]).
     */
    private var micDoubt: Any? = null

    /** The room was joined again for the mic, which has not been published since. */
    private var micRejoined = false

    private val micUnpublishedState = MutableStateFlow(false)
    override val micUnpublished: StateFlow<Boolean> = micUnpublishedState.asStateFlow()

    /**
     * The camera as the user set it, for this call: a reconnect or a rejoin publishes it again. It
     * is off from the moment the app shows it off, whoever ended it (the user, the server, a failed
     * publish), so nothing brings back a camera that isn't shown ([publish], [loseRights]).
     */
    private var cameraOn = false

    /** [cameraOn] without the turn-ons still under way: what a failed one goes back to. */
    private var cameraKept = false

    /** The highest call number `connect` has had. */
    private var latestConnect: ULong = 0u

    /** Counts [setCamera]'s calls: one that fails late must not undo a newer choice. */
    private var cameraRequests = 0

    /** Camera calls the room has not answered: what it publishes meanwhile is not the outcome. */
    private var cameraCalls = 0

    /** Which camera captures, for this call: a flip keeps it across off/on and a rejoin. */
    private var cameraFacing = CameraFacing.Front

    /** The push-to-talk button is held; the gate opens only while it is. */
    private var pttHeld = false

    /** The tiles on screen, as core last said. */
    private var videoDemands: List<VideoDemand> = emptyList()

    /**
     * The streams the user watches (Watch / Stop watching), as core last said. Kept across a
     * rejoin, since a watch is by person; a new call or a leave forgets it, as the desktop's
     * engine does, so a watch never carries into another room.
     */
    private var watched: List<WatchedStream> = emptyList()


    private val volumes = mutableMapOf<String, UInt>()

    /** Settings > Voice & video: the gateway applies most of it; the output volume is ours. */
    private var settings = MediaSettings()
    private val screenShareVolumes = mutableMapOf<String, UInt>()

    private var lastReport: MediaReport? = null
    private var rejoin: Job? = null

    /**
     * Puts the mic and camera back after the SDK's own reconnect (see [startSettle]). The SDK holds
     * a change made before it has republished our tracks, so this can wait, off the event loop.
     */
    private var settle: Job? = null

    /**
     * Set while [settle] or a rejoin's [restore] puts our tracks back: until it is done, a camera
     * missing from the room is on its way, not off. The newest one's.
     */
    private var settling: Any? = null

    /** A flip pressed while there was no camera track to take it; [cameraFacing] already says it. */
    private var flipHeld = false

    /** The byte totals of the last [diagnostics], for its bitrates; a new call starts again. */
    private var statsTotals: StatsTotals? = null

    /**
     * The join under way, first or rejoin; null between them. The mic waits for it ([syncMic]): a
     * mic published before the room's transport is up is registered by the server without sound,
     * and the next attempt is queued behind it until it times out.
     */
    private var joining: Any? = null

    /**
     * The room took us and its end has not been handled: there is a room to tell. A rejoin is still
     * running for a while after its room is up ([restore]), and that room can drop again.
     */
    private var roomUp = false

    /** Set while [disconnect] runs: a disconnect of our own is not one to rejoin. */
    private var leaving = false

    /** The soundboard sound playing (#1182), by id, until it plays out or is stopped. */
    private var sound: String? = null

    /** Each play's number: a stop or a newer play makes an older one's end do nothing. */
    private var soundTurn = 0

    /** Settings > Voice & video's soundboard volume, 0 to 100, as core says it. */
    private var soundboardVolume = 100u

    /** "Mute soundboard", by identity: a device preference, kept across calls and accounts. */
    private val soundboardMuted = mutableSetOf<String>()

    /** A server event's sound playing on this phone, and the timer that ends it. */
    private class EventSound(val identity: String, val ending: Job)

    private val eventSounds = mutableMapOf<String, EventSound>()

    /** Play ids being decoded: a stop takes theirs out, and they never start. */
    private val startingSounds = mutableSetOf<String>()

    /** What [canSendSoundboardTrack] answers, from any thread. */
    @Volatile private var trackPlayable = false

    /**
     * Decoded sounds by id (or file id), the most recently played last, for this call only: as many as fit in
     * [KEPT_SAMPLES] samples (a 30 s sound at 48 kHz is 5.8 MB of floats).
     */
    private val clips = object : LinkedHashMap<String, SoundboardClip>(8, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, SoundboardClip>?): Boolean {
            var kept = values.sumOf { it.samples.size.toLong() }
            val each = entries.iterator()
            // Drop the least recently played until the rest fit, keeping the newest even if it alone doesn't.
            while (kept > KEPT_SAMPLES && size > 1) {
                kept -= each.next().value.samples.size
                each.remove()
            }
            return false
        }
    }

    init {
        engineScope.launch {
            gateway.events.collect { event ->
                try {
                    onEvent(event)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    log.error("a room event was not handled", failed)
                }
            }
        }
    }

    override suspend fun connect(url: String, token: String, call: ULong) = onEngine {
        // Numbers rise with each connect, and two can reach the engine's turn out of order.
        if (call < latestConnect) throw MediaException.Failed(reason = "a newer join replaced this one")
        latestConnect = call
        leaving = false
        synchronized(micGate) { askedLeave = false }
        rejoin?.cancel()
        rejoin = null
        endSettle()
        flipHeld = false
        endMicRetry()
        micUnpublishedState.value = false
        micRejoined = false
        this@LiveKitMediaEngine.call = call
        this@LiveKitMediaEngine.url = url
        link = Link.Connecting
        lastReport = null
        statsTotals = null
        forgetCamera()
        roomUp = false
        pttHeld = false
        talkHeld = false
        gateway.setPushToTalk(false)
        endSound()
        endEventSounds()
        videoDemands = emptyList()
        watched = emptyList()
        begin(call)
        applyMicGate()
        try {
            join(url, token)
        } catch (cancelled: CancellationException) {
            // A cancelled connect can still be half in the room: leave it, uncancellably.
            withContext(NonCancellable) { runCatching { gateway.disconnect() } }
            this@LiveKitMediaEngine.call = null
            this@LiveKitMediaEngine.url = null
            link = Link.Disconnected(null)
            throw cancelled
        } catch (failed: Exception) {
            rejoin?.cancel()
            rejoin = null
            link = Link.Disconnected(failed.message)
            this@LiveKitMediaEngine.call = null
            this@LiveKitMediaEngine.url = null
            runCatching { gateway.disconnect() }
            throw MediaException.Failed(reason = failed.message ?: failed.javaClass.simpleName)
        }
        link = Link.Connected
        restoreSafely()
        publish()
    }

    override suspend fun disconnect() {
        // Before the engine's turn: nothing said from here on goes out.
        askMic { askedLeave = true }
        // Whoever gives up on the call: a room kept with its mic closed would be a dead one.
        withContext(NonCancellable) { onEngine { leave() } }
    }

    private fun leave() {
        leaving = true
        rejoin?.cancel()
        rejoin = null
        endSettle()
        flipHeld = false
        endMicRetry()
        micUnpublishedState.value = false
        call = null
        url = null
        link = Link.Disconnected(null)
        lastReport = null
        statsTotals = null
        forgetCamera()
        roomUp = false
        applyMicGate()
        pttHeld = false
        talkHeld = false
        gateway.setPushToTalk(false)
        endSound()
        endEventSounds()
        trackPlayable = false
        clips.clear()
        videoDemands = emptyList()
        watched = emptyList()
        gateway.disconnect()
    }

    /** A call starts or ends: the camera is off, and the front one is next. */
    private fun forgetCamera() {
        cameraOn = false
        cameraKept = false
        cameraFacing = CameraFacing.Front
    }

    /** The number of the call the engine is in or joining, null outside one. For tests. */
    internal suspend fun callForTest(): ULong? = onEngine { call }

    /**
     * The call's numbers for the call details sheet, from the room's WebRTC stats
     * ([StatsSummary]). Null outside a connected call, or when the stats could not be read.
     */
    override suspend fun diagnostics(): MediaDiagnostics? = onEngine {
        if (call == null || link != Link.Connected) return@onEngine null
        val measured = call
        val stats = try {
            gateway.stats()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            log.error("the call's stats could not be read", failed)
            null
        } ?: return@onEngine null
        // The call ended and another started while the stats were awaited: not this call's.
        if (call != measured || link != Link.Connected) return@onEngine null
        val (summary, totals) = StatsSummary.summarize(stats.publisher, stats.subscriber, statsTotals, clock())
        statsTotals = totals
        summary
    }

    /**
     * Runs [block] on the engine's dispatcher but as the caller's child, so a failure reaches
     * [connect]'s or [disconnect]'s caller instead of the engine's scope. The engine's state is
     * only touched from that one-at-a-time dispatcher.
     */
    private suspend fun <T> onEngine(block: suspend () -> T): T =
        withContext(dispatcher) { block() }

    /**
     * Starts [block] on the engine's dispatcher, logging an exception instead of letting it take the
     * engine's loop down with it: one SDK failure must not stop the room's events for good.
     */
    private fun launchEngine(what: String, block: suspend CoroutineScope.() -> Unit): Job =
        engineScope.launch {
            try {
                block()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failed: Exception) {
                log.error(what, failed)
            }
        }

    override fun setMuted(muted: Boolean) {
        askMic { askedMuted = muted }
        launchEngine("the mic could not be set to $muted") {
            nextStart?.let { (call, start) ->
                // An unmute is the next call's alone: it must not open the one it replaces.
                nextStart = call to start.copy(muted = muted, roomMuted = start.roomMuted && muted)
                if (!muted) return@launchEngine
            }
            this@LiveKitMediaEngine.muted = muted
            roomMuted = false
            micUnpublishedState.value = false
            micRejoined = false
            // Muted stays muted: holding the talk button does not unmute it, so its gate closes too.
            if (muted) applyPushToTalk(false)
            // A muted mic captures nothing, so the sound could not go on: it stops, not pauses.
            if (muted) endSound()
            syncMic()
            publish()
        }
    }

    override fun setRoomMuted() {
        launchEngine("the room's mute could not be set") {
            nextStart?.let { (call, start) -> nextStart = call to start.copy(roomMuted = true) }
            muteForRoom()
            syncMic()
            publish()
        }
    }

    /**
     * Held until [connect] of [call]: the engine may still be in the call this one replaces, where
     * nothing may open for it.
     */
    override fun startWith(call: ULong, start: MicStart) {
        askMic {
            askedMuted = start.muted
            askedDeafened = start.deafened
        }
        launchEngine("the mic of call $call could not be set") { nextStart = call to start }
    }

    /** [call]'s mic starts as [startWith] said, in place of what the last call left. */
    private fun begin(call: ULong) {
        val start = nextStart?.takeIf { it.first == call }?.second ?: return
        nextStart = null
        gateway.setChannelBitrate(start.channelKbps)
        muted = start.muted
        deafened = start.deafened
        roomMuted = false
        // The user's own mute is the stronger one: the room's must not be what lifts it.
        if (start.roomMuted) muteForRoom()
    }

    override fun setChannelBitrate(kbps: UInt?) {
        launchEngine("the channel's bitrate could not be set") {
            val next = nextStart
            if (next != null) {
                nextStart = next.first to next.second.copy(channelKbps = kbps)
            } else {
                gateway.setChannelBitrate(kbps)
            }
        }
    }

    override fun connectivityChanged(available: Boolean) {
        network.update { Rejoin.Network(available, if (available) it.returns + 1 else it.returns) }
    }

    override fun setDeafened(deafened: Boolean) {
        askMic { askedDeafened = deafened }
        launchEngine("the deafen could not be set to $deafened") {
            nextStart?.let { (call, start) ->
                nextStart = call to start.copy(deafened = deafened)
                if (!deafened) return@launchEngine
            }
            this@LiveKitMediaEngine.deafened = deafened
            if (deafened) endSound()
            // Before the mic, which can wait out a reconnect.
            applyAudio()
            syncMic()
            publish()
        }
    }

    /** The talk button went down or up (or the bar left the screen): the gate follows it at once. */
    override fun setPushToTalkHeld(held: Boolean) {
        launchEngine("the push-to-talk button could not be set") {
            talkHeld = held
            applyPushToTalk(held)
        }
    }

    /** Captures from the other camera for the rest of the call (see [cameraFacing]). */
    override fun switchCamera() {
        launchEngine("the camera could not be switched") {
            val next = cameraFacing.other()
            // With the camera on but its track not back yet, the flip is kept for when it is.
            if (cameraOn && (link is Link.Reconnecting || joining != null || settling != null)) {
                cameraFacing = next
                flipHeld = true
                return@launchEngine
            }
            // Only a switch the room made is the call's camera: no track, or a failed switch,
            // leaves the next flip where it was.
            if (gateway.switchCamera(next)) cameraFacing = next
        }
    }

    private fun applyPushToTalk(held: Boolean) {
        // Muted stays muted: a held button under a mute opens nothing.
        val open = held && !muted
        if (pttHeld == open) return
        pttHeld = open
        gateway.setPushToTalk(open)
        publish()
    }

    /** The tiles on screen: a watched picture flows while shown and pauses when not (see [applySubscriptions]). */
    override fun setVideoDemands(demands: List<VideoDemand>) {
        launchEngine("the video demands could not be set") {
            videoDemands = demands
            applySubscriptions()
            publish()
        }
    }

    /** Watch / Stop watching: only the watched cameras and screens are received (see [applySubscriptions]). */
    override fun setWatchedStreams(watched: List<WatchedStream>) {
        launchEngine("the watched streams could not be set") {
            this@LiveKitMediaEngine.watched = watched
            applySubscriptions()
            publish()
        }
    }

    override suspend fun setCamera(on: Boolean) = onEngine {
        if (call == null) throw MediaException.Unavailable(what = "camera (not in a call)")
        if (on) {
            gateway.cameraUnavailable()?.let { throw MediaException.Failed(reason = it) }
            val snapshot = gateway.snapshot()
            if (roomSettled(snapshot) && !snapshot.permissions.canPublishCamera) {
                throw MediaException.Failed(reason = CAMERA_NOT_ALLOWED)
            }
        }
        // Set before the call, which can wait out a reconnect: a later choice must win.
        val request = ++cameraRequests
        cameraOn = on
        // Our own rejoin has no room to tell yet: [restore] publishes what the user chose.
        if (!roomUp && (joining != null || rejoin?.isActive == true)) {
            cameraKept = on
            publish()
            return@onEngine
        }
        if (!on) cameraKept = false
        val mine = call
        // A failed turn-on goes back to what was, unless the user chose again since. A failed
        // turn-off stays an off: nothing may bring the camera back.
        suspend fun undo() {
            if (call != mine) return
            if (on && request == cameraRequests) cameraOn = cameraKept
            if (on) closeStrayCamera()
            publish()
        }
        try {
            if (on) {
                sendCamera(true)
            } else {
                // A caller that gives up does not leave the camera on.
                withContext(NonCancellable) { sendCamera(false) }
            }
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable) { undo() }
            throw cancelled
        } catch (failed: Exception) {
            // The room went from under it: the choice stands, and the reconnect's end or the
            // rejoin publishes it.
            if (on && cameraOn && call == mine && request == cameraRequests && !roomThere()) {
                cameraKept = true
                publish()
                return@onEngine
            }
            undo()
            // An older turn-on's camera is still live: it is on, as asked, and must show so.
            if (on && cameraOn && call == mine && request == cameraRequests) return@onEngine
            // The call shows this under its buttons: the SDK's own words go to the log.
            log.error("the camera could not be set to $on", failed)
            throw MediaException.Failed(reason = if (on) "it couldn't be started" else "it couldn't be turned off")
        }
        if (call != mine) return@onEngine
        // Not after a newer off, which this must not bring back.
        cameraKept = on && cameraOn
        if (on) closeStrayCamera()
        // The camera's track may have been replaced (another size): the call keeps its camera.
        if (on && cameraOn && cameraFacing != CameraFacing.Front) runCatching { gateway.switchCamera(cameraFacing) }
        publish()
        // Taken away as it started, and not by a newer choice: core must not show it on.
        if (on && !cameraOn && call == mine && request == cameraRequests) {
            throw MediaException.Failed(reason = "the camera was turned off as it started")
        }
    }

    /** Every camera call to the room goes through here, for [cameraCalls]. */
    private suspend fun sendCamera(on: Boolean) {
        cameraCalls++
        try {
            gateway.setCameraEnabled(on)
        } finally {
            cameraCalls--
        }
    }

    /**
     * After an enable: one that went through although the camera has been given up since (a failed
     * press, a right lost) must not leave it live. Another call still under way does this at its end.
     */
    private suspend fun closeStrayCamera() {
        if (call == null || cameraOn || cameraCalls > 0 || gateway.snapshot().localCamera == null) return
        withContext(NonCancellable) {
            runCatching { sendCamera(false) }.onFailure { log.error("the camera could not be turned off", it) }
        }
    }

    /**
     * Publishes the camera again if it is on. One the room refuses is off from then on; if the room
     * itself went meanwhile, the next reconnect or rejoin tries again.
     */
    private suspend fun restoreCamera() {
        if (!cameraOn) return
        val mine = call
        val request = cameraRequests
        try {
            sendCamera(true)
            if (call == mine && cameraOn) cameraKept = true
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            log.error("the camera was not published again", failed)
            if (call == mine && request == cameraRequests && roomThere()) forgetCameraOn()
        }
        closeStrayCamera()
    }

    private fun forgetCameraOn() {
        cameraOn = false
        cameraKept = false
    }

    /** A room took us and is not reconnecting: what it refuses, it refuses for good. */
    private fun roomThere(): Boolean = roomUp && gateway.snapshot().connected

    /** Nothing of ours is on its way back: the room's publications are what we send. */
    private fun roomSettled(snapshot: RoomGateway.Snapshot): Boolean =
        roomUp && link is Link.Connected && settling == null && snapshot.connected

    /**
     * Ends what the room no longer allows: the server took it down, and it must not come back by
     * itself when the right does. The mic's is [muteWithoutSpeech].
     */
    private fun loseRights(permissions: RoomGateway.Permissions) {
        if (call == null || !roomUp) return
        if (!permissions.canPublishCamera && cameraOn) {
            forgetCameraOn()
            launchEngine("the camera could not be turned off") {
                if (!cameraOn) sendCamera(false)
                publish()
            }
        }
    }

    /**
     * Plays a soundboard sound into the call: decoded off the engine's thread (once per sound,
     * then kept), then mixed into the mic and into what we hear ([SoundboardMixer]), replacing any
     * sound playing. Refused, in words fit to show, when the mic can't carry it: muted, deafened,
     * not allowed to speak, or not in a connected call. Returns once it has started.
     */
    override suspend fun playSoundboard(soundId: String, bytes: ByteArray) = onEngine {
        soundRefusal()?.let { throw MediaException.Failed(reason = it) }
        val forCall = call
        val clip = clip(soundId, bytes)
        // The decode let other work run: the call may have ended (or another begun), or the mic
        // gone off, meanwhile. A sound tapped in one call never plays into the next.
        soundRefusal()?.let { throw MediaException.Failed(reason = it) }
        if (call != forCall) throw MediaException.Failed(reason = CallSoundboardText.NOT_IN_CALL)
        val turn = ++soundTurn
        gateway.playSoundboard(clip) {
            launchEngine("the end of a soundboard sound was not handled") { soundEnded(turn) }
        }
        sound = soundId
        publish()
    }

    override fun stopSoundboard() {
        launchEngine("the soundboard could not be stopped") {
            endSound()
            publish()
        }
    }

    /** [key]'s decoded clip, decoded once per call, off the engine's thread. */
    private suspend fun clip(key: String, bytes: ByteArray): SoundboardClip = clips[key] ?: try {
        withContext(decoding) { decoder.decode(bytes) }.also { clips[key] = it }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failed: Exception) {
        throw MediaException.Failed(reason = failed.message ?: CallSoundboardText.UNREADABLE)
    }

    override fun playsSoundEvents(): Boolean = true

    /** The mic can carry a sound now (not muted, among others): an old client can be sent it. */
    override fun canSendSoundboardTrack(): Boolean = trackPlayable

    /**
     * Plays an event's sound into this phone's own ears (#1309): into the playout, or on its own
     * track if the playout has not taken it [FALLBACK_MS] later. Null when it doesn't play: stopped,
     * the call over, or not ready within [startWithinMs].
     */
    override suspend fun playSoundEvent(
        playId: String,
        identity: String,
        fileId: String,
        bytes: ByteArray,
        startWithinMs: ULong,
    ): UInt? = onEngine {
        val forCall = call ?: return@onEngine null
        val asked = clock()
        startingSounds += playId
        val clip = try {
            clip(fileId, bytes)
        } catch (failed: Exception) {
            startingSounds -= playId
            throw failed
        }
        val wanted = startingSounds.remove(playId)
        if (!wanted || call != forCall || clock() - asked > startWithinMs.toLong()) return@onEngine null
        endEventSound(playId)
        gateway.eventSounds.play(playId, clip, eventGain(identity))
        eventSounds[playId] = EventSound(
            identity,
            launchEngine("a soundboard sound was not ended") {
                delay(FALLBACK_MS)
                if (gateway.eventSounds.fallBack(playId)) {
                    // Its own track starts now, from the top.
                    delay(clip.durationMs + FALLBACK_TAIL_MS)
                } else {
                    delay((clip.durationMs - FALLBACK_MS + TAIL_MS).coerceAtLeast(0))
                }
                endEventSound(playId)
            },
        )
        clip.durationMs.toUInt()
    }

    override fun stopSoundEvent(playId: String) {
        launchEngine("the soundboard sound $playId could not be stopped") {
            startingSounds -= playId
            endEventSound(playId)
        }
    }

    override fun setSoundboardVolume(percent: UInt) {
        launchEngine("the soundboard volume could not be set") {
            soundboardVolume = percent.coerceAtMost(100u)
            applyAudio()
            applySubscriptions()
        }
    }

    override fun setSoundboardMuted(identity: String, muted: Boolean) {
        launchEngine("the soundboard of $identity could not be muted") {
            if (muted) soundboardMuted += identity else soundboardMuted -= identity
            applyAudio()
        }
    }

    private fun endEventSound(playId: String) {
        eventSounds.remove(playId)?.ending?.cancel()
        gateway.eventSounds.stop(playId)
    }

    private fun endEventSounds() {
        startingSounds.clear()
        eventSounds.values.forEach { it.ending.cancel() }
        eventSounds.clear()
        gateway.eventSounds.stopAll()
    }

    /** Output times soundboard volume times their voice's; nothing while deafened or muted. */
    private fun eventGain(identity: String): Float {
        if (deafened || identity in soundboardMuted) return 0f
        val output = settings.outputVolume / 100.0
        return (output * (soundboardVolume.toInt() / 100.0) * volume(volumes[identity])).toFloat()
    }

    /** Why a sound can't go into the call now, or null when it can. */
    private fun soundRefusal(): String? = when {
        call == null || link !is Link.Connected -> CallSoundboardText.NOT_IN_CALL
        deafened -> CallSoundboardText.DEAFENED
        // Before the mute: losing the right to speak sets `muted`, but that isn't the user's mute.
        !gateway.snapshot().permissions.canPublishMicrophone -> CallSoundboardText.CANT_SPEAK
        muted -> CallSoundboardText.MUTED
        else -> null
    }

    /** Stops the sound playing, if any; its end, when it comes, then does nothing. */
    private fun endSound() {
        soundTurn++
        if (sound != null) gateway.stopSoundboard()
        sound = null
    }

    /** The sound [turn] played out. */
    private fun soundEnded(turn: Int) {
        if (turn != soundTurn) return
        sound = null
        publish()
    }

    /**
     * Settings > Voice & video changed (or was read at start). Applied to the room now, and again
     * on every join; the output volume scales every remote voice at once.
     */
    fun setMediaSettings(settings: MediaSettings) {
        launchEngine("the voice settings could not be applied") {
            val before = this@LiveKitMediaEngine.settings.inputMode
            this@LiveKitMediaEngine.settings = settings.clamped()
            // Back on voice activity, the talk button has nothing to hold open.
            if (this@LiveKitMediaEngine.settings.inputMode != InputMode.PushToTalk) {
                talkHeld = false
                applyPushToTalk(false)
            }
            val republished = gateway.applySettings(this@LiveKitMediaEngine.settings)
            // Changed to push to talk, a mute the room left on is lifted now: the button can't unmute.
            val toPushToTalk = before != InputMode.PushToTalk &&
                this@LiveKitMediaEngine.settings.inputMode == InputMode.PushToTalk
            if (republished || (toPushToTalk && roomMuted)) syncMic()
            applyAudio()
            applySubscriptions()
            publish()
        }
    }

    /** The account signed out: the volumes it set (per user, and per share) do not carry to the next. */
    fun sessionEnded() {
        launchEngine("the volumes could not be cleared") {
            volumes.clear()
            screenShareVolumes.clear()
            applyAudio()
        }
    }

    override fun setParticipantVolume(identity: String, percent: UInt) {
        launchEngine("the volume of $identity could not be set") {
            volumes[identity] = percent.coerceAtMost(200u)
            applyAudio()
        }
    }

    override fun setScreenShareVolume(identity: String, percent: UInt) {
        launchEngine("the screen-share volume of $identity could not be set") {
            screenShareVolumes[identity] = percent.coerceAtMost(200u)
            applyAudio()
        }
    }

    /**
     * One of the room's events. Never suspends: a mic or camera call can wait out a whole reconnect,
     * whose end is itself one of these events, so those are launched instead.
     */
    private fun onEvent(event: RoomGateway.Event) {
        when (event) {
            // Not cancelling a rejoin here: the SDK emits Connected from inside its connect, and
            // the rejoin still has the mic, the deafen and the volumes to put back.
            is RoomGateway.Event.Connected -> {
                // An ICE flicker can end a full reconnect with this rather than Reconnected.
                val reconnected = link is Link.Reconnecting && roomUp
                link = Link.Connected
                if (joining == null) {
                    if (reconnected) newMicSession()
                    startSettle()
                }
            }
            is RoomGateway.Event.Reconnecting ->
                link = Link.Reconnecting((link as? Link.Reconnecting)?.attempt ?: 1u)
            is RoomGateway.Event.Reconnected -> {
                link = Link.Connected
                newMicSession()
                startSettle()
            }
            is RoomGateway.Event.Disconnected -> {
                // A closed DM room is the call's end: rejoining an empty one would ring the other
                // person.
                val closedDm = event.reason == DisconnectReason.ROOM_CLOSED.name && call?.let(core::roomCloseEndsCall) == true
                if (leaving) {
                    link = Link.Disconnected(event.reason)
                } else if (event.rejoinable && !closedDm && canRejoin(event)) {
                    endSound()
                    endSettle()
                    startRejoin()
                    return
                } else if ((event.serverEnded || closedDm) &&
                    (link is Link.Connected || link is Link.Reconnecting)
                ) {
                    // The server ended the call: stop a rejoin in progress and stand it down. The
                    // other non-rejoinable reasons are ours, not the server's: a CLIENT_INITIATED
                    // from a room already left is stale, and a rejoin's own JOIN_FAILURE belongs
                    // to the attempt that is retrying it.
                    rejoin?.cancel()
                    rejoin = null
                    endSettle()
                    forgetCamera()
                    endEventSounds()
                    link = Link.Disconnected(event.reason)
                }
            }
            is RoomGateway.Event.LocalPermissionsChanged -> {
                // No longer allowed to speak (a server mute takes only the mic's source): the
                // sound goes with the mic, and does not come back when the mute is lifted.
                if (!event.permissions.canPublishMicrophone) endSound()
                // By the event, not the room as it is now: a right taken and given back is a loss.
                muteWithoutSpeech(event.permissions)
                loseRights(event.permissions)
                launchSyncMic()
            }
            // The SDK's own full reconnect takes our mic down and publishes it again as it was, live:
            // a mute or deafen in between found no track to mute, so it is set again here.
            is RoomGateway.Event.AudioPublished ->
                if (event.identity.isNotEmpty() && event.identity == gateway.snapshot().localIdentity) launchSyncMic()
            // Data saver follows the network mid-call: the gateway sizes the camera again.
            is RoomGateway.Event.MeteredChanged ->
                if (settings.dataSaver && cameraOn && link is Link.Connected) {
                    launchEngine("the camera could not be sized again for the network") {
                        // Off, or the room gone, since: nothing to size.
                        if (roomUp) restoreCamera()
                        publish()
                    }
                }
            else -> {}
        }
        applyMicGate()
        applyAudio()
        applySubscriptions()
        publish()
    }

    /**
     * A full reconnect is over. The mic's requests went with the old session: the settle's publish
     * must not wait them out.
     */
    private fun newMicSession() {
        micSession = Any()
        endMicRetry()
        micPublishes.toList().forEach { it.cancel() }
    }

    /**
     * The SDK is connected again after a reconnect of its own, and republishes our tracks as it
     * saved them. Puts on them what the user chose meanwhile, and what the room now allows.
     */
    private fun startSettle() {
        if (call == null) return
        val snapshot = gateway.snapshot()
        if (!snapshot.permissions.canPublishMicrophone) endSound()
        // A right lost during the reconnect raised no event. A room gone again has none to read.
        if (snapshot.connected) loseRights(snapshot.permissions)
        endSettle()
        val mine = Any()
        settling = mine
        settle = launchEngine("the mic and camera were not restored after a reconnect") {
            try {
                syncMicSafely()
                // An off is said again too: whatever the reconnect brought back, it is not the camera.
                if (cameraOn) restoreCamera() else sendCamera(false)
                makeHeldFlip()
            } finally {
                if (settling === mine) settling = null
            }
            publish()
        }
    }

    private fun endSettle() {
        settle?.cancel()
        settle = null
        settling = null
    }

    /** The flips pressed while the camera's track was away. */
    private suspend fun makeHeldFlip() {
        while (flipHeld) {
            flipHeld = false
            gateway.switchCamera(cameraFacing)
        }
    }

    /**
     * Whether [event] is a drop to rejoin from: a room the call is still in, that the network took
     * from us (not our own hang-up, not a join that never took), with no rejoin already looking for
     * one. A rejoin whose room is up but still being restored starts over: that room is gone too.
     */
    private fun canRejoin(event: RoomGateway.Event.Disconnected): Boolean =
        event.rejoinable &&
            !leaving &&
            call != null &&
            (rejoin?.isActive != true || roomUp) &&
            (link is Link.Connected || link is Link.Reconnecting)

    /**
     * Waits out [Rejoin.delayMs] before every attempt, asks core for a fresh token each time, and
     * puts back the mic, the deafen and the volumes once the room takes us. After
     * [Rejoin.MAX_ATTEMPTS] failures, or [Rejoin.MAX_OFFLINE_MS] with no network, the call ends
     * ([giveUp]).
     */
    private fun startRejoin() {
        val url = url ?: return
        val joined = call ?: return
        roomUp = false
        applyMicGate()
        rejoin?.cancel()
        rejoin = launchEngine("the rejoin of call $joined stopped") {
            var attempt = 1u
            var offlineLeft = Rejoin.MAX_OFFLINE_MS
            while (isActive && !leaving && call == joined) {
                link = Link.Reconnecting(attempt)
                publish()
                Rejoin.backOff(network, Rejoin.delayMs(attempt))
                if (!network.value.up) {
                    val lost = clock()
                    if (!Rejoin.awaitNetwork(network, offlineLeft)) return@launchEngine giveUp(joined)
                    offlineLeft -= clock() - lost
                }
                if (leaving || call != joined) return@launchEngine
                val token = try {
                    core.voiceToken(joined)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    null
                }
                val connected = token != null && try {
                    join(url, token)
                    true
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    false
                }
                if (connected) {
                    link = Link.Connected
                    restoreSafely()
                    publish()
                    return@launchEngine
                }
                if (attempt >= Rejoin.MAX_ATTEMPTS) return@launchEngine giveUp(joined)
                attempt++
            }
        }
    }

    /**
     * The rejoin of [joined] is over: core ends the call on this report, saying so and offering
     * Retry. It doesn't ask us to leave, so everything the call holds is let go here. A call that
     * was left meanwhile, or that another has replaced, is not ours to end.
     */
    private fun giveUp(joined: ULong) {
        if (leaving || call != joined) return
        link = Link.Disconnected("could not reconnect")
        publish()
        // By its turn, another call may have been joined.
        engineScope.launch { if (call == joined) disconnect() }
    }

    /** Connects the room; [restore] follows and sets the mic, whatever changed during the join. */
    private suspend fun join(url: String, token: String) {
        val mine = Any()
        joining = mine
        try {
            gateway.connect(url, token)
            if (joining === mine) {
                roomUp = true
                micSession = Any()
            }
        } finally {
            // A cancelled rejoin can end after the next call's join began.
            if (joining === mine) joining = null
        }
    }

    /**
     * What this call sends: on unless the user muted, deafened, or the room won't allow it.
     *
     * Tries once. A publish can fail without a word from the room: a quick reconnect cuts it off,
     * and says nothing when it is over (#1481). [retryMic] then makes it again, on its own, so
     * nobody waits for it. The SDK runs mic calls one at a time and in order, so of several only
     * the newest answers for the outcome. The mic is silent before an off goes to the room
     * ([applyMicGate]).
     */
    private suspend fun syncMic() {
        if (call != null && joining == null) {
            muteWithoutSpeech()
            liftRoomMute()
        }
        // An on opens it before the room's mic goes on, so nothing said is cut off.
        applyMicGate()
        if (call == null || joining != null) return
        val turn = ++micTurn
        if (!micWanted()) {
            endMicRetry()
            gateway.setMicrophoneEnabled(false)
            return
        }
        // After a failed one this one may never be answered either, so it has the retries' limit.
        val doubted = micDoubt === micSession
        if (doubted || (!publishMic() && micStillDue(turn))) {
            endMicRetry()
            micRetry = launchEngine("the mic could not be published again") {
                retryMic(turn, if (doubted) 0 else MIC_RETRY_FIRST_MS)
            }
        }
    }

    /**
     * Lets what the mic captures out, or only silence, at once and on our side. Open only
     * while the newest state wants the mic in a room that is up, no mute or deafen is waiting
     * for the engine's turn, and no leave has been asked for.
     */
    private fun applyMicGate() {
        val wanted = roomUp && micWanted()
        synchronized(micGate) { gateway.setMicOpen(wanted && !askedMuted && !askedDeafened && !askedLeave) }
    }

    /** Takes a mute, deafen or leave as asked, on the caller's thread: it only ever closes the mic. */
    private fun askMic(ask: () -> Unit) = synchronized(micGate) {
        ask()
        if (askedMuted || askedDeafened || askedLeave) gateway.setMicOpen(false)
    }

    /**
     * Publishes the mic again until it works, something newer sets it, or the connection has been
     * up for [MIC_RETRY_MS] without it: then the room is joined again for it, and if that didn't
     * help either, it shows off. The SDK says nothing to the room about a quick reconnect. It opens
     * the new connection within half a second of losing the old one and holds requests until that
     * is up, so the first wait is only long enough not to send into the old one.
     */
    private suspend fun retryMic(turn: Int, first: Long) {
        val settled = whileUp(MIC_RETRY_MS) {
            var wait = first
            do {
                delay(wait)
                wait = (wait * 2).coerceAtLeast(MIC_RETRY_FIRST_MS)
            } while (micStillDue(turn) && !publishMic())
        }
        if (settled || !micStillDue(turn)) return
        if (!micRejoined) {
            // Alone, a leave ends the call, and the join after it rings again. Nobody is missing
            // the audio meanwhile: it waits for someone to hear it, still due.
            while (gateway.snapshot().participants.isEmpty() || !gateway.connectionUp()) {
                delay(MIC_POLL_MS)
                if (!micStillDue(turn)) return
            }
        }
        // What follows sets the mic itself, and must not end the job it runs in.
        micRetry = null
        if (!micRejoined) {
            rejoinForMic()
            return
        }
        muted = true
        micUnpublishedState.value = true
        applyPushToTalk(false)
        endSound()
        // The last try may have got through as its time ran out: off in the room as well.
        syncMicSafely()
        publish()
    }

    /**
     * Runs [block] until the connection has been up for [limit] ms of it: time spent reconnecting
     * is not the mic's. False when that ran out first, and [block] was cancelled.
     */
    private suspend fun whileUp(limit: Long, block: suspend () -> Unit): Boolean = coroutineScope {
        val work = launch(start = CoroutineStart.UNDISPATCHED) { block() }
        var left = limit
        while (!work.isCompleted && left > 0) {
            val up = gateway.connectionUp()
            withTimeoutOrNull(MIC_POLL_MS) { work.join() }
            if (up && gateway.connectionUp()) left -= MIC_POLL_MS
        }
        work.isCompleted.also { if (!it) work.cancelAndJoin() }
    }

    /**
     * Leaves the room and joins it again, as after a drop, for a mic it doesn't take. A new track
     * in the same session is not enough: the server gives the old one's audio, once it arrives, to
     * any mic request still open. Leaving takes down whatever it holds of the old one.
     */
    private fun rejoinForMic() {
        micRejoined = true
        endSound()
        endSettle()
        gateway.disconnect()
        startRejoin()
    }

    /**
     * Whether the mic of [turn] is still to be published. Not once a newer [syncMic] has it, nor
     * while the room is away: the end of a full reconnect or a rejoin sets the mic itself.
     */
    private fun micStillDue(turn: Int): Boolean =
        turn == micTurn && call != null && joining == null && micWanted() && roomThere()

    private fun micWanted(): Boolean =
        !muted && !deafened && gateway.snapshot().permissions.canPublishMicrophone

    private suspend fun publishMic(): Boolean {
        val session = micSession
        try {
            coroutineScope {
                // Undispatched: the room gets the mic calls in the order they were made.
                val publish = async(start = CoroutineStart.UNDISPATCHED) { gateway.setMicrophoneEnabled(true) }
                micPublishes += publish
                try {
                    publish.await()
                } finally {
                    micPublishes -= publish
                }
            }
            if (micDoubt === session) micDoubt = null
            micRejoined = false
            return true
        } catch (cancelled: CancellationException) {
            micDoubt = session
            // Unless only the publish was cancelled, by the end of its session.
            currentCoroutineContext().ensureActive()
            return false
        } catch (failed: Exception) {
            micDoubt = session
            log.error("the mic was not published", failed)
            return false
        }
    }

    private fun endMicRetry() {
        micRetry?.cancel()
        micRetry = null
    }

    /** [syncMic] with more to restore after it: a mic the SDK refuses must not keep that back. */
    private suspend fun syncMicSafely() {
        try {
            syncMic()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            log.error("the mic was not restored", failed)
        }
    }

    /** [syncMic] from an event, off the event loop. */
    private fun launchSyncMic() {
        launchEngine("the mic could not be set after a room event") {
            syncMic()
            publish()
        }
    }

    /** Without the right to speak the user is muted, as if they had pressed it. */
    private fun muteWithoutSpeech(permissions: RoomGateway.Permissions = gateway.snapshot().permissions) {
        if (call == null || joining != null) return
        // Only while connected, and in a room: the gateway answers "no permission" until a room is
        // joined again (every rejoin), and that is not a loss. A dropped room has no identity
        // before the drop's event is handled.
        if (!permissions.canPublishMicrophone && link is Link.Connected && gateway.snapshot().localIdentity.isNotEmpty()) {
            muteForRoom()
        }
    }

    /**
     * The mic shows muted, so that lifting a moderator's mute (or a timeout) doesn't open it by
     * itself: the user unmutes. A user's own mute stays theirs.
     */
    private fun muteForRoom() {
        if (muted) return
        muted = true
        roomMuted = true
        applyPushToTalk(false)
        endSound()
    }

    /**
     * The room lets us speak. In push to talk the talk button doesn't unmute, so the room's mute
     * must not outlive the lift, or the button stays dead; the mic still opens only while held.
     */
    private fun liftRoomMute() {
        if (!roomMuted || settings.inputMode != InputMode.PushToTalk || link !is Link.Connected) return
        val snapshot = gateway.snapshot()
        if (!snapshot.permissions.canPublishMicrophone || snapshot.localIdentity.isEmpty()) return
        muted = false
        roomMuted = false
        applyPushToTalk(talkHeld)
    }

    /**
     * The room connects with auto-subscribe off, and this decides what downloads ([receptions],
     * core's rule): every mic and soundboard track; a camera, or a screen share and its audio,
     * only once watched. [Reception.RECEIVE] subscribes; [Reception.DROP] unsubscribes (Stop
     * watching, or never watched); [Reception.PAUSE] (a watched picture no tile shows) keeps a
     * subscribed track subscribed and subscribes nothing new.
     *
     * The pause itself is the SDK's: the room runs with adaptive stream on, which makes every
     * remote video track auto-managed, and an auto-managed track is disabled at the server as soon
     * as no visible renderer is attached (`RemoteTrackPublication.handleVisibilityChanged`). The
     * SDK's `setEnabled` does nothing on an auto-managed track, so the engine does not call it: a
     * tile that leaves the screen detaches its renderer, and that pauses the track.
     *
     * Runs on every event, and changes only a publication whose `desired` differs from the policy:
     * every change sends the server an update, so a speaker event sends nothing, while a full
     * reconnect's new publications (same sids, nothing asked for) are subscribed again whatever
     * order the SDK reports them in.
     */
    private fun applySubscriptions(snapshot: RoomGateway.Snapshot = gateway.snapshot()) {
        val publications = snapshot.participants.flatMap { participant ->
            participant.publications.map { participant.identity to it }
        }
        val tracks = publications.map { (identity, publication) ->
            RemoteTrackInfo(identity, publication.sid, publication.name, publication.source, publication.video)
        }
        receptions(tracks, watched, videoDemands, soundboard = soundboardVolume > 0u).forEachIndexed { index, answer ->
            val publication = publications[index].second
            when (answer) {
                Reception.RECEIVE -> if (!publication.desired) publication.setSubscribed(true)
                Reception.DROP -> if (publication.desired) publication.setSubscribed(false)
                // Subscribed stays subscribed (adaptive stream pauses it); not subscribed stays so.
                Reception.PAUSE -> Unit
            }
        }
    }

    /**
     * Puts the deafen and the volumes on every remote track there is. Run for every event, so a
     * track that arrives late gets them too.
     */
    private fun applyAudio() {
        val output = settings.outputVolume.toDouble() / 100.0
        val soundboard = soundboardVolume.toInt() / 100.0
        val playback = RoomGateway.Playback(
            enabled = !deafened,
            micVolumes = volumes.mapValues { volume(it.value) * output },
            shareVolumes = screenShareVolumes.mapValues { volume(it.value) * output },
            defaultVolume = output,
            soundboardVolume = output * soundboard,
            soundboardTracks = soundboard,
            soundboardMuted = soundboardMuted.toSet(),
        )
        gateway.setPlayback(playback)
        eventSounds.forEach { (playId, sound) -> gateway.eventSounds.setGain(playId, eventGain(sound.identity)) }
        for (participant in gateway.snapshot().participants) {
            for (track in participant.audioTracks) {
                track.setEnabled(playback.enabled)
                track.setVolume(playback.volume(participant.identity, track.screenShareAudio, track.soundboard))
            }
        }
    }

    private fun volume(percent: UInt?): Double = (percent ?: 100u).coerceAtMost(200u).toDouble() / 100.0

    /** Puts the mic, the deafen and the volumes back after a join or a rejoin. */
    private suspend fun restore() {
        val mine = Any()
        settling = mine
        try {
            // A right lost while we were away.
            val snapshot = gateway.snapshot()
            if (snapshot.connected) loseRights(snapshot.permissions)
            gateway.applySettings(settings)
            syncMicSafely()
            applyAudio()
            applySubscriptions()
            // The camera below is put on [cameraFacing], whatever was pressed during the join.
            flipHeld = false
            restoreCamera()
            // A rejoin makes a new track, on the front camera: put the call's camera back.
            if (cameraOn && cameraFacing != CameraFacing.Front) gateway.switchCamera(cameraFacing)
            makeHeldFlip()
        } finally {
            if (settling === mine) settling = null
        }
    }

    /**
     * [restore] with the room already up: a mic the SDK refuses must not fail the join that worked
     * or end a rejoin that succeeded.
     */
    private suspend fun restoreSafely() {
        try {
            restore()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            log.error("the call was not fully restored", failed)
        }
    }

    private fun publish() {
        val call = call ?: return
        val snapshot = gateway.snapshot()
        // Shown off from here on, so off: it ended without us (the server unpublished it, a
        // publish failed), and no later reconnect may bring it back.
        if (cameraCalls == 0 && snapshot.localCamera == null && roomSettled(snapshot)) forgetCameraOn()
        trackPlayable = soundRefusal() == null
        val report = report(snapshot)
        if (report == lastReport) return
        lastReport = report
        runCatching { core.ingestMediaReport(call, report) }
    }

    /**
     * Whether our camera shows as on. In a settled room, whether it is published. While a reconnect,
     * a rejoin or a camera call is under way its publication comes and goes, so what the user chose
     * counts: core turns the camera off at the first report without it, and never on again.
     */
    private fun cameraShown(snapshot: RoomGateway.Snapshot): Boolean =
        snapshot.localCamera != null ||
            (cameraOn && (!roomSettled(snapshot) || (cameraCalls > 0 && cameraKept)))

    private fun report(snapshot: RoomGateway.Snapshot): MediaReport {
        // Under push to talk our ring follows the mic's own level, as desktop's does, rather than
        // the server's active speaker (which lags): held and above the threshold.
        val selfSpeaking = if (settings.inputMode == InputMode.PushToTalk) {
            val level = gateway.micState()?.level
            pttHeld && level != null && level > settings.sensitivity
        } else {
            snapshot.localSpeaking
        }
        val self = MediaParticipant(
            identity = snapshot.localIdentity,
            isSelf = true,
            name = snapshot.localName,
            speaking = selfSpeaking,
            muted = muted || deafened,
            deafened = deafened,
            camera = snapshot.localCamera?.cameraView(),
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
                // A muted track is a camera (or share) turned off: its last frame must not show.
                camera = participant.videoTracks.firstOrNull { it.camera && !it.muted }?.cameraView(),
                screenShare = participant.videoTracks.firstOrNull { !it.camera && !it.muted }?.cameraView(),
                // Published, watched or not: the share's volume can be set before it is watched.
                screenShareAudio = participant.audioTracks.any { it.screenShareAudio } ||
                    participant.publications.any { it.source == TrackSource.ScreenShareAudio },
                quality = participant.quality,
                serverMuted = false,
            )
        }
        return MediaReport(
            status = status(),
            muted = muted || deafened,
            deafened = deafened,
            roomMuted = roomMuted,
            participants = listOf(self) + others,
            local = MediaLocal(
                cameraOn = cameraShown(snapshot),
                screenOn = false,
                screenAudioOn = false,
                screenAudioError = null,
                mayCamera = snapshot.permissions.canPublishCamera,
                mayShare = false,
                maySpeak = snapshot.permissions.canPublishMicrophone,
                screenTracks = null,
                soundboard = sound,
            ),
        )
    }

    /** A publication as core's `VideoTrackView`, for the tile's demand. */
    private fun RoomGateway.VideoPublication.cameraView(): VideoTrackView =
        VideoTrackView(trackSid = sid, width = width.toUInt(), height = height.toUInt())

    private fun status(): MediaStatus = when (val link = link) {
        is Link.Connecting -> MediaStatus.Connecting
        is Link.Connected -> MediaStatus.Connected
        is Link.Reconnecting -> MediaStatus.Reconnecting(link.attempt)
        is Link.Disconnected -> MediaStatus.Disconnected(link.reason)
        is Link.Idle -> MediaStatus.Disconnected(null)
    }

    private companion object {
        const val TAG = "SemaphoreVoice"

        /** How long the playout has to take an event's sound before it plays on its own. */
        const val FALLBACK_MS = 100L

        /** A sound is kept this much past its length, for a late start in the playout. */
        const val TAIL_MS = 200L

        /**
         * The same for a sound on its own track, past its start: the output's delay is still to
         * come, a Bluetooth headset's being a few hundred ms.
         */
        const val FALLBACK_TAIL_MS = 600L

        /** Decoded samples kept at once, across sounds: about 24 MB of floats. */
        const val KEPT_SAMPLES = 6_000_000L

        /** The wait before the mic is published again, doubled after every try. */
        const val MIC_RETRY_FIRST_MS = 1_000L

        /**
         * How long that goes on, counting only while the connection is up
         * ([RoomGateway.connectionUp]): a quick reconnect may take 10 s for the socket and 20 s
         * more for ICE. A mic still without an answer after this much is not going to get one.
         */
        const val MIC_RETRY_MS = 14_000L

        /** How often the connection, and the company, are looked at while the mic waits. */
        const val MIC_POLL_MS = 500L

        /** Core's words for a camera the room refuses (`CAMERA_NOT_ALLOWED`). */
        const val CAMERA_NOT_ALLOWED = "you can't use video in this channel"
    }
}

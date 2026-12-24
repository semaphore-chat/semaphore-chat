// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.NotificationManager
import android.content.Context
import android.content.SharedPreferences
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.os.SystemClock
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.VoiceCallModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.SoundCue

/*
 * The call's sound cues (#1183): core decides them (`CoreEvent::Sound`: joins and leaves, you
 * connected, your own mute, undeafen and camera toggles, a moderator's mute), and the phone plays
 * them with desktop's files.
 *
 * - **Where they go:** the call's own audio (voice-communication usage), so they follow the call's
 *   route (earpiece, speaker, headset) and its volume, mixed into it with no audio focus asked for.
 *   The ringer mode doesn't apply in a call, as in Discord.
 * - **A preview out of a call** (the settings' play buttons) is an ordinary interface sound: silent
 *   on silent, vibrate and Do Not Disturb.
 * - **Only in a call:** nothing once it is over. Core says "disconnected" (and "call ended") before
 *   the call's audio is let go, which then goes mid-sound, and the sound's tail could play outside
 *   the call (the loudspeaker of a phone on vibrate). So a phone plays neither.
 * - **Not the ring:** the phone rings with its own ringtone ([Ringer]).
 * - **Off:** Settings > Voice & video > Call sounds, this phone's own setting ([CallSoundsStore]).
 */

/**
 * A cue's sound file, or null for the cues a phone doesn't play: the ring ([Ringer] has it),
 * disconnected and call ended (after the call: see above), and screen sharing (a phone shares none).
 */
fun cueSound(cue: SoundCue): Int? = when (cue) {
    SoundCue.USER_JOINED -> R.raw.cue_user_joined
    SoundCue.USER_LEFT -> R.raw.cue_user_left
    SoundCue.CONNECTED -> R.raw.cue_connected
    SoundCue.MIC_MUTED -> R.raw.cue_mic_muted
    // Undeafening and the camera are toggles too: desktop's same two files.
    SoundCue.MIC_UNMUTED, SoundCue.UNDEAFENED, SoundCue.CAMERA_ON -> R.raw.cue_mic_unmuted
    SoundCue.CAMERA_OFF -> R.raw.cue_mic_muted
    SoundCue.ERROR -> R.raw.cue_error
    SoundCue.DISCONNECTED, SoundCue.CALL_ENDED,
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP,
    // The phone shares no screen.
    SoundCue.SCREEN_SHARE_STARTED, SoundCue.SCREEN_SHARE_STOPPED, SoundCue.SCREEN_SHARE_FAILED -> null
}

/** The settings row a cue belongs to; null for the cues a phone doesn't play. */
fun cueRow(cue: SoundCue): CallSoundRow? = when (cue) {
    SoundCue.USER_JOINED, SoundCue.USER_LEFT -> CallSoundRow.JoinLeave
    SoundCue.CONNECTED -> CallSoundRow.Connected
    SoundCue.MIC_MUTED -> CallSoundRow.MicMuted
    SoundCue.MIC_UNMUTED -> CallSoundRow.MicUnmuted
    SoundCue.UNDEAFENED -> CallSoundRow.Undeafened
    SoundCue.CAMERA_ON, SoundCue.CAMERA_OFF -> CallSoundRow.Camera
    SoundCue.ERROR -> CallSoundRow.Errors
    SoundCue.DISCONNECTED, SoundCue.CALL_ENDED,
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP,
    // The phone shares no screen.
    SoundCue.SCREEN_SHARE_STARTED, SoundCue.SCREEN_SHARE_STOPPED, SoundCue.SCREEN_SHARE_FAILED -> null
}

/**
 * The file to play for [cue], or null for none: only while [inCall] (a call is up, connecting
 * included), only a cue a phone plays, and only with its row switched on.
 */
fun cueToPlay(cue: SoundCue, settings: CallSoundsModel, inCall: Boolean): Int? {
    if (!inCall) return null
    val row = cueRow(cue) ?: return null
    if (!settings.plays(row)) return null
    return cueSound(cue)
}

/** What a row's play button plays: the first of its pair, as desktop's `CueRow::preview`. */
fun previewCue(row: CallSoundRow): SoundCue = when (row) {
    CallSoundRow.JoinLeave -> SoundCue.USER_JOINED
    CallSoundRow.Connected -> SoundCue.CONNECTED
    CallSoundRow.MicMuted -> SoundCue.MIC_MUTED
    CallSoundRow.MicUnmuted -> SoundCue.MIC_UNMUTED
    CallSoundRow.Undeafened -> SoundCue.UNDEAFENED
    CallSoundRow.Camera -> SoundCue.CAMERA_ON
    CallSoundRow.Errors -> SoundCue.ERROR
}

/** What plays the cues: a [SoundPool] in the app, a fake in tests. */
interface CuePlayer {
    /** Decodes the files ahead of the first cue: a call is starting. */
    fun preload()

    /**
     * Plays [sound] (a raw resource) at [volume] percent, stopping the cue playing, if one is. One
     * asked for before its file has decoded waits for it, briefly, and plays then only if
     * [stillWanted] says so.
     */
    fun play(sound: Int, volume: Int = 100, stillWanted: () -> Boolean = { true })

    /**
     * Plays [sound] out of a call, as an ordinary interface sound. False, with nothing played,
     * when the phone is on silent, vibrate or Do Not Disturb.
     */
    fun preview(sound: Int, volume: Int): Boolean

    /** Lets go of the decoded files and the player: the call is over. The next [preload] makes them again. */
    fun release()
}

/**
 * Plays core's cues through [player] as [settings] allow, from [events]. [calling] is whether a
 * call is up (connecting included): the files load as one starts, so the joining cue isn't lost to
 * decoding, and are let go when it ends.
 */
class CallCues(
    events: Flow<CoreEvent>,
    calling: Flow<Boolean>,
    scope: CoroutineScope,
    private val settings: () -> CallSoundsModel,
    private val player: CuePlayer,
    /** Whether the call has been joined: core's error cue is a failed join's too, which ends as it plays. */
    private val joined: () -> Boolean = { true },
) {
    @Volatile private var inCall = false

    init {
        scope.launch {
            calling.distinctUntilChanged().collect { up ->
                val wasUp = inCall
                inCall = up
                // Made as a call starts, let go as it ends: never for the "no call" a start reads.
                if (up) guarded("call started") { player.preload() } else if (wasUp) guarded("call ended") { player.release() }
            }
        }
        scope.launch {
            // Every cue is its own sound: none is dropped while one is handled.
            events.filterIsInstance<CoreEvent.Sound>().buffer(Channel.UNLIMITED).collect { guarded("cue ${it.cue}") { onCue(it.cue) } }
        }
    }

    fun onCue(cue: SoundCue) {
        val sound = wanted(cue) ?: return
        // Asked again if the file was still decoding: the switches and the call may have changed.
        player.play(sound, settings().volume) { wanted(cue) == sound }
    }

    private fun wanted(cue: SoundCue): Int? =
        if (cue == SoundCue.ERROR && !joined()) null else cueToPlay(cue, settings(), inCall)

    /**
     * A settings play button: [row]'s sound at the chosen volume, whether the row is on or not. In a
     * call it goes where the call's cues go; out of one the phone's ringer decides, and false says
     * it kept the preview silent.
     */
    fun preview(row: CallSoundRow): Boolean {
        val sound = cueSound(previewCue(row)) ?: return true
        var heard = true
        guarded("preview ${row.key}") {
            if (inCall) player.play(sound, settings().volume) else heard = player.preview(sound, settings().volume)
        }
        return heard
    }

    /** The session is closing: the player goes. */
    fun close() = guarded("close") { player.release() }

    /** A sound is never worth the process: a player or audio service that throws is logged and skipped. */
    private inline fun guarded(what: String, block: () -> Unit) {
        runCatching(block).onFailure { failure ->
            // The log itself must not throw out of here either (the JVM tests' stubbed Log does).
            runCatching { AppLog.w(TAG, "$what: ${failure.javaClass.simpleName}: ${failure.message}") }
        }
    }

    private companion object {
        const val TAG = "SemaphoreCues"
    }
}

/**
 * [CuePlayer] over a [SoundPool] in the call's audio: voice-communication usage, so the cues go where
 * the call's audio goes, at its volume. A SoundPool asks for no audio focus, so it never takes the
 * call's. One stream: a new cue stops the one playing. A cue asked for before its file has decoded
 * plays once it has, if it is still wanted and no more than [PENDING_MS] later.
 */
class SoundPoolCuePlayer(
    context: Context,
    private val attributes: AudioAttributes = CUE_ATTRIBUTES,
    private val now: () -> Long = SystemClock::uptimeMillis,
) : CuePlayer {
    private val app = context.applicationContext
    private val lock = Any()
    private var pool: SoundPool? = null

    /** Raw resource to the pool's sound id. */
    private val ids = HashMap<Int, Int>()
    private val loaded = HashSet<Int>()

    /** A cue asked for before its file had loaded. */
    private class Pending(val id: Int, val volume: Int, val at: Long, val stillWanted: () -> Boolean)

    private var pending: Pending? = null
    private var stream = 0

    /** The previews' player, out of a call: the interface sounds' audio, not the call's. */
    private var outside: SoundPoolCuePlayer? = null

    override fun preload() {
        synchronized(lock) {
            // A call is starting: previews go into it from here.
            outside?.release()
            outside = null
            poolLocked()
        }
    }

    /** The pool, once made: for the tests. */
    internal fun poolForTest(): SoundPool? = synchronized(lock) { pool }

    override fun preview(sound: Int, volume: Int): Boolean {
        // The system stream follows these on most phones; asked here so that it is true on all.
        val ringer = app.getSystemService(AudioManager::class.java)?.ringerMode
        val filter = app.getSystemService(NotificationManager::class.java)?.currentInterruptionFilter
        if (ringer != AudioManager.RINGER_MODE_NORMAL) return false
        if (filter != null && filter != NotificationManager.INTERRUPTION_FILTER_ALL &&
            filter != NotificationManager.INTERRUPTION_FILTER_UNKNOWN
        ) {
            return false
        }
        synchronized(lock) { outside ?: SoundPoolCuePlayer(app, PREVIEW_ATTRIBUTES, now).also { outside = it } }
            .play(sound, volume)
        return true
    }

    /** The previews' player, once made: for the tests. */
    internal fun outsideForTest(): SoundPoolCuePlayer? = synchronized(lock) { outside }

    override fun play(sound: Int, volume: Int, stillWanted: () -> Boolean) {
        synchronized(lock) {
            val pool = poolLocked() ?: return
            val id = ids[sound] ?: return
            if (id in loaded) start(pool, id, volume) else pending = Pending(id, volume, now(), stillWanted)
        }
    }

    override fun release() {
        synchronized(lock) {
            outside?.release()
            outside = null
            val released = pool ?: return
            pool = null
            ids.clear()
            loaded.clear()
            pending = null
            stream = 0
            released.release()
        }
    }

    private fun start(pool: SoundPool, id: Int, volume: Int) {
        if (stream != 0) pool.stop(stream)
        val gain = volume.coerceIn(0, 100) / 100f
        stream = pool.play(id, gain, gain, 1, 0, 1f)
    }

    private fun poolLocked(): SoundPool? {
        pool?.let { return it }
        val created = runCatching {
            SoundPool.Builder().setMaxStreams(1).setAudioAttributes(attributes).build()
        }.onFailure { AppLog.w(TAG, "no sound pool: ${it.javaClass.simpleName}") }.getOrNull() ?: return null
        created.setOnLoadCompleteListener { loadedPool, id, status ->
            synchronized(lock) {
                // A pool released meanwhile: its loads are nothing to us.
                if (loadedPool !== pool || status != 0) return@synchronized
                loaded += id
                val waiting = pending?.takeIf { it.id == id } ?: return@synchronized
                pending = null
                val fresh = now() - waiting.at <= PENDING_MS
                if (fresh && runCatching(waiting.stillWanted).getOrDefault(false)) start(loadedPool, id, waiting.volume)
            }
        }
        pool = created
        CUE_FILES.forEach { res ->
            runCatching { ids[res] = created.load(app, res, 1) }
                .onFailure { AppLog.w(TAG, "cue $res not loaded: ${it.javaClass.simpleName}") }
        }
        return created
    }

    companion object {
        private const val TAG = "SemaphoreCues"

        /** How long a cue waits for its file: later than this, it is about something past. */
        const val PENDING_MS = 500L

        /** The call's own audio: where LiveKit's `CallAudioType` plays. */
        val CUE_ATTRIBUTES: AudioAttributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()

        /** A preview out of a call: an interface sound, which the ringer mode and DND silence. */
        val PREVIEW_ATTRIBUTES: AudioAttributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()

        val CUE_FILES: List<Int> = SoundCue.entries.mapNotNull(::cueSound).distinct()
    }
}

/** Where the call sounds' setting is kept. */
interface CallSoundsStorage {
    fun load(): CallSoundsModel

    fun save(model: CallSoundsModel)
}

/**
 * The call sounds' setting in its own preferences file: a device preference, like desktop's,
 * never sent to the server. Nothing stored, or a value it can't read, is the default (all on).
 */
class PrefsCallSoundsStorage(private val prefs: SharedPreferences) : CallSoundsStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override fun load(): CallSoundsModel = CallSoundsModel(
        enabled = runCatching { prefs.getBoolean(ENABLED, true) }.getOrDefault(true),
        off = runCatching { prefs.getStringSet(OFF, emptySet()) }.getOrNull().orEmpty()
            .mapNotNull(CallSoundRow::fromKey).toSet(),
        volume = runCatching { prefs.getInt(VOLUME, 100) }.getOrDefault(100).coerceIn(0, 100),
    )

    override fun save(model: CallSoundsModel) {
        prefs.edit()
            .putBoolean(ENABLED, model.enabled)
            .putStringSet(OFF, model.off.map { it.key }.toSet())
            .putInt(VOLUME, model.volume)
            .apply()
    }

    companion object {
        const val FILE = "call_sounds"
        const val ENABLED = "enabled"
        const val OFF = "off"
        const val VOLUME = "volume"
    }
}

/** Settings > Voice & video > Call sounds: each change kept at once. */
class CallSoundsStore(private val storage: CallSoundsStorage) {
    private val state = MutableStateFlow(storage.load())

    val settings: StateFlow<CallSoundsModel> = state

    fun setEnabled(on: Boolean) = update { it.copy(enabled = on) }

    fun setVolume(volume: Int) = update { it.copy(volume = volume.coerceIn(0, 100)) }

    /**
     * Plays a row's sound ([CallCues.preview], wired where the cues are made). False: the phone's
     * ringer kept it silent.
     */
    @Volatile var preview: (CallSoundRow) -> Boolean = { true }

    fun setRow(row: CallSoundRow, on: Boolean) = update { if (on) it.copy(off = it.off - row) else it.copy(off = it.off + row) }

    private fun update(change: (CallSoundsModel) -> CallSoundsModel) {
        while (true) {
            val before = state.value
            val after = change(before)
            if (after == before) return
            if (state.compareAndSet(before, after)) {
                storage.save(after)
                return
            }
        }
    }
}

/** Whether [call] has been joined: up, or coming back after a drop. */
fun joined(call: VoiceCallModel?): Boolean =
    call != null && (call.status == CallStatus.Connected || call.status == CallStatus.Reconnecting)

/** Whether a call is up, connecting included, from the voice store's call. */
fun calling(call: Flow<*>): Flow<Boolean> = call.map { it != null }

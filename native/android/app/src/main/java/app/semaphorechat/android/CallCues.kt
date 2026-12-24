// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import android.media.AudioAttributes
import android.media.SoundPool
import android.os.SystemClock
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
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
 * connected, your own mute toggles, your screen share), as on desktop and the web, and the phone
 * plays them with the same files.
 *
 * - **Where they go:** the call's own audio (voice-communication usage), so they follow the call's
 *   route (earpiece, speaker, headset) and its volume, mixed into it with no audio focus asked for.
 *   The ringer mode doesn't apply in a call, as in Discord.
 * - **Only in a call:** nothing once it is over. Core says "disconnected" (and "call ended") before
 *   the call's audio is let go, which then goes mid-sound, and the sound's tail could play outside
 *   the call (the loudspeaker of a phone on vibrate). So a phone plays neither.
 * - **Not the ring:** the phone rings with its own ringtone ([Ringer]).
 * - **Off:** Settings > Voice & video > Call sounds, this phone's own setting ([CallSoundsStore]).
 */

/**
 * A cue's sound file, or null for the cues a phone doesn't play: the ring ([Ringer] has it), and
 * disconnected and call ended (after the call: see above), and the desktop-only undeafen, camera and
 * error cues.
 */
fun cueSound(cue: SoundCue): Int? = when (cue) {
    SoundCue.USER_JOINED -> R.raw.cue_user_joined
    SoundCue.USER_LEFT -> R.raw.cue_user_left
    SoundCue.CONNECTED -> R.raw.cue_connected
    SoundCue.MIC_MUTED -> R.raw.cue_mic_muted
    SoundCue.MIC_UNMUTED -> R.raw.cue_mic_unmuted
    SoundCue.SCREEN_SHARE_STARTED -> R.raw.cue_share_started
    SoundCue.SCREEN_SHARE_STOPPED -> R.raw.cue_share_stopped
    SoundCue.SCREEN_SHARE_FAILED -> R.raw.cue_share_failed
    SoundCue.DISCONNECTED, SoundCue.CALL_ENDED,
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP,
    // Desktop only: the phone stays silent for these.
    SoundCue.UNDEAFENED, SoundCue.CAMERA_ON, SoundCue.CAMERA_OFF, SoundCue.ERROR -> null
}

/** The settings row a cue belongs to; null for the cues a phone doesn't play. */
fun cueRow(cue: SoundCue): CallSoundRow? = when (cue) {
    SoundCue.USER_JOINED, SoundCue.USER_LEFT -> CallSoundRow.JoinLeave
    SoundCue.CONNECTED -> CallSoundRow.Connected
    SoundCue.MIC_MUTED -> CallSoundRow.MicMuted
    SoundCue.MIC_UNMUTED -> CallSoundRow.MicUnmuted
    SoundCue.SCREEN_SHARE_STARTED -> CallSoundRow.ShareStarted
    SoundCue.SCREEN_SHARE_STOPPED -> CallSoundRow.ShareStopped
    SoundCue.SCREEN_SHARE_FAILED -> CallSoundRow.ShareFailed
    SoundCue.DISCONNECTED, SoundCue.CALL_ENDED,
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP,
    // Desktop only: the phone stays silent for these.
    SoundCue.UNDEAFENED, SoundCue.CAMERA_ON, SoundCue.CAMERA_OFF, SoundCue.ERROR -> null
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

/** What plays the cues: a [SoundPool] in the app, a fake in tests. */
interface CuePlayer {
    /** Decodes the files ahead of the first cue: a call is starting. */
    fun preload()

    /**
     * Plays [sound] (a raw resource), stopping the cue playing, if one is. One asked for before its
     * file has decoded waits for it, briefly, and plays then only if [stillWanted] says so.
     */
    fun play(sound: Int, stillWanted: () -> Boolean = { true })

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
        val sound = cueToPlay(cue, settings(), inCall) ?: return
        // Asked again if the file was still decoding: the switches and the call may have changed.
        player.play(sound) { cueToPlay(cue, settings(), inCall) == sound }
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
    private val now: () -> Long = SystemClock::uptimeMillis,
) : CuePlayer {
    private val app = context.applicationContext
    private val lock = Any()
    private var pool: SoundPool? = null

    /** Raw resource to the pool's sound id. */
    private val ids = HashMap<Int, Int>()
    private val loaded = HashSet<Int>()

    /** A cue asked for before its file had loaded. */
    private class Pending(val id: Int, val at: Long, val stillWanted: () -> Boolean)

    private var pending: Pending? = null
    private var stream = 0

    override fun preload() {
        synchronized(lock) { poolLocked() }
    }

    /** The pool, once made: for the tests. */
    internal fun poolForTest(): SoundPool? = synchronized(lock) { pool }

    override fun play(sound: Int, stillWanted: () -> Boolean) {
        synchronized(lock) {
            val pool = poolLocked() ?: return
            val id = ids[sound] ?: return
            if (id in loaded) start(pool, id) else pending = Pending(id, now(), stillWanted)
        }
    }

    override fun release() {
        synchronized(lock) {
            val released = pool ?: return
            pool = null
            ids.clear()
            loaded.clear()
            pending = null
            stream = 0
            released.release()
        }
    }

    private fun start(pool: SoundPool, id: Int) {
        if (stream != 0) pool.stop(stream)
        stream = pool.play(id, 1f, 1f, 1, 0, 1f)
    }

    private fun poolLocked(): SoundPool? {
        pool?.let { return it }
        val created = runCatching {
            SoundPool.Builder().setMaxStreams(1).setAudioAttributes(CUE_ATTRIBUTES).build()
        }.onFailure { AppLog.w(TAG, "no sound pool: ${it.javaClass.simpleName}") }.getOrNull() ?: return null
        created.setOnLoadCompleteListener { loadedPool, id, status ->
            synchronized(lock) {
                // A pool released meanwhile: its loads are nothing to us.
                if (loadedPool !== pool || status != 0) return@synchronized
                loaded += id
                val waiting = pending?.takeIf { it.id == id } ?: return@synchronized
                pending = null
                val fresh = now() - waiting.at <= PENDING_MS
                if (fresh && runCatching(waiting.stillWanted).getOrDefault(false)) start(loadedPool, id)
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
    )

    override fun save(model: CallSoundsModel) {
        prefs.edit()
            .putBoolean(ENABLED, model.enabled)
            .putStringSet(OFF, model.off.map { it.key }.toSet())
            .apply()
    }

    companion object {
        const val FILE = "call_sounds"
        const val ENABLED = "enabled"
        const val OFF = "off"
    }
}

/** Settings > Voice & video > Call sounds: each change kept at once. */
class CallSoundsStore(private val storage: CallSoundsStorage) {
    private val state = MutableStateFlow(storage.load())

    val settings: StateFlow<CallSoundsModel> = state

    fun setEnabled(on: Boolean) = update { it.copy(enabled = on) }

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

/** Whether a call is up, connecting included, from the voice store's call. */
fun calling(call: Flow<*>): Flow<Boolean> = call.map { it != null }

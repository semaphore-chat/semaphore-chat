// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.util.Log
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.SoundCue

/*
 * The call's sound cues (#1183): core decides them (`CoreEvent::Sound`: joins and leaves, you
 * connected or disconnected, your own mute toggles, your screen share), as on desktop and the web,
 * and the phone plays them with the same files.
 *
 * - **Where they go:** the call's own audio (voice-communication usage), so they follow the call's
 *   route (earpiece, speaker, headset) and its volume, mixed into it with no audio focus asked for.
 *   The ringer mode doesn't apply in a call, as in Discord.
 * - **After the call** (disconnected, call ended): only while the phone is still in the call's
 *   audio mode, else dropped: never a surprise sound on the loudspeaker of a phone on vibrate.
 * - **Not the ring:** the phone rings with its own ringtone ([Ringer]).
 * - **Off:** Settings > Voice & video > Call sounds, this phone's own setting ([CallSoundsStore]).
 */

/** A cue's sound file, or null for the cues a phone doesn't play (the ring: [Ringer] has it). */
fun cueSound(cue: SoundCue): Int? = when (cue) {
    SoundCue.USER_JOINED -> R.raw.cue_user_joined
    SoundCue.USER_LEFT -> R.raw.cue_user_left
    SoundCue.CONNECTED -> R.raw.cue_connected
    SoundCue.DISCONNECTED -> R.raw.cue_disconnected
    SoundCue.CALL_ENDED -> R.raw.cue_call_ended
    SoundCue.MIC_MUTED -> R.raw.cue_mic_muted
    SoundCue.MIC_UNMUTED -> R.raw.cue_mic_unmuted
    SoundCue.SCREEN_SHARE_STARTED -> R.raw.cue_share_started
    SoundCue.SCREEN_SHARE_STOPPED -> R.raw.cue_share_stopped
    SoundCue.SCREEN_SHARE_FAILED -> R.raw.cue_share_failed
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP -> null
}

/** The settings row a cue belongs to; null for the ring, which has none on a phone. */
fun cueRow(cue: SoundCue): CallSoundRow? = when (cue) {
    SoundCue.USER_JOINED, SoundCue.USER_LEFT -> CallSoundRow.JoinLeave
    // Call ended is the end of your call: with disconnected, as its sound is the leaving one.
    SoundCue.CONNECTED, SoundCue.DISCONNECTED, SoundCue.CALL_ENDED -> CallSoundRow.Connection
    SoundCue.MIC_MUTED -> CallSoundRow.MicMuted
    SoundCue.MIC_UNMUTED -> CallSoundRow.MicUnmuted
    SoundCue.SCREEN_SHARE_STARTED -> CallSoundRow.ShareStarted
    SoundCue.SCREEN_SHARE_STOPPED -> CallSoundRow.ShareStopped
    SoundCue.SCREEN_SHARE_FAILED -> CallSoundRow.ShareFailed
    SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP -> null
}

/** Cues that come once the call is over: played only while the call's audio is still up. */
fun afterCall(cue: SoundCue): Boolean = cue == SoundCue.DISCONNECTED || cue == SoundCue.CALL_ENDED

/**
 * The file to play for [cue], or null for none: the ring never, a row switched off never, and a
 * cue after the call only while [inCallAudio] (the phone still in the call's audio mode).
 */
fun cueToPlay(cue: SoundCue, settings: CallSoundsModel, inCallAudio: Boolean): Int? {
    val row = cueRow(cue) ?: return null
    if (!settings.plays(row)) return null
    if (afterCall(cue) && !inCallAudio) return null
    return cueSound(cue)
}

/** What plays the cues: a [SoundPool] in the app, a fake in tests. */
interface CuePlayer {
    /** Decodes the files ahead of the first cue: a call is starting. */
    fun preload()

    /** Plays [sound] (a raw resource), stopping the cue playing, if one is. */
    fun play(sound: Int)
}

/**
 * Plays core's cues through [player] as [settings] allow, from [events]. [calling] is whether a
 * call is up (connecting included): the files load as one starts, so the joining cue isn't lost to
 * decoding. [inCallAudio] reads the phone's audio mode.
 */
class CallCues(
    events: Flow<CoreEvent>,
    calling: Flow<Boolean>,
    scope: CoroutineScope,
    private val settings: () -> CallSoundsModel,
    private val inCallAudio: () -> Boolean,
    private val player: CuePlayer,
) {
    init {
        scope.launch {
            calling.distinctUntilChanged().collect { if (it) player.preload() }
        }
        scope.launch {
            events.filterIsInstance<CoreEvent.Sound>().collect { onCue(it.cue) }
        }
    }

    fun onCue(cue: SoundCue) {
        cueToPlay(cue, settings(), inCallAudio())?.let(player::play)
    }
}

/** Whether the phone is in a call's audio mode (LiveKit's `MODE_IN_COMMUNICATION` while in one). */
fun inCallAudio(context: Context): Boolean {
    val mode = context.getSystemService(AudioManager::class.java)?.mode
    return mode == AudioManager.MODE_IN_COMMUNICATION || mode == AudioManager.MODE_IN_CALL
}

/**
 * [CuePlayer] over a [SoundPool] in the call's audio: voice-communication usage, so the cues go where
 * the call's audio goes, at its volume. A SoundPool asks for no audio focus, so it never takes the
 * call's. One stream: a new cue stops the one playing. A cue asked for before its file has decoded
 * plays once it has.
 */
class SoundPoolCuePlayer(context: Context) : CuePlayer {
    private val app = context.applicationContext
    private val lock = Any()
    private var pool: SoundPool? = null

    /** Raw resource to the pool's sound id. */
    private val ids = HashMap<Int, Int>()
    private val loaded = HashSet<Int>()

    /** A sound id asked for before it had loaded. */
    private var pending: Int? = null
    private var stream = 0

    override fun preload() {
        synchronized(lock) { poolLocked() }
    }

    /** The pool, once made: for the tests. */
    internal fun poolForTest(): SoundPool? = synchronized(lock) { pool }

    override fun play(sound: Int) {
        synchronized(lock) {
            val pool = poolLocked() ?: return
            val id = ids[sound] ?: return
            if (id in loaded) start(pool, id) else pending = id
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
        }.onFailure { Log.w(TAG, "no sound pool: ${it.javaClass.simpleName}") }.getOrNull() ?: return null
        created.setOnLoadCompleteListener { loadedPool, id, status ->
            synchronized(lock) {
                if (status != 0) return@synchronized
                loaded += id
                if (pending == id) {
                    pending = null
                    start(loadedPool, id)
                }
            }
        }
        CUE_FILES.forEach { res ->
            runCatching { ids[res] = created.load(app, res, 1) }
                .onFailure { Log.w(TAG, "cue $res not loaded: ${it.javaClass.simpleName}") }
        }
        pool = created
        return created
    }

    companion object {
        private const val TAG = "SemaphoreCues"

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

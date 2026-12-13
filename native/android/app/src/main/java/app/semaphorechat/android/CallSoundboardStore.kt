// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallSound
import app.semaphorechat.android.screens.CallSoundboardModel
import app.semaphorechat.android.screens.CallSoundboardText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.errorText
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SoundboardView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceStatus

/** What the user may do with a community's soundboard (core's `CommunityCaps`). */
data class SoundboardRights(
    /** READ_SOUNDBOARD_SOUND: the call's soundboard button. */
    val read: Boolean,
    /** CREATE_SOUNDBOARD_SOUND: the empty soundboard says where sounds are added. */
    val add: Boolean,
)

/** The call's soundboard as the call screen reads it: whether its button shows, and the sheet. */
data class CallSoundboardState(
    val available: Boolean = false,
    val sheet: CallSoundboardModel = CallSoundboardModel(),
)

/** What [CallSoundboardStore] needs from core: a fake in the tests. */
interface CallSoundboardBackend {
    /** The user's soundboard rights in [communityId]; null until they are known. */
    fun rights(communityId: String): SoundboardRights?

    /** The community's sounds (fetched when missing) and what plays. */
    fun sounds(communityId: String): SoundboardView

    /** Why nothing can be played into the call now, or null. */
    fun blocked(): String?

    suspend fun play(soundId: String)

    fun stop()
}

class CoreCallSoundboard(private val core: SemaphoreCoreInterface) : CallSoundboardBackend {
    override fun rights(communityId: String): SoundboardRights? {
        val view = core.communityPermissions(communityId)
        if (view.state !is LoadState.Ready) return null
        return SoundboardRights(read = view.caps.readSounds, add = view.caps.createSound)
    }

    override fun sounds(communityId: String): SoundboardView = core.soundboard(communityId)

    override fun blocked(): String? {
        val view = core.voice()
        return soundboardBlock(
            connected = view.status == VoiceStatus.CONNECTED || view.status == VoiceStatus.RECONNECTING,
            deafened = view.deafened,
            serverMuted = view.serverMuted,
            muted = view.muted,
            maySpeak = view.local.maySpeak,
        )
    }

    override suspend fun play(soundId: String) = core.playSound(soundId)

    override fun stop() = core.stopSound()
}

/**
 * Why a sound can't go into the call (#1182): the phone mixes it into the mic, which a mute, a
 * deafen or a room that won't hear us switches off. Null when it can.
 */
fun soundboardBlock(connected: Boolean, deafened: Boolean, serverMuted: Boolean, muted: Boolean, maySpeak: Boolean): String? = when {
    !connected -> CallSoundboardText.NOT_IN_CALL
    deafened -> CallSoundboardText.DEAFENED
    serverMuted -> CallSoundboardText.SERVER_MUTED
    !maySpeak -> CallSoundboardText.CANT_SPEAK
    muted -> CallSoundboardText.MUTED
    else -> null
}

/** Core's soundboard view as the sheet's list. */
fun callSounds(view: SoundboardView): Load<List<CallSound>> = when (val state = view.state) {
    LoadState.Ready -> Load.Ready(view.sounds.map { CallSound(it.id, it.name, it.emoji) })
    is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
    else -> Load.Loading
}

/**
 * The soundboard of the call in [communityId] (#1182; the web's `SoundboardButton`, desktop's
 * `voice::soundboard`): whether the call screen shows its button (READ_SOUNDBOARD_SOUND), and the
 * sheet's sounds, read only while the sheet is open. A press plays one through core
 * (`play_sound`), and the grid waits until core answers; a failure shows core's words. One per
 * call: [CoreStore.keepCallSoundboard] drops it when the call leaves the community.
 */
class CallSoundboardStore(
    val communityId: String,
    private val backend: CallSoundboardBackend,
    private val scope: CoroutineScope,
) {
    private val lock = Any()
    private val state = MutableStateFlow(CallSoundboardState())
    val model: StateFlow<CallSoundboardState> = state.asStateFlow()

    private var rights: SoundboardRights? = null
    private var sounds: SoundboardView? = null
    private var blocked: String? = null
    private var starting: String? = null
    private var error: String? = null

    @Volatile
    var opened = false
        private set

    init {
        read()
    }

    /** The sheet opened: its sounds are read (core fetches them) and the last failure goes. */
    fun open() {
        opened = true
        synchronized(lock) { error = null }
        read()
    }

    fun close() {
        opened = false
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.Soundboard && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId) ||
                it == ViewKey.Voice
        }
        if (requested || mine || ViewKey.Session in views) read()
    }

    fun read() {
        val rights = runCatching { backend.rights(communityId) }.getOrNull()
        // The list is fetched only for someone who may see it, and only while the sheet is open.
        val sounds = if (opened && rights?.read == true) runCatching { backend.sounds(communityId) }.getOrNull() else null
        val blocked = runCatching { backend.blocked() }.getOrNull()
        synchronized(lock) {
            this.rights = rights
            if (sounds != null) this.sounds = sounds
            this.blocked = blocked
            publish()
        }
    }

    /** Plays [soundId] to everyone in the call; nothing while another press waits or nothing can play. */
    fun play(soundId: String) {
        synchronized(lock) {
            if (starting != null || blocked != null || rights?.read != true) return
            starting = soundId
            error = null
            publish()
        }
        scope.launch {
            val failure = try {
                backend.play(soundId)
                null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failed: CoreException) {
                (failed as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: CallSoundboardText.FAILED
            } catch (failed: Exception) {
                CallSoundboardText.FAILED
            }
            synchronized(lock) {
                starting = null
                error = failure
            }
            read()
        }
    }

    /** Stops the sound playing. */
    fun stop() {
        runCatching { backend.stop() }
        read()
    }

    private fun publish() {
        val view = sounds
        state.value = CallSoundboardState(
            available = rights?.read == true,
            sheet = CallSoundboardModel(
                sounds = view?.let(::callSounds) ?: Load.Loading,
                playing = view?.playing,
                starting = starting,
                error = error,
                blocked = blocked,
                canAdd = rights?.add == true,
            ),
        )
    }
}


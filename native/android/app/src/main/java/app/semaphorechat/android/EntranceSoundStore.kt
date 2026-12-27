// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallSound
import app.semaphorechat.android.screens.EntranceSoundModel
import app.semaphorechat.android.screens.EntranceSoundState
import app.semaphorechat.android.screens.EntranceWords
import app.semaphorechat.android.screens.SoundText
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.EntranceSoundView
import uniffi.semaphore.EntranceState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** What [EntranceSoundStore] needs from core: a fake in the tests. */
interface EntranceSoundBackend {
    fun view(communityId: String): EntranceSoundView

    /** Forgets why the last save failed: the sheet opened. */
    fun clearError(communityId: String)

    suspend fun set(communityId: String, soundId: String?)

    /** A stored file's bytes (the clip to preview). */
    suspend fun file(fileId: String): ByteArray
}

class CoreEntranceSound(private val core: SemaphoreCoreInterface) : EntranceSoundBackend {
    override fun view(communityId: String): EntranceSoundView = core.entranceSound(communityId)

    override fun clearError(communityId: String) = core.clearEntranceError(communityId)

    override suspend fun set(communityId: String, soundId: String?) = core.setEntranceSound(communityId, soundId)

    override suspend fun file(fileId: String): ByteArray = core.file(fileId, false)
}

private fun entranceState(state: EntranceState): EntranceSoundState = when (state) {
    EntranceState.LOADING -> EntranceSoundState.Loading
    EntranceState.FAILED -> EntranceSoundState.Failed
    EntranceState.OLD_SERVER -> EntranceSoundState.OldServer
    EntranceState.NO_RIGHT -> EntranceSoundState.NoRight
    EntranceState.NO_SOUNDS -> EntranceSoundState.NoSounds
    EntranceState.DELETED -> EntranceSoundState.Deleted
    EntranceState.READY -> EntranceSoundState.Ready
}

/**
 * The "Entrance sound" sheet for one community (the web's `useEntranceSound`), on the server that
 * community belongs to. A pick saves at once; core shows it and takes it back if refused. The
 * preview plays on this phone only, for at most [maxMs], and needs no call.
 */
class EntranceSoundStore(
    val communityId: String,
    private val backend: EntranceSoundBackend,
    words: EntranceWords,
    private val scope: CoroutineScope,
    private val previewer: SoundPreviewer,
    private val maxMs: Long,
) {
    private val readLock = Any()
    private val state = MutableStateFlow(EntranceSoundModel(words))
    val model: StateFlow<EntranceSoundModel> = state.asStateFlow()

    /** The clips of the listed sounds, by sound id. */
    @Volatile
    private var files: Map<String, String> = emptyMap()
    private var previewJob: Job? = null

    /** The clip being previewed. */
    @Volatile
    private var previewing: String? = null

    /** Each preview's number: a stopped or older one's end and timer do nothing. */
    private val turn = AtomicInteger()

    @Volatile
    private var disposed = false

    init {
        runCatching { backend.clearError(communityId) }
        read()
    }

    fun read() {
        synchronized(readLock) {
            if (disposed) return
            val view = runCatching { backend.view(communityId) }.getOrNull() ?: return
            files = view.sounds.associate { it.id to it.fileId }
            state.update {
                it.copy(
                    state = entranceState(view.state),
                    note = view.note,
                    sounds = view.sounds.map { sound -> CallSound(sound.id, sound.name, sound.emoji) },
                    selected = view.selected,
                    // While loading failed, the error is the load's, which has its own words.
                    saveFailed = view.error != null && view.state != EntranceState.FAILED,
                )
            }
            // The choice changed under the preview (a refused pick, a deleted sound, the right gone).
            if (previewing != null && previewing != view.selected?.let(files::get)) stopPreview()
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.EntranceSound && it.communityId == communityId) ||
                (it is ViewKey.Soundboard && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId) ||
                it == ViewKey.Communities
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /** Saves [soundId] (null: None). Calls reach core in the order they are made. */
    fun pick(soundId: String?) {
        val now = state.value
        if (soundId == now.selected && now.state != EntranceSoundState.Deleted) return
        if (now.state == EntranceSoundState.NoRight && soundId != null) return
        stopPreview()
        state.update { it.copy(previewError = null) }
        // Undispatched: the second of two quick picks must not overtake the first.
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                backend.set(communityId, soundId)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: CoreException) {
                // The view carries why.
            }
            read()
        }
    }

    /** Play or Stop the picked sound's clip. Only ever on a tap. */
    fun togglePreview() {
        if (state.value.playing) {
            stopPreview()
            return
        }
        val fileId = state.value.selected?.let(files::get) ?: return
        stopPlaying()
        val mine = turn.incrementAndGet()
        previewing = fileId
        state.update { it.copy(playing = true, previewError = null) }
        previewJob = scope.launch {
            val bytes = try {
                backend.file(fileId)
            } catch (failure: CoreException) {
                finished(mine, failureText(failure, SoundText.PLAY_FAILED))
                return@launch
            }
            val wanted = { mine == turn.get() }
            if (!wanted()) return@launch
            val started = CompletableDeferred<Unit>()
            previewer.play(bytes, wanted, onStart = { started.complete(Unit) }) { error -> finished(mine, error) }
            // As long as an entrance is heard, from when the sound is.
            started.await()
            delay(maxMs)
            if (wanted()) stopPreview()
        }
    }

    private fun finished(mine: Int, error: String?) {
        if (!turn.compareAndSet(mine, mine + 1)) return
        previewing = null
        state.update { it.copy(playing = false, previewError = error) }
        previewJob?.cancel()
    }

    fun stopPreview() {
        if (!state.value.playing) return
        stopPlaying()
        state.update { it.copy(playing = false) }
    }

    private fun stopPlaying() {
        turn.incrementAndGet()
        previewing = null
        previewJob?.cancel()
        previewJob = null
        previewer.stop()
    }

    /** The sheet closed. A save on its way still ends. */
    fun dispose() {
        synchronized(readLock) { disposed = true }
        stopPreview()
    }
}

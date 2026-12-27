// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.graphics.ImageBitmap
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.CustomEmojiModel
import app.semaphorechat.android.screens.EmojiDraft
import app.semaphorechat.android.screens.EmojiItem
import app.semaphorechat.android.screens.EmojiRules
import app.semaphorechat.android.screens.EmojiText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.SoundDraftModel
import app.semaphorechat.android.screens.SoundItem
import app.semaphorechat.android.screens.SoundRules
import app.semaphorechat.android.screens.SoundText
import app.semaphorechat.android.screens.SoundboardModel
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.AdminOp
import uniffi.semaphore.CoreException
import uniffi.semaphore.DraftFile
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SoundDraft
import uniffi.semaphore.ViewKey

/** What the asset pages need from the phone and core; quiet fakes by default (the JVM tests). */
class AssetPlatform(
    val backend: (SemaphoreCoreInterface) -> CommunityAssetsBackend = ::CoreCommunityAssets,
    val previewer: () -> SoundPreviewer = { SilentPreviewer },
    val decode: (ByteArray) -> ImageBitmap? = { null },
    val durationMs: (ByteArray) -> Long? = { null },
    /** The entrance sound's preview, at the soundboard volume. */
    val entrancePreviewer: () -> SoundPreviewer = { SilentPreviewer },
    val entrance: (SemaphoreCoreInterface) -> EntranceSoundBackend = ::CoreEntranceSound,
)

/** A previewer that plays nothing and ends at once. */
object SilentPreviewer : SoundPreviewer {
    override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) = onEnd(null)
    override fun stop() = Unit
}

/** A file read and checked, ready to go up: its bytes stay in the store, never in saved state. */
class CheckedFile(val name: String, val mimeType: String, val bytes: ByteArray)

/** The calls Settings > Custom emoji and Settings > Soundboard make on core; a fake in the tests. */
interface CommunityAssetsBackend {
    fun rights(communityId: String): CommunityRights?
    fun emojis(communityId: String): Load<List<EmojiItem>>
    /** The emoji going up, as "Uploading x… n%", while one does. */
    fun emojiUpload(communityId: String): String?
    suspend fun addEmoji(communityId: String, name: String, file: CheckedFile)
    /** Core drops the row at once and puts it back if the server refuses. */
    suspend fun deleteEmoji(communityId: String, emojiId: String)
    fun sounds(communityId: String): Load<List<SoundItem>>
    fun soundUpload(communityId: String): String?
    suspend fun addSound(communityId: String, name: String, emoji: String?, file: CheckedFile)
    /** Core drops the row at once and puts it back if the server refuses. */
    suspend fun deleteSound(communityId: String, soundId: String)
    /** A stored file's bytes (a sound to preview). */
    suspend fun file(fileId: String): ByteArray
}

private fun <T> loaded(state: LoadState, rows: List<T>): Load<List<T>> = when (state) {
    LoadState.Ready -> Load.Ready(rows)
    is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(rows)
    LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows)
}

/** The upload [op] reports for [kind] only: the community's settings view carries Overview's too. */
internal fun uploadText(op: AdminOp, kind: AdminActionKind): String? {
    if (op.action?.kind != kind) return null
    return op.upload?.let { OverviewText.uploading(it.name, it.sentBytes.toLong(), it.sizeBytes.toLong()) }
}

/** [CommunityAssetsBackend] over core. */
class CoreCommunityAssets(private val core: SemaphoreCoreInterface) : CommunityAssetsBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))

    override fun emojis(communityId: String): Load<List<EmojiItem>> {
        val view = core.customEmoji(communityId)
        return loaded(
            view.state,
            view.emojis.map { EmojiItem(it.id, it.name, it.fileId, it.createdBy?.let { user -> user.displayName?.takeIf(String::isNotBlank) ?: user.username }) },
        )
    }

    override fun emojiUpload(communityId: String) = uploadText(core.customEmoji(communityId).op, AdminActionKind.ADD_CUSTOM_EMOJI)

    override suspend fun addEmoji(communityId: String, name: String, file: CheckedFile) =
        refused({ core.customEmoji(communityId).op }, AdminActionKind.ADD_CUSTOM_EMOJI) {
            core.addCustomEmoji(communityId, name, DraftFile(file.name, file.mimeType, file.bytes))
        }

    override suspend fun deleteEmoji(communityId: String, emojiId: String) =
        refused({ core.customEmoji(communityId).op }, AdminActionKind.DELETE_CUSTOM_EMOJI) { core.deleteCustomEmoji(communityId, emojiId) }

    override fun sounds(communityId: String): Load<List<SoundItem>> {
        val view = core.soundboard(communityId)
        return loaded(view.state, view.sounds.map { SoundItem(it.id, it.name, it.emoji, it.fileId) })
    }

    override fun soundUpload(communityId: String) = uploadText(core.communitySettings(communityId).op, AdminActionKind.ADD_SOUND)

    override suspend fun addSound(communityId: String, name: String, emoji: String?, file: CheckedFile) =
        refused({ core.communitySettings(communityId).op }, AdminActionKind.ADD_SOUND) {
            core.addSound(communityId, SoundDraft(name, emoji, DraftFile(file.name, file.mimeType, file.bytes)))
        }

    override suspend fun deleteSound(communityId: String, soundId: String) =
        refused({ core.communitySettings(communityId).op }, AdminActionKind.DELETE_SOUND) { core.deleteSound(communityId, soundId) }

    override suspend fun file(fileId: String): ByteArray = core.file(fileId, false)
}

/**
 * Runs a change; a failed one reads as the view's op has it ([AdminOp.error], set as the change
 * ends). A server refusal ([CoreException.Refused]) passes through as it is.
 */
private suspend fun refused(op: () -> AdminOp, kind: AdminActionKind, change: suspend () -> Unit) {
    try {
        change()
    } catch (failure: CoreException) {
        if (failure !is CoreException.Failed && failure !is CoreException.Server) throw failure
        val shown = op().takeIf { it.action?.kind == kind }?.error ?: throw failure
        throw CoreException.Failed(viewErrorText(shown))
    }
}

/** Reads a picked file under [limit]: its bytes, or why not ([tooLarge] for a file past it). */
private sealed interface Read {
    class Bytes(val bytes: ByteArray) : Read
    data class Refused(val message: String) : Read
}

private fun readPicked(file: PickedFile, tooLarge: String, unreadable: String): Read = try {
    Read.Bytes(file.read())
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (failure: UnreadableFile) {
    Read.Refused(if (failure.tooLarge) tooLarge else unreadable)
} catch (_: Exception) {
    Read.Refused(unreadable)
}

// ----- Settings > Custom emoji -------------------------------------------------------------------------

/**
 * Settings > Custom emoji: the list, a picked image checked against the server's rules then named
 * in a sheet and uploaded, and Delete after a question. Lives in [CoreStore] while the page is on
 * the stack, so a rotation (or the picker's answer reaching a new activity) keeps the sheet.
 */
class CustomEmojiStore(
    val communityId: String,
    private val backend: CommunityAssetsBackend,
    private val scope: CoroutineScope,
    /** The picked image, small, for the sheet; null when it can't be drawn. */
    private val decode: (ByteArray) -> ImageBitmap? = { null },
    private val io: CoroutineDispatcher = Dispatchers.IO,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(CustomEmojiModel())
    private var file: CheckedFile? = null
    private var pickJob: Job? = null
    /** A pick that came before the rights did (a restored process, the picker in front): kept for them. */
    private var waiting: PickedFile? = null

    val model: StateFlow<CustomEmojiModel> = state

    fun read() {
        synchronized(readLock) {
            val emojis = backend.emojis(communityId)
            val can = backend.rights(communityId)?.manageEmoji
            val uploading = if (state.value.adding) backend.emojiUpload(communityId) else null
            // The right went: an idle sheet and question close; a call on its way still ends.
            val lost = can == false
            val waited = waiting.takeIf { can != null }
            if (waited != null) waiting = null
            if (lost && !state.value.adding) {
                file = null
                pickJob?.cancel()
            }
            state.update {
                it.copy(
                    emojis = emojis,
                    canManage = can ?: it.canManage,
                    uploading = if (it.adding) uploading ?: it.uploading else null,
                    draft = if (lost && !it.adding) null else it.draft,
                    picking = if (lost) false else it.picking,
                    pickError = if (lost) waited?.let { EmojiText.NOT_ALLOWED } else it.pickError,
                    confirmDelete = if (lost && !it.deleting) null else it.confirmDelete,
                    deleteError = if (lost && !it.deleting) null else it.deleteError,
                )
            }
            // The rights came, with the right: the waiting pick goes on.
            if (waited != null && can == true) pick(waited)
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.CustomEmoji && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /**
     * The picker answered with a URI: [open] (the content resolver's metadata query) runs here, in
     * the store's scope, so a rotation while it runs doesn't lose the pick.
     */
    fun pickFrom(open: () -> PickedFile) {
        if (state.value.adding) return
        state.update { it.copy(picking = true, pickError = null) }
        pickJob?.cancel()
        pickJob = scope.launch {
            val picked = withContext(io) { runCatching(open).getOrNull() }
            if (picked == null) pickFailed() else pick(picked)
        }
    }

    /** The picker answered: the file is checked (type and size, then its bytes) before the sheet opens. */
    fun pick(picked: PickedFile) {
        val current = state.value
        if (current.adding) return
        val allowed = backend.rights(communityId)?.manageEmoji
        if (allowed == null) {
            // Rights not read yet: the pick waits for them ([read]).
            waiting = picked
            state.update { it.copy(picking = true, pickError = null) }
            return
        }
        if (!allowed) return
        val mime = EmojiRules.type(picked.mimeType, picked.name)
        EmojiRules.fileProblem(mime, picked.sizeBytes)?.let { problem ->
            state.update { it.copy(pickError = problem, picking = false) }
            return
        }
        state.update { it.copy(picking = true, pickError = null) }
        pickJob?.cancel()
        pickJob = scope.launch {
            val (read, picture) = withContext(io) {
                val read = readPicked(picked, EmojiRules.FILE_PROBLEM, EmojiText.UNREADABLE)
                read to (read as? Read.Bytes)?.let { runCatching { decode(it.bytes) }.getOrNull() }
            }
            when (read) {
                is Read.Refused -> state.update { it.copy(picking = false, pickError = read.message) }
                is Read.Bytes -> {
                    val problem = EmojiRules.fileProblem(mime, read.bytes.size.toLong())
                    if (problem != null) {
                        state.update { it.copy(picking = false, pickError = problem) }
                    } else {
                        file = CheckedFile(picked.name, mime, read.bytes)
                        state.update {
                            it.copy(
                                picking = false,
                                draft = EmojiDraft(picked.name, read.bytes.size.toLong(), EmojiRules.nameFromFile(picked.name), picture = picture),
                                addError = null,
                            )
                        }
                    }
                }
            }
        }
    }

    /** The picked file couldn't even be looked at. */
    fun pickFailed() = state.update { it.copy(picking = false, pickError = EmojiText.UNREADABLE) }

    fun setName(name: String) = state.update { it.copy(draft = it.draft?.copy(name = name), addError = null) }

    /** Closes the sheet, unless its upload is on its way. */
    fun cancelAdd() {
        state.update {
            if (it.adding) return@update it
            file = null
            it.copy(draft = null, addError = null)
        }
    }

    fun submit() {
        var send: Pair<String, CheckedFile>? = null
        state.update {
            val draft = it.draft ?: return@update it
            val picked = file ?: return@update it
            if (it.adding) return@update it
            val tried = draft.copy(tried = true)
            if (EmojiRules.nameError(tried.name) != null) return@update it.copy(draft = tried)
            send = EmojiRules.shortcode(tried.name) to picked
            it.copy(draft = tried, adding = true, addError = null, uploading = null)
        }
        val (name, picked) = send ?: return
        scope.launch {
            val error = try {
                backend.addEmoji(communityId, name, picked)
                null
            } catch (failure: CoreException) {
                failureText(failure, EmojiText.ADD_FAILED)
            }
            if (error == null) file = null
            state.update {
                if (error == null) it.copy(adding = false, uploading = null, draft = null) else it.copy(adding = false, uploading = null, addError = error)
            }
            read()
        }
    }

    fun askDelete(emoji: EmojiItem) = state.update { if (it.deleting || !it.canManage) it else it.copy(confirmDelete = emoji, deleteError = null) }

    fun cancelDelete() = state.update { if (it.deleting) it else it.copy(confirmDelete = null, deleteError = null) }

    fun confirmDelete() {
        var target: EmojiItem? = null
        state.update {
            val emoji = it.confirmDelete
            if (it.deleting || emoji == null) return@update it
            target = emoji
            it.copy(deleting = true, deleteError = null)
        }
        val emoji = target ?: return
        scope.launch {
            val error = try {
                backend.deleteEmoji(communityId, emoji.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, EmojiText.DELETE_FAILED)
            }
            state.update {
                if (error == null) it.copy(deleting = false, confirmDelete = null) else it.copy(deleting = false, deleteError = error)
            }
            read()
        }
    }

    fun dispose() {
        pickJob?.cancel()
        waiting = null
        file = null
    }
}

// ----- Settings > Soundboard ---------------------------------------------------------------------------

/**
 * Plays a preview: one at a time, on this phone only, only when asked. [play] stops whatever was
 * playing first, and calls [onEnd] once when it ends (finished, stopped by the platform, or
 * failed: with why); [stop] ends it without calling back.
 *
 * [play] may be asked from any thread, and a Stop can land between the store's decision and the
 * player starting: the previewer asks [play]'s `stillWanted` on the thread that plays, right
 * before it starts, and plays nothing once it says no. [onStart] is called when the sound has
 * started, which the fetch and the player's preparing can put well after [play].
 */
interface SoundPreviewer {
    fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit = {}, onEnd: (error: String?) -> Unit)
    fun stop()
}

/**
 * Settings > Soundboard: the list with a Play for each, a picked clip checked against the
 * server's rules (type, size, then its length) then named in a sheet and uploaded, and Delete
 * after a question. Lives in [CoreStore] while the page is on the stack.
 */
class SoundboardAdminStore(
    val communityId: String,
    private val backend: CommunityAssetsBackend,
    private val scope: CoroutineScope,
    private val previewer: SoundPreviewer,
    /** A clip's length in ms, or null when it can't be read (the server judges then). */
    private val durationMs: (ByteArray) -> Long? = { null },
    private val io: CoroutineDispatcher = Dispatchers.IO,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(SoundboardModel())
    private var file: CheckedFile? = null
    private var pickJob: Job? = null
    /** A pick that came before the rights did (a restored process, the picker in front): kept for them. */
    private var waiting: PickedFile? = null
    private var previewJob: Job? = null
    /** Each preview's number: an old one's end doesn't touch a newer one. */
    private val previewSeq = AtomicInteger()

    val model: StateFlow<SoundboardModel> = state

    fun read() {
        synchronized(readLock) {
            val sounds = backend.sounds(communityId)
            val rights = backend.rights(communityId)
            val current = state.value
            val uploading = if (current.adding) backend.soundUpload(communityId) else null
            val lostAdd = rights != null && !rights.createSound
            val lostDelete = rights != null && !rights.deleteSound
            val waited = waiting.takeIf { rights != null }
            if (waited != null) waiting = null
            // The right to add went: an idle sheet closes (its clip stops); an upload on its way still ends.
            val dropSheet = lostAdd && !current.adding
            if (dropSheet) {
                file = null
                pickJob?.cancel()
            }
            // A sound the list no longer has stops playing, and so does a closed sheet's clip.
            val playing = current.playing
            val gone = when {
                playing == null -> false
                playing == SoundText.PICKED -> dropSheet
                else -> sounds is Load.Ready && sounds.value.none { it.id == playing }
            }
            if (gone) stopPreview()
            state.update {
                it.copy(
                    sounds = sounds,
                    canAdd = rights?.createSound ?: it.canAdd,
                    canDelete = rights?.deleteSound ?: it.canDelete,
                    uploading = if (it.adding) uploading ?: it.uploading else null,
                    draft = if (dropSheet && !it.adding) null else it.draft,
                    picking = if (lostAdd) false else it.picking,
                    pickError = if (lostAdd) waited?.let { SoundText.NOT_ALLOWED } else it.pickError,
                    confirmDelete = if (lostDelete && !it.deleting) null else it.confirmDelete,
                    deleteError = if (lostDelete && !it.deleting) null else it.deleteError,
                )
            }
            // The rights came, with the right: the waiting pick goes on.
            if (waited != null && rights?.createSound == true) pick(waited)
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.Soundboard && it.communityId == communityId) ||
                (it is ViewKey.CommunitySettings && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /**
     * The picker answered with a URI: [open] (the content resolver's metadata query) runs here, in
     * the store's scope, so a rotation while it runs doesn't lose the pick.
     */
    fun pickFrom(open: () -> PickedFile) {
        if (state.value.adding) return
        state.update { it.copy(picking = true, pickError = null) }
        pickJob?.cancel()
        pickJob = scope.launch {
            val picked = withContext(io) { runCatching(open).getOrNull() }
            if (picked == null) pickFailed() else pick(picked)
        }
    }

    /** The picker answered: type and size, then its bytes and length, before the sheet opens. */
    fun pick(picked: PickedFile) {
        val current = state.value
        if (current.adding) return
        val allowed = backend.rights(communityId)?.createSound
        if (allowed == null) {
            // Rights not read yet: the pick waits for them ([read]).
            waiting = picked
            state.update { it.copy(picking = true, pickError = null) }
            return
        }
        if (!allowed) return
        val mime = SoundRules.type(picked.mimeType, picked.name)
        SoundRules.fileProblem(mime, picked.sizeBytes)?.let { problem ->
            state.update { it.copy(pickError = problem, picking = false) }
            return
        }
        state.update { it.copy(picking = true, pickError = null) }
        pickJob?.cancel()
        pickJob = scope.launch {
            val (read, length) = withContext(io) {
                val read = readPicked(picked, SoundRules.TOO_LARGE, SoundText.UNREADABLE)
                read to (read as? Read.Bytes)?.let { runCatching { durationMs(it.bytes) }.getOrNull() }
            }
            val problem = when (read) {
                is Read.Refused -> read.message
                is Read.Bytes -> SoundRules.fileProblem(mime, read.bytes.size.toLong()) ?: SoundRules.TOO_LONG.takeIf { SoundRules.tooLong(length) }
            }
            if (problem != null || read !is Read.Bytes) {
                state.update { it.copy(picking = false, pickError = problem) }
                return@launch
            }
            // A new clip: whatever played stops (the old picked one among them).
            stopPreview()
            file = CheckedFile(picked.name, mime, read.bytes)
            state.update {
                it.copy(picking = false, draft = SoundDraftModel(picked.name, read.bytes.size.toLong(), SoundRules.nameFromFile(picked.name)), addError = null)
            }
        }
    }

    fun pickFailed() = state.update { it.copy(picking = false, pickError = SoundText.UNREADABLE) }

    fun setName(name: String) = state.update { it.copy(draft = it.draft?.copy(name = name), addError = null) }

    fun setEmoji(emoji: String) = state.update { it.copy(draft = it.draft?.copy(emoji = emoji), addError = null) }

    fun cancelAdd() {
        var closed = false
        state.update {
            if (it.adding) return@update it
            closed = true
            it.copy(draft = null, addError = null)
        }
        if (!closed) return
        file = null
        if (state.value.playing == SoundText.PICKED) stopPreview()
    }

    fun submit() {
        var send: Triple<String, String?, CheckedFile>? = null
        state.update {
            val draft = it.draft ?: return@update it
            val picked = file ?: return@update it
            if (it.adding) return@update it
            val tried = draft.copy(tried = true)
            if (tried.nameError != null || tried.emojiError != null) return@update it.copy(draft = tried)
            send = Triple(tried.name.trim(), tried.emoji.trim().ifEmpty { null }, picked)
            it.copy(draft = tried, adding = true, addError = null, uploading = null)
        }
        val (name, emoji, picked) = send ?: return
        scope.launch {
            val error = try {
                backend.addSound(communityId, name, emoji, picked)
                null
            } catch (failure: CoreException) {
                failureText(failure, SoundText.ADD_FAILED)
            }
            if (error == null) {
                file = null
                if (state.value.playing == SoundText.PICKED) stopPreview()
            }
            state.update {
                if (error == null) it.copy(adding = false, uploading = null, draft = null) else it.copy(adding = false, uploading = null, addError = error)
            }
            read()
        }
    }

    /** Play or Stop: [key] is a sound's id, or [SoundText.PICKED] for the sheet's clip. Only ever on a tap. */
    fun preview(key: String) {
        if (state.value.playing == key) {
            stopPreview()
            return
        }
        // The picked clip's bytes are here; a listed sound's are fetched.
        val picked = if (key == SoundText.PICKED) file?.bytes ?: return else null
        val fileId = if (picked == null) {
            (state.value.sounds as? Load.Ready)?.value?.firstOrNull { it.id == key }?.fileId ?: return
        } else {
            null
        }
        stopPlaying()
        val seq = previewSeq.incrementAndGet()
        state.update { it.copy(playing = key, previewError = null) }
        previewJob = scope.launch {
            val bytes = try {
                picked ?: backend.file(fileId!!)
            } catch (failure: CoreException) {
                finished(seq, failureText(failure, SoundText.PLAY_FAILED))
                return@launch
            }
            // Asked again where the player starts: a Stop after this line still wins.
            val wanted = { seq == previewSeq.get() }
            if (!wanted()) return@launch
            previewer.play(bytes, wanted) { error -> finished(seq, error) }
        }
    }

    private fun finished(seq: Int, error: String?) {
        if (seq != previewSeq.get()) return
        state.update { it.copy(playing = null, previewError = error) }
    }

    /** Ends a preview, if one plays: the page left, the app went to the background, a new one started. */
    fun stopPreview() {
        stopPlaying()
        state.update { if (it.playing == null) it else it.copy(playing = null) }
    }

    private fun stopPlaying() {
        previewSeq.incrementAndGet()
        previewJob?.cancel()
        previewJob = null
        previewer.stop()
    }

    fun askDelete(sound: SoundItem) = state.update { if (it.deleting || !it.canDelete) it else it.copy(confirmDelete = sound, deleteError = null) }

    fun cancelDelete() = state.update { if (it.deleting) it else it.copy(confirmDelete = null, deleteError = null) }

    fun confirmDelete() {
        var target: SoundItem? = null
        state.update {
            val sound = it.confirmDelete
            if (it.deleting || sound == null) return@update it
            target = sound
            it.copy(deleting = true, deleteError = null)
        }
        val sound = target ?: return
        if (state.value.playing == sound.id) stopPreview()
        scope.launch {
            val error = try {
                backend.deleteSound(communityId, sound.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, SoundText.DELETE_FAILED)
            }
            state.update {
                if (error == null) it.copy(deleting = false, confirmDelete = null) else it.copy(deleting = false, deleteError = error)
            }
            read()
        }
    }

    fun dispose() {
        pickJob?.cancel()
        waiting = null
        stopPreview()
        file = null
    }
}

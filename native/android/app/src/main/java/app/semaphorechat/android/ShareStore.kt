// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.delay
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.DmItem
import app.semaphorechat.android.screens.ShareRow
import app.semaphorechat.android.screens.ShareRowLook
import app.semaphorechat.android.screens.ShareSection
import app.semaphorechat.android.screens.ShareTarget
import app.semaphorechat.android.screens.ShareText
import app.semaphorechat.android.screens.fileSizeText
import app.semaphorechat.android.kit.chat.displayName
import java.io.File
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import uniffi.semaphore.fileTooLarge
import kotlinx.coroutines.withTimeoutOrNull

/**
 * A share waiting for its conversation: the [text], the files' [names] (for the summary), how
 * many of [total] are [copied] while [copying], the copies ready to attach ([files]), why some or
 * all couldn't be taken ([problem]), and the direct-share conversation ([shortcutId]) if one was
 * picked in the system's sheet.
 */
data class PendingShare(
    val id: Long,
    val text: String?,
    val names: List<String>,
    val total: Int,
    val copied: Int = 0,
    val copying: Boolean = false,
    val files: List<SharedFile> = emptyList(),
    val problem: String? = null,
    val shortcutId: String? = null,
)

/**
 * The share another app sent (#1178), process-wide: it is copied in at once, whether or not the
 * app is signed in (the sender's grant ends with the receiving activity, and the sign-in can take
 * minutes), and held until a conversation is picked ([take]), the picker is closed ([cancel]) or
 * the session ends ([dropAll]). A newer share replaces an older one, whose copies are deleted.
 */
class ShareStore(
    private val scope: CoroutineScope,
    /** Where the copies go: the app's own cache, wiped at each process start. */
    private val dir: File,
    /** One URI's name, size, type and stream (the content resolver's, or a test's). */
    private val resolve: (Uri, String?) -> ShareSource,
    private val copierFor: (perFileLimit: Long, dir: File) -> ShareCopier = { limit, into -> ShareCopier(into, limit) },
    /** Camera captures (cache/capture): swept with the share's copies when the session ends. */
    private val captureDir: File? = null,
    /** The composers' copies ([outgoingDir]): all the ending session's. */
    private val outgoing: File? = null,
    /** A provider's query that takes longer is given up on (it can't be interrupted: left behind). */
    private val resolveTimeoutMs: Long = SHARE_STALL_MS,
    /** The whole share, queries and copies: a provider that trickles never holds it longer. */
    private val deadlineMs: Long = SHARE_DEADLINE_MS,
    private val readers: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.IO),
) {
    private val state = MutableStateFlow<PendingShare?>(null)
    private val ids = AtomicLong()
    private var job: Job? = null

    val pending: StateFlow<PendingShare?> = state

    /**
     * A share arrived: its files are copied into a folder of their own, each at most
     * [perFileLimit] bytes (the server's limit when known, capped for this phone). A text-only
     * share copies nothing and checks no storage.
     */
    fun receive(request: ShareRequest, perFileLimit: Long) {
        val id = ids.incrementAndGet()
        val folder = File(dir, id.toString())
        val problems = buildList {
            if (request.tooMany) add("Maximum ${ComposerCaps.MAX_FILES} files per message")
            if (request.refused > 0) add(refusedText(request.refused))
        }
        val first = PendingShare(
            id = id,
            text = request.text,
            names = emptyList(),
            total = request.streams.size,
            copying = request.streams.isNotEmpty(),
            problem = problems.firstOrNull(),
            shortcutId = request.shortcutId,
        )
        val older = synchronized(this) {
            val previous = job
            job = null
            previous
        }
        older?.cancel()
        discard(state.getAndSet(first))
        if (request.streams.isEmpty()) return
        val started = scope.launch(Dispatchers.IO) {
            val finished = withTimeoutOrNull(deadlineMs) {
                val sources = request.streams.map { uri -> resolveOrNamed(uri, request.typeHint) }
                state.update { if (it?.id == id) it.copy(names = sources.map(ShareSource::name)) else it }
                val result = copierFor(perFileLimit, folder).copy(sources) { done ->
                    state.update { if (it?.id == id) it.copy(copied = done) else it }
                }
                sources to result
            }
            val sources = finished?.first.orEmpty()
            // Out of time: the copier deleted what it had copied; nothing is attached.
            val result = finished?.second ?: ShareCopyResult(emptyList(), emptyList())
            if (finished == null) AppLog.w(TAG, "share not taken: ${ShareFailure.Stalled}")
            AppLog.d(
                TAG,
                "share copy outcome copied=${result.files.size} failed=${result.failures.size} total=${sources.size} timed_out=${finished == null} kinds=${result.failures.map { it.second.name }.distinct().joinToString(",").ifEmpty { "none" }}",
            )
            val problem = problems.firstOrNull()
                ?: (if (finished == null) SHARE_TIMED_OUT else null)
                ?: failureText(result.failures, perFileLimit)
            var stale = false
            state.update {
                if (it?.id != id) {
                    stale = true
                    it
                } else {
                    it.copy(copying = false, copied = maxOf(sources.size, it.copied), files = result.files, problem = problem)
                }
            }
            // Replaced or cancelled while it copied: its copies are no one's.
            if (stale) folder.deleteRecursively()
        }
        synchronized(this) { job = started }
    }

    /**
     * The share for the conversation just picked, once its files are copied; the files are then
     * the composer's (they're deleted once sent or taken off the tray). Null while copying.
     */
    fun take(): PendingShare? {
        val current = state.value ?: return null
        if (current.copying) return null
        return if (state.compareAndSet(current, null)) current else null
    }

    /**
     * [uri]'s name, size, type and stream, or a "file" that can't be read when the provider refuses
     * the query or doesn't answer within [resolveTimeoutMs] (that call is left behind on [readers]).
     */
    private suspend fun resolveOrNamed(uri: Uri, typeHint: String?): ShareSource {
        val unreadable = ShareSource("file", null, "application/octet-stream") { null }
        val query = readers.async { runCatching { resolve(uri, typeHint) }.getOrNull() }
        return withTimeoutOrNull(resolveTimeoutMs) { query.await() } ?: unreadable
    }

    /** The picker was closed: the share and its copies go. */
    fun cancel() {
        synchronized(this) { job.also { job = null } }?.cancel()
        discard(state.getAndSet(null))
    }

    /** The session ended: the share and every copy, attached or not (the composers went with it). */
    fun dropAll() {
        cancel()
        ShareCopier.sweep(dir)
        captureDir?.let(ShareCopier::sweep)
        outgoing?.let(ShareCopier::sweep)
    }

    private fun discard(share: PendingShare?) {
        share ?: return
        share.files.forEach { it.file.delete() }
        File(dir, share.id.toString()).deleteRecursively()
    }

    private fun <T> MutableStateFlow<T>.getAndSet(value: T): T {
        while (true) {
            val current = this.value
            if (compareAndSet(current, value)) return current
        }
    }

    companion object {
        private val store = AtomicReferenceHolder()

        private const val TAG = "SemaphoreShare"

        /** A new process's state, for the sweep's test. */
        internal fun forgetForTest() = store.clear()

        /**
         * The process's store. The first time, an older process's share copies and composers'
         * copies are wiped, and its camera captures over a day old. No composer of this process
         * exists before the first call ([SemaphoreHost] makes it).
         */
        fun get(context: Context): ShareStore = store.get {
            val app = context.applicationContext
            val dir = File(app.cacheDir, "share")
            val captures = captureDir(app)
            ShareCopier.sweep(dir)
            // A killed process's camera capture may still be on its way to its conversation
            // (SavedPlace brings the screen back): only old ones go. A session's end takes all.
            ShareCopier.sweepOlderThan(captures, CAPTURE_MAX_AGE_MS)
            val outgoing = outgoingDir(app)
            ShareCopier.sweep(outgoing)
            ShareStore(
                CoroutineScope(SupervisorJob() + Dispatchers.IO),
                dir,
                contentSource(app.contentResolver),
                captureDir = captures,
                outgoing = outgoing,
            )
        }
    }
}

private class AtomicReferenceHolder {
    private var value: ShareStore? = null

    @Synchronized
    fun get(create: () -> ShareStore): ShareStore = value ?: create().also { value = it }

    @Synchronized
    fun clear() {
        value = null
    }
}

/** The private copies of picked, shared and captured files, until sent or dropped. */
fun outgoingDir(context: Context): File = File(context.cacheDir, "outgoing")

/** The whole share (queries and copies) is given up on after this long. */
const val SHARE_DEADLINE_MS = 10L * 60 * 1000

/** What the picker says while a large share waits for the server's limit, and when it gave up. */
const val SHARE_CONNECTING = "Connecting to the server\u2026"
const val SHARE_NOT_CONNECTED = "Couldn't reach the server. Try again in a moment."

/** What the picker says when the share ran out of time. */
const val SHARE_TIMED_OUT = "Couldn't read the shared files in time"

/** "1 file couldn't be shared from there" and the like: files refused for their address. */
fun refusedText(count: Int): String = if (count == 1) "1 file can't be shared from there" else "$count files can't be shared from there"

/** The first failure in words, and how many more there were; null with none. */
fun failureText(failures: List<Pair<String, ShareFailure>>, perFileLimit: Long): String? {
    val (name, why) = failures.firstOrNull() ?: return null
    val shown = displayName(name)
    val first = when (why) {
        ShareFailure.Unreadable, ShareFailure.Stalled -> "Couldn't read \"$shown\""
        ShareFailure.TooLarge -> fileTooLarge(shown, fileSizeText(perFileLimit))
        ShareFailure.TotalTooLarge -> "These files are too large to share at once (max ${fileSizeText(SHARE_TOTAL_BYTES)})"
        ShareFailure.NoSpace -> "Not enough free space on this phone for \"$shown\""
    }
    val more = failures.size - 1
    return if (more > 0) "$first and $more more" else first
}

/** Reads one URI with the content resolver: its name, size and type made safe, its stream on demand. */
fun contentSource(resolver: ContentResolver): (Uri, String?) -> ShareSource = { uri, hint ->
    var rawName: String? = null
    var size: Long? = null
    try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameAt = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeAt = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (nameAt >= 0 && !cursor.isNull(nameAt)) rawName = cursor.getString(nameAt)
                if (sizeAt >= 0 && !cursor.isNull(sizeAt)) size = cursor.getLong(sizeAt).takeIf { it >= 0 }
            }
        }
    } catch (_: RuntimeException) {
        // A provider that refuses the query can still serve the stream; the name falls back.
    }
    val providerType = runCatching { resolver.getType(uri) }.getOrNull()
    val mime = safeMimeType(providerType, hint, rawName) { MimeTypeMap.getSingleton().getMimeTypeFromExtension(it) }
    val name = safeFileName(rawName, mime) { MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
    ShareSource(name, size, mime) { resolver.openInputStream(uri) }
}

/** The conversations opened last, newest first, as [ShareTarget.key]s: the picker's Recent. */
interface RecentConversations {
    val keys: StateFlow<List<String>>

    fun opened(key: String)

    fun clear()

    /** In memory only (tests, and a store with nowhere to write). */
    open class InMemory(initial: List<String> = emptyList()) : RecentConversations {
        protected val state = MutableStateFlow(initial)
        override val keys: StateFlow<List<String>> = state

        override fun opened(key: String) {
            state.update { recentWith(it, key) }
            saved(state.value)
        }

        override fun clear() {
            state.value = emptyList()
            saved(emptyList())
        }

        protected open fun saved(keys: List<String>) = Unit
    }

    companion object {
        /** How many the list keeps. */
        const val SIZE = 8
    }
}

/** [list] with [key] moved (or added) to the front, at most [RecentConversations.SIZE] long. */
fun recentWith(list: List<String>, key: String): List<String> =
    (listOf(key) + list.filter { it != key }).take(RecentConversations.SIZE)

/** The recent list in a file in the app's own storage (ids only); cleared at sign-out. */
class FileRecentConversations(private val file: File) : RecentConversations.InMemory(read(file)) {
    override fun saved(keys: List<String>) {
        runCatching {
            if (keys.isEmpty()) file.delete() else file.writeText(keys.joinToString("\n"))
        }
    }

    private companion object {
        fun read(file: File): List<String> = runCatching {
            if (!file.exists()) emptyList() else file.readLines().filter { ShareTarget.fromKey(it) != null }.distinct().take(RecentConversations.SIZE)
        }.getOrDefault(emptyList())
    }
}

/**
 * The picker's sections: Recent (the [recent] keys this account still has), then Direct messages
 * newest first, then each community's text channels; or, with a [query], every match by name
 * (case ignored), Recent left out. Empty sections are left out.
 */
fun shareSections(
    query: String,
    dms: List<DmItem>,
    communities: List<CommunitySummary>,
    channels: Map<String, CommunityChannels?>,
    recent: List<String>,
): List<ShareSection> {
    val needle = query.trim()
    fun matches(name: String) = needle.isEmpty() || name.contains(needle, ignoreCase = true)
    val dmRows = dms.sortedByDescending { it.atMs ?: Long.MIN_VALUE }.map { dm ->
        val person = dm.people.singleOrNull()
        val look = if (dm.isGroup || person == null) ShareRowLook.Group else ShareRowLook.Person(person.id, person.avatarFileId)
        ShareRow(ShareTarget.Dm(dm.id), dm.name, look)
    }
    val channelSections = communities.mapNotNull { community ->
        val rows = channels[community.id]?.text.orEmpty().map { channel ->
            ShareRow(ShareTarget.Channel(community.id, channel.id), channel.name, ShareRowLook.Channel(channel.icon), community.name)
        }
        rows.takeIf { it.isNotEmpty() }?.let { community to it }
    }
    val byKey = (dmRows + channelSections.flatMap { it.second }).associateBy { it.target.key }
    val sections = mutableListOf<ShareSection>()
    if (needle.isEmpty()) {
        val recentRows = recent.mapNotNull { byKey[it] }
        if (recentRows.isNotEmpty()) sections += ShareSection(ShareText.RECENT, recentRows)
    }
    dmRows.filter { matches(it.name) }.takeIf { it.isNotEmpty() }?.let { sections += ShareSection(ShareText.DIRECT_MESSAGES, it) }
    channelSections.forEach { (community, rows) ->
        // Under its community's heading a row needs no second line naming it.
        rows.filter { matches(it.name) }.map { it.copy(detail = null) }.takeIf { it.isNotEmpty() }?.let {
            sections += ShareSection(community.name, it)
        }
    }
    return sections
}

/** How long a picked conversation waits for the server to say its upload limit. */
const val SERVER_LIMIT_WAIT_MS = 15_000L

/**
 * The limit to attach a share's [files] under: the server's once [known] says it, or the fallback
 * when that takes them all. A larger file waits up to [waitMs] for the server (a cold start: the
 * share arrives before the probe answers); null when it still hasn't said, and the share stays.
 */
suspend fun shareLimit(files: List<SharedFile>, known: () -> Long?, waitMs: Long = SERVER_LIMIT_WAIT_MS, pollMs: Long = 200L): Long? =
    known()
        ?: if (files.all { it.file.length() <= ComposerCaps.MAX_FILE_BYTES }) {
            ComposerCaps.MAX_FILE_BYTES
        } else {
            withTimeoutOrNull(waitMs) {
                var limit = known()
                while (limit == null) {
                    delay(pollMs)
                    limit = known()
                }
                limit
            }
        }

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.chat.ReceivedContent
import app.semaphorechat.android.screens.BlockedDmText
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.ComposerMode
import app.semaphorechat.android.screens.ComposerModel
import app.semaphorechat.android.screens.MentionSuggestion
import app.semaphorechat.android.screens.PickedFileModel
import app.semaphorechat.android.screens.PreparingModel
import app.semaphorechat.android.screens.SuggestionKind
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelPermissions
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.DraftMention
import uniffi.semaphore.FileBody
import uniffi.semaphore.MentionCandidate
import uniffi.semaphore.MentionKind
import uniffi.semaphore.MessageLink
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.OutgoingFile
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.mentionSuggestionText

/**
 * "Started typing" goes out at most this often while keys arrive: the web's `TYPING_DEBOUNCE_MS`
 * and desktop's `TYPING_EVERY`.
 */
const val TYPING_EVERY_MS = 3_000L

/**
 * "Stopped typing" goes out once keys have stopped arriving this long: the web's `TYPING_IDLE_MS`.
 * Every keystroke starts the countdown again.
 */
const val TYPING_IDLE_MS = 5_000L

/**
 * After an edit is saved, Send ignores taps this long (Android's double-tap timeout): the field
 * holds the draft put aside for the edit by then, and a second tap on Save mustn't send it.
 */
const val SAVE_QUIET_MS = 300L

/** How many listed candidates a composer remembers for names typed out in full. */
private const val SEEN_MAX = 500

/** How many sent pictures a composer remembers the copies of. */
private const val PICTURES_KEPT = 32

/** At most this many suggestions are listed; the list shows [ComposerCaps.SUGGESTIONS_SHOWN] then scrolls. */
const val SUGGESTIONS_MAX = 25

/** How often a copy's progress is shown: every hundredth of the file, and at least this far apart. */
private const val PREPARING_STEP_BYTES = 256L * 1024

/** Where a provider's blocking calls are left when they don't return. */
private val readers = CoroutineScope(SupervisorJob() + Dispatchers.IO)

/** The composer's problem line when something pasted or sent by the keyboard isn't a picture. */
const val ONLY_PICTURES = "Only pictures can be pasted here"

/** The composer's problem line when a picture is pasted into an open edit, which takes no files. */
const val NO_PICTURES_IN_EDIT = "Pictures can't be added to an edit"

/** An address in a paste that may not be read, standing where its source would be. */
val REFUSED_SOURCE = ShareSource("file", null, "application/octet-stream") { null }

/**
 * How what is pasted or sent by the keyboard gets in: [sources] has one reader for each content URI,
 * run off the main thread, which answers [REFUSED_SOURCE] for one that may not be read; a sender
 * that doesn't say a file's type gets the paste's. The copies go into [dir].
 */
class ContentIntake(val dir: File, val sources: (List<Uri>, String?) -> List<() -> ShareSource>)

/** The composer's problem line after a picked GIF couldn't be sent (no pending row to retry from). */
const val GIF_NOT_SENT = "Couldn't send the GIF"

// ---- The composer's text rules, in UTF-16 units (Kotlin's), with the byte offsets core wants. ----

/** A mention being typed: `@sa` or `#de` with the caret at its end. [start] is at the `@` or `#`. */
data class TypedMention(val trigger: Char, val query: String, val start: Int, val end: Int)

/** `[\w-]` as the web's `\w` is: ASCII only, so any other character ends a name. */
private fun isNameChar(c: Char): Boolean =
    c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == '_' || c == '-'

/**
 * The mention the caret at [cursor] is at the end of (core's `get_current_mention`, the web's
 * `getCurrentMention`): back from the caret over name characters to an `@` or `#`.
 */
fun currentMention(text: String, cursor: Int): TypedMention? {
    if (cursor < 0 || cursor > text.length) return null
    var start = cursor
    while (start > 0) {
        val c = text[start - 1]
        when {
            c == '@' || c == '#' -> return TypedMention(c, text.substring(start, cursor), start - 1, cursor)
            isNameChar(c) -> start--
            else -> return null
        }
    }
    return null
}

/**
 * Replaces the mention being typed at [cursor] with [insertText] and a space (core's
 * `insert_mention`), or inserts them at the caret. Returns the text and the caret after the space.
 */
fun insertMention(text: String, cursor: Int, insertText: String): Pair<String, Int> {
    val at = cursor.coerceIn(0, text.length)
    // Never between the halves of a surrogate pair.
    val caret = if (at in 1 until text.length && text[at - 1].isHighSurrogate() && text[at].isLowSurrogate()) at - 1 else at
    val insert = (if (insertText.startsWith('@') || insertText.startsWith('#')) insertText else "@$insertText") + " "
    val typed = currentMention(text, caret)
    val from = typed?.start ?: caret
    val to = typed?.end ?: caret
    return (text.substring(0, from) + insert + text.substring(to)) to from + insert.length
}

/**
 * [text] with every unpaired surrogate replaced by U+FFFD. The FFI's encoder refuses malformed
 * UTF-16 (it throws), and a keyboard that deletes half an emoji, or a paste cut mid-pair, can leave
 * one, so anything sent goes through this first.
 */
fun wellFormed(text: String): String {
    if (text.none { it.isSurrogate() }) return text
    val out = StringBuilder(text.length)
    var i = 0
    while (i < text.length) {
        val c = text[i]
        when {
            c.isHighSurrogate() && i + 1 < text.length && text[i + 1].isLowSurrogate() -> {
                out.append(c).append(text[i + 1])
                i += 2
                continue
            }
            c.isSurrogate() -> out.append('\uFFFD')
            else -> out.append(c)
        }
        i++
    }
    return out.toString()
}

/**
 * How many UTF-8 bytes the first [index] UTF-16 units of [text] are, as core counts them: a
 * surrogate pair is 4 bytes. [text] is [wellFormed] (a lone surrogate counts 3, as the U+FFFD it
 * becomes). An [index] between a pair's halves counts up to the pair.
 */
fun utf8Offset(text: String, index: Int): Int {
    val end = index.coerceIn(0, text.length)
    var bytes = 0
    var i = 0
    while (i < end) {
        val c = text[i]
        when {
            c.isHighSurrogate() && i + 1 < text.length && text[i + 1].isLowSurrogate() -> {
                if (i + 1 >= end) return bytes
                bytes += 4
                i += 2
                continue
            }
            c.code < 0x80 -> bytes += 1
            c.code < 0x800 -> bytes += 2
            else -> bytes += 3
        }
        i++
    }
    return bytes
}

/** A mention found in outgoing text: UTF-16 [start] and [end], and what it names. */
data class FoundMention(val start: Int, val end: Int, val suggestion: MentionSuggestion)

/** A picked `:emoji:`: an edit's custom emoji is matched by its words at a word start. */
private fun isEmojiPick(pick: MentionSuggestion): Boolean =
    pick.kind == SuggestionKind.Emoji && pick.insertText.length >= 3 &&
        pick.insertText.startsWith(':') && pick.insertText.endsWith(':')

/**
 * The mentions in [text] (desktop's `resolve_mentions`): at each `@` or `#` that starts a token,
 * the longest picked insert text that is there whole, or else the token typed out in full if
 * [lookup] knows it (a member's `@username`, a `#channel`). Text changed after picking simply no
 * longer matches, so ranges aren't tracked through edits.
 */
fun findMentions(
    text: String,
    picked: List<MentionSuggestion>,
    lookup: (String) -> MentionSuggestion? = { null },
): List<FoundMention> {
    val found = mutableListOf<FoundMention>()
    var at = 0
    while (at < text.length) {
        val c = text[at]
        val sigil = c == '@' || c == '#'
        val boundary = at == 0 || !(isNameChar(text[at - 1]) || text[at - 1] == '.')
        // A picked `:emoji:` (an edit keeps the message's custom emoji) starts at a word start;
        // a pick's words inside a word are just that word's letters.
        val starts = if (sigil) {
            boundary
        } else {
            (at == 0 || !isNameChar(text[at - 1])) &&
                picked.any { isEmojiPick(it) && text.startsWith(it.insertText, at) }
        }
        if (!starts) {
            at++
            continue
        }
        val pick = picked
            .filter { pick ->
                (sigil || isEmojiPick(pick)) && pick.insertText.isNotEmpty() && text.startsWith(pick.insertText, at) &&
                    // A name must end where the pick does; a pick ending in `:` ends itself.
                    (!isNameChar(pick.insertText.last()) || text.getOrNull(at + pick.insertText.length)?.let(::isNameChar) != true)
            }
            .maxByOrNull { it.insertText.length }
        var end = at + 1
        while (end < text.length && isNameChar(text[end])) end++
        val typed = if (sigil && pick == null && end > at + 1) lookup(text.substring(at, end))?.takeIf { it.insertText == text.substring(at, end) } else null
        val mention = pick ?: typed
        if (mention != null) {
            found += FoundMention(at, at + mention.insertText.length, mention)
            at += mention.insertText.length
        } else {
            at = end
        }
    }
    return found
}

/**
 * The UTF-16 index of UTF-8 byte offset [byte] in [text] (the inverse of [utf8Offset]): core's
 * draft ranges are bytes. Null when [byte] is past the end or inside a character.
 */
fun utf16Index(text: String, byte: Int): Int? {
    if (byte < 0) return null
    var bytes = 0
    var i = 0
    while (i < text.length) {
        if (bytes == byte) return i
        if (bytes > byte) return null
        val c = text[i]
        when {
            c.isHighSurrogate() && i + 1 < text.length && text[i + 1].isLowSurrogate() -> {
                bytes += 4
                i += 2
                continue
            }
            c.code < 0x80 -> bytes += 1
            c.code < 0x800 -> bytes += 2
            else -> bytes += 3
        }
        i++
    }
    return if (bytes == byte) text.length else null
}

/**
 * The mentions of an edit's draft as the composer tracks them: each range of [text] with its id,
 * its words as the pick's insert text (so [findMentions] finds it again where it is left whole).
 */
fun editPicks(text: String, mentions: List<DraftMention>): List<MentionSuggestion> =
    mentions.mapNotNull { mention ->
        val start = utf16Index(text, mention.start.toInt()) ?: return@mapNotNull null
        val end = utf16Index(text, mention.end.toInt()) ?: return@mapNotNull null
        if (end <= start) return@mapNotNull null
        val words = text.substring(start, end)
        MentionSuggestion(suggestionKind(mention.kind), mention.id, words, words)
    }.distinct()

/** The first line of a replied message's words, for the reply bar. */
fun replyLine(text: String): String = text.lineSequence().firstOrNull { it.isNotBlank() }?.trim().orEmpty()

/** The mentions of [text] as core takes them: byte ranges into the UTF-8 text. */
fun draftMentions(
    text: String,
    picked: List<MentionSuggestion>,
    lookup: (String) -> MentionSuggestion? = { null },
): List<DraftMention> =
    findMentions(text, picked, lookup).map { found ->
        DraftMention(
            start = utf8Offset(text, found.start).toUInt(),
            end = utf8Offset(text, found.end).toUInt(),
            kind = when (found.suggestion.kind) {
                SuggestionKind.User -> MentionKind.USER
                SuggestionKind.Special -> MentionKind.SPECIAL
                SuggestionKind.Alias -> MentionKind.ALIAS
                SuggestionKind.Channel -> MentionKind.CHANNEL
                SuggestionKind.Community -> MentionKind.COMMUNITY
                SuggestionKind.Emoji -> MentionKind.EMOJI
            },
            id = found.suggestion.id,
        )
    }

fun suggestionKind(kind: MentionKind): SuggestionKind = when (kind) {
    MentionKind.USER -> SuggestionKind.User
    MentionKind.SPECIAL -> SuggestionKind.Special
    MentionKind.ALIAS -> SuggestionKind.Alias
    MentionKind.CHANNEL -> SuggestionKind.Channel
    MentionKind.COMMUNITY -> SuggestionKind.Community
    MentionKind.EMOJI -> SuggestionKind.Emoji
}

fun suggestionOf(candidate: MentionCandidate): MentionSuggestion {
    val kind = suggestionKind(candidate.kind)
    // Core's words for the row, as desktop's list reads. A channel is its name beside the `#` icon.
    val text = if (kind == SuggestionKind.Channel) null else mentionSuggestionText(candidate)
    return MentionSuggestion(
        kind = kind,
        id = candidate.id,
        label = text?.name ?: candidate.label,
        insertText = candidate.insertText,
        avatarFileId = candidate.avatarFileId,
        detail = text?.detail,
    )
}

/** `formatTimeLeft`: "42 s", "12 min", "2 h 5 min". Rounded up, so it never reads "0". */
fun timeLeftText(leftMs: Long): String {
    val seconds = ((leftMs.coerceAtLeast(0) + 999) / 1000).coerceAtLeast(1)
    if (seconds < 60) return "$seconds s"
    val minutes = (seconds + 59) / 60
    if (minutes < 60) return "$minutes min"
    val hours = minutes / 60
    val rest = minutes % 60
    return if (rest == 0L) "$hours h" else "$hours h $rest min"
}

/** "Moderator, Admin and Owner". */
fun roleList(roles: List<String>): String = when (roles.size) {
    0 -> ""
    1 -> roles[0]
    else -> roles.dropLast(1).joinToString(", ") + " and " + roles.last()
}

/**
 * Whether the reader may post here (desktop's `availability_for`, the web's
 * `useComposerAvailability`): a timeout still running wins, then no post permission (read-only
 * when some roles can post). Permissions not known yet leave the composer open.
 */
fun composerAccess(permissions: ChannelPermissions?, channelName: String, nowMs: Long): ComposerAccess {
    permissions ?: return ComposerAccess.Open
    val until = permissions.timedOutUntilMs
    if (until != null && until > nowMs) {
        return ComposerAccess.Blocked("Timed out, ${timeLeftText(until - nowMs)} left", BlockedKind.TimedOut)
    }
    if (!permissions.post) {
        val where = if (channelName.isEmpty()) "this channel" else "#$channelName"
        return if (permissions.postingRoleNames.isEmpty()) {
            ComposerAccess.Blocked("You can't send messages in $where", BlockedKind.NoPermission)
        } else {
            val subject = if (channelName.isEmpty()) "This channel" else "#$channelName"
            ComposerAccess.Blocked("$subject is read-only. Only ${roleList(permissions.postingRoleNames)} can post.", BlockedKind.ReadOnly)
        }
    }
    return ComposerAccess.Open
}

/**
 * One conversation's composer: its unsent draft (kept in memory while the app runs, per conversation), the
 * mention suggestions for what is being typed, typing signals out, and sending. Send sends a new
 * message, or one replying to a message ([reply], kept with the draft), or saves an edit of the
 * reader's own message ([startEdit]): the draft is put aside while the edit is open and comes back
 * when it ends, files and reply included. CoreStore holds
 * one per conversation and calls [refresh] from its collector after each burst of core's events,
 * and [mentionablesChanged] when core says the community's mention candidates changed.
 */
class ComposerStore(
    val conversation: Conversation,
    /** The channel's community; null in a direct message, which has no mentions to suggest. */
    private val communityId: String?,
    /** The channel; null in a direct message, where anyone in it may post and attach. */
    private val channelId: String?,
    private val core: SemaphoreCoreInterface,
    private val scope: CoroutineScope,
    /** A saved edit was refused (core put the message back): the chat says so. */
    /** A save was refused: the reason in words fit to show, or null for the generic line. */
    private val onEditFailed: (String?) -> Unit = {},
    /** Copies a picked file in, given its limit and the folder; a test's fakes the disk. */
    private val copierFor: (limit: Long, dir: File) -> ShareCopier = { limit, dir -> pickCopier(limit, dir) },
    /** Told of each send while it is being prepared. */
    private val sends: SendWatch = SendWatch.None,
    /** Reads pasted and keyboard pictures; null where there is no phone to read them from. */
    private val intake: ContentIntake? = null,
    /** Last, so a test's trailing lambda is the clock. */
    private val nowMs: () -> Long = System::currentTimeMillis,
) {
    /** The field's text and caret. Compose state, so the field it drives stays in step as keys arrive. */
    var draft by mutableStateOf(TextFieldValue())
        private set

    private val lock = Any()
    private val picked = mutableListOf<MentionSuggestion>()
    /** Files picked for the next message, in the tray's order. */
    private val files = mutableListOf<PickedFile>()
    private var fileProblem: String? = null
    /** Something joined the problem line while the composer wasn't on screen: the next pick keeps it. */
    private var problemUnseen = false
    /** The picks being copied in, and what the one in turn has come to. Under [lock]. */
    private val preparing = LinkedHashSet<Job>()
    /** What keeps each paste's read permission alive until its pictures are copied. Under [lock]. */
    private val holds = HashMap<Job, Any>()
    /** One instance, so the model that carries it stays equal. */
    private val onContent: ((ReceivedContent) -> Unit)? = intake?.let { { content -> receive(content) } }
    private var preparingNow: PreparingModel? = null
    /** One pick's files are copied at a time, so free space is checked against what is there. */
    private val copying = Mutex()
    private var canAttach = true
    private var channelName = ""
    private var query: String? = null
    private var access: ComposerAccess = ComposerAccess.Open
    private var slowmode: String? = null

    /** A 1:1 DM's partner the reader blocked, as last read (#1259); null otherwise. Under [lock]. */
    private var blockedPartner: BlockedKind.BlockedUser? = null
    private var blocksRead = false
    private var lastStartedMs: Long? = null
    /** Sends "stopped typing" once [TYPING_IDLE_MS] passes with no keystroke; null when none is counting. */
    private var typingIdle: Job? = null
    private var tick: Job? = null
    /** On screen with the app resumed: only then does a timeout count down. */
    private var shown = false
    private var closed = false
    /**
     * Every candidate listed while typing, by its insert text: a name typed out in full and sent at
     * once is still known when core's search for that exact name hasn't come back yet.
     */
    private val seen = LinkedHashMap<String, MentionSuggestion>()
    /** Normal, replying or editing. Under [lock]. */
    private var mode: ComposerMode = ComposerMode.Normal
    /** The edited message's words as it was opened: saving them unchanged sends nothing. */
    private var editOriginal = ""
    /**
     * Edits the server refused while the composer held something else, by message, the latest
     * last: each is offered back until it is saved again or discarded. Under [lock].
     */
    private val refused = LinkedHashMap<String, Refused>()
    /** The pictures of files sent from here, for their tiles while they go up: the latest [PICTURES_KEPT]. */
    private val sentPictures = LinkedHashMap<Triple<String, String, Long>, String>()
    /** What the composer held when the edit started, put back when it ends. */
    private var stash: Stash? = null
    /** Send ignores taps until then, just after an edit was saved. */
    private var quietUntilMs = 0L
    /**
     * The store changed the words or the caret itself (a send, a pick, a draft coming back), and the
     * field hasn't shown that yet ([fieldShows]). Compose takes in a value set from here only when it
     * next recomposes, and until then every change the field reports is made to the text from before:
     * the keyboard catching up with the last keystroke (a composing region, an autocorrection
     * committed) would put sent words back, or lose a draft that just returned. Every change from the
     * field is dropped meanwhile. It lasts one frame. Under [lock].
     */
    private var fieldStale = false
    /** The words and caret the field holds, as far as it has said. Under [lock]. */
    private var fieldHas = TextFieldValue()

    private class Refused(
        val messageId: String,
        /** The words as they were saved. */
        val text: String,
        val picked: List<MentionSuggestion>,
        /** The message's words, which the edit was made to. */
        val original: String,
        val allowBlank: Boolean,
    )

    private class Stash(
        val draft: TextFieldValue,
        val picked: List<MentionSuggestion>,
        val files: List<PickedFile>,
        var fileProblem: String?,
        val reply: ComposerMode.Replying?,
    )

    private val stateFlow = MutableStateFlow(ComposerModel(onContent = onContent))
    val state: StateFlow<ComposerModel> = stateFlow

    /** Typing signals, sent one after another in the order they were made. */
    private val typingOut = Channel<Boolean>(Channel.UNLIMITED)

    init {
        scope.launch {
            for (started in typingOut) {
                try {
                    core.sendTyping(conversation, started)
                } catch (_: CoreException) {
                    // Offline: the signal would be stale by the time the socket is back.
                }
            }
        }
        refresh()
    }

    /** The field changed: the text (a typing signal), the caret (the mention typed at it), or both. */
    fun onDraftChange(value: TextFieldValue) {
        synchronized(lock) {
            if (fieldStale) return
            fieldHas = value
        }
        setField(value, signal = true, typedInField = true)
    }

    /** The field has drawn [value]: once that is the draft, what the keyboard sends is made to it. */
    fun fieldShows(value: TextFieldValue) {
        if (value != draft) return
        synchronized(lock) {
            fieldStale = false
            fieldHas = value
        }
    }

    /**
     * The store is about to set [value]: what the field says is dropped until it has taken that in.
     * Not when it holds it already, as it would then never say so.
     */
    private fun expectShown(value: TextFieldValue) = synchronized(lock) {
        fieldStale = value.text != fieldHas.text || value.selection != fieldHas.selection
    }

    /**
     * Sets the field. [signal]: a change typed by the reader (an edit's text never signals typing).
     * [suggest] false leaves nothing to suggest: an edit opens with its message's words (which may
     * end in a mention) and its own picks, and closing one puts the draft back.
     */
    private fun setField(value: TextFieldValue, signal: Boolean, suggest: Boolean = true, typedInField: Boolean = false) {
        if (!typedInField) expectShown(value)
        val textChanged = value.text != draft.text
        draft = value
        if (signal && textChanged && synchronized(lock) { mode !is ComposerMode.Editing }) typed(value.text)
        synchronized(lock) {
            query = if (suggest && value.selection.collapsed) {
                currentMention(value.text, value.selection.end)?.let { value.text.substring(it.start, it.end) }
            } else {
                null
            }
            publish()
        }
    }

    private fun typed(text: String) {
        if (text.isEmpty()) {
            stopTyping()
            return
        }
        val now = nowMs()
        // Under the lock, as stopTyping sends: a start and the stop of a countdown that was already
        // due can never reach the sender in the wrong order.
        synchronized(lock) {
            val last = lastStartedMs
            if (last == null || now - last >= TYPING_EVERY_MS) {
                lastStartedMs = now
                typingOut.trySend(true)
            }
            // Every keystroke restarts the idle countdown, whether or not this one sent a start.
            typingIdle?.cancel()
            typingIdle = scope.launch {
                delay(TYPING_IDLE_MS)
                stopTyping()
            }
        }
    }

    /** Sends "stopped typing" once, if a start is outstanding, and ends the idle countdown. */
    private fun stopTyping(): Unit = synchronized(lock) {
        typingIdle?.cancel()
        typingIdle = null
        if (lastStartedMs != null) {
            lastStartedMs = null
            typingOut.trySend(false)
        }
    }

    /** A suggestion was tapped: its text replaces the mention typed, and it is recorded for sending. */
    fun pick(suggestion: MentionSuggestion) {
        val (text, caret) = insertMention(draft.text, draft.selection.end, suggestion.insertText)
        synchronized(lock) {
            if (picked.none { it == suggestion }) picked += suggestion
        }
        setField(TextFieldValue(text, TextRange(caret)), signal = true)
    }

    /**
     * Core's candidates for [query] here: a DM's or group's people, those who can see the
     * channel, or the community's. A thread in a direct message has none.
     */
    private fun candidates(query: String): List<MentionCandidate> {
        val dm = conversation as? Conversation.DirectMessage
        if (dm != null) return core.dmMentionCandidates(dm.id, query)
        val community = communityId ?: return emptyList()
        return if (channelId == null) core.mentionCandidates(community, query) else core.channelMentionCandidates(community, channelId, query)
    }

    /** A token typed out in full (`@sam`, `#design`): what core or the list while typing knows it as. */
    private fun lookup(token: String): MentionSuggestion? {
        val known = candidates(token).firstOrNull { it.insertText == token }?.let(::suggestionOf)
        val community = communityId ?: return known ?: synchronized(lock) { seen[token] }
        return known
            ?: synchronized(lock) { seen[token] }
            // A #channel: the community's text channels are loaded already, mentionables or not.
            ?: token.takeIf { it.startsWith('#') }?.let { name ->
                core.channels(community).firstOrNull { it.kind == ChannelKind.TEXT && "#${it.name}" == name }
                    ?.let { MentionSuggestion(SuggestionKind.Channel, it.id, it.name, name) }
            }
    }

    /**
     * Files were picked: they join the tray unless desktop's rules refuse the pick (attaching off
     * here, a file over the server's limit or this phone's, more than 10 in all), in which case
     * none of them do and the tray says why. [maxFileBytes] is the server's limit the picker read
     * with the file; when null it is read now ([shareReceiveLimit]: one not known refuses nothing).
     */
    fun attach(picks: List<PickedFile>, maxFileBytes: Long? = null) {
        if (picks.isEmpty()) return
        synchronized(lock) {
            // An edit can't add files (its attach button is hidden; a late pick is dropped).
            if (closed || mode is ComposerMode.Editing) {
                discard(picks)
                return
            }
            newPick()
            add(picks, maxFileBytes ?: shareReceiveLimit(core))
        }
    }

    /**
     * [picks] into the tray (the one put aside, while an edit is open) unless the rules refuse
     * them; else [problem], or nothing. Under [lock].
     */
    private fun add(picks: List<PickedFile>, limit: Long, problem: String? = null) {
        val held = stash.takeIf { mode is ComposerMode.Editing }
        val refused = attachProblem((held?.files ?: files).size, picks, canAttach, channelName, limit) {
            typeLimitNow(core, it.mimeType, limit)
        }
        if (refused != null) discard(picks)
        val added = if (refused == null) picks else emptyList()
        if (held != null) {
            stash = Stash(held.draft, held.picked, held.files + added, held.fileProblem, held.reply)
        } else {
            files += added
        }
        note(refused ?: problem)
        publish()
    }

    /**
     * [problem] on the tray's line (the one put aside, while an edit is open), after what is there:
     * only the reader's own pick, removal or send clears it. Under [lock].
     */
    private fun note(problem: String?) {
        if (problem == null) return
        fun joined(old: String?) = (old?.lines().orEmpty() + problem.lines()).distinct().joinToString("\n")
        val held = stash.takeIf { mode is ComposerMode.Editing }
        if (held != null) held.fileProblem = joined(held.fileProblem) else fileProblem = joined(fileProblem)
        if (!shown) problemUnseen = true
    }

    /** A new pick: a line the reader has seen goes; one that arrived while they were away stays. Under [lock]. */
    private fun newPick() {
        if (!problemUnseen) fileProblem = null
    }

    private fun discard(picks: List<PickedFile>) = picks.forEach { runCatching { it.discard() } }

    /**
     * Files were picked from another app: each is copied into [dir] as a stream, then joins the
     * tray as [attach] would have it. The limits are checked on what the picker says before
     * copying, and on the copy. Send waits meanwhile; [cancelPreparing] stops it. It runs on the
     * composer's own scope, so a rotation or leaving the screen doesn't stop it.
     */
    fun prepare(
        picks: List<() -> ShareSource>,
        dir: File,
        maxFileBytes: Long? = null,
        /** Refuse what isn't a picture (a paste, or the keyboard's). */
        picturesOnly: Boolean = false,
        /** Held until the copying is over: the picks can't be read once it is let go. */
        hold: Any? = null,
    ) {
        if (picks.isEmpty()) return
        val job = scope.launch(Dispatchers.IO, start = CoroutineStart.LAZY) {
            copying.withLock { copyIn(picks, dir, maxFileBytes, picturesOnly) }
        }
        synchronized(lock) {
            if (closed || mode is ComposerMode.Editing) {
                job.cancel()
                return
            }
            preparing += job
            if (hold != null) holds[job] = hold
            if (preparingNow == null) preparingNow = PreparingModel(null, 1, picks.size, 0, null)
            newPick()
            publish()
        }
        job.invokeOnCompletion {
            synchronized(lock) {
                holds.remove(job)
                if (preparing.remove(job)) {
                    if (preparing.isEmpty()) preparingNow = null
                    publish()
                }
            }
        }
        job.start()
    }

    /**
     * Pictures were pasted, dropped or sent by the keyboard into the field: they are copied in as
     * picked files are. An edit takes none, and says so.
     */
    private fun receive(content: ReceivedContent) {
        val intake = intake ?: return
        synchronized(lock) {
            if (closed) return
            if (mode is ComposerMode.Editing) {
                // Ending the edit restores the line put aside, so this one goes with it.
                fileProblem = NO_PICTURES_IN_EDIT
                publish()
                return
            }
        }
        // Before anything is asked about any of them: a paste can hold hundreds.
        if (content.uris.size > ComposerCaps.MAX_FILES) {
            synchronized(lock) {
                newPick()
                note(tooManyFiles())
                publish()
            }
            return
        }
        prepare(intake.sources(content.uris, content.mimeType), intake.dir, picturesOnly = true, hold = content.hold)
    }

    /** A paste's pictures are still being copied, and its read permission held (for the tests). */
    val holdingPaste: Boolean get() = synchronized(lock) { holds.isNotEmpty() }

    /**
     * The pictures among a paste's [sources]; the rest are said so on the problem line: an address
     * that may not be read, a file that can't be, and one that isn't a picture.
     */
    private suspend fun picturesOf(sources: List<ShareSource>): List<ShareSource> {
        val refused = sources.count { it === REFUSED_SOURCE }
        val (pictures, others) = sources.filter { it !== REFUSED_SOURCE }.partition { it.mimeType.startsWith("image/") }
        // A file nobody can name the type of may just be one that can't be read any more.
        val unreadable = others.filter { it.mimeType == "application/octet-stream" && !opens(it) }
        val problems = buildList {
            if (refused > 0) add(refusedText(refused))
            failureText(unreadable.map { it.name to ShareFailure.Unreadable }, 0)?.let(::add)
            if (others.size > unreadable.size) add(ONLY_PICTURES)
        }
        if (problems.isNotEmpty()) {
            val job = currentCoroutineContext().job
            synchronized(lock) {
                if (job.isActive) {
                    problems.forEach(::note)
                    publish()
                }
            }
        }
        return pictures
    }

    private suspend fun opens(source: ShareSource): Boolean {
        val opened = readers.async { runCatching { source.open()?.use { true } }.getOrNull() == true }
        return withTimeoutOrNull(SHARE_STALL_MS) { opened.await() } == true
    }

    /** Stops the copying: those picks' copies, finished or not, are deleted. */
    fun cancelPreparing(): Unit = synchronized(lock) {
        val jobs = preparing.toList()
        preparing.clear()
        preparingNow = null
        jobs.forEach { it.cancel() }
        publish()
    }

    private suspend fun copyIn(picks: List<() -> ShareSource>, dir: File, maxFileBytes: Long?, picturesOnly: Boolean) {
        val job = currentCoroutineContext().job
        var sources = picks.map { sourceOf(it) }
        if (picturesOnly) {
            sources = picturesOf(sources)
            if (sources.isEmpty()) return
        }
        val limit = maxFileBytes ?: shareReceiveLimit(core)
        synchronized(lock) {
            if (!job.isActive) return
            val queued = (stash?.takeIf { mode is ComposerMode.Editing }?.files ?: files).size
            val claimed = sources.map { source -> PickedFile(source.name, source.sizeBytes, source.mimeType) { ByteArray(0) } }
            val refused = attachProblem(queued, claimed, canAttach, channelName, limit) { typeLimitNow(core, it.mimeType, limit) }
            if (refused != null) {
                note(refused)
                publish()
                return
            }
        }
        val copies = mutableListOf<SharedFile>()
        var problem: String? = null
        var failed = 0
        var handed = false
        try {
            sources.forEachIndexed { index, source ->
                val step = maxOf((source.sizeBytes ?: 0) / 100, PREPARING_STEP_BYTES)
                var shown = -1L
                fun show(copied: Long) {
                    if (copied / step == shown) return
                    shown = copied / step
                    synchronized(lock) {
                        if (job !in preparing) return
                        preparingNow = PreparingModel(source.name, index + 1, sources.size, copied, source.sizeBytes)
                        publish()
                    }
                }
                show(0)
                val typeLimit = typeLimitNow(core, source.mimeType, limit)
                val result = copierFor(typeLimit, dir).copy(listOf(source), written = ::show)
                copies += result.files
                if (result.failures.isNotEmpty()) {
                    failed++
                    if (problem == null) problem = failureText(result.failures, typeLimit)
                }
            }
            synchronized(lock) {
                if (!job.isActive || closed) return
                handed = true
                add(copies.map { it.picked() }, limit, problem?.let { if (failed > 1) "$it and ${failed - 1} more" else it })
            }
        } finally {
            if (!handed) copies.forEach { it.file.delete() }
        }
    }

    /** What a pick says about itself; one that doesn't answer in time can't be read. */
    private suspend fun sourceOf(pick: () -> ShareSource): ShareSource {
        val query = readers.async { runCatching(pick).getOrNull() }
        return withTimeoutOrNull(SHARE_STALL_MS) { query.await() }
            ?: ShareSource("file", null, "application/octet-stream") { null }
    }

    /**
     * What another app shared (#1178): [text] added to the draft (after what is there, on a line of
     * its own) and [picks] to the tray, unsent, with [problem] under it. An open edit ends first: shared content is a new
     * message's. A reply stays open, as it would for typing.
     */
    fun share(text: String?, picks: List<PickedFile>, maxFileBytes: Long? = null, problem: String? = null) {
        if (synchronized(lock) { mode is ComposerMode.Editing }) cancelMode()
        if (!text.isNullOrEmpty()) {
            val current = draft.text
            val joined = if (current.isBlank()) text else current.trimEnd() + "\n" + text
            setField(TextFieldValue(joined, TextRange(joined.length)), signal = false, suggest = false)
        }
        attach(picks, maxFileBytes)
        // Why some of the share didn't come along (a file too large, unreadable).
        if (problem != null) {
            synchronized(lock) {
                note(problem)
                publish()
            }
        }
    }

    /** A picked file was taken off the tray. */
    fun removeFile(index: Int): Unit = synchronized(lock) {
        if (index in files.indices) runCatching { files.removeAt(index).discard() }
        fileProblem = null
        problemUnseen = false
        publish()
    }

    /**
     * A pick that couldn't even be read from the picker (its provider refused): the tray says so
     * instead of the file silently not being sent.
     */
    fun unreadable(name: String) {
        synchronized(lock) {
            note("Couldn't read \"$name\"")
            publish()
        }
    }

    /**
     * Sends the draft, trimmed, as the web and desktop do: the field clears at once, and the pending
     * row carries the text from then on. From history the list goes back to the newest first. Core
     * sends nothing unless that row shows (`send_message_with_row`), so if it can't (the list isn't
     * loaded, the jump failed) or anything else goes wrong, the text, its mentions and its files come back.
     */
    fun send() {
        val current = synchronized(lock) {
            if (nowMs() < quietUntilMs) return
            mode
        }
        if (current is ComposerMode.Editing) {
            saveEdit(current)
            return
        }
        // Slow mode: the words stay until the wait is over.
        if (slowmodeWait() != null) return
        val raw = draft.text
        val text = wellFormed(raw).trim()
        val reply = current as? ComposerMode.Replying
        val (picks, sending) = synchronized(lock) {
            // The files still being copied in go with the words: Send waits for them.
            if (preparing.isNotEmpty()) return
            if (text.isEmpty() && files.isEmpty()) return
            fileProblem = null
            problemUnseen = false
            // The reply goes with this send; the bar closes at once, with the field.
            if (reply != null && mode == reply) mode = ComposerMode.Normal
            (picked.toList().also { picked.clear() }) to files.toList().also { files.clear() }
        }
        stopTyping()
        setField(TextFieldValue(), signal = true)
        // Before anything waits: leaving the app now must keep core connected.
        val over = sends.composing(sending.size)
        scope.launch {
            var failure: UploadNotice? = null
            val nonce = try {
                val mentions = draftMentions(text, picks, ::lookup)
                // Core streams each copy from its path, and deletes it once it is attached or
                // removed. A refused send leaves them, for the tray they come back to.
                val drafts = withContext(Dispatchers.IO) { sending.map(::outgoingFile) }
                if (!core.atLiveEdge(conversation)) core.jumpToPresent(conversation)
                core.sendMessageWithRow(conversation, MessageDraft(text, mentions, reply?.messageId, drafts))
            } catch (cancelled: CancellationException) {
                restore(raw, picks, sending, null, reply = reply)
                throw cancelled
            } catch (unreadable: UnreadableFile) {
                failure = unsentNotice(sending)
                restore(raw, picks, sending, "Couldn't read \"${unreadable.name}\"", reply = reply)
                return@launch
            } catch (error: Exception) {
                failure = unsentNotice(sending)
                // Not only CoreException: nothing that goes wrong here may end the process or the text.
                // A refusal (core's "Messages can be at most ...") says why under the field.
                restore(raw, picks, sending, coreErrorText(error), reply = reply)
                return@launch
            } finally {
                over(failure)
            }
            // Sent: nothing from here on may bring the draft back, or it could be sent twice.
            runCatching {
                rememberPictures(nonce, sending)
                // The copies are core's now; anything read into the draft is done with.
                discard(sending.filter { it.file == null })
                // The send starts a slow-mode wait.
                readAccess()
            }
        }
    }

    /** What to leave behind for a send that failed; nothing once the session is over. */
    private fun unsentNotice(sending: List<PickedFile>): UploadNotice? {
        if (synchronized(lock) { closed }) return null
        val thread = (conversation as? Conversation.Thread)?.parentMessageId
        // A thread is opened from its channel; a DM thread's isn't known here.
        val home = if (thread == null) conversation else channelId?.let(Conversation::Channel)
        val tap = home?.let { NotificationTap(MessageLink(communityId, it, null), thread) }
        return UploadText.unsent(sending.map { it.name }, tap)
    }

    /**
     * Sends a picked GIF's [url] as a message of its own (desktop's `pick_draft`), as a reply when a
     * reply is open (Discord's), leaving the draft as it is. Nothing while an edit is open. A send
     * core refuses before a pending row shows (the list isn't loaded, the jump to the newest failed)
     * puts the reply back and says so on the composer's problem line ([GIF_NOT_SENT]): a GIF has no
     * text to put back, so it must not vanish without a word.
     */
    fun sendGif(url: String) {
        // Slow mode: as for text, nothing goes yet; the reply stays and the countdown shows.
        if (slowmodeWait() != null) {
            readAccess()
            return
        }
        val reply = synchronized(lock) {
            val current = mode
            if (current is ComposerMode.Editing) return
            fileProblem = fileProblem?.lines()?.filter { it != GIF_NOT_SENT }?.joinToString("\n")?.ifEmpty { null }
            (current as? ComposerMode.Replying)?.also {
                mode = ComposerMode.Normal
            }.also { publish() }
        }
        scope.launch {
            try {
                if (!core.atLiveEdge(conversation)) core.jumpToPresent(conversation)
                core.sendMessageWithRow(conversation, MessageDraft(url, emptyList(), reply?.messageId, emptyList()))
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                synchronized(lock) {
                    if (reply != null && mode == ComposerMode.Normal) mode = reply
                    note(GIF_NOT_SENT)
                    publish()
                }
            }
        }
    }

    /** The app's copy of a picked picture, which the tiles draw. */
    private fun pictureOf(pick: PickedFile): String? = pick.file?.takeIf { pick.mimeType.startsWith("image/") }?.absolutePath

    /** The picture of the file [name] of [sizeBytes] in the send [clientNonce], while it goes up. */
    fun sentPicture(clientNonce: String, name: String, sizeBytes: Long): String? =
        synchronized(lock) { sentPictures[Triple(clientNonce, name, sizeBytes)] }

    private fun rememberPictures(clientNonce: String, sent: List<PickedFile>): Unit = synchronized(lock) {
        sent.forEach { pick ->
            pictureOf(pick)?.let { sentPictures[Triple(clientNonce, pick.name, pick.sizeBytes ?: 0)] = it }
        }
        while (sentPictures.size > PICTURES_KEPT) sentPictures.remove(sentPictures.keys.first())
    }

    /** A picked file as core takes it. A copy the cache no longer has can't be sent. */
    private fun outgoingFile(pick: PickedFile): OutgoingFile {
        val copy = pick.file
        val body = if (copy == null) {
            FileBody.Bytes(pick.read())
        } else {
            if (!copy.isFile) throw UnreadableFile(pick.name)
            FileBody.Path(copy.absolutePath, deleteWhenDone = true)
        }
        return OutgoingFile(pick.name, pick.mimeType, body)
    }

    /** Puts an unsent draft back: alone if the field is still empty, else before what was typed since. */
    private fun restore(
        text: String,
        picks: List<MentionSuggestion>,
        sent: List<PickedFile>,
        problem: String?,
        reply: ComposerMode.Replying? = null,
    ) {
        synchronized(lock) {
            // While an edit is open, what comes back joins the draft put aside for it.
            val held = stash
            if (mode is ComposerMode.Editing && held != null) {
                val back = if (held.draft.text.isEmpty()) text else "$text\n${held.draft.text}"
                stash = Stash(
                    TextFieldValue(back, TextRange(back.length)),
                    held.picked + picks.filter { it !in held.picked },
                    sent + held.files,
                    held.fileProblem,
                    held.reply ?: reply,
                )
                note(problem)
                publish()
                return
            }
            // The reply comes back too, unless another has started since.
            if (reply != null && mode == ComposerMode.Normal) mode = reply
            picks.filter { it !in picked }.forEach { picked += it }
            // The session ended under the send: no tray will show them again.
            if (closed) discard(sent) else files.addAll(0, sent)
            note(problem)
            publish()
        }
        // Snapshot state may be written from any thread; the field picks it up next frame.
        val now = draft.text
        val back = if (now.isEmpty()) text else "$text\n$now"
        val restored = TextFieldValue(back, TextRange(back.length))
        expectShown(restored)
        draft = restored
    }

    /**
     * Reply to [messageId]: the bar shows [author] and the first line of [text], and the next send
     * carries the reply. What is typed stays; an edit that was open ends first (Discord's way).
     */
    fun reply(messageId: String, author: String, text: String) {
        if (synchronized(lock) { mode is ComposerMode.Editing }) cancelMode()
        synchronized(lock) {
            mode = ComposerMode.Replying(messageId, author, replyLine(text))
            publish()
        }
    }

    /**
     * Edit the reader's own [messageId] here: core's draft of it (mentions and custom emoji keep
     * their ids) replaces the field, and what was in the composer is put aside until the edit ends.
     * [hasAttachments]: its words may be emptied. False when core doesn't have the message loaded.
     */
    fun startEdit(messageId: String, hasAttachments: Boolean): Boolean {
        val edit = core.editDraft(messageId) ?: return false
        openEdit(messageId, hasAttachments, edit.text, editPicks(edit.text, edit.mentions), edit.text)
        return true
    }

    /** Puts the draft aside and opens [text] as an edit of [messageId], whose words are [original]. */
    private fun openEdit(messageId: String, allowBlank: Boolean, text: String, picks: List<MentionSuggestion>, original: String) {
        stopTyping()
        synchronized(lock) {
            // A second edit replaces the first; the draft put aside stays the one from before both.
            if (mode !is ComposerMode.Editing) {
                stash = Stash(draft, picked.toList(), files.toList(), fileProblem, mode as? ComposerMode.Replying)
            }
            picked.clear()
            picked += picks
            files.clear()
            fileProblem = null
            editOriginal = original
            mode = ComposerMode.Editing(messageId, allowBlank)
        }
        setField(TextFieldValue(text, TextRange(text.length)), signal = false, suggest = false)
    }

    /** Ends a reply (the words stay) or an edit (its words go, the draft put aside comes back). */
    fun cancelMode() {
        val back = synchronized(lock) {
            when (mode) {
                ComposerMode.Normal -> return
                is ComposerMode.Replying -> {
                    mode = ComposerMode.Normal
                    publish()
                    return
                }
                is ComposerMode.Editing -> endEdit()
            }
        }
        setField(back, signal = false, suggest = false)
    }

    /** Leaves edit mode, restoring what was put aside; returns the field to show. Under [lock]. */
    private fun endEdit(): TextFieldValue {
        val held = stash
        stash = null
        editOriginal = ""
        picked.clear()
        files.clear()
        held?.let {
            picked += it.picked
            files += it.files
        }
        fileProblem = held?.fileProblem
        mode = held?.reply ?: ComposerMode.Normal
        if (shown) problemUnseen = false
        return held?.draft ?: TextFieldValue()
    }

    /**
     * Save: the edit shows at once (core) and the draft put aside comes back. Unchanged words send
     * nothing. If the server refuses, core puts the message back, the chat says so, and the
     * words come back in an edit, but only into an empty composer, never over what was typed since.
     */
    private fun saveEdit(editing: ComposerMode.Editing) {
        val raw = draft.text
        val text = wellFormed(raw).trim()
        if (text.isEmpty() && !editing.allowBlank) return
        val (picks, original) = synchronized(lock) {
            if (mode != editing) return
            val taken = picked.toList() to editOriginal
            quietUntilMs = nowMs() + SAVE_QUIET_MS
            taken
        }
        val back = synchronized(lock) { endEdit() }
        setField(back, signal = false)
        if (text == wellFormed(original).trim()) return
        // This save replaces what was offered back for the message.
        synchronized(lock) { if (refused.remove(editing.messageId) != null) publish() }
        scope.launch {
            try {
                val mentions = draftMentions(text, picks, ::lookup)
                core.editMessage(editing.messageId, MessageDraft(text, mentions, null, emptyList()), null)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                // Not only CoreException: a UniFFI internal failure mustn't end the process.
                onEditFailed(coreErrorText(error))
                // A deleted message has nothing left to edit: its words aren't offered back.
                if ((error as? CoreException.Refused)?.code == "NOT_FOUND" || core.messageDeleted(editing.messageId)) {
                    return@launch
                }
                val reopen = synchronized(lock) {
                    // Not while the reader can't post: the edit would be closed again at once.
                    val idle = access == ComposerAccess.Open && mode == ComposerMode.Normal &&
                        files.isEmpty() && preparing.isEmpty() && draft.text.isEmpty()
                    if (!idle) {
                        keep(Refused(editing.messageId, raw, picks, original, editing.allowBlank))
                        publish()
                    }
                    if (idle) {
                        stash = Stash(TextFieldValue(), emptyList(), emptyList(), fileProblem, null)
                        picked.clear()
                        picked += picks
                        editOriginal = original
                        mode = editing
                    }
                    idle
                }
                // Snapshot state may be written from any thread; the field picks it up next frame.
                if (reopen) setField(TextFieldValue(raw, TextRange(raw.length)), signal = false)
            }
        }
    }

    /** Under [lock]. */
    private fun keep(edit: Refused) {
        refused.remove(edit.messageId)
        refused[edit.messageId] = edit
    }

    /** "Edit again": the latest refused words go back in an edit; the draft is put aside for it. */
    fun editAgain() {
        val edit = synchronized(lock) {
            if (access != ComposerAccess.Open || mode is ComposerMode.Editing) return
            refused.values.lastOrNull()
        } ?: return
        openEdit(edit.messageId, edit.allowBlank, edit.text, edit.picked, edit.original)
    }

    /** The latest refused edit's words are given up. */
    fun discardRefused(): Unit = synchronized(lock) {
        refused.keys.lastOrNull()?.let(refused::remove)
        publish()
    }

    /** On screen with the app resumed, or not: a timeout's countdown runs only while shown. */
    fun setShown(shown: Boolean) {
        synchronized(lock) {
            this.shown = shown
            // While an edit is open the line put aside isn't drawn: it is seen when the edit ends.
            if (shown && mode !is ComposerMode.Editing) problemUnseen = false
        }
        if (shown) {
            refresh()
        } else {
            synchronized(lock) { tick?.cancel(); tick = null }
            // Off the screen (another conversation, or the app in the background): no one can keep
            // typing here, so the reader stops for everyone else now rather than at the idle timeout.
            stopTyping()
        }
    }

    /** A timeout's countdown is running (for the tests). */
    val countingDown: Boolean get() = synchronized(lock) { tick?.isActive == true }

    /** The session ended: stop the typing sender and the countdown. */
    fun close(): Unit = synchronized(lock) {
        closed = true
        preparing.toList().forEach { it.cancel() }
        preparing.clear()
        preparingNow = null
        discard(files + stash?.files.orEmpty())
        files.clear()
        stash = null
        tick?.cancel()
        tick = null
        typingIdle?.cancel()
        typingIdle = null
        typingOut.close()
        Unit
    }

    /**
     * Re-reads who may post (on CoreStore's collector, after each burst). A reply or edit ends once
     * posting isn't allowed. [blocks]: the burst changed the friends view or the DM list, so a DM
     * reads again whether its partner is blocked.
     */
    fun refresh(blocks: Boolean = false) {
        // Core is asked outside the lock.
        val gone = synchronized(lock) { refused.keys.toList() }.filter(core::messageDeleted)
        if (gone.isNotEmpty()) synchronized(lock) { if (refused.keys.removeAll(gone.toSet())) publish() }
        readAccess(blocks)
        val closing = synchronized(lock) {
            if (access == ComposerAccess.Open || mode == ComposerMode.Normal) return
            // An edit closed under the reader (a timeout): changed words are kept for later.
            val editing = mode as? ComposerMode.Editing
            if (editing != null && wellFormed(draft.text).trim() != wellFormed(editOriginal).trim()) {
                keep(Refused(editing.messageId, draft.text, picked.toList(), editOriginal, editing.allowBlank))
            }
            true
        }
        if (closing) cancelMode()
    }

    private fun readAccess(blocks: Boolean = false): Unit = synchronized(lock) {
        // A 1:1 DM with someone the reader blocked: core asks for the block list itself the first
        // time; the friends view and the DM list changing say when to read again. The block the
        // other way round is never known here (the server doesn't tell).
        val dmId = (conversation as? Conversation.DirectMessage)?.id
        if (dmId != null && (blocks || !blocksRead)) {
            blocksRead = true
            blockedPartner = core.dmBlockedPartner(dmId)?.let { partner ->
                BlockedKind.BlockedUser(partner.id, busy = core.friends().blocked.any { it.user.id == partner.id && it.busy })
            }
        }
        // A direct message: open, attachments allowed (the server has no per-conversation rules).
        val channel = if (communityId == null || channelId == null) null else core.channels(communityId).firstOrNull { it.id == channelId }
        val now = blockedPartner?.let { ComposerAccess.Blocked(BlockedDmText.NOTICE, it) }
            ?: composerAccess(channel?.permissions, channel?.name.orEmpty(), nowMs())
        val attach = channel?.permissions?.attach != false
        channelName = channel?.name.orEmpty()
        val wait = slowmodeWait()
        // Only a change re-reads the suggestions: reading them can itself make core send events.
        if (now != access || attach != canAttach || stateFlow.value.access != now) {
            access = now
            canAttach = attach
            slowmode = wait
            publish()
        } else if (wait != slowmode || query != null) {
            // While a mention is typed, a burst may have brought the people it is looking for.
            slowmode = wait
            publish()
        }
        // A timeout or a slow-mode wait counts down while shown: read again each second.
        val timedOut = (access as? ComposerAccess.Blocked)?.kind == BlockedKind.TimedOut
        if ((timedOut || wait != null) && shown && !closed && tick?.isActive != true) {
            tick = scope.launch {
                delay(1_000)
                synchronized(lock) { tick = null }
                refresh()
            }
        }
    }

    /** Core's slow-mode line for this channel, while the next message must wait. */
    private fun slowmodeWait(): String? {
        val community = communityId ?: return null
        return channelId?.let { core.slowmodeWait(community, it) }
    }

    /** Core's mention candidates for the community changed (members found, channels loaded). */
    fun mentionablesChanged(): Unit = synchronized(lock) { publish() }

    /** Under [lock]. */
    private fun publish() {
        val typed = query
        val suggestions = if (typed != null && access == ComposerAccess.Open) {
            candidates(typed).take(SUGGESTIONS_MAX).map(::suggestionOf).onEach {
                seen[it.insertText] = it
                if (seen.size > SEEN_MAX) seen.remove(seen.keys.first())
            }
        } else {
            emptyList()
        }
        // Core counts as the server does (spans, mentions as their text) against its limit.
        val text = wellFormed(draft.text).trim()
        // The same mentions send and save resolve (typed #channel names too), so the counter and
        // core's own refusal agree.
        val length = if (text.isEmpty()) null else core.draftLength(MessageDraft(text, draftMentions(text, picked.toList(), ::lookup), null, emptyList()))
        stateFlow.value = ComposerModel(
            access,
            suggestions,
            files.map { PickedFileModel(it.name, it.sizeBytes ?: 0, pictureOf(it)) },
            canAttach,
            fileProblem,
            mode,
            counter = length?.takeIf { it.showCounter }?.remaining?.toInt(),
            overLimit = length?.over == true,
            preparing = preparingNow,
            slowmode = slowmode,
            refusedEdit = refused.values.lastOrNull()?.let { replyLine(it.text) },
            onContent = onContent,
        )
    }

    /** The community this composer's channel is in (for routing core's mentionables changes); null in a DM. */
    val community: String? get() = communityId
}

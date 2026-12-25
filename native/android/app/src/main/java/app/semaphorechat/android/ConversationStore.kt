// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.time.Instant
import java.time.ZoneId
import uniffi.semaphore.LinkPreviewView
import app.semaphorechat.android.screens.LinkCardModel
import androidx.compose.foundation.lazy.LazyListState
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.PieceKind
import app.semaphorechat.android.kit.chat.PieceStyle
import app.semaphorechat.android.kit.chat.ReactionText
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.ChatConnection
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.UploadModel
import app.semaphorechat.android.screens.SeenByModel
import app.semaphorechat.android.screens.UnreadModel
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.JumpLabel
import app.semaphorechat.android.screens.LandingAt
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.MessageRights
import app.semaphorechat.android.screens.QuoteItem
import app.semaphorechat.android.screens.ReactionModel
import app.semaphorechat.android.screens.ReactionPeopleGroup
import app.semaphorechat.android.screens.ReactionPeopleModel
import app.semaphorechat.android.screens.ReactionPerson
import app.semaphorechat.android.screens.ThreadHeaderModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.AttachmentKind
import uniffi.semaphore.AttachmentView
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.EmojiHit
import uniffi.semaphore.Landing
import uniffi.semaphore.ListOp
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessagePiece
import uniffi.semaphore.MessageRow
import uniffi.semaphore.RowStamp
import uniffi.semaphore.ReactionView
import uniffi.semaphore.SegKind
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SendState
import uniffi.semaphore.SessionState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey

/** A message's words as plain text: `message_plain_text`, or a fake in a pure test. */
typealias PlainText = (display: String, segs: List<TextSeg>) -> String

/** Core's `message_plain_text`, for copy, pins and search. */
val NativePlainText: PlainText = { display, segs -> uniffi.semaphore.messagePlainText(display, segs) }

/** The chat's pure rules, from Rust through the FFI; a fake in the JVM's pure tests. */
interface ChatRules {
    fun pieces(display: String, segs: List<TextSeg>): List<MessagePiece>
    /** The words as plain text (`message_plain_text`): a custom emoji is `:name:`, not its blank placeholder. */
    fun plainText(display: String, segs: List<TextSeg>): String
    fun typing(names: List<String>): String
    fun jump(newCount: Int): JumpLabel
    /** The dp box an image is drawn in (`image_box`). */
    fun imageBox(width: UInt?, height: UInt?): Pair<Float, Float>
    /** "Removed by Ada: spam", or null when neither is known (`removed_line`). */
    fun removedLine(by: String?, reason: String?): String?
    /** For each row, oldest first, whether it continues the one before it (`message_continuations`). */
    fun continuations(rows: List<RowStamp>): List<Boolean>

    /** `semaphore_design::chat` and `semaphore_core::links`, through the FFI. */
    object Native : ChatRules {
        override fun pieces(display: String, segs: List<TextSeg>) = uniffi.semaphore.messagePieces(display, segs)
        override fun plainText(display: String, segs: List<TextSeg>) = uniffi.semaphore.messagePlainText(display, segs)
        override fun typing(names: List<String>) = uniffi.semaphore.typingText(names)
        override fun jump(newCount: Int): JumpLabel =
            uniffi.semaphore.jumpText(newCount.coerceAtLeast(0).toUInt()).let { JumpLabel(it.text, it.name, it.counted) }
        override fun imageBox(width: UInt?, height: UInt?) = uniffi.semaphore.imageBox(width, height).let { it.width to it.height }
        override fun removedLine(by: String?, reason: String?) = uniffi.semaphore.removedLine(by, reason)
        override fun continuations(rows: List<RowStamp>) = uniffi.semaphore.messageContinuations(rows)
    }
}

/** How long the message a jump went to stays tinted (the web's flash). */
const val HIGHLIGHT_MS = 3_000L

/** How often the typing line is re-read while someone types: core expires names without an event. */
const val TYPING_RECHECK_MS = 1_000L

/** The special mentions whose chip is drawn as the reader's own. */
private val EVERYONE = setOf("here", "channel", "everyone")

/** What core's grouping reads of a row, its day counted in [zone]. */
fun rowStamp(row: MessageRow, zone: ZoneId): RowStamp = RowStamp(
    authorId = row.author.id,
    webhook = row.webhook,
    sentAtMs = row.sentAtMs,
    utcOffsetSecs = zone.rules.getOffset(Instant.ofEpochMilli(row.sentAtMs)).totalSeconds,
    reply = row.replyTo != null,
    replyCount = row.replyCount,
)

/**
 * Applies core's list changes, in order, to [rows]. Returns how many rows by others landed at the
 * end of a list that already had rows: the new messages a reader scrolled away has not seen.
 */
fun applyOps(rows: MutableList<MessageRow>, ops: List<ListOp>): Int {
    var arrived = 0
    for (op in ops) {
        when (op) {
            is ListOp.Reset -> {
                rows.clear()
                rows.addAll(op.rows)
            }
            is ListOp.Insert -> {
                val at = op.index.toLong().coerceAtMost(rows.size.toLong()).toInt()
                if (at == rows.size && rows.isNotEmpty()) arrived += op.rows.count { !it.mine }
                rows.addAll(at, op.rows)
            }
            is ListOp.Remove -> {
                val start = op.index.toLong().coerceAtMost(rows.size.toLong()).toInt()
                val end = (start.toLong() + op.count.toLong()).coerceAtMost(rows.size.toLong()).toInt()
                rows.subList(start, end).clear()
            }
            is ListOp.Replace -> op.rows.forEachIndexed { offset, row ->
                val at = op.index.toLong() + offset
                if (at < rows.size) rows[at.toInt()] = row
            }
        }
    }
    return arrived
}

private fun nameOf(user: UserView): String = user.displayName?.takeIf { it.isNotBlank() } ?: user.username

/** Someone under a reaction, for the people sheet: their name and their avatar. */
fun reactionPerson(user: UserView) = ReactionPerson(user.id, nameOf(user), user.avatarFileId)

/**
 * A core run as the kit draws it. A link's address is already `check_link`'s (`message_pieces`). A
 * custom emoji gets its picture's file from [customEmoji] (the community's list): none in a DM, or
 * for an emoji the list doesn't have, and it draws as `:name:`.
 */
fun chatPiece(piece: MessagePiece, meId: String?, customEmoji: (String) -> CustomEmojiRef? = { null }): ChatPiece {
    val style = PieceStyle(piece.style.bold, piece.style.italic, piece.style.strikethrough, piece.style.code)
    val kind = when (val kind = piece.kind) {
        is SegKind.Link -> PieceKind.Link(kind.url)
        is SegKind.UserMention -> PieceKind.Mention(MentionTarget.User(kind.userId), mine = kind.userId == meId)
        is SegKind.SpecialMention -> PieceKind.Mention(MentionTarget.None, mine = kind.kind in EVERYONE)
        is SegKind.ChannelMention -> PieceKind.Mention(
            kind.communityId?.let { MentionTarget.Channel(kind.channelId, it) } ?: MentionTarget.Hidden,
        )
        is SegKind.CommunityMention, is SegKind.AliasMention -> PieceKind.Mention(MentionTarget.None)
        is SegKind.Emoji -> PieceKind.Emoji(kind.name, customEmoji(kind.emojiId)?.fileId)
        SegKind.CodeBlock -> PieceKind.CodeBlock
        SegKind.Text -> PieceKind.Text
    }
    return ChatPiece(piece.text, kind, style)
}

/** Core's attachment as the chat draws it: images and videos in their `image_box`, the rest as files. */
fun attachmentModel(view: AttachmentView, rules: ChatRules): AttachmentModel {
    val look = when (view.kind) {
        AttachmentKind.IMAGE -> AttachmentLook.Image
        AttachmentKind.VIDEO -> AttachmentLook.Video
        else -> AttachmentLook.File
    }
    val (width, height) = rules.imageBox(view.width, view.height)
    return AttachmentModel(view.fileId, view.filename, view.mimeType, view.sizeBytes.toLong(), look, width, height, view.hasThumbnail)
}

/** Core's row as the chat screen draws it. [reactionLabel] names a built-in reaction in words. */
fun chatMessage(
    row: MessageRow,
    meId: String?,
    rules: ChatRules,
    reactionLabel: (String) -> String = { it },
    customEmoji: (String) -> CustomEmojiRef? = { null },
): ChatMessage {
    return ChatMessage(
        key = row.seq,
        id = row.id,
        authorId = row.webhook?.id ?: row.author.id,
        author = row.authorName,
        sentAtMs = row.sentAtMs,
        pieces = rules.pieces(row.display, row.segs).map { chatPiece(it, meId, customEmoji) },
        edited = row.edited,
        removed = row.removed,
        state = when (val state = row.sendState) {
            SendState.Sent -> MessageState.Sent
            SendState.Pending -> MessageState.Pending
            // The server's reason when it gave one; a generic failure reads "Not sent".
            is SendState.Failed -> MessageState.Failed(
                viewErrorText(state.error)
                    .takeUnless { it == SERVER_ERROR_FALLBACK || state.error.code == "UNKNOWN" }
                    ?: ChatKitText.NOT_SENT,
            )
        },
        mentionsMe = row.mentionsMe,
        replyTo = row.replyTo?.let {
            QuoteItem(it.authorName, it.text, it.deleted, authorId = it.author.id, mark = it.authorMark, messageId = it.messageId.takeUnless { _ -> it.deleted })
        },
        replyCount = row.replyCount.toInt(),
        attachments = row.attachments.map { attachmentModel(it, rules) },
        uploads = row.uploads.map { upload ->
            UploadModel(
                upload.id,
                upload.name,
                upload.sizeBytes.toLong(),
                upload.sentBytes.toLong(),
                upload.failed?.let { viewErrorText(it) },
            )
        },
        clientNonce = row.clientNonce,
        mine = row.mine,
        pinned = row.pinned,
        copyText = rules.plainText(row.display, row.segs),
        reactions = row.reactions.filter { it.count > 0u }.map { reactionModel(it, reactionLabel(it.emoji), customEmoji) },
        linkCards = if (row.removed) emptyList() else row.linkPreviews.map(::linkCardModel),
        gif = row.gif?.url?.takeIf { !row.removed },
        authorAvatarFileId = row.author.avatarFileId.takeIf { row.webhook == null },
        webhook = row.webhook != null,
        lastReplyAtMs = row.lastReplyAtMs,
        removedBy = if (row.removed) rules.removedLine(row.removedBy?.let(::nameOf), row.removedReason) else null,
    )
}

/** Core's link preview as a card draws it. Its picture's address is only fetched while pictures from other sites are on. */
fun linkCardModel(preview: LinkPreviewView): LinkCardModel = LinkCardModel(
    url = preview.url,
    site = previewSite(preview),
    title = preview.title?.takeIf { it.isNotBlank() },
    description = preview.description?.takeIf { it.isNotBlank() },
    imageUrl = preview.imageUrl?.takeIf { it.startsWith("https://", ignoreCase = true) || it.startsWith("http://", ignoreCase = true) },
)

/** The site a preview names: its own name, else the link's host (desktop's `preview_site`). */
fun previewSite(preview: LinkPreviewView): String {
    preview.siteName?.takeIf { it.isNotBlank() }?.let { return it }
    val rest = preview.url.substringAfter("://", preview.url)
    return rest.substringBefore('/').substringBefore('?').substringBefore('#').substringAfterLast('@').ifEmpty { preview.url }
}

/** A community emoji as a reaction draws it: its name and the file its image loads from. */
data class CustomEmojiRef(val name: String, val fileId: String)

/** The community emoji a reaction is, by its id (`customEmojiId`, else the `custom:<id>` key), or null for a built-in one. */
fun customEmojiId(view: ReactionView): String? =
    view.customEmojiId ?: view.emoji.takeIf { it.startsWith("custom:") }?.removePrefix("custom:")

/**
 * Core's reaction as drawn. A community emoji is drawn as its image when [customEmoji] knows it
 * (the community's emoji list has loaded and still has it), else as the unknown-emoji
 * placeholder, as the web does.
 */
fun reactionModel(view: ReactionView, label: String = view.emoji, customEmoji: (String) -> CustomEmojiRef? = { null }): ReactionModel {
    val id = customEmojiId(view) ?: return ReactionModel(key = view.emoji, emoji = view.emoji, label = label, count = view.count.toInt(), mine = view.me)
    val known = customEmoji(id)
    return ReactionModel(
        key = view.emoji,
        emoji = ReactionText.CUSTOM_EMOJI,
        label = known?.name ?: ReactionText.CUSTOM_LABEL,
        count = view.count.toInt(),
        mine = view.me,
        customFileId = known?.fileId,
    )
}

/**
 * Core's rows as the screen's messages, mapping again only rows that changed. A cached message is
 * reused only for a row equal to the one it was made from: core's `(seq, revision)` is unique
 * within one window, but a window core forgot and loaded again numbers its rows the same way, for
 * other messages. A reset whose rows carry other ids under seqs the cache holds empties it.
 */
class RowMapper(
    private val rules: ChatRules,
    private val reactionLabel: (String) -> String = { it },
    private val customEmoji: (String) -> CustomEmojiRef? = { null },
    private val zone: () -> ZoneId = ZoneId::systemDefault,
) {
    private val cache = HashMap<Long, Pair<MessageRow, ChatMessage>>()

    /** A reset arrived: if it isn't the window the cache was filled from, forget everything. */
    fun reset(rows: List<MessageRow>) {
        if (rows.any { row -> cache[row.seq]?.first?.let { it.id != row.id || it.clientNonce != row.clientNonce } == true }) {
            cache.clear()
        }
    }

    /** Forgets every mapped message: what they were drawn from (the community's emoji) changed. */
    fun forget() = cache.clear()

    fun map(rows: List<MessageRow>, meId: String?): List<ChatMessage> {
        val seen = HashSet<Long>(rows.size)
        val zone = zone()
        val continued = rules.continuations(rows.map { rowStamp(it, zone) })
        val mapped = rows.mapIndexed { index, row ->
            seen += row.seq
            val cached = cache[row.seq]?.takeIf { it.first == row }?.second
            val message = cached ?: chatMessage(row, meId, rules, reactionLabel, customEmoji)
            // The one thing a row takes from its neighbour, so it is set apart from the cached rest.
            val result = if (message.continues == continued[index]) message else message.copy(continues = continued[index])
            result.also { cache[row.seq] = row to it }
        }
        cache.keys.retainAll(seen)
        return mapped
    }

    val size: Int get() = cache.size
}

/**
 * One conversation's list for the chat screen: core's rows, kept current by core's list changes
 * ([apply], from CoreStore's one collector), with the paging, the typing line and "Jump to
 * latest" around them, as one [state]. Commands run on [scope]; every state change is under one
 * lock and ends in one publish, so the screen sees a burst of changes as one frame.
 *
 * Kept while the app runs (CoreStore holds it): the rows, the scroll position ([listState]) and the
 * reader's place survive a rotation and a screen over the chat, and are forgotten once the
 * conversation leaves the stack (#1415).
 */
class ConversationStore(
    val conversation: Conversation,
    private val core: SemaphoreCoreInterface,
    private val scope: CoroutineScope,
    private val rules: ChatRules = ChatRules.Native,
    /** The channel's community, to read whether the reader may react there; null for a DM. */
    private val communityId: String? = null,
    /** A thread's channel, for its moderation rights; null in a DM (or a DM thread). */
    private val channelId: String? = null,
    /**
     * Runs a command's result after the list changes core sent before the command returned
     * (CoreStore's collector): otherwise "loaded", and core's flags read with it, could be
     * published before the rows they belong to. Inline for a store with no CoreStore.
     */
    private val onCollector: (() -> Unit) -> Unit = { it() },
    /** The reader's recent emoji, shared by every conversation; null: none kept (tests). */
    private val recentEmoji: RecentEmoji? = null,
) {
    /** The list's scroll position, kept here rather than in the composition. */
    val listState = LazyListState()

    private val lock = Any()
    private val rows = ArrayList<MessageRow>()
    private var mapped: List<ChatMessage> = emptyList()
    /** Names for built-in reactions, read from core's emoji labels once per emoji. Under [lock]. */
    private val reactionNames = HashMap<String, String>()
    private val mapper = RowMapper(rules, ::reactionName, ::customEmoji)
    /** The community's emoji by id, read from core once and again when it says they changed. Under [lock]; null: not read. */
    private var customEmojis: Map<String, CustomEmojiRef>? = null
    private val emojiVersion = MutableStateFlow(0)

    /** The emoji picker's data for this conversation's community (built-ins only in a DM). */
    val emoji: EmojiData by lazy { emojiData(core, communityId, emojiVersion, recentEmoji) }
    private var face: ChatFace = ChatFace.Loading
    /** The open or jump asked for last: only its failure says anything. */
    private var openSeq = 0
    private var loadingOlder = false
    private var olderFailed: String? = null
    private var away = false
    private var newCount = 0
    private var connection = ConnectionState.CONNECTED
    /** [ChatModel.landing] and [ChatModel.landingAt]: core's newest landing, 0 before a visit's first. */
    private var landing = 0L
    private var landingAt = LandingAt.Unread
    /** [ChatModel.visit]. */
    private var visit = 0
    /** A screen shows this conversation: between [open] and [cover] or [leave]. */
    @Volatile
    private var displayed = false
    /**
     * Core's live edge for the rows held here. Core says it at once but the rows come by event, so
     * it is read only on CoreStore's collector: a screen told of the newest rows before it has
     * them would report the old ones as the newest, and core would mark what wasn't seen.
     */
    private var atLiveEdge = true
    /** In the stack and covered ([cover]): the list, and the reader's place in it, are kept. */
    @Volatile
    private var covered = false
    /** Left ([forget]): an open that reaches core after that is closed again, not covered. */
    private var left = false
    /**
     * Forgotten ([forget]), and no reset since. List changes and landings core sent before the
     * reader left can still be on their way here, for rows this list no longer has: a landing
     * would show it "ready" and empty (#1522). The next visit always starts with a reset.
     */
    private var awaitingReset = false
    /** Dropped by CoreStore with its session ([retire]). Under [lock]. */
    private var retired = false
    /** Opens and jumps on their way in core. Written under [lock]. */
    @Volatile
    private var opening = 0
    /**
     * Whether CoreStore must keep this list: a screen shows it, Back returns to it, or an open is
     * on its way. That open, ending after the reader left, closes the conversation ([run]): from a
     * dropped list, it would close the chat a newer list has opened again.
     */
    val kept: Boolean get() = displayed || covered || opening > 0
    private var typingCheck: Job? = null
    /** Failed sends whose Retry is running: drawn busy. */
    private val retrying = HashSet<String>()
    /** The message the list should show and scroll to (a mention's, a thread reply's), by id. */
    private var wanted: String? = null
    /** The message just shown by a jump, tinted until [highlightJob] ends. Under [lock]. */
    private var highlighted: String? = null
    private var highlightJob: Job? = null
    /** A thread's Follow/Unfollow is on its way to the server. */
    private var followingBusy = false
    /** Reactions whose toggle is on its way ("messageId|key"): drawn busy, taps ignored. */
    private val reacting = HashSet<String>()
    /** The message whose "who reacted" is open, and the reaction whose group comes first. */
    private var peopleFor: Pair<String, String?>? = null
    /** A thread's parent row, drawn by its channel's list, for "who reacted" on it. Under [lock]. */
    private var parentMessage: ChatMessage? = null
    private var actionProblem: String? = null
    /**
     * What the reader may do here, read from core when the views it comes from change (and first
     * on publish), not on every publish. Volatile: a publish off the collector reads it.
     */
    @Volatile
    private var cachedRights: MessageRights? = null
    private val meId: String? by lazy { (core.session() as? SessionState.SignedIn)?.me?.id }
    /** "Seen by" as last read from core ([readSeen]), the message it was read for, and whether to read it again. Under [lock]. */
    private var seen: SeenByModel? = null
    private var seenFor: String? = null
    private var seenStale = true

    private val stateFlow = MutableStateFlow(ChatModel())
    val state: StateFlow<ChatModel> = stateFlow

    /** Core's list changes for this conversation. On CoreStore's collector. */
    fun apply(sent: List<ListOp>) = synchronized(lock) {
        val ops = if (awaitingReset) sent.dropWhile { it !is ListOp.Reset } else sent
        if (ops.any { it is ListOp.Reset }) awaitingReset = false
        ops.filterIsInstance<ListOp.Reset>().forEach { mapper.reset(it.rows) }
        val arrived = applyOps(rows, ops)
        // A message of mine on its way: the unread divider goes, as Discord's does when you post.
        if (rows.any { it.sendState == SendState.Pending }) clearUnreadMarker()
        // A page `load_newer` brought toward the present lands at the end too: that is history.
        if (away && atLiveEdge) newCount += arrived
        atLiveEdge = core.atLiveEdge(conversation)
        mapped = mapper.map(rows, meId)
        // Rows arriving while the first page loads mean it is there. After the reader left they are
        // the ended visit's: kept in step with core, but not shown as the next one's.
        if (!left && face != ChatFace.Ready && rows.isNotEmpty()) face = ChatFace.Ready
        publish()
    }

    /**
     * Re-reads what core keeps beside the rows: the edges, the typing line, the connection.
     * [views] are the views the burst changed and [requested] says a refresh asked for everything:
     * only then (and on the first publish) are the rights read again.
     */
    fun refresh(connection: ConnectionState, views: Set<ViewKey> = emptySet(), requested: Boolean = false) = synchronized(lock) {
        this.connection = connection
        if (requested || rightsViewsChanged(views)) cachedRights = readRights()
        if (requested || seenViewsChanged(views)) seenStale = true
        if (emojiViewsChanged(views)) {
            // `Mentionables` also fires for member searches: only a different list is a change.
            // Otherwise every @mention search would redraw reactions and re-read the picker.
            val fresh = readCustomEmojis()
            if (fresh != null && fresh != customEmojis) {
                // Custom emoji reactions drawn before the list arrived are drawn again with their images.
                customEmojis = fresh
                mapper.forget()
                mapped = mapper.map(rows, meId)
                emojiVersion.value++
            }
        }
        publish()
    }

    /** Whether [views] say the community's emoji changed (core: `Mentionables` says when to read them again). */
    private fun emojiViewsChanged(views: Set<ViewKey>): Boolean {
        val community = communityId ?: return false
        return views.any { it is ViewKey.Mentionables && it.communityId == community }
    }

    /** The community's emoji by id, in the order core lists them; null when the read failed. Under [lock]. */
    private fun readCustomEmojis(): Map<String, CustomEmojiRef>? {
        val community = communityId ?: return null
        return runCatching {
            core.searchEmoji("", community).filterIsInstance<EmojiHit.Custom>().associate { it.id to CustomEmojiRef(it.name, it.fileId) }
        }.getOrNull()
    }

    /** A community emoji by id, from the list core holds. Under [lock]. */
    private fun customEmoji(id: String): CustomEmojiRef? {
        val known = customEmojis ?: readCustomEmojis()?.also { customEmojis = it } ?: return null
        return known[id]
    }

    /**
     * Whether [views] changed "Seen by": the DM's read marks, its messages' readers, or the profile
     * of someone named (a name arrives after the marks that name them).
     */
    private fun seenViewsChanged(views: Set<ViewKey>): Boolean {
        val dm = (conversation as? Conversation.DirectMessage)?.id ?: return false
        if (views.isEmpty()) return false
        val named = seen?.readers?.map { it.id }.orEmpty()
        return views.any { view ->
            (view is ViewKey.DmPeerReads && view.dmGroupId == dm) ||
                (view is ViewKey.SeenBy && view.conversation == conversation) ||
                (view is ViewKey.Profile && view.userId in named)
        }
    }

    /** Whether [views] changed what [readRights] reads: the community's channels or this channel's moderation. */
    private fun rightsViewsChanged(views: Set<ViewKey>): Boolean {
        if (views.isEmpty()) return false
        val channel = when (val here = conversation) {
            is Conversation.Channel -> here.id
            is Conversation.Thread -> channelId
            else -> null
        } ?: return false
        val community = communityId
        return views.any { view ->
            (view is ViewKey.Channels && (community == null || view.communityId == community)) ||
                (view is ViewKey.ChannelModeration && view.channelId == channel)
        }
    }

    /**
     * Opens the conversation, or comes back to it: core decides whether that is a new visit (at the
     * first unread, else the newest) or a return that moves nothing, and says so ([landed]).
     */
    fun open() {
        var target: String? = null
        val seq = synchronized(lock) {
            target = wanted
            displayed = true
            covered = false
            left = false
            if (face is ChatFace.Failed) face = ChatFace.Loading
            publish()
            ++openSeq
        }
        run(seq, jump = target != null) {
            val at = target
            if (at != null) core.openConversationAt(conversation, at) else core.openConversationUnread(conversation)
        }
    }

    /**
     * Runs an open or a jump. Success changes nothing here: [landed] does. A failure may still come
     * with rows (the ones shown, or the newest page after a failed jump): then the chat stays, and
     * a failed [jump] says so on the problem line.
     */
    private fun run(seq: Int, jump: Boolean, command: suspend () -> Unit) {
        synchronized(lock) { opening++ }
        scope.launch {
            val failure = try {
                command()
                null
            } catch (error: CoreException) {
                failureText(error, SERVER_ERROR_FALLBACK)
            }
            // Core counts an opened conversation as the one on screen. With no screen showing it (a
            // thread's channel opened around its parent, a jump the reader has moved on from), its
            // messages would never count as unread or notify. Left meanwhile, it is left again: the
            // open may have reached core after the close.
            synchronized(lock) {
                try {
                    // A retired list's open is another session's: the chat may be a newer list's.
                    if (!retired) {
                        if (left) core.closeConversation(conversation) else if (!displayed) core.coverConversation(conversation)
                    }
                } finally {
                    // Last: until the close is done the list must stay [kept].
                    opening--
                }
            }
            if (failure == null) return@launch
            onCollector {
                synchronized(lock) {
                    if (seq != openSeq) return@synchronized
                    wanted = null
                    face = if (rows.isEmpty()) ChatFace.Failed(failure) else ChatFace.Ready
                    if (jump && rows.isNotEmpty()) actionProblem = MessageActionText.COULDNT_JUMP
                    publish()
                }
            }
        }
    }

    /**
     * Core landed (`CoreEvent.Landed`), after the rows it is about. On CoreStore's collector. A
     * landing of a visit that ended is dropped: every open lands again.
     */
    fun landed(id: Long, at: Landing) = synchronized(lock) {
        if (left || awaitingReset) return@synchronized
        atLiveEdge = core.atLiveEdge(conversation)
        landing = id
        landingAt = when (at) {
            is Landing.Kept -> LandingAt.Kept
            is Landing.Newest -> LandingAt.Newest
            is Landing.Unread -> LandingAt.Unread
            is Landing.Message -> LandingAt.Message
        }
        face = ChatFace.Ready
        publish()
    }

    /**
     * The list should show [messageId]: a mention's message, or the reply a thread notification
     * named. Rows that are already loaded scroll there; one outside them is read around it (a
     * channel's window), and a thread reads its replies whole.
     */
    fun focus(messageId: String) {
        val fetch = synchronized(lock) {
            wanted = messageId
            // The last jump's failure says nothing about this one.
            if (actionProblem == MessageActionText.COULDNT_JUMP) actionProblem = null
            // Rows a late open left in a chat that was left aren't held: core has it closed.
            val held = !left && rows.any { it.id == messageId }
            publish()
            !held
        }
        if (fetch) openAround(messageId)
    }

    /** The list scrolled to [wanted]: it need not be scrolled to again. */
    fun clearFocus() = synchronized(lock) {
        // Tinted from when it is on screen, however long it took to load.
        wanted?.let(::highlight)
        wanted = null
        publish()
    }

    /** Tints a message that is on screen but not among the rows: a thread's parent. */
    fun tint(messageId: String) = synchronized(lock) {
        highlight(messageId)
        publish()
    }

    /** Under [lock]. */
    private fun highlight(messageId: String) {
        highlighted = messageId
        highlightJob?.cancel()
        highlightJob = scope.launch {
            delay(HIGHLIGHT_MS)
            synchronized(lock) {
                highlighted = null
                publish()
            }
        }
    }

    /** Reads the window around [messageId] (the mention jump, the parent a thread needs). */
    private fun openAround(messageId: String) {
        val seq = synchronized(lock) {
            left = false
            if (face is ChatFace.Failed) face = ChatFace.Loading
            publish()
            ++openSeq
        }
        run(seq, jump = true) { core.openConversationAt(conversation, messageId) }
    }

    /**
     * A thread's Follow/Unfollow. Core shows it at once and puts it back if the server refuses;
     * either way the header reads core's `thread_info` again afterwards.
     */
    fun toggleFollow() {
        val parent = (conversation as? Conversation.Thread)?.parentMessageId ?: return
        val following = synchronized(lock) {
            if (followingBusy) return
            followingBusy = true
            publish()
            stateFlow.value.thread?.following ?: false
        }
        scope.launch {
            var failed = false
            try {
                core.setThreadSubscribed(parent, !following)
            } catch (_: CoreException) {
                failed = true
            } catch (_: Exception) {
                // A UniFFI internal failure is not a CoreException: the toggle must not stay busy.
                failed = true
            }
            onCollector {
                synchronized(lock) {
                    followingBusy = false
                    if (failed) actionProblem = MessageActionText.COULDNT_FOLLOW
                    publish()
                }
            }
        }
    }

    /** Older rows, near the top. One page at a time; nothing at the start or after a failure. */
    fun loadOlder() {
        synchronized(lock) {
            if (loadingOlder || face != ChatFace.Ready || core.atHistoryStart(conversation)) return
            loadingOlder = true
            olderFailed = null
            publish()
        }
        scope.launch {
            val failure = try {
                core.loadOlder(conversation)
                null
            } catch (error: CoreException) {
                failureText(error, SERVER_ERROR_FALLBACK)
            }
            onCollector {
                synchronized(lock) {
                    loadingOlder = false
                    olderFailed = failure
                    publish()
                }
            }
        }
    }

    /** Newer rows, near the bottom of a list that moved away from the newest. */
    fun loadNewer() {
        scope.launch {
            runCatching { core.loadNewer(conversation) }
            // The last page may add no row, and then no event says the list reaches the newest.
            onCollector {
                synchronized(lock) {
                    atLiveEdge = core.atLiveEdge(conversation)
                    publish()
                }
            }
        }
    }

    /** "Jump to latest": back to the newest rows, which a list that moved away loads again. */
    fun jump() {
        synchronized(lock) {
            newCount = 0
            publish()
        }
        scope.launch { runCatching { core.jumpToPresent(conversation) } }
    }

    /** The reader scrolled away from the newest row, or back. Back clears the "N new" count. */
    fun setAway(away: Boolean) = synchronized(lock) {
        this.away = away
        if (!away) newCount = 0
        publish()
    }

    /**
     * The chat is on screen with the app resumed ([shown]), or not. Core is told whether a chat is
     * being looked at, so it bumps unread counts while none is.
     */
    fun setShown(shown: Boolean) = core.setFocused(shown)

    /**
     * Something Back returns from is on top (a thread, search, settings, a call, the viewer): core
     * keeps the place and counts what arrives as unread until [open].
     */
    fun cover() {
        setShown(false)
        core.coverConversation(conversation)
        // The list composed again places nothing until core lands it again.
        synchronized(lock) {
            displayed = false
            covered = true
            landingAt = LandingAt.Kept
            publish()
        }
    }

    /** The chat left the stack: choosing it again is a new visit. */
    fun leave() {
        setShown(false)
        forget()
    }

    /**
     * Ends the visit: core closes the conversation, and its rows, its place and its "N new" are
     * forgotten. Under one lock, so a reset core sends after the close can't be cleared here.
     */
    fun forget() = synchronized(lock) {
        core.closeConversation(conversation)
        awaitingReset = true
        rows.clear()
        mapped = emptyList()
        newCount = 0
        away = false
        olderFailed = null
        wanted = null
        highlightJob?.cancel()
        highlighted = null
        displayed = false
        covered = false
        left = true
        atLiveEdge = true
        landing = 0
        face = ChatFace.Loading
        // A failure of an open from that visit says nothing now.
        openSeq++
        visit++
        listState.requestScrollToItem(0)
        publish()
    }

    /**
     * CoreStore dropped this list with its session: an open still on its way no longer closes or
     * covers the conversation.
     */
    fun retire() = synchronized(lock) { retired = true }

    /** The screen's word on whether the newest row is in view, for the landing numbered [landing]. */
    fun atNewest(landing: Long, at: Boolean) = core.setAtNewest(conversation, landing.toULong(), at)

    /** The unread divider goes until the conversation next opens. Under [lock] or not. */
    private fun clearUnreadMarker() {
        if (conversation !is Conversation.Thread) core.clearUnreadMarker(conversation)
    }

    /** The unread bar was tapped with the first unread not loaded: read the rows around it. */
    fun jumpToUnread() {
        val after = core.unreadMarker(conversation)?.afterMessageId
        // With the row held the list scrolls itself.
        if (after != null && synchronized(lock) { rows.none { it.id == after } }) openAround(after)
    }

    /**
     * The unread bar's "Mark as read": read to the newest, wherever the list is. The divider goes
     * once the server has it; if it can't be marked, the divider stays and the chat says so.
     */
    fun markAllRead() {
        scope.launch {
            val marked = try {
                core.markConversationRead(conversation)
                true
            } catch (error: CoreException) {
                false
            }
            onCollector {
                if (marked) clearUnreadMarker()
                synchronized(lock) {
                    if (!marked) actionProblem = ChatText.COULDNT_MARK_READ
                    publish()
                }
            }
        }
    }

    /** Retry of a failed send: busy until core has taken it (its row turns pending again). */
    fun retrySend(clientNonce: String) {
        synchronized(lock) {
            if (!retrying.add(clientNonce)) return
            publish()
        }
        scope.launch {
            runCatching { core.retrySend(clientNonce) }
            onCollector {
                synchronized(lock) {
                    retrying.remove(clientNonce)
                    publish()
                }
            }
        }
    }

    /** Delete of a failed send: its row goes (a list change from core) and it can't be retried. */
    fun discardSend(clientNonce: String) {
        scope.launch { runCatching { core.discardFailedSend(clientNonce) } }
    }

    /** Retry of a failed upload: upload [id] of the send [clientNonce]; its row shows progress again. */
    fun retryUpload(clientNonce: String, id: ULong) {
        scope.launch { runCatching { core.retryUpload(clientNonce, id) } }
    }

    /** Takes an upload off its message (core releases its slot); the row changes through core's list. */
    fun removeUpload(clientNonce: String, id: ULong) {
        scope.launch { runCatching { core.removeUpload(clientNonce, id) } }
    }

    /**
     * Toggles the reader's reaction. Core shows it at once (a list change) and puts it back if the
     * server refuses; meanwhile the chip is busy. A failure is said above the composer.
     */
    fun react(messageId: String, key: String) {
        val token = "$messageId|$key"
        synchronized(lock) {
            if (!reacting.add(token)) return
            actionProblem = null
            publish()
        }
        scope.launch {
            var failure: String? = null
            try {
                core.toggleReaction(messageId, key)
            } catch (error: CoreException) {
                failure = MessageActionText.COULDNT_REACT
            } catch (error: Exception) {
                // A UniFFI internal failure is not a CoreException: the chip must not stay busy.
                failure = MessageActionText.COULDNT_REACT
            } finally {
                // Cleared here, whatever the call did: no chip can stay busy forever.
                synchronized(lock) { reacting.remove(token) }
                onCollector {
                    synchronized(lock) {
                        if (failure != null) actionProblem = failure
                        publish()
                    }
                }
            }
        }
    }

    /**
     * Deletes a message (the author's own, or a moderator's removal, with its [reason]). Nothing
     * changes until the server agrees.
     */
    fun delete(messageId: String, reason: String? = null) = command(MessageActionText.COULDNT_DELETE) { core.deleteMessage(messageId, reason) }

    fun pin(messageId: String) = command(MessageActionText.COULDNT_PIN) { core.pinMessage(messageId, null) }

    fun unpin(messageId: String) = command(MessageActionText.COULDNT_PIN) { core.unpinMessage(messageId, null) }

    private fun command(problem: String, run: suspend () -> Unit) {
        synchronized(lock) {
            actionProblem = null
            publish()
        }
        scope.launch {
            val failed = try {
                run()
                false
            } catch (error: CoreException) {
                true
            }
            if (failed) {
                onCollector {
                    synchronized(lock) {
                        actionProblem = problem
                        publish()
                    }
                }
            }
        }
    }

    /** Says [text] on the problem line above the composer (a refused edit). */
    fun showProblem(text: String) = synchronized(lock) {
        actionProblem = text
        publish()
    }

    fun dismissProblem() = synchronized(lock) {
        actionProblem = null
        publish()
    }

    /** A reaction chip the reader may not toggle was tapped: say why above the composer. */
    fun cannotReact() = synchronized(lock) {
        actionProblem = MessageActionText.CANNOT_REACT
        publish()
    }

    /** Opens "who reacted" for a message: [first] is the reaction whose group comes first. */
    fun showPeople(messageId: String, first: String?) = synchronized(lock) {
        peopleFor = messageId to first
        publish()
    }

    fun hidePeople() = synchronized(lock) {
        peopleFor = null
        publish()
    }

    /** The built-in emoji's name in words from core's emoji label, kept per emoji. Under [lock]. */
    private fun reactionName(emoji: String): String {
        if (emoji.startsWith("custom:")) return ReactionText.CUSTOM_LABEL
        reactionNames[emoji]?.let { return it }
        val label = runCatching {
            core.searchEmoji(emoji, communityId).filterIsInstance<EmojiHit.Unicode>().firstOrNull { it.emoji == emoji }?.label
        }.getOrNull()?.takeIf { it.isNotBlank() } ?: emoji
        reactionNames[emoji] = label
        return label
    }

    /** A thread's header, read from core; null outside a thread. Under [lock]. */
    private fun readThread(): ThreadHeaderModel? {
        val parent = (conversation as? Conversation.Thread)?.parentMessageId ?: return null
        val info = runCatching { core.threadInfo(parent) }.getOrNull()
            ?: return ThreadHeaderModel(loading = false, failed = SERVER_ERROR_FALLBACK)
        val failed = (info.state as? LoadState.Failed)?.let { viewErrorText(it.error) }
        return ThreadHeaderModel(
            following = info.subscribed,
            replyCount = info.replyCount.toInt(),
            loading = info.state == LoadState.Loading,
            failed = failed,
            toggling = followingBusy,
        )
    }

    /** What the reader may do in a channel: its moderation rights and whether they may react. Under [lock]. */
    private fun channelRights(channel: String): MessageRights {
        val allowed = core.channelModeration(channel).allowed
        val react = communityId?.let { id -> core.channels(id).firstOrNull { it.id == channel }?.permissions?.react } ?: true
        return MessageRights(canReact = react, pin = allowed.pin, unpin = allowed.unpin, removeAny = allowed.removeAny)
    }

    /** What the reader may do to others' messages here, read from core. Under [lock]. */
    private fun readRights(): MessageRights = when (conversation) {
        is Conversation.DirectMessage -> MessageRights(inDm = true)
        is Conversation.Channel -> channelRights(conversation.id)
        // A thread's replies are its channel's messages; in a DM thread they are the DM's.
        is Conversation.Thread -> channelId?.let(::channelRights) ?: MessageRights(inDm = true)
    }

    /**
     * A thread's parent row, which its channel's list draws and this store's does not: kept for
     * "who reacted" on the parent (its reactions are not in [rows]).
     */
    fun setParentMessage(message: ChatMessage?) = synchronized(lock) {
        if (parentMessage == message) return
        parentMessage = message
        if (peopleFor?.first == message?.id) publish()
    }

    /** The open "who reacted": each reaction's first people by name, the asked one first. Under [lock]. */
    private fun readPeople(): ReactionPeopleModel? {
        val (messageId, first) = peopleFor ?: return null
        // A thread's parent is not in its rows: the channel's copy of it is.
        val reactions = rows.firstOrNull { it.id == messageId }
            ?.reactions?.filter { it.count > 0u }
            ?.map { reactionModel(it, reactionName(it.emoji), ::customEmoji) }
            ?: parentMessage?.takeIf { it.id == messageId }?.reactions?.filter { it.count > 0 }
            ?: return null
        val ordered = reactions.sortedByDescending { it.key == first }
        return ReactionPeopleModel(
            messageId,
            ordered.map { shown ->
                val users = core.reactionUsers(messageId, shown.key)
                ReactionPeopleGroup(
                    key = shown.key,
                    emoji = shown.emoji,
                    label = shown.label,
                    count = shown.count,
                    people = users.users.map(::reactionPerson),
                    more = users.more.toInt(),
                    customFileId = shown.customFileId,
                )
            },
        )
    }

    /** Core's unread divider for a channel or DM, as the list draws it. Under [lock]. */
    private fun readUnread(): UnreadModel? {
        // Before this visit's open lands, core still holds the last visit's divider.
        if (conversation is Conversation.Thread || landing == 0L) return null
        val marker = core.unreadMarker(conversation) ?: return null
        return UnreadModel(afterKey = marker.afterSeq, count = marker.unreadCount.toInt())
    }

    /**
     * "Seen by" for a DM: who has read the reader's own newest message (sent, not removed), as
     * desktop's `own_latest`. Only at the live edge: away from it, the newest own row loaded isn't
     * the newest there is. Read from core again only when that message changes (a new one, or one
     * removed) or [seenStale] (who read it changed: [seenViewsChanged]); other row changes (a
     * reaction, an edit, a message from them) keep the last answer. An answer for another message,
     * one still loading or failed, or nobody, is no line. Under [lock].
     */
    private fun readSeen(atLiveEdge: Boolean): SeenByModel? {
        val target = if (conversation is Conversation.DirectMessage && atLiveEdge) {
            rows.lastOrNull { it.mine && !it.removed && it.sendState == SendState.Sent && it.id != null }
        } else {
            null
        }
        val id = target?.id
        if (target == null || id == null) {
            seen = null
            seenFor = null
            return null
        }
        if (id == seenFor && !seenStale) {
            // The same message under a new row key (a reload): the same answer, under that row.
            seen = seen?.let { if (it.messageKey == target.seq) it else it.copy(messageKey = target.seq) }
            return seen
        }
        seenFor = id
        seenStale = false
        val view = runCatching { core.seenBy(conversation, id) }.getOrNull()
        seen = view
            ?.takeIf { it.messageId == id && it.state is LoadState.Ready && it.readers.isNotEmpty() }
            ?.let { answer ->
                SeenByModel(
                    messageKey = target.seq,
                    messageId = id,
                    readers = answer.readers.map(::reactionPerson),
                    count = maxOf(answer.count.toInt(), answer.readers.size + answer.more.toInt()),
                )
            }
        return seen
    }

    /** Builds the state from what is held and what core says now. Under [lock]. */
    private fun publish() {
        val typingNames = core.typingUsers(conversation).map(::nameOf)
        stateFlow.value = ChatModel(
            face = face,
            messages = if (retrying.isEmpty() && reacting.isEmpty()) {
                mapped
            } else {
                mapped.map { message ->
                    val state = message.state
                    val busy = if (reacting.isEmpty() || message.reactions.isEmpty()) {
                        message
                    } else {
                        message.copy(reactions = message.reactions.map { it.copy(busy = "${message.id}|${it.key}" in reacting) })
                    }
                    if (state is MessageState.Failed && message.clientNonce in retrying) busy.copy(state = state.copy(retrying = true)) else busy
                }
            },
            atLiveEdge = atLiveEdge,
            atStart = core.atHistoryStart(conversation),
            loadingOlder = loadingOlder,
            olderFailed = olderFailed,
            typing = if (typingNames.isEmpty()) "" else rules.typing(typingNames),
            jump = if (away || !atLiveEdge) rules.jump(newCount) else null,
            connection = connection.toChat(),
            rights = cachedRights ?: readRights().also { cachedRights = it },
            people = readPeople(),
            actionProblem = actionProblem,
            thread = readThread(),
            focusKey = wanted?.let { id -> rows.firstOrNull { it.id == id }?.seq },
            highlightedId = highlighted,
            unread = readUnread(),
            landing = landing,
            landingAt = landingAt,
            visit = visit,
            seen = readSeen(atLiveEdge),
        )
        // Core drops a name once its typing goes quiet, without an event: look again soon.
        if (typingNames.isNotEmpty() && typingCheck?.isActive != true) {
            typingCheck = scope.launch {
                delay(TYPING_RECHECK_MS)
                synchronized(lock) {
                    typingCheck = null
                    publish()
                }
            }
        }
    }
}

/** Core's connection as the screens' line says it. */
internal fun ConnectionState.toChat(): ChatConnection = when (this) {
    ConnectionState.OFFLINE -> ChatConnection.Offline
    ConnectionState.DISCONNECTED -> ChatConnection.Reconnecting
    else -> ChatConnection.Live
}

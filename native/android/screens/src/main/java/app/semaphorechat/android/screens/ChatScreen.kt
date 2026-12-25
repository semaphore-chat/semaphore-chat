// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.RemoteKind
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.LinkCard
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.chat.GifEmbed
import androidx.compose.foundation.clickable
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import app.semaphorechat.android.kit.layout.LocalDetailBeside
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.key
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.AvatarStack
import app.semaphorechat.android.kit.StackPerson
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.chat.DayDivider
import app.semaphorechat.android.kit.chat.ListSeparator
import app.semaphorechat.android.kit.chat.ListSeparatorVariant
import app.semaphorechat.android.kit.chat.UnreadBar
import app.semaphorechat.android.kit.chat.SeenLine
import androidx.compose.runtime.DisposableEffect
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.GifPickerText
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.EmojiPicker
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.chat.reactionKey
import app.semaphorechat.android.kit.chat.JumpToLatest
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.MessageQuoteItem
import app.semaphorechat.android.kit.chat.MessageRow
import app.semaphorechat.android.kit.chat.ReactionChip
import app.semaphorechat.android.kit.chat.ReactionRow
import app.semaphorechat.android.kit.chat.RowState
import app.semaphorechat.android.kit.chat.TypingLine
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import kotlinx.coroutines.launch

/** The chat screen's texts, shared with the tests. */
object ChatText {
    const val LOADING = "Loading messages"
    const val EMPTY_TITLE = "No messages yet."
    const val EMPTY_LINE = "Start the conversation!"
    const val FAILED = "Couldn't load messages"
    const val OLDER_FAILED = "Couldn't load older messages"
    const val TRY_AGAIN = "Try again"
    const val RECONNECTING = "Reconnecting…"
    const val OFFLINE = "You're offline. New messages arrive once you're back."
    const val LIST_TAG = "chat-list"
    const val ATTACH_TITLE = "Attach"
    const val ATTACH_MEDIA = "Photos and videos"
    const val ATTACH_FILES = "Files"
    const val ATTACH_PHOTO = "Take a photo"
    const val ATTACH_VIDEO = "Record a video"
    const val BACK_TO_INBOX = "Back to the inbox"
    fun start(name: String) = "This is the start of #$name."
    /** The unread divider's label (the guide's `ListSeparator` "New"). */
    const val UNREAD = "New"
    const val COULDNT_MARK_READ = "Couldn't mark the conversation as read. Try again."

    /** How many names "Seen by" spells out before "+N" (desktop's `LINE_NAMES`). */
    const val SEEN_NAMES = 2

    /** "Seen by Ava, Ben": the first [SEEN_NAMES] readers. */
    fun seenNames(seen: SeenByModel): String = "Seen by " + seen.readers.take(SEEN_NAMES).joinToString(", ") { it.name }

    /** The readers past the names on the line, never fewer than core counted. */
    private fun seenRest(seen: SeenByModel): Int = (seen.count - seen.readers.take(SEEN_NAMES).size).coerceAtLeast(0)

    /** "+3" after the names, or null when they are everyone. */
    fun seenMore(seen: SeenByModel): String? = seenRest(seen).takeIf { it > 0 }?.let { "+$it" }

    /** What TalkBack reads: "Seen by Ava, Ben and 3 more". */
    fun seenLabel(seen: SeenByModel): String {
        val rest = seenRest(seen)
        return if (rest > 0) "${seenNames(seen)} and $rest more" else seenNames(seen)
    }

    /** The sheet's title: "Seen by Ava" for one, else "Seen by 4". */
    fun seenTitle(seen: SeenByModel): String =
        if (seen.count == 1 && seen.readers.isNotEmpty()) "Seen by ${seen.readers[0].name}" else "Seen by ${seen.count}"

    /** The unread bar: "12 new messages since 3:42 PM", or without the time when it isn't loaded. */
    fun unreadSince(count: Int, since: String?): String {
        val messages = if (count == 1) "1 new message" else "$count new messages"
        return if (since == null) messages else "$messages since ${if (since == "Yesterday") "yesterday" else since}"
    }

    /** What TalkBack says for several arriving messages: "3 new messages" (#1193). */
    fun newMessages(count: Int) = "$count new messages"

    /** What TalkBack says for one: "Ava: hello", or just the words when nobody is named. */
    fun newMessage(author: String, preview: String) = if (author.isEmpty()) preview else "$author: $preview"

    /** The preview of a message whose only words are its files. */
    const val SENT_ATTACHMENT = "Sent an attachment"

    /** The preview of a message with nothing to read. */
    const val NEW_MESSAGE = "New message"

    /** The live region the announcements are read from, for the tests. */
    const val ANNOUNCEMENT_TAG = "chat-announcement"
}

/** The line at the top of a conversation's history: a channel's, or a DM's. */
fun chatStartLine(header: ChatHeaderModel): String =
    header.dm?.let { dmStartLine(header.name, it.isGroup) } ?: ChatText.start(header.name)

/**
 * A conversation's avatar: the other person's (with presence), or the group's stack of at most
 * [max] faces and a count of the rest.
 */
@Composable
internal fun DmLeading(dm: DmHeaderModel, size: AvatarSize = AvatarSize.Md, max: Int = 2) {
    val first = dm.people.firstOrNull()
    if (dm.isGroup || first == null) {
        // The row and the header show the name as text: the stack keeps it out of the merged row.
        AvatarStack(dm.people.map { StackPerson(it.id, it.name, picture = it.avatarFileId) }, max = max, size = AvatarSize.Sm, decorative = true)
    } else {
        Avatar(
            first.name,
            colour = personColour(first.id),
            size = size,
            presence = presenceOf(dm.online, dm.idle),
            decorative = true,
            picture = first.avatarFileId,
        )
    }
}

/** Rows from the oldest loaded at which older ones are fetched, and from the newest for newer. */
private const val PAGE_AHEAD = 10

/** What the chat screen asks of the app. */
class ChatActions(
    val onBack: () -> Unit = {},
    /** A conversation's header was tapped: its details open (members, add people, leave). */
    val onOpenDetails: () -> Unit = {},
    /** A channel header's Members: the community's members open. */
    val onOpenMembers: () -> Unit = {},
    /** A channel header's title or "Channel options": the channel sheet opens. */
    val onOpenChannelMenu: () -> Unit = {},
    /** "Try again" after the first page failed. */
    val onRetry: () -> Unit = {},
    val onLoadOlder: () -> Unit = {},
    val onLoadNewer: () -> Unit = {},
    val onJump: () -> Unit = {},
    /** The unread bar was tapped and the first unread isn't loaded: read the rows around it. */
    val onJumpToUnread: () -> Unit = {},
    /** The unread bar's "Mark as read": the conversation is read to its newest, the divider goes. */
    val onMarkAllRead: () -> Unit = {},
    /** The reader scrolled away from the newest row (`true`), or back to it. */
    val onAwayChanged: (Boolean) -> Unit = {},
    /**
     * For the landing numbered `landing`, now that the list is placed: whether the newest row is in
     * view. Said again when that changes, and for every new landing. Core marks messages read by it.
     */
    val onAtNewest: (landing: Long, at: Boolean) -> Unit = { _, _ -> },
    /** A link was tapped: its checked address (`check_link`'s, never the text it was written as). */
    val onOpenLink: (String) -> Unit = {},
    /** A #channel mention was tapped: the channel and the community core says it is in. */
    val onOpenChannel: (communityId: String, channelId: String) -> Unit = { _, _ -> },
    /** A person's profile, by user id: a message author's name or avatar, or an @mention. */
    val onOpenProfile: (String) -> Unit = {},
    /** The composer's text or caret changed. */
    val onDraftChange: (TextFieldValue) -> Unit = {},
    /** The composer's field has drawn this value (`ComposerField`'s `onShown`). */
    val onDraftShown: (TextFieldValue) -> Unit = {},
    val onSend: () -> Unit = {},
    val onPickMention: (MentionSuggestion) -> Unit = {},
    /** Retry of a failed send, by its client nonce. */
    val onRetrySend: (String) -> Unit = {},
    /** Delete of a failed send, by its client nonce. */
    val onDiscardSend: (String) -> Unit = {},
    /** Pick photos and videos (the system photo picker). */
    val onAttachMedia: () -> Unit = {},
    /** Pick any files (the system's document picker). */
    val onAttachFiles: () -> Unit = {},
    /** Take a photo with the phone's camera app; null: no camera app, the row is hidden. */
    val onTakePhoto: (() -> Unit)? = null,
    /** Record a video with the phone's camera app; null: no camera app, the row is hidden. */
    val onRecordVideo: (() -> Unit)? = null,
    /** Remove a picked file from the composer, by its place in the tray. */
    val onRemoveFile: (Int) -> Unit = {},
    /** Stop copying the picked files in. */
    val onCancelPreparing: () -> Unit = {},
    /** Open a refused edit again with its words. */
    val onEditAgain: () -> Unit = {},
    /** Give a refused edit's words up. */
    val onDiscardRefused: () -> Unit = {},
    /** Open a sent file in another app. */
    val onOpenAttachment: (AttachmentModel) -> Unit = {},
    /**
     * A picture or video tapped: the viewer over the message's [media] (its pictures and videos,
     * in order) at [index]. Without one, the tap opens the file like any other.
     */
    val onOpenMedia: ((media: List<AttachmentModel>, index: Int) -> Unit)? = null,
    /** The picture on this phone of a file still on its way: the nonce, its name and size. */
    val uploadPicture: (String, String, Long) -> String? = { _, _, _ -> null },
    /** Retry a failed upload: the send's client nonce and core's upload id. */
    val onRetryUpload: (String, ULong) -> Unit = { _, _ -> },
    /** Remove an upload from its message: the send's client nonce and core's upload id. */
    val onRemoveUpload: (String, ULong) -> Unit = { _, _ -> },
    /** A DM's call button: start (or join) its call, with the camera on for [video]. */
    val onCall: (video: Boolean) -> Unit = {},
    /** The DM's call is yours: open its screen. */
    val onOpenCall: () -> Unit = {},
    /** Decline the DM's ringing call. */
    val onDeclineCall: () -> Unit = {},
    /** Unblock, on the notice in a DM with someone the reader blocked: their user id (#1259). */
    val onUnblock: (String) -> Unit = {},
    /** Toggles the reader's reaction: the message id and the reaction's key. */
    val onReact: (String, String) -> Unit = { _, _ -> },
    /** Copy puts a message's words on the clipboard. */
    val onCopy: (String) -> Unit = {},
    /** "Copy message link" (#1177): the message's web link to the clipboard; null: no row. */
    val onCopyLink: ((ChatMessage) -> Unit)? = null,
    /** Deletes a message, once the sheet's question was answered. */
    val onDelete: (String) -> Unit = {},
    /** A moderator's removal of someone else's message, with the reason typed (null: none). */
    val onRemove: (String, String?) -> Unit = { id, _ -> onDelete(id) },
    val onPin: (String) -> Unit = {},
    val onUnpin: (String) -> Unit = {},
    /** Who reacted: the message id, and the reaction whose group comes first (null: the message's order). */
    val onShowPeople: (String, String?) -> Unit = { _, _ -> },
    val onHidePeople: () -> Unit = {},
    /** A chip the reader may not toggle here was tapped: say why above the composer. */
    val onCannotReact: () -> Unit = {},
    /** The failed-action line was dismissed. */
    val onDismissProblem: () -> Unit = {},
    /** Reply to a message: the composer shows the reply bar and sends with it. */
    val onReply: (ChatMessage) -> Unit = {},
    /** Edit the reader's own message in the composer. */
    val onEdit: (ChatMessage) -> Unit = {},
    /** Ends the composer's reply or edit (the bar's X, Back, Escape). */
    val onCancelMode: () -> Unit = {},
    /** An edit ended because its message is no longer in the list: the chat says so. */
    val onEditEnded: () -> Unit = {},
    /** A message's thread: "N replies" and "Reply in thread" open it. */
    val onOpenThread: (ChatMessage) -> Unit = {},
    /** The thread header's Follow/Unfollow. */
    val onFollowThread: () -> Unit = {},
    /** Save a sent file or sound where the reader chooses; null: not offered. */
    val onSaveAttachment: ((AttachmentModel) -> Unit)? = null,
    /** The audio row's speed button: the next speed, by the file id. Null: no button. */
    val onAudioSpeed: ((String) -> Unit)? = null,
    /** A reply's quote was tapped: go to the message it quotes, by its id. */
    val onOpenQuote: (String) -> Unit = {},
    /** The list scrolled to the message [ChatModel.focusKey] named: it may be cleared. */
    val onFocusShown: () -> Unit = {},
    /** A thread scrolled to its parent, which is not among its rows: tint it. */
    val onTint: (String) -> Unit = {},
    /** The composer's GIF tab is shown (`true`) or not: only while it is are GIFs read. */
    val onGifShown: (Boolean) -> Unit = {},
    /** The GIF search's text changed. */
    val onGifQuery: (String) -> Unit = {},
    /** A GIF was picked: it is sent as a message of its own. */
    val onGifPick: (GifItem) -> Unit = {},
    /** The GIF grid's end came into view. */
    val onGifMore: () -> Unit = {},
    /** "Try again" after the GIFs failed to load. */
    val onGifRetry: () -> Unit = {},
    /** The GIF notice's Allow: pictures from other sites on (the Privacy setting). */
    val onGifAllow: () -> Unit = {},
    /** An audio attachment's Play, Pause, Resume or replay, by its file id. */
    val onAudioPlayPause: (String) -> Unit = {},
    /** An audio attachment's seek bar moved, by its file id and the position in ms. */
    val onAudioSeek: (String, Long) -> Unit = { _, _ -> },
)

/** The composer's GIF tab, when the server offers GIF search: the search's text, and what it shows (null until shown). */
data class GifTab(val query: String = "", val panel: GifPanel? = null)

/** The composer panel's tabs (Discord's phone picker): emoji, and GIFs when the server has them. */
object ExpressionText {
    const val EMOJI = "Emoji"
    const val GIFS = GifPickerText.TAB
    const val TABS = "Emoji and GIFs"
    const val EMOJI_TAB = "emoji"
    const val GIF_TAB = "gifs"
}

/**
 * Inserts [text] at the caret of [value], replacing the selection, and puts the caret after it
 * (the composer's emoji picker).
 */
fun insertAtCaret(value: TextFieldValue, text: String): TextFieldValue {
    val length = value.text.length
    val start = minOf(value.selection.start, value.selection.end).coerceIn(0, length)
    val end = maxOf(value.selection.start, value.selection.end).coerceIn(0, length)
    return TextFieldValue(value.text.replaceRange(start, end, text), TextRange(start + text.length))
}

/**
 * A text channel on a phone (the web Lounge's `ChannelChat` at phone width): the header with Back,
 * the connection line, the message list or why there is none, "Jump to latest", the typing
 * line and the composer (or the line saying why the reader can't post). The screen follows the
 * keyboard: `safeDrawingPadding` includes the IME's inset (the activity resizes for it). The list
 * is newest at the bottom ([LazyColumn] with `reverseLayout`), keyed by core's row `seq`, so older pages land above what is read without moving it, and new messages land below.
 */
@Composable
fun ChatScreen(
    header: ChatHeaderModel,
    chat: ChatModel,
    format: ChatFormat,
    actions: ChatActions,
    listState: LazyListState = rememberLazyListState(),
    draft: TextFieldValue = TextFieldValue(),
    composer: ComposerModel = ComposerModel(),
    attaching: Boolean = false,
    onAttachingChange: (Boolean) -> Unit = {},
    /** The message whose actions are open at the start (a story's; the screen keeps it after). */
    initialActionsFor: Long? = null,
    /** Delete's question is showing at the start (a story's). */
    initialConfirming: Boolean = false,
    /**
     * The emoji picker's data. Given, "More reactions" and the composer's emoji button open the
     * picker; null (no core behind the screen), neither is drawn.
     */
    emoji: EmojiData? = null,
    /** The message whose reaction picker is open at the start (a story's). */
    initialReactFor: Long? = null,
    /** The composer's emoji panel is open at the start (a story's). */
    initialEmojiPanel: Boolean = false,
    /** The composer's GIF tab; null when the server offers no GIF search. */
    gifs: GifTab? = null,
    /** The panel opens on its GIF tab (a story's). */
    initialGifTab: Boolean = false,
    /** The audio attachment playing (or loading, paused or failed), if any: its row shows this. */
    audio: AudioPlayback = AudioPlayback(),
) {
    // The message whose actions are open, and whether Delete's question shows. Saved by message id
    // (as the picker's and Select text's), not row key: keys start over in a new process.
    fun savedIdOf(key: Long?) = key?.let { wanted -> chat.messages.firstOrNull { it.key == wanted }?.savedId }
    var actionId by rememberSaveable { mutableStateOf(savedIdOf(initialActionsFor)) }
    var confirming by rememberSaveable { mutableStateOf(initialConfirming) }
    // The message the reaction picker is for, and whether the composer's emoji panel is open.
    var reactId by rememberSaveable { mutableStateOf(savedIdOf(initialReactFor)) }
    var selectId by rememberSaveable { mutableStateOf<String?>(null) }
    var emojiPanel by rememberSaveable { mutableStateOf(initialEmojiPanel) }
    val reactMessage = chat.messages.saved(reactId)
    val actionMessage = chat.messages.saved(actionId)
    // A restored screen loads first: only a loaded list can say a saved message is not there.
    val ready = chat.face == ChatFace.Ready
    val canPost = composer.access == ComposerAccess.Open
    val actionModel = actionMessage?.let { messageActions(it, chat.rights, canPost) }
    // The message went (deleted, or its window reset) or lost every action: close the sheet.
    val stale = actionId != null && ready && (actionMessage == null || actionModel == null)
    LaunchedEffect(stale) {
        if (stale) {
            actionId = null
            confirming = false
        }
    }
    // The same for the picker: its message went, or the reader may no longer react to it.
    val reactStale = reactId != null && ready && (reactMessage?.id == null || !chat.rights.canReact || emoji == null)
    LaunchedEffect(reactStale) { if (reactStale) reactId = null }
    // The message being edited went (deleted, removed, its window reset): the edit ends, and the
    // chat says why on its problem line.
    val editing = composer.mode as? ComposerMode.Editing
    val editGone = editing != null && chat.face == ChatFace.Ready &&
        chat.messages.none { it.id == editing.messageId && !it.removed }
    LaunchedEffect(editGone) {
        if (editGone) {
            actions.onCancelMode()
            actions.onEditEnded()
        }
    }
    // TalkBack's announcement of messages arriving while the reader is scrolled up (#1193):
    // MessageAnnouncer decides, the polite live region in the root Box says it, and a timer is the
    // desktop's two-second window. A landing (a page of history, a conversation opened again) is a
    // reset: the batch it interrupts is dropped, and its timer says nothing.
    val announcer = remember { MessageAnnouncer() }
    var announcement by remember { mutableStateOf("") }
    val announcementTimer = remember { mutableStateOf<Job?>(null) }
    val lastLanding = remember { mutableStateOf(chat.landing) }
    // Away as it was before this change: rows landing at the live edge move the list's anchor for
    // a frame (the newest row slides in below), which must not read as the reader having scrolled up.
    val lastAway = remember { mutableStateOf(false) }
    val announceScope = rememberCoroutineScope()
    // The Jump to latest control's signal: the list has moved off its newest row.
    val away by remember(listState) { derivedStateOf { listState.firstVisibleItemIndex > 0 } }
    LaunchedEffect(chat.messages, away, chat.atLiveEdge, chat.face, chat.landing) {
        if (chat.landing != lastLanding.value) {
            lastLanding.value = chat.landing
            announcer.reset()
            announcementTimer.value?.cancel()
            announcementTimer.value = null
        }
        val awayBefore = lastAway.value
        lastAway.value = away
        // A detached list is not away from the live edge but at it: its newer pages are history.
        val windowStarted = announcer.observe(
            chat.messages,
            away = awayBefore && chat.atLiveEdge,
            loading = chat.face != ChatFace.Ready,
        )
        if (windowStarted) {
            val epoch = announcer.epoch()
            announcementTimer.value = announceScope.launch(UiDispatcher) {
                delay(ANNOUNCEMENT_WINDOW_MS)
                announcementTimer.value = null
                val said = announcer.flush(epoch) ?: return@launch
                // A live region only says a change: clear it, then set the words a frame later.
                announcement = ""
                delay(ANNOUNCEMENT_SETTLE_MS)
                announcement = said.text
            }
        }
    }
    DisposableEffect(Unit) {
        onDispose {
            announcementTimer.value?.cancel()
            announcementTimer.value = null
        }
    }
    Box(Modifier.fillMaxSize()) {
    PaneColumn {
        PaneIsland(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) {
            // A DM with someone the reader blocked: no calls either, as no messages (#1259).
            val blockedPartner = (composer.access as? ComposerAccess.Blocked)?.kind is BlockedKind.BlockedUser
            ChatHeader(header, actions, callsBlocked = blockedPartner)
            header.call?.takeIf { it.mode == DmCallMode.Ringing }?.let { call ->
                Box(Modifier.padding(horizontal = Tokens.Space.Sm).padding(bottom = Tokens.Space.Sm)) {
                    IncomingCallBanner(
                        name = call.caller ?: header.name,
                        isGroup = call.isGroup,
                        onJoin = { actions.onCall(false) },
                        onDecline = actions.onDeclineCall,
                        elsewhere = call.elsewhere,
                        // A 1:1's ring: the other person is the caller.
                        picture = header.dm?.takeIf { !call.isGroup }?.people?.singleOrNull()?.avatarFileId,
                    )
                }
            }
            ConnectionLine(chat.connection)
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when (val face = chat.face) {
                    ChatFace.Loading -> LoadingRows()
                    is ChatFace.Failed -> StateMessage(ChatText.FAILED, face.message) {
                        Button(ChatText.TRY_AGAIN, onClick = actions.onRetry)
                    }
                    ChatFace.Ready -> if (chat.messages.isEmpty()) {
                        StateMessage(ChatText.EMPTY_TITLE, ChatText.EMPTY_LINE)
                    } else {
                        ChatList(chatStartLine(header), chat, format, actions, listState, away, audio) { actionId = it.savedId }
                    }
                }
            }
            chat.actionProblem?.let { ActionProblem(it, actions.onDismissProblem) }
            TypingLine(chat.typing)
            val scope = rememberCoroutineScope()
            // Sending needs the list loaded: the pending row is what carries the text once sent.
            ComposerArea(
                if (header.dm != null) "" else header.name,
                draft,
                composer,
                actions,
                ready = chat.face == ChatFace.Ready,
                onAttach = { onAttachingChange(true) },
                emoji = emoji,
                emojiOpen = emojiPanel,
                onEmojiOpenChange = { emojiPanel = it },
                gifs = gifs,
                initialGifTab = initialGifTab,
            ) {
                val saving = composer.mode is ComposerMode.Editing
                actions.onSend()
                // What was sent lands at the bottom: go there, as Discord does. From history the
                // store brings the newest rows back before it sends. A saved edit stays where it is.
                if (!saving) scope.launch { listState.scrollToItem(0) }
            }
        }
    }
    // What "3 new messages" or "Ava: hello" is read from: a polite live region with no look.
    Box(
        Modifier
            .size(Tokens.Space.Xs)
            .testTag(ChatText.ANNOUNCEMENT_TAG)
            .semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = announcement
            },
    )
    // The sheets draw over the frame themselves, with the chat's locals (the picker's pictures).
    AttachSheet(attaching, onClose = { onAttachingChange(false) }, actions)
    MessageActionsSheet(
        actionMessage,
        actionModel,
        confirming,
        onConfirmingChange = { confirming = it },
        onClose = {
            actionId = null
            confirming = false
        },
        actions,
        onMoreReactions = emoji?.let { { key -> reactId = savedIdOf(key) } },
        onReplyInThread = { message -> actions.onOpenThread(message) },
        emoji = emoji,
        onSelectText = { selectId = it.savedId },
    )
    SelectTextSheet(selectId, chat.messages, ready, onClose = { selectId = null })
    ReactionPickerSheet(emoji, reactMessage, onClose = { reactId = null }, actions)
    ReactionPeopleSheet(chat.people, onClose = actions.onHidePeople)
    }
}

/**
 * "More reactions": the emoji picker as a sheet (the web's `EmojiPickerSheet` titled "Add
 * reaction"). A pick toggles that reaction on [message] (a toggle, so a reaction the reader
 * already has is taken back) and closes the sheet, as Discord does.
 */
@Composable
internal fun ReactionPickerSheet(emoji: EmojiData?, message: ChatMessage?, onClose: () -> Unit, actions: ChatActions) {
    Sheet(open = emoji != null && message?.id != null, onClose = onClose, title = EmojiPickerText.ADD_REACTION) {
        val id = message?.id
        if (emoji == null || id == null) return@Sheet
        // The sheet is as tall as it may be and stays so as the results change.
        EmojiPicker(
            emoji,
            onPick = { cell ->
                onClose()
                actions.onReact(id, cell.reactionKey())
            },
            modifier = Modifier.weight(1f),
        )
    }
}

/** What to attach: photos and videos through the photo picker, any file, or a new photo or video from the camera app. */
@Composable
internal fun AttachSheet(open: Boolean, onClose: () -> Unit, actions: ChatActions) {
    Sheet(open = open, onClose = onClose, title = ChatText.ATTACH_TITLE) {
        ListRow(ChatText.ATTACH_MEDIA, leading = { Icon(Icons.Image, size = IconSize.Md) }, onClick = {
            onClose()
            actions.onAttachMedia()
        })
        ListRow(ChatText.ATTACH_FILES, leading = { Icon(Icons.Paperclip, size = IconSize.Md) }, onClick = {
            onClose()
            actions.onAttachFiles()
        })
        actions.onTakePhoto?.let { take ->
            ListRow(ChatText.ATTACH_PHOTO, leading = { Icon(Icons.Camera, size = IconSize.Md) }, onClick = {
                onClose()
                take()
            })
        }
        actions.onRecordVideo?.let { record ->
            ListRow(ChatText.ATTACH_VIDEO, leading = { Icon(Icons.Video, size = IconSize.Md) }, onClick = {
                onClose()
                record()
            })
        }
    }
}

@Composable
private fun ChatHeader(header: ChatHeaderModel, actions: ChatActions, callsBlocked: Boolean = false) {
    val onBack = actions.onBack
    Row(
        modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        val dm = header.dm
        if (!(header.firstLevel && LocalDetailBeside.current)) {
            IconButton(Icons.ArrowLeft, label = if (dm != null) ChatText.BACK_TO_INBOX else LoungeText.BACK, onClick = onBack)
        }
        if (dm == null) {
            Icon(
                when (header.icon) {
                    ChannelIcon.Hash -> Icons.Hash
                    ChannelIcon.Lock -> Icons.Lock
                    ChannelIcon.Megaphone -> Icons.Megaphone
                },
                size = IconSize.Md,
            )
        } else {
            // One face and the count: the header's call buttons and Info leave a phone's group name little room.
            DmLeading(dm, max = 1)
        }
        val subtitle = if (dm != null) dmSubtitle(dm).orEmpty() else header.community
        // A channel's title opens its sheet, as Discord's; "Channel options" below is the visible way.
        val titleTap = if (dm == null && header.menu) {
            Modifier.clickable(onClickLabel = ChannelMenuText.OPEN, role = Role.Button, onClick = actions.onOpenChannelMenu)
        } else {
            Modifier
        }
        Column(Modifier.weight(1f).then(titleTap)) {
            Text(header.name, variant = TextVariant.Name, heading = true, truncate = true)
            if (subtitle.isNotEmpty()) {
                Text(subtitle, variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
            }
        }
        header.call?.let { call -> DmCallButtons(call, actions, enabled = !callsBlocked) }
        if (dm != null) IconButton(Icons.Info, label = PeopleText.DETAILS, onClick = actions.onOpenDetails, selected = header.listShown)
        if (dm == null && header.members) IconButton(Icons.Users, label = MembersText.OPEN, onClick = actions.onOpenMembers, selected = header.listShown)
        if (dm == null && header.menu) IconButton(Icons.Ellipsis, label = ChannelMenuText.OPEN, onClick = actions.onOpenChannelMenu)
    }
}

/** The DM header's call buttons: voice and video, or "Open call" while the call is yours. */
@Composable
private fun DmCallButtons(call: DmCallModel, actions: ChatActions, enabled: Boolean = true) {
    when (call.mode) {
        DmCallMode.InCall, DmCallMode.Joining ->
            IconButton(Icons.Phone, label = DmCallText.OPEN, onClick = actions.onOpenCall, variant = IconButtonVariant.Soft, selected = true)
        DmCallMode.Idle, DmCallMode.Ringing -> {
            // Off in a DM with someone blocked: a call can't start there.
            IconButton(Icons.Phone, label = DmCallText.VOICE, onClick = { actions.onCall(false) }, enabled = enabled)
            IconButton(Icons.Video, label = DmCallText.VIDEO, onClick = { actions.onCall(true) }, enabled = enabled)
        }
    }
}

@Composable
internal fun ConnectionLine(connection: ChatConnection) {
    val text = when (connection) {
        ChatConnection.Live -> return
        ChatConnection.Reconnecting -> ChatText.RECONNECTING
        ChatConnection.Offline -> ChatText.OFFLINE
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Xs)
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        if (connection == ChatConnection.Reconnecting) Spinner(size = SpinnerSize.Sm) else Icon(Icons.Info, size = IconSize.Sm)
        Text(text, variant = TextVariant.Small, tone = TextTone.Secondary)
    }
}

@Composable
internal fun LoadingRows() {
    Column(
        Modifier.fillMaxSize().padding(Tokens.Space.Md),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
    ) {
        Text(ChatText.LOADING, variant = TextVariant.Small, tone = TextTone.Secondary)
        repeat(6) { index ->
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                Skeleton(SkeletonShape.TextLines(if (index % 2 == 0) 2 else 1), Modifier.weight(1f))
            }
        }
    }
}

@Composable
internal fun StateMessage(title: String, line: String?, action: (@Composable () -> Unit)? = null) {
    Column(
        Modifier.fillMaxSize().padding(Tokens.Space.Lg),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm, Alignment.Bottom),
    ) {
        Text(title, variant = TextVariant.Title, heading = true)
        line?.let { Text(it, tone = TextTone.Secondary) }
        action?.invoke()
    }
}

@Composable
private fun ChatList(
    startLine: String,
    chat: ChatModel,
    format: ChatFormat,
    actions: ChatActions,
    listState: LazyListState,
    /** The reader scrolled off the newest row (the screen's, shared with the announcements). */
    away: Boolean,
    audio: AudioPlayback,
    onMessageActions: (ChatMessage) -> Unit,
) {
    val unreadAfter = chat.unread?.afterKey
    val entries = remember(chat.messages, format, unreadAfter) { chatEntries(chat.messages, format, unreadAfter).asReversed() }
    val dividerIndex = remember(entries) { entries.indexOfFirst { it is ChatEntry.Unread } }
    val scope = rememberCoroutineScope()
    // "Seen by"'s list of everyone, opened from its line; it closes when the line goes.
    var seenOpen by rememberSaveable { mutableStateOf(false) }
    val showSeen = { seenOpen = true }
    val seenGone = chat.seen == null
    LaunchedEffect(seenGone) { if (seenGone) seenOpen = false }

    // Read at composition, before the new rows are laid out: was the newest row on screen?
    val newest = chat.messages.lastOrNull()?.key
    // Whether the rows drawn before these reached the newest there is. A plain holder: only the
    // next change reads it.
    val reachedNewest = remember(listState) { BooleanArray(1) { chat.atLiveEdge } }
    val pinned = remember(newest, listState) { listState.firstVisibleItemIndex == 0 && reachedNewest[0] }
    SideEffect { reachedNewest[0] = chat.atLiveEdge }
    LaunchedEffect(newest) {
        // A new row below one the reader was at: follow it. Scrolled up, the row they read stays
        // put, and so does the last row loaded while newer ones weren't: following a page of
        // history would pull the list on to the newest and read it all unseen.
        if (pinned && chat.atLiveEdge) listState.goTo(0)
    }
    // A mention's or a thread parent's message: shown where it is.
    LaunchedEffect(chat.focusKey, entries) {
        val focus = chat.focusKey ?: return@LaunchedEffect
        val index = entries.indexOfFirst { it.key == "m-$focus" }
        if (index >= 0) {
            listState.goTo(index)
            actions.onFocusShown()
        }
    }

    // The list is put where core says ([ChatModel.landingAt]), once per landing. Until it's placed
    // nothing is said about the newest row, so an open doesn't read what the reader hasn't seen.
    var placedLanding by remember(listState) { mutableStateOf(-1L) }
    val placed = chat.landing != 0L && placedLanding == chat.landing
    LaunchedEffect(chat.landing, chat.landingAt, dividerIndex, chat.messages.isEmpty(), chat.focusKey) {
        val landing = chat.landing
        if (landing == 0L || placedLanding == landing || chat.messages.isEmpty()) return@LaunchedEffect
        // A message to show wins over every landing. A divider whose row isn't loaded has nowhere
        // to go: this landing is done all the same, so a divider that comes later moves nothing.
        if (chat.focusKey == null) {
            when (chat.landingAt) {
                LandingAt.Kept, LandingAt.Message -> Unit
                LandingAt.Newest -> listState.goTo(0)
                // Straight to the divider, never by way of the newest end: standing there even for a
                // moment asks for the next page, which pulls a list in history along. With less
                // below the divider than the screen holds, the scroll stops at that end by itself.
                LandingAt.Unread -> if (dividerIndex >= 0) {
                    // The rows with the divider among them, once laid out.
                    snapshotFlow { listState.layoutInfo.totalItemsCount }.first { it > dividerIndex }
                    placeAtTop(listState, dividerIndex)
                } else {
                    listState.goTo(0)
                }
            }
        }
        placedLanding = landing
    }

    // The bar shows while the divider is above the screen (or not loaded), until the reader has
    // been at the newest row: reading on below the divider, it takes them back to it.
    var readToNewest by remember(listState, chat.landing) { mutableStateOf(false) }
    val dividerAbove by remember(listState, dividerIndex) {
        derivedStateOf {
            val top = listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: return@derivedStateOf false
            dividerIndex < 0 || dividerIndex > top
        }
    }
    val since = remember(chat.messages, unreadAfter) {
        val after = chat.messages.indexOfFirst { it.key == unreadAfter }
        if (after >= 0) chat.messages.getOrNull(after + 1)?.sentAtMs else null
    }

    // Everything read from the list is keyed on it, and every effect on the actions: one call site
    // shows one channel, then another (a #mention, then Back), each with its own list and actions.
    LaunchedEffect(away, actions) { actions.onAwayChanged(away) }
    // Keyed on the landing: core waits for a word on each one, also one that moved nothing.
    LaunchedEffect(chat.landing, newest, away, chat.atLiveEdge, placed, actions) {
        if (!placed) return@LaunchedEffect
        // After the frame that lays these rows out: before it the list still sits at the end of
        // the last ones, and a page just arrived below would read as the newest being in view.
        withFrameNanos {}
        val atNewest = listState.firstVisibleItemIndex == 0 && chat.atLiveEdge
        if (atNewest) readToNewest = true
        actions.onAtNewest(chat.landing, atNewest)
    }

    val nearTop by remember(listState) {
        derivedStateOf {
            val info = listState.layoutInfo
            val last = info.visibleItemsInfo.lastOrNull()?.index ?: 0
            info.totalItemsCount > 0 && last >= info.totalItemsCount - PAGE_AHEAD
        }
    }
    LaunchedEffect(nearTop, chat.messages.size, chat.atStart, chat.loadingOlder, chat.olderFailed, actions) {
        if (nearTop && !chat.atStart && !chat.loadingOlder && chat.olderFailed == null) actions.onLoadOlder()
    }
    val nearBottom by remember(listState) { derivedStateOf { listState.firstVisibleItemIndex < PAGE_AHEAD } }
    // Not before the list is placed: until then it stands at the newest end of whatever rows came,
    // and a page asked for from there arrives under a reader who is about to be somewhere else.
    LaunchedEffect(nearBottom, chat.messages.size, chat.atLiveEdge, placed, actions) {
        if (placed && nearBottom && !chat.atLiveEdge) actions.onLoadNewer()
    }

    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            state = listState,
            reverseLayout = true,
            modifier = Modifier.fillMaxSize().testTag(ChatText.LIST_TAG),
            contentPadding = PaddingValues(vertical = Tokens.Space.Sm),
        ) {
            items(entries, key = { it.key }, contentType = { it::class }) { entry ->
                when (entry) {
                    is ChatEntry.Day -> DayDivider(entry.label)
                    is ChatEntry.Unread -> ListSeparator(ChatText.UNREAD, ListSeparatorVariant.Unread)
                    is ChatEntry.Message -> MessageItem(
                        entry,
                        format,
                        actions,
                        chat.rights,
                        audio,
                        onMessageActions,
                        seen = chat.seen?.takeIf { it.messageKey == entry.message.key },
                        onShowSeen = showSeen,
                        highlighted = entry.message.id != null && entry.message.id == chat.highlightedId,
                    )
                }
            }
            item(key = "top", contentType = "top") { ListTop(startLine, chat, actions.onLoadOlder) }
        }
        chat.jump?.let { jump ->
            JumpToLatest(
                jump.text,
                jump.name,
                jump.counted,
                onJump = {
                    actions.onJump()
                    scope.launch { listState.scrollToItem(0) }
                },
                modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = Tokens.Space.Sm),
            )
        }
        val unread = chat.unread
        if (unread != null && placed && !readToNewest && dividerAbove) {
            UnreadBar(
                ChatText.unreadSince(unread.count, since?.let(format::listTime)),
                // Not loaded: the app reads the rows around it, and their landing places it.
                onJump = {
                    if (dividerIndex >= 0) scope.launch { placeAtTop(listState, dividerIndex) } else actions.onJumpToUnread()
                },
                onMarkRead = actions.onMarkAllRead,
                modifier = Modifier.align(Alignment.TopCenter).padding(horizontal = Tokens.Space.Sm, vertical = Tokens.Space.Xs),
            )
        }
    }
    SeenBySheet(chat.seen?.takeIf { seenOpen }, onClose = { seenOpen = false })
}

/**
 * Scrolls to [index] and returns once the list is laid out there. `scrollToItem` measures the list
 * at once, which Compose refuses while it is measuring: a Compose test rule starts effects right
 * there (#1717). This leaves it to the list's next measure, before anything more is drawn. A list
 * that is being scrolled still goes through `scrollToItem`, which gives way to a finger.
 */
private suspend fun LazyListState.goTo(index: Int, offset: Int = 0) {
    if (isScrollInProgress) return scrollToItem(index, offset)
    val before = layoutInfo
    requestScrollToItem(index, offset)
    snapshotFlow { layoutInfo }.first { it !== before }
}

/**
 * Brings the list's [index] to the top of the screen, the newer rows below it. The list is
 * reversed and an item's offset counts from the bottom, so that is the item after it (an older row,
 * or the list's top) standing just above the screen: no need to know how tall [index] is. With less
 * than a screen of newer rows the list stops at their end by itself.
 */
private suspend fun placeAtTop(listState: LazyListState, index: Int) {
    val height = listState.layoutInfo.viewportEndOffset
    listState.goTo(index + 1, -height)
    // Laid out at another height (the keyboard came in that measure), or moved by a finger before
    // it was laid out: once more, from a frame, as the list drops a request made inside its own
    // measure.
    val info = listState.layoutInfo
    if (info.viewportEndOffset != height || info.visibleItemsInfo.none { it.index == index }) {
        withFrameNanos {}
        listState.goTo(index + 1, -listState.layoutInfo.viewportEndOffset)
    }
}

@Composable
internal fun MessageItem(
    entry: ChatEntry.Message,
    format: ChatFormat,
    actions: ChatActions,
    rights: MessageRights,
    audio: AudioPlayback,
    onMessageActions: (ChatMessage) -> Unit,
    /** Inside a thread: no "N replies" link (the thread's own count is the divider) and no nested thread. */
    inThread: Boolean = false,
    /** "Seen by" when this is the reader's own newest message in a DM. */
    seen: SeenByModel? = null,
    /** A tap on "Seen by" in a group DM: everyone who has seen it. */
    onShowSeen: () -> Unit = {},
    highlighted: Boolean = false,
    onOpenQuote: (String) -> Unit = actions.onOpenQuote,
) {
    val message = entry.message
    // A GIF message draws the GIF instead of its link while pictures from other sites are on and
    // it loads; off, or when it won't load, the link and its card stand (the web's GifEmbed).
    val pictures = LocalRemotePictures.current
    val gifFlow = remember(pictures, message.gif) {
        if (pictures != null && message.gif != null && !message.removed) pictures.picture(message.gif, RemoteKind.Gif) else null
    }
    val gifPicture = gifFlow?.collectOnMain()?.value
    val showGif = gifPicture != null && gifPicture != RemotePicture.Failed
    val cards = if (showGif || message.removed) emptyList() else message.linkCards
    val hasFiles = message.attachments.isNotEmpty() || message.uploads.isNotEmpty()
    MessageRow(
        author = message.author,
        authorColourId = message.authorId,
        authorPicture = message.authorAvatarFileId,
        authorColour = authorColour(message.authorId),
        time = format.time(message.sentAtMs),
        pieces = if (showGif) emptyList() else message.pieces,
        continued = entry.continued,
        mentioned = message.mentionsMe,
        edited = message.edited,
        removed = message.removed,
        state = when (val state = message.state) {
            MessageState.Sent -> RowState.Sent
            MessageState.Pending -> RowState.Pending
            is MessageState.Failed -> RowState.Failed(state.reason, state.retrying)
        },
        quote = message.replyTo?.let {
            MessageQuoteItem(it.author, it.text, it.deleted, authorColour = authorColour(it.authorId.takeUnless { _ -> it.deleted }), mark = it.mark)
        },
        replyCount = if (inThread) 0 else message.replyCount,
        highlighted = highlighted,
        tag = ChatKitText.APP_TAG.takeIf { message.webhook },
        pinned = message.pinned,
        lastReply = message.lastReplyAtMs?.let(format::lastReply),
        removedBy = message.removedBy,
        onOpenQuote = message.replyTo?.messageId?.let { id -> { onOpenQuote(id) } },
        extras = message.extras,
        attachments = if (!hasFiles && !showGif && cards.isEmpty()) null else {
            {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    if (showGif) GifEmbed(message.gif!!, onOpen = { actions.onOpenLink(message.gif) }) {}
                    cards.forEach { card ->
                        LinkCard(card.site, card.title, card.description, card.imageUrl, onOpen = { actions.onOpenLink(card.url) })
                    }
                    if (hasFiles) Attachments(message, actions, audio)
                }
            }
        },
        onLink = actions.onOpenLink,
        onMention = { target -> openMention(target, actions) },
        onAuthor = message.authorId.takeIf { it.isNotBlank() && !message.webhook }?.let { id -> { actions.onOpenProfile(id) } },
        onRetry = message.clientNonce?.takeIf { message.state is MessageState.Failed }?.let { nonce -> { actions.onRetrySend(nonce) } },
        onDelete = message.clientNonce?.takeIf { message.state is MessageState.Failed }?.let { nonce -> { actions.onDiscardSend(nonce) } },
        reactions = message.reactions.takeIf { it.isNotEmpty() && message.id != null }?.let { list ->
            {
                ReactionRow {
                    list.forEach { reaction ->
                        ReactionChip(
                            emoji = reaction.emoji,
                            label = reaction.label,
                            count = reaction.count,
                            mine = reaction.mine,
                            busy = reaction.busy,
                            unavailable = !rights.canReact,
                            onUnavailable = actions.onCannotReact,
                            onToggle = { actions.onReact(message.id!!, reaction.key) },
                            customFileId = reaction.customFileId,
                            onShowPeople = { actions.onShowPeople(message.id!!, reaction.key) },
                        )
                    }
                }
            }
        },
        // Only a message with something to offer long-presses to actions; TalkBack gets no custom
        // action for one without.
        onLongPress = messageActions(message, rights)?.let { { onMessageActions(message) } },
        onOpenThread = message.id?.takeIf { !inThread && message.replyCount > 0 && !message.removed }?.let { { actions.onOpenThread(message) } },
        seen = seen?.let { line ->
            {
                SeenLine(
                    ChatText.seenNames(line),
                    ChatText.seenMore(line),
                    label = ChatText.seenLabel(line),
                    // One reader is all the line says; with more, a tap lists them.
                    onShow = onShowSeen.takeIf { line.count > 1 },
                )
            }
        },
    )
}

/** Why the last reaction, delete or pin failed: a polite line above the composer, with Dismiss. */
@Composable
internal fun ActionProblem(text: String, onDismiss: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.Md).semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Icon(Icons.CircleAlert, size = IconSize.Sm, colour = app.semaphorechat.android.kit.Kit.palette.danger)
        Box(Modifier.weight(1f)) { Text(text, variant = TextVariant.Small, tone = TextTone.Danger) }
        IconButton(Icons.X, label = MessageActionText.DISMISS, onClick = onDismiss, size = ButtonSize.Sm)
    }
}

/** The top of the list: the conversation's start, older rows on their way, or why they aren't. */
@Composable
private fun ListTop(startLine: String, chat: ChatModel, onLoadOlder: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(Tokens.Space.Md),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        horizontalAlignment = if (chat.atStart) Alignment.Start else Alignment.CenterHorizontally,
    ) {
        when {
            chat.atStart -> Text(startLine, variant = TextVariant.Title, heading = true)
            chat.olderFailed != null -> {
                Text(ChatText.OLDER_FAILED, variant = TextVariant.Small, tone = TextTone.Secondary)
                Button(ChatText.TRY_AGAIN, onClick = onLoadOlder, size = ButtonSize.Sm)
            }
            else -> Spinner(size = SpinnerSize.Md, label = ChatText.LOADING)
        }
    }
}

/** A tapped mention: a #channel opens it, an @person their profile; the rest are only drawn. */
internal fun openMention(target: MentionTarget, actions: ChatActions) = when (target) {
    is MentionTarget.Channel -> actions.onOpenChannel(target.communityId, target.id)
    is MentionTarget.User -> actions.onOpenProfile(target.id)
    MentionTarget.None, MentionTarget.Hidden -> Unit
}

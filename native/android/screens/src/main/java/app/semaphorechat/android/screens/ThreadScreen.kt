// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.DayDivider
import app.semaphorechat.android.kit.chat.EmojiData
import kotlinx.coroutines.launch

/** The thread screen's texts, shared with the tests. */
object ThreadText {
    const val TITLE = "Thread"
    const val FOLLOW = "Follow thread"
    const val UNFOLLOW = "Unfollow thread"
    const val LOADING = "Loading the thread"
    const val FAILED = "Couldn't load replies"
    const val GONE_TITLE = "This thread is gone"
    const val GONE_LINE = "The message it was on may have been deleted, or the link is wrong."
    const val BACK = "Back to the channel"
    const val BACK_TO_CONVERSATION = "Back to the conversation"
    fun backTo(channel: String) = "Back to #$channel"
    const val PARENT_MISSING = "The message this thread is on isn't here yet."
    const val NO_REPLIES = "No replies yet"
    const val PLACEHOLDER = "Reply in thread"
    const val LIST_TAG = "thread-list"
    fun replies(count: Int) = ChatKitText.replies(count)
    /** The divider under the parent: its count, or that there are none. */
    fun replyCount(count: Int) = if (count == 0) NO_REPLIES else replies(count)
}

/**
 * A thread on a phone (the web's `ThreadView`): the parent message at the top, its replies oldest
 * first under it, and the channel's composer at the bottom with the reply and edit modes. The
 * header has Back and a Follow/Unfollow toggle. The list is not the chat's reversed one: a thread
 * reads from its parent down.
 *
 * [parent] is the channel's (or DM's) copy of the parent message, which may not have loaded yet.
 * [thread] is core's header state; a parent that is gone reads as [ThreadHeaderModel.failed] and
 * takes the composer with it, as the web does. Nothing is marked read here: a thread has no read
 * state of its own.
 */
@Composable
fun ThreadScreen(
    thread: ThreadHeaderModel,
    channelName: String,
    /** Back's spoken name ("Back to #design"). */
    backLabel: String = ThreadText.BACK,
    parent: ChatMessage?,
    chat: ChatModel,
    format: ChatFormat,
    actions: ChatActions,
    listState: LazyListState = rememberLazyListState(),
    draft: TextFieldValue = TextFieldValue(),
    composer: ComposerModel = ComposerModel(),
    attaching: Boolean = false,
    onAttachingChange: (Boolean) -> Unit = {},
    emoji: EmojiData? = null,
    /** The composer's GIF tab; null when the server offers no GIF search. */
    gifs: GifTab? = null,
    /** The audio attachment playing (or loading, paused or failed), if any: its row shows this. */
    audio: AudioPlayback = AudioPlayback(),
) {
    // By message id, not row key: the parent and the replies are two windows, and their seqs can
    // coincide.
    var actionId by rememberSaveable { mutableStateOf<String?>(null) }
    var confirming by rememberSaveable { mutableStateOf(false) }
    var reactId by rememberSaveable { mutableStateOf<String?>(null) }
    var selectId by rememberSaveable { mutableStateOf<String?>(null) }
    var emojiPanel by rememberSaveable { mutableStateOf(false) }
    val messages = remember(chat.messages, parent) { listOfNotNull(parent) + chat.messages }
    val actionMessage = actionId?.let { id -> messages.firstOrNull { it.id == id } }
    val canPost = composer.access == ComposerAccess.Open
    val actionModel = actionMessage?.let { messageActions(it, chat.rights, canPost, inThread = true) }
    val stale = actionId != null && (actionMessage == null || actionModel == null)
    LaunchedEffect(stale) {
        if (stale) {
            actionId = null
            confirming = false
        }
    }
    val reactMessage = reactId?.let { id -> messages.firstOrNull { it.id == id } }
    val reactStale = reactId != null && (reactMessage?.id == null || !chat.rights.canReact || emoji == null)
    LaunchedEffect(reactStale) { if (reactStale) reactId = null }

    // The replies as one list with the parent, so a first reply on the parent's day gets no
    // second day divider under the count; one on a later day keeps its divider. The parent
    // itself is drawn above the count.
    val entries = remember(parent, chat.messages, format) { threadEntries(parent, chat.messages, format) }
    val gone = thread.failed != null && chat.messages.isEmpty() && parent == null
    Box(Modifier.fillMaxSize()) {
        PaneColumn {
            PaneIsland(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) {
                ThreadHeader(thread, channelName, backLabel, onBack = actions.onBack, onFollow = actions.onFollowThread)
                ConnectionLine(chat.connection)
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when {
                        gone -> StateMessage(ThreadText.GONE_TITLE, ThreadText.GONE_LINE) {
                            Button(backLabel, onClick = actions.onBack)
                        }
                        chat.face is ChatFace.Loading -> LoadingThread()
                        chat.face is ChatFace.Failed -> StateMessage(ThreadText.FAILED, (chat.face as ChatFace.Failed).message) {
                            Button(ChatText.TRY_AGAIN, onClick = actions.onRetry)
                        }
                        else -> ThreadList(parent, thread, chat, format, actions, listState, entries, audio, onMessageActions = { actionId = it.id })
                    }
                }
                chat.actionProblem?.let { ActionProblem(it, actions.onDismissProblem) }
                if (!gone) {
                    val scope = rememberCoroutineScope()
                    var followOwn by remember { mutableStateOf(false) }
                    val last = chat.messages.lastOrNull()?.key
                    LaunchedEffect(last) {
                        if (followOwn && last != null && chat.face is ChatFace.Ready) {
                            // The list's last item: the parent, the count, then the entries.
                            listState.scrollToItem(1 + entries.size)
                            followOwn = false
                        }
                    }
                    ComposerArea(
                        "",
                        draft,
                        composer,
                        actions,
                        ready = chat.face is ChatFace.Ready,
                        onAttach = { onAttachingChange(true) },
                        emoji = emoji,
                        emojiOpen = emojiPanel,
                        onEmojiOpenChange = { emojiPanel = it },
                        gifs = gifs,
                        onSend = {
                            val saving = composer.mode is ComposerMode.Editing
                            actions.onSend()
                            if (!saving) {
                                followOwn = true
                                scope.launch { listState.scrollToItem(1 + entries.size) }
                            }
                        },
                        placeholder = ThreadText.PLACEHOLDER,
                    )
                }
            }
        }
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
            onMoreReactions = emoji?.let { { key -> reactId = messages.firstOrNull { it.key == key }?.id } },
            emoji = emoji,
            onSelectText = { selectId = it.id },
        )
        SelectTextSheet(
            selectId?.let { id -> messages.firstOrNull { it.id == id && !it.removed }?.copyText },
            onClose = { selectId = null },
        )
        ReactionPickerSheet(emoji, reactMessage, onClose = { reactId = null }, actions)
        ReactionPeopleSheet(chat.people, onClose = actions.onHidePeople)
    }
}

@Composable
private fun ThreadHeader(
    thread: ThreadHeaderModel,
    channelName: String,
    backLabel: String,
    onBack: () -> Unit,
    onFollow: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(Tokens.Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        IconButton(Icons.ArrowLeft, label = backLabel, onClick = onBack)
        Column(Modifier.weight(1f)) {
            Text(ThreadText.TITLE, variant = TextVariant.Name, heading = true, truncate = true)
            if (channelName.isNotBlank()) {
                Text("in #$channelName", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
            }
        }
        IconButton(
            if (thread.following) Icons.Bell else Icons.BellOff,
            label = if (thread.following) ThreadText.UNFOLLOW else ThreadText.FOLLOW,
            onClick = onFollow,
            variant = if (thread.following) IconButtonVariant.Soft else IconButtonVariant.Ghost,
            selected = thread.following,
            enabled = !thread.toggling && thread.failed == null,
        )
    }
}

@Composable
private fun LoadingThread() {
    Column(
        Modifier.fillMaxSize().padding(Tokens.Space.Md),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Text(ThreadText.LOADING, variant = TextVariant.Small, tone = TextTone.Secondary)
        LoadingRows()
    }
}

/**
 * The thread's one list: the parent at row 0, the replies' count under it, then the replies
 * oldest first (with their day dividers). A parent the channel hasn't loaded is a line where it
 * would be; the replies stay there.
 */
@Composable
private fun ThreadList(
    parent: ChatMessage?,
    thread: ThreadHeaderModel,
    chat: ChatModel,
    format: ChatFormat,
    actions: ChatActions,
    listState: LazyListState,
    entries: List<ChatEntry>,
    audio: AudioPlayback,
    onMessageActions: (ChatMessage) -> Unit,
) {
    val scope = rememberCoroutineScope()
    // The thread's parent is above its replies, not among them: a quote of it scrolls up to it.
    val openQuote: (String) -> Unit = { id ->
        if (id == parent?.id) {
            scope.launch {
                listState.animateScrollToItem(0)
                actions.onTint(id)
            }
        } else {
            actions.onOpenQuote(id)
        }
    }
    val highlighted = { message: ChatMessage -> message.id != null && message.id == chat.highlightedId }
    LaunchedEffect(chat.focusKey, entries) {
        val focus = chat.focusKey ?: return@LaunchedEffect
        val index = entries.indexOfFirst { it.key == "m-$focus" }
        if (index >= 0) {
            listState.scrollToItem(index + 2)
            actions.onFocusShown()
        }
    }
    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize().testTag(ThreadText.LIST_TAG),
        contentPadding = PaddingValues(vertical = Tokens.Space.Sm),
    ) {
            item(key = "parent", contentType = "parent") {
                if (parent != null) {
                    MessageItem(ChatEntry.Message(parent, false), format, actions, chat.rights, audio, onMessageActions, inThread = true, highlighted = highlighted(parent), onOpenQuote = openQuote)
                } else {
                    Text(
                        ThreadText.PARENT_MISSING,
                        variant = TextVariant.Small,
                        tone = TextTone.Secondary,
                        modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
                    )
                }
            }
            item(key = "replies", contentType = "replies") {
                DayDivider(ThreadText.replyCount(maxOf(thread.replyCount, chat.messages.count { !it.removed })))
            }
            items(entries, key = { it.key }, contentType = { it::class }) { entry ->
                when (entry) {
                    is ChatEntry.Day -> DayDivider(entry.label)
                    // A thread has no unread divider (core keeps none for it).
                    is ChatEntry.Unread -> Unit
                    is ChatEntry.Message -> MessageItem(entry, format, actions, chat.rights, audio, onMessageActions, inThread = true, highlighted = highlighted(entry.message), onOpenQuote = openQuote)
                }
            }
        }
}

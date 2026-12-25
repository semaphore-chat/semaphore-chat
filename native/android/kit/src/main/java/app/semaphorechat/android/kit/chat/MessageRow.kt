// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.mix
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.tintBase
import app.semaphorechat.android.kit.kitTextStyle

/** Where a row is on its way to the server (the web kit's `MessageState`). */
sealed interface RowState {
    data object Sent : RowState
    data object Pending : RowState
    /** Not sent; [reason] in place of "Not sent" when there is one. [retrying] while Retry runs. */
    data class Failed(val reason: String?, val retrying: Boolean = false) : RowState
}

/** The texts the chat pieces say, shared with the tests. */
object ChatKitText {
    const val SENDING = "Sending…"
    const val NOT_SENT = "Not sent"
    const val EDITED = "(edited)"
    const val REMOVED = "Message removed"
    /** A reply's quote whose original was deleted. */
    const val QUOTE_DELETED = "Original message was deleted"
    const val RETRY = "Retry"
    const val DELETE = "Delete"
    /** The row's long press, as the custom action TalkBack lists. */
    const val MESSAGE_ACTIONS = "Message actions"
    /** The "N replies" link, for tests that tap it. */
    const val REPLIES_TAG = "message-replies"
    /** The author's name, pressable when the row opens profiles. */
    const val AUTHOR_TAG = "message-author"
    const val OPEN_PROFILE = "Open profile"
    /** The tag after an integration's name, so its post is not taken for a person's (the desktop's). */
    const val APP_TAG = "APP"
    const val PINNED = "Pinned"
    /** What a tap on a reply's quote does. */
    const val OPEN_QUOTE = "Show the original message"
    /** The quote, when it is tappable, for tests. */
    const val QUOTE_TAG = "message-quote"
    /** The row a jump went to, for tests. */
    const val HIGHLIGHT_TAG = "message-highlighted"
    fun replies(count: Int) = if (count == 1) "1 reply" else "$count replies"
}

/**
 * One message in a compact list (the web kit's `MessageRow`, principles §4): the author's avatar,
 * name and time on one line, the words under them. A [continued] row (same author, close in time)
 * drops the avatar and the header. [mentioned] tints it and draws the mention rail. A pending row
 * is dimmed and says "Sending…"; a failed one says why it wasn't sent, with Retry ([onRetry], busy
 * while it runs) and Delete ([onDelete]) when given. [attachments] draws the files under the words; [reactions] draws the reaction chips under them; [onLongPress] opens the message's actions; [extras] are lines for what this
 * build does not draw yet. [onOpenThread] makes "N replies" open the thread; [seen] goes under it.
 * [highlighted] is the jump target's stronger tint, faded in and out (at once with animations off).
 * [tag] follows the name, [pinned] marks a pinned message, [lastReply] goes beside the reply
 * count, [removedBy] under "Message removed", and [onOpenQuote] makes the quote tappable.
 */
@OptIn(ExperimentalFoundationApi::class, ExperimentalLayoutApi::class)
@Composable
fun MessageRow(
    author: String,
    authorColourId: String,
    time: String,
    pieces: List<ChatPiece>,
    modifier: Modifier = Modifier,
    continued: Boolean = false,
    mentioned: Boolean = false,
    edited: Boolean = false,
    removed: Boolean = false,
    state: RowState = RowState.Sent,
    quote: MessageQuoteItem? = null,
    replyCount: Int = 0,
    extras: List<String> = emptyList(),
    attachments: (@Composable () -> Unit)? = null,
    onLink: (String) -> Unit = {},
    onMention: (MentionTarget) -> Unit = {},
    onRetry: (() -> Unit)? = null,
    onDelete: (() -> Unit)? = null,
    reactions: (@Composable () -> Unit)? = null,
    onLongPress: (() -> Unit)? = null,
    /** "N replies" opens the thread when given. */
    onOpenThread: (() -> Unit)? = null,
    /** The author's avatar file id ([Avatar]'s `picture`). */
    authorPicture: String? = null,
    /** A tap on the author's name or avatar: their profile. A long press there still opens the actions. */
    onAuthor: (() -> Unit)? = null,
    /** "Seen by" ([SeenLine]) under the reader's own newest message, below the thread link. */
    seen: (@Composable () -> Unit)? = null,
    /** The author's role name colour ([roleColour]); a mentioned row draws the name in `text`. */
    authorColour: Color? = null,
    highlighted: Boolean = false,
    tag: String? = null,
    pinned: Boolean = false,
    lastReply: String? = null,
    removedBy: String? = null,
    onOpenQuote: (() -> Unit)? = null,
) {
    val palette = Kit.palette
    val under = palette.tintBase(Kit.surface)
    val rail = palette.accent
    val railWidth = Tokens.Border.Selected
    val background by animateColorAsState(
        when {
            highlighted -> mix(palette.accent, under, Tokens.State.HoverOnFill)
            mentioned -> mix(palette.accent, under, Tokens.State.Pressed)
            else -> under
        },
        tween(Tokens.Motion.SlowMs.toInt()),
        label = "row-tint",
    )
    // A tinted row draws the name, and its quote's, in `text`: a role colour would be too faint.
    val tinted = mentioned || highlighted
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(background, RoundedCornerShape(Tokens.Radius.Md))
            .then(if (highlighted) Modifier.testTag(ChatKitText.HIGHLIGHT_TAG) else Modifier)
            .then(
                if (onLongPress != null) {
                    // A long press opens the message's actions; TalkBack gets the same as a custom
                    // action, so the row stays a set of separate nodes (its heading, its links).
                    // combinedClickable, not a bare pointerInput: a child that is itself
                    // clickable (a chip, Retry, Delete) takes the press, so only the row's own
                    // area opens the actions.
                    Modifier
                        .combinedClickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClick = {},
                            onLongClick = onLongPress,
                        )
                        .semantics {
                            customActions = listOf(CustomAccessibilityAction(ChatKitText.MESSAGE_ACTIONS) { onLongPress(); true })
                        }
                } else {
                    Modifier
                },
            )
            .then(
                if (mentioned) {
                    Modifier.drawBehind {
                        drawRect(rail, Offset.Zero, Size(railWidth.toPx(), size.height))
                    }
                } else {
                    Modifier
                },
            )
            .padding(
                start = Tokens.Space.Md,
                end = Tokens.Space.Md,
                top = if (continued) Tokens.Space.TwoXs else Tokens.Space.Sm,
                bottom = Tokens.Space.TwoXs,
            ),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
    ) {
        Box(Modifier.width(Tokens.Avatar.Md)) {
            if (!continued) {
                // The name below is the accessible way to the profile; the avatar is only a bigger target.
                val tap = if (onAuthor != null) {
                    Modifier.pointerInput(onAuthor, onLongPress) {
                        detectTapGestures(onTap = { onAuthor() }, onLongPress = onLongPress?.let { open -> { open() } })
                    }
                } else {
                    Modifier
                }
                Avatar(author, modifier = tap, colour = personColour(authorColourId), size = AvatarSize.Md, decorative = true, picture = authorPicture)
            }
        }
        // A pending row's words are dimmed; its uploads are not: their Retry and Remove work.
        val dim = Modifier.alpha(if (state == RowState.Pending) Tokens.State.Disabled else 1f)
        Column(
            Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
        ) {
            val marks = listOfNotNull(
                ChatKitText.EDITED.takeIf { edited },
                ChatKitText.SENDING.takeIf { state == RowState.Pending },
            )
            if (!continued) {
                Row(dim, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    val nameTap = if (onAuthor != null) {
                        Modifier
                            .combinedClickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                onClickLabel = ChatKitText.OPEN_PROFILE,
                                role = Role.Button,
                                onClick = onAuthor,
                                onLongClick = onLongPress,
                            )
                            .testTag(ChatKitText.AUTHOR_TAG)
                    } else {
                        Modifier
                    }
                    Box(Modifier.weight(1f, fill = false).semantics { heading() }.then(nameTap)) {
                        BasicText(
                            author,
                            style = kitTextStyle(TextVariant.Name).copy(color = authorColour?.takeUnless { tinted } ?: palette.text),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    tag?.let { Pill(it, small = true) }
                    Text(time, variant = TextVariant.Small, tone = TextTone.Dim)
                    marks.forEach { Text(it, variant = TextVariant.Small, tone = TextTone.Dim) }
                    if (pinned) PinnedMark()
                }
            } else if (marks.isNotEmpty() || pinned) {
                Row(dim, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    marks.forEach { Text(it, variant = TextVariant.Small, tone = TextTone.Dim) }
                    if (pinned) PinnedMark()
                }
            }
            quote?.let {
                val open = onOpenQuote?.takeUnless { _ -> it.deleted }
                val tap = if (open != null) {
                    Modifier
                        .combinedClickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                            onClickLabel = ChatKitText.OPEN_QUOTE,
                            role = Role.Button,
                            onClick = open,
                            onLongClick = onLongPress,
                        )
                        .testTag(ChatKitText.QUOTE_TAG)
                } else {
                    Modifier
                }
                MessageQuote(if (tinted) it.copy(authorColour = null) else it, dim.then(tap))
            }
            if (removed) {
                Text(ChatKitText.REMOVED, tone = TextTone.Dim)
                removedBy?.let { Text(it, variant = TextVariant.Small, tone = TextTone.Danger) }
            } else {
                if (pieces.isNotEmpty()) Box(dim) { MessageText(pieces, onLink = onLink, onMention = onMention) }
                attachments?.invoke()
                extras.forEach { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
            }
            if (!removed) reactions?.invoke()
            if (replyCount > 0) {
                val open = onOpenThread
                val link = if (open != null) {
                    Modifier
                        .clickable(onClickLabel = ChatKitText.replies(replyCount), role = Role.Button, onClick = open)
                        .testTag(ChatKitText.REPLIES_TAG)
                } else {
                    Modifier
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Row(
                        link,
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                    ) {
                        Icon(Icons.MessageSquare, size = IconSize.Xs)
                        Text(ChatKitText.replies(replyCount), variant = TextVariant.Small, tone = TextTone.Accent)
                    }
                    lastReply?.let { Text(it, variant = TextVariant.Small, tone = TextTone.Secondary) }
                }
            }
            if (!removed) seen?.invoke()
            if (state is RowState.Failed) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    Icon(Icons.CircleAlert, size = IconSize.Xs, colour = palette.danger)
                    Text(state.reason ?: ChatKitText.NOT_SENT, variant = TextVariant.Small, tone = TextTone.Danger)
                }
                FailedActions(state.retrying, onRetry, onDelete)
            }
        }
    }
}

@Composable
private fun PinnedMark() = Icon(Icons.Pin, size = IconSize.Xs, label = ChatKitText.PINNED)

/** The message a reply answers (the web kit's `MessageQuote`). */
data class MessageQuoteItem(
    val author: String,
    val text: String,
    val deleted: Boolean = false,
    /** The quoted author's role name colour ([roleColour]). */
    val authorColour: Color? = null,
    /** A short word after the name ("(APP)"): a long name is cut before it, never with it. */
    val mark: String = "",
)

@Composable
fun MessageQuote(quote: MessageQuoteItem, modifier: Modifier = Modifier) {
    val palette = Kit.palette
    val rail = palette.hairline
    Row(
        modifier
            .fillMaxWidth()
            .drawBehind { drawRect(rail, Offset.Zero, Size(Tokens.Border.Selected.toPx(), size.height)) }
            .padding(start = Tokens.Space.Sm),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Reply, size = IconSize.Xs)
        if (quote.deleted) {
            Text(ChatKitText.QUOTE_DELETED, variant = TextVariant.Small, tone = TextTone.Dim, truncate = true)
        } else {
            // The name gets up to 40% of the line, the words the rest.
            val style = kitTextStyle(TextVariant.Small).copy(color = quote.authorColour ?: palette.textSecondary)
            BasicText(
                quote.author,
                modifier = Modifier.weight(0.4f, fill = false),
                style = style,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            // Outside the name's share: it takes its own width first, so it is never cut.
            if (quote.mark.isNotEmpty()) BasicText(quote.mark, style = style, maxLines = 1)
            Text(quote.text, variant = TextVariant.Small, tone = TextTone.Dim, truncate = true, modifier = Modifier.weight(1f))
        }
    }
}

/** Which break a [ListSeparator] marks (the web kit's `variant`). */
enum class ListSeparatorVariant {
    /** A new day: a hairline with the day's name in the middle ("Today"). */
    Day,

    /** Where the unread messages start: an accent line running to its name at the end ("New"). */
    Unread,
}

/**
 * A break in a list of messages (the web kit's `ListSeparator`): a new day, or where the unread
 * messages start. A heading named by its label.
 */
@Composable
fun ListSeparator(label: String, variant: ListSeparatorVariant, modifier: Modifier = Modifier) {
    val palette = Kit.palette
    val line = if (variant == ListSeparatorVariant.Day) palette.hairline else palette.accent
    BoxWithConstraints(modifier.fillMaxWidth().padding(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Sm).semantics { heading() }) {
        // An unread label gets at most half the line, so a long one is cut and the rule still shows.
        val labelMax = maxWidth / 2
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            Box(Modifier.weight(1f).height(Tokens.Border.Hairline).background(line))
            when (variant) {
                ListSeparatorVariant.Day -> {
                    Text(label, variant = TextVariant.Small, tone = TextTone.Secondary, truncate = true)
                    Box(Modifier.weight(1f).height(Tokens.Border.Hairline).background(line))
                }
                ListSeparatorVariant.Unread ->
                    Text(label, variant = TextVariant.Small, tone = TextTone.Accent, truncate = true, modifier = Modifier.widthIn(max = labelMax))
            }
        }
    }
}

/** A day's separator in the list: [ListSeparator]'s [ListSeparatorVariant.Day]. */
@Composable
fun DayDivider(label: String, modifier: Modifier = Modifier) = ListSeparator(label, ListSeparatorVariant.Day, modifier)

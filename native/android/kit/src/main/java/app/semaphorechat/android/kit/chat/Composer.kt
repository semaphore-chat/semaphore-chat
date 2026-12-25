// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import android.net.Uri
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.standOutFill
import kotlin.math.ceil

/** The composer's texts, shared with the tests. */
object ComposerText {
    /** `semaphore_design::chat::submit_label(Send)`. */
    const val SEND = "Send message"
    /** Send while editing: the edit is saved (Discord's checkmark). */
    const val SAVE = "Save edit"
    const val EDIT_PLACEHOLDER = "Edit message"
    fun replyingTo(author: String) = "Replying to $author"
    const val EDITING = "Editing message"
    const val CANCEL_REPLY = "Cancel reply"
    const val CANCEL_EDIT = "Cancel edit"
    /** An edit the server refused while something else was being written. */
    const val NOT_SAVED = "Edit not saved"
    const val EDIT_AGAIN = "Edit again"
    const val DISCARD_EDIT = "Discard the unsaved edit"
    const val FIELD_TAG = "composer-field"
    const val BANNER_TAG = "composer-banner"
    const val NOTICE_TAG = "composer-notice"
    /** The second line of a refusal that gives a reason ("Reason: slow mode is on"). */
    fun reason(reason: String) = "Reason: $reason"
    fun placeholder(channel: String) = if (channel.isEmpty()) "Message" else "Message #$channel"
    const val COUNTER_TAG = "composer-counter"
    /** The counter's spoken words, as the desktop's `ComposerCounter::spoken`. */
    fun counterSpoken(remaining: Int) = when {
        remaining == 1 -> "1 character left"
        remaining >= 0 -> "$remaining characters left"
        remaining == -1 -> "1 character over the limit"
        else -> "${-remaining} characters over the limit"
    }
}

/**
 * What was pasted, dropped or sent by the keyboard into the field that isn't words: the [uris] to
 * read, and what keeps them readable, to [hold] until they have been copied.
 */
class ReceivedContent(
    val uris: List<Uri>,
    val hold: Any,
    /** The picture type the paste says it holds, for a sender that doesn't say each one's. */
    val mimeType: String? = null,
)

/** Lets what sits beside the field (suggestions, the emoji panel) work on what is typed right now. */
class ComposerFieldHandle {
    internal var flushing: () -> Unit = {}
    internal var editing: ((TextFieldValue) -> TextFieldValue) -> Unit = {}

    /** Tells the field's caller of a keystroke it hasn't heard of yet. */
    fun flush() = flushing()

    /** Changes what the field holds at this moment, and tells the caller. */
    fun edit(change: (TextFieldValue) -> TextFieldValue) = editing(change)
}

/** Puts [value] in the field. This empties the field's undo history: the public API has no undoable way. */
private fun TextFieldState.put(value: TextFieldValue) = edit {
    if (!asCharSequence().contentEquals(value.text)) replace(0, length, value.text)
    selection = value.selection
}

/** What the field and its caller last agreed the field holds. */
private class Agreed(var value: TextFieldValue)

/**
 * The message field (the web kit's `Composer` at phone width): a rounded box in the stand-out
 * fill that grows with its lines up to [maxLines], then scrolls, with Send at its end. Enter adds a
 * new line, as on a phone keyboard; Send is enabled while [canSend]. With [onAttach], a paperclip
 * at the start picks files. With [onContent], pictures can be pasted into it, dropped on it, or
 * sent by the keyboard (its GIFs and stickers); words in the same paste go into the field.
 *
 * The caller holds the words and the caret ([value]); the field tells it what is typed
 * ([onValueChange]), and takes over whatever the caller sets instead.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ComposerField(
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    placeholder: String,
    maxLines: Int,
    canSend: Boolean,
    onSend: () -> Unit,
    modifier: Modifier = Modifier,
    onAttach: (() -> Unit)? = null,
    /** With it, an emoji button before Send opens the picker; [emojiOpen] says it is open (the button is then on, and closes it). */
    onEmoji: (() -> Unit)? = null,
    emojiOpen: Boolean = false,
    /** With it, the caller moves focus here (back from the emoji panel). */
    focusRequester: FocusRequester? = null,
    /** The field gained or lost focus (the screen closes the emoji panel when it gains it). */
    onFocusChanged: ((Boolean) -> Unit)? = null,
    /** Send's picture and spoken name: a checkmark and "Save edit" while an edit is open. */
    sendIcon: ImageVector = Icons.Send,
    sendLabel: String = ComposerText.SEND,
    /**
     * After each composition, the [value] the field now edits. Until then, a command from the
     * keyboard is applied to the value from before (the text field takes in a new value only when
     * it recomposes), so a caller that cleared the field can tell such a late command from typing.
     */
    onShown: ((TextFieldValue) -> Unit)? = null,
    /**
     * Characters left before the server's limit, shown at the field's end near the limit (the
     * caller decides when: core's `draft_length`); negative, over it, in the danger colour.
     */
    counter: Int? = null,
    onContent: ((ReceivedContent) -> Unit)? = null,
    handle: ComposerFieldHandle? = null,
    scroll: ScrollState = rememberScrollState(),
) {
    val state = remember { TextFieldState(value.text, value.selection) }
    val agreed = remember { Agreed(value) }
    val change by rememberUpdatedState(onValueChange)
    // Tells the caller what was typed, or where the caret went, since the two last agreed.
    val report = remember {
        {
            val text = state.text.toString()
            val selection = state.selection
            if (text != agreed.value.text || selection != agreed.value.selection) {
                agreed.value = TextFieldValue(text, selection)
                change(agreed.value)
            }
        }
    }
    LaunchedEffect(state) { snapshotFlow { state.text.toString() to state.selection }.collect { report() } }
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    var laidOut by remember { mutableStateOf<(() -> TextLayoutResult?)?>(null) }
    // The field follows its caret only while it has focus. Without it (a kept draft, an emoji picked
    // with the keyboard away) the caret's line is brought into view here.
    LaunchedEffect(state, scroll) {
        snapshotFlow { Triple(laidOut?.invoke(), state.selection.end, scroll.maxValue) }.collect { (layout, caret, max) ->
            if (focused || layout == null || max == Int.MAX_VALUE || caret > layout.layoutInput.text.length) return@collect
            val line = layout.getCursorRect(caret)
            val height = layout.size.height - max
            when {
                line.top < scroll.value -> scroll.scrollTo(line.top.toInt())
                line.bottom > scroll.value + height -> scroll.scrollTo(ceil(line.bottom - height).toInt())
            }
        }
    }
    SideEffect {
        handle?.flushing = report
        handle?.editing = { change ->
            state.put(change(TextFieldValue(state.text.toString(), state.selection)))
            report()
        }
        // The caller set something else (a picked mention, a sent draft, another conversation's).
        if (value.text != agreed.value.text || value.selection != agreed.value.selection) {
            agreed.value = value
            state.put(value)
        }
        onShown?.invoke(value)
    }
    val receive by rememberUpdatedState(onContent)
    val receiver = remember {
        ReceiveContentListener { content ->
            val uris = mutableListOf<Uri>()
            val words = StringBuilder()
            val rest = content.consume { item ->
                val uri = item.uri?.takeIf { it.scheme == "content" || it.scheme == "file" }
                if (uri != null) {
                    uris += uri
                    // Words that came on the picture's own item would be lost with it.
                    item.text?.toString()?.takeIf { it != uri.toString() }?.let(words::append)
                }
                uri != null
            }
            if (uris.isNotEmpty()) {
                val described = content.clipMetadata.clipDescription
                val picture = (0 until described.mimeTypeCount).map(described::getMimeType)
                    .firstOrNull { it.startsWith("image/") && '*' !in it }
                receive?.invoke(ReceivedContent(uris, content, picture))
            }
            if (words.isNotEmpty()) {
                state.edit {
                    val at = selection.min
                    replace(at, selection.max, words)
                    selection = TextRange(at + words.length)
                }
            }
            rest
        }
    }
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Field)
    val text = kitTextStyle(TextVariant.Body)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = Kit.density.controlLg)
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .border(Tokens.Border.Selected, if (focused) palette.focus else Color.Transparent, shape)
            .padding(start = if (onAttach != null) Tokens.Space.Xs else Tokens.Space.Lg, end = Tokens.Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        onAttach?.let { IconButton(Icons.Paperclip, label = AttachmentText.ATTACH, onClick = it) }
        Box(Modifier.weight(1f).padding(vertical = Tokens.Space.Sm)) {
            if (state.text.isEmpty()) {
                // A long channel name ends in an ellipsis rather than wrapping out of sight.
                BasicText(text = placeholder, style = text.copy(color = palette.textDim), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
            BasicTextField(
                state = state,
                scrollState = scroll,
                onTextLayout = { laidOut = it },
                lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = maxLines.coerceAtLeast(1)),
                textStyle = text.copy(color = palette.text),
                cursorBrush = SolidColor(palette.accent),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Default,
                ),
                interactionSource = interaction,
                modifier = Modifier
                    .fillMaxWidth()
                    .then(if (onContent != null) Modifier.contentReceiver(receiver) else Modifier)
                    .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
                    .then(if (onFocusChanged != null) Modifier.onFocusChanged { onFocusChanged(it.isFocused) } else Modifier)
                    .testTag(ComposerText.FIELD_TAG)
                    .semantics { contentDescription = placeholder },
            )
        }
        counter?.let { remaining ->
            Text(
                remaining.toString(),
                variant = TextVariant.Meta,
                tone = if (remaining < 0) TextTone.Danger else TextTone.Secondary,
                modifier = Modifier.testTag(ComposerText.COUNTER_TAG).semantics {
                    contentDescription = ComposerText.counterSpoken(remaining)
                    liveRegion = LiveRegionMode.Polite
                },
            )
        }
        onEmoji?.let {
            IconButton(
                Icons.Smile,
                label = EmojiPickerText.ADD_EMOJI,
                onClick = it,
                selected = emojiOpen,
            )
        }
        IconButton(
            sendIcon,
            label = sendLabel,
            // A keystroke the caller hasn't heard of yet goes first.
            onClick = {
                report()
                onSend()
            },
            variant = if (canSend) IconButtonVariant.Primary else IconButtonVariant.Ghost,
            enabled = canSend,
        )
    }
}

/**
 * The bar above the field while a reply or an edit is open (the web's `ComposerBanner`, Discord's
 * reply bar): an [icon], the [title] ("Replying to Ava", "Editing message"), the replied message's
 * first line as [detail], and an X that ends the mode, spoken as [cancelLabel]. With [action], its
 * button comes before the X.
 */
@Composable
fun ComposerBanner(
    icon: ImageVector,
    title: String,
    detail: String?,
    cancelLabel: String,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
    action: ComposerNoticeAction? = null,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Tokens.Radius.Field))
            .background(Kit.palette.standOutFill(Kit.surface))
            .padding(start = Tokens.Space.Md, end = Tokens.Space.Xs)
            .testTag(ComposerText.BANNER_TAG),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Icon(icon, size = IconSize.Sm)
        Column(
            Modifier.weight(1f).padding(vertical = Tokens.Space.Xs).semantics(mergeDescendants = true) {
                liveRegion = LiveRegionMode.Polite
            },
        ) {
            Text(title, variant = TextVariant.Small, tone = TextTone.Secondary, truncate = true)
            detail?.takeIf { it.isNotBlank() }?.let { Text(it, variant = TextVariant.Small, tone = TextTone.Dim, truncate = true) }
        }
        action?.let { Button(it.label, onClick = it.onClick, variant = ButtonVariant.Soft, size = ButtonSize.Sm, loading = it.busy) }
        IconButton(Icons.X, label = cancelLabel, onClick = onCancel)
    }
}

/**
 * The notice's one action ([ComposerNotice]): a Soft button at its end, with [icon] when given,
 * spinning and not pressable while [busy].
 */
data class ComposerNoticeAction(
    val label: String,
    val onClick: () -> Unit,
    val busy: Boolean = false,
    val icon: ImageVector? = null,
)

/**
 * Stands in for the composer when the reader can't post here (`ComposerUnavailableNotice`): why,
 * and the moderator's [reason] when there is one. Announced politely, at about the field's height.
 * An [action] (Unblock in a DM with someone blocked) is its own button after the words, so it
 * stays a separate stop for TalkBack while the words are read as one.
 */
@Composable
fun ComposerNotice(
    text: String,
    icon: ImageVector,
    modifier: Modifier = Modifier,
    reason: String? = null,
    action: ComposerNoticeAction? = null,
) {
    val label = if (reason != null) "$text. Reason: $reason" else text
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = Kit.density.controlLg)
            .clip(RoundedCornerShape(Tokens.Radius.Field))
            .background(Kit.palette.standOutFill(Kit.surface))
            .padding(start = Tokens.Space.Lg, end = if (action != null) Tokens.Space.Sm else Tokens.Space.Lg, top = Tokens.Space.Sm, bottom = Tokens.Space.Sm)
            .testTag(ComposerText.NOTICE_TAG),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Row(
            Modifier.weight(1f).semantics(mergeDescendants = true) {
                contentDescription = label
                liveRegion = LiveRegionMode.Polite
            },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            Icon(icon, size = IconSize.Sm)
            Column(Modifier.weight(1f)) {
                Text(text, variant = TextVariant.Small, tone = TextTone.Secondary)
                reason?.let { Text(ComposerText.reason(it), variant = TextVariant.Small, tone = TextTone.Dim) }
            }
        }
        action?.let {
            Button(
                it.label,
                onClick = it.onClick,
                variant = ButtonVariant.Soft,
                size = ButtonSize.Sm,
                startIcon = it.icon,
                // Busy spins and refuses taps (the kit button's loading); not disabled, which would hide the spinner.
                loading = it.busy,
            )
        }
    }
}

/** What a suggestion is, for its leading picture. */
sealed interface SuggestionLook {
    /** A member: their avatar, in their colour. */
    data class Person(val colourId: String, val picture: String? = null) : SuggestionLook
    data object Channel : SuggestionLook
    /** @here, @channel, a mention group. */
    data object Group : SuggestionLook
}

data class SuggestionItem(val label: String, val detail: String?, val look: SuggestionLook)

/**
 * The mention suggestions above the composer (the web's `SuggestionList`): a [heading], then the
 * [items], [shown] rows tall before it scrolls. Tapping one picks it.
 */
@Composable
fun SuggestionList(
    heading: String,
    items: List<SuggestionItem>,
    shown: Int,
    onPick: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (items.isEmpty()) return
    val row = Kit.density.controlLg
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Tokens.Radius.Md))
            .background(Kit.palette.standOutFill(Kit.surface))
            .padding(vertical = Tokens.Space.Xs),
    ) {
        Box(Modifier.padding(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Xs).semantics { heading() }) {
            Text(heading, variant = TextVariant.Small, tone = TextTone.Secondary)
        }
        // Each row is at least the large control's height: [shown] of them, and a little of the next.
        val max = with(LocalDensity.current) { (row.toPx() * (shown.coerceAtLeast(1) + 0.5f)).toDp() }
        // Fewer rows when the space it is given is short (the keyboard is up): it scrolls.
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false).heightIn(max = max.coerceAtLeast(48.dp))) {
            itemsIndexed(items) { index, item ->
                ListRow(
                    primary = item.label,
                    secondary = item.detail,
                    leading = {
                        when (val look = item.look) {
                            is SuggestionLook.Person -> Avatar(item.label, colour = personColour(look.colourId), size = AvatarSize.Sm, decorative = true, picture = look.picture)
                            SuggestionLook.Channel -> Icon(Icons.Hash, size = IconSize.Md)
                            SuggestionLook.Group -> Icon(Icons.AtSign, size = IconSize.Md)
                        }
                    },
                    onClick = { onPick(index) },
                )
            }
        }
    }
}

/** The Retry and Delete of a failed row, under why it wasn't sent. */
@Composable
internal fun FailedActions(retrying: Boolean, onRetry: (() -> Unit)?, onDelete: (() -> Unit)?) {
    if (onRetry == null && onDelete == null) return
    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
        onRetry?.let {
            app.semaphorechat.android.kit.Button(
                ChatKitText.RETRY,
                onClick = it,
                variant = app.semaphorechat.android.kit.ButtonVariant.Text,
                size = ButtonSize.Sm,
                loading = retrying,
            )
        }
        onDelete?.let {
            app.semaphorechat.android.kit.Button(
                ChatKitText.DELETE,
                onClick = it,
                variant = app.semaphorechat.android.kit.ButtonVariant.QuietDanger,
                size = ButtonSize.Sm,
                enabled = !retrying,
            )
        }
    }
}

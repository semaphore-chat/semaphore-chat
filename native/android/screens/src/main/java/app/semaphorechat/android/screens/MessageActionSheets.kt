// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.material3.LocalContentColor
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import android.os.SystemClock
import android.view.ViewConfiguration
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.EmojiImage
import app.semaphorechat.android.kit.chat.recentEmojiCells
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.IconButtonVariant

/**
 * A message's actions (the web Lounge's `MessageActionsSheet`, opened by a long press): the quick
 * reactions on top, then Reply, Edit, Copy, Pin or Unpin, See reactions and Delete (the web's
 * order), as [model] allows. Delete asks first, as a second step of this sheet ([confirming]):
 * "Delete message?" with Delete and Cancel. The full emoji picker is behind "More reactions",
 * which shows only when [onMoreReactions] is given.
 */
@Composable
internal fun MessageActionsSheet(
    message: ChatMessage?,
    model: MessageActionsModel?,
    confirming: Boolean,
    onConfirmingChange: (Boolean) -> Unit,
    onClose: () -> Unit,
    actions: ChatActions,
    /** Opens the emoji picker for this message ("More reactions"); null: the button is not drawn. */
    onMoreReactions: ((messageKey: Long) -> Unit)? = null,
    /** "Reply in thread"; null inside a thread, where nothing opens another. */
    onReplyInThread: ((ChatMessage) -> Unit)? = null,
    /** The picker's data: the reader's recent emoji lead the quick reactions. */
    emoji: EmojiData? = null,
    /** "Select text": the message's words in a sheet; null: not offered. */
    onSelectText: ((ChatMessage) -> Unit)? = null,
) {
    val open = message != null && model != null
    // The order is known at once from the recent list (built-in emoji only), on every opening;
    // the spoken names and the community's custom emoji come from the catalogue, read off the main
    // thread while the sheet slides in.
    val recentTokens = remember(emoji, open) { emoji?.recent?.value.orEmpty() }
    val quick by produceState(quickReactionsFromTokens(recentTokens), emoji, recentTokens) {
        value = quickReactionsFromTokens(recentTokens)
        if (emoji == null || recentTokens.isEmpty()) return@produceState
        withContext(UiDispatcher) {
            val cells = withContext(Dispatchers.Default) { runCatching { recentEmojiCells(recentTokens, emoji.search("")) }.getOrNull() }
            if (cells != null) value = quickReactions(cells)
        }
    }
    // Back in the question goes back to the actions, not out of the sheet.
    val close = if (confirming) ({ onConfirmingChange(false) }) else onClose
    // When the question appeared: its Delete ignores a tap until the double-tap window has passed,
    // so a second tap on the first Delete can't answer it.
    val confirmShownAt = remember(confirming) { if (confirming) SystemClock.uptimeMillis() else 0L }
    val title = when {
        message == null -> MessageActionText.TITLE
        confirming -> MessageActionText.CONFIRM_TITLE
        message.author.isNotBlank() -> MessageActionText.title(message.author)
        else -> MessageActionText.TITLE
    }
    Sheet(open = open, onClose = close, title = title) {
        if (message == null || model == null) return@Sheet
        val id = message.id
        if (confirming) {
            // A moderator's removal asks for a reason; kept across a rotation, fresh for each message.
            var reason by rememberSaveable(id) { mutableStateOf("") }
            DeleteQuestion(
                message,
                confirmShownAt,
                reason = if (model.removal) reason else null,
                onReason = { reason = it },
                onCancel = { onConfirmingChange(false) },
            ) {
                onClose()
                if (id != null) {
                    if (model.removal) actions.onRemove(id, reasonForSend(reason)) else actions.onDelete(id)
                }
            }
            return@Sheet
        }
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            if (model.canReact && id != null) {
                QuickReactions(message, quick, onMoreReactions?.let { more -> { onClose(); more(message.key) } }) { emoji ->
                    onClose()
                    actions.onReact(id, emoji)
                }
            }
            Column {
                if (model.canReply && id != null) {
                    ActionRow(MessageActionText.REPLY, Icons.Reply) {
                        onClose()
                        actions.onReply(message)
                    }
                }
                if (model.canReplyInThread && id != null && onReplyInThread != null) {
                    ActionRow(MessageActionText.REPLY_IN_THREAD, Icons.MessageSquare) {
                        onClose()
                        onReplyInThread(message)
                    }
                }
                if (model.canEdit && id != null) {
                    ActionRow(MessageActionText.EDIT, Icons.Pencil) {
                        onClose()
                        actions.onEdit(message)
                    }
                }
                if (model.canCopy) {
                    ActionRow(MessageActionText.COPY, Icons.Copy) {
                        onClose()
                        actions.onCopy(message.copyText)
                    }
                }
                if (model.canCopy && onSelectText != null) {
                    ActionRow(MessageActionText.SELECT, Icons.Copy) {
                        onClose()
                        onSelectText(message)
                    }
                }
                val save = actions.onSaveAttachment
                if (save != null) {
                    // Files and sounds: a picture or video is saved from the viewer.
                    val files = message.attachments.filter { it.look == AttachmentLook.File }
                    files.forEach { file ->
                        ActionRow(if (files.size == 1) MessageActionText.SAVE_FILE else MessageActionText.save(file.name), Icons.Download) {
                            onClose()
                            save(file)
                        }
                    }
                }
                val copyLink = actions.onCopyLink
                if (model.canCopyLink && copyLink != null) {
                    ActionRow(MessageActionText.COPY_LINK, Icons.Link) {
                        onClose()
                        copyLink(message)
                    }
                }
                when (model.pin) {
                    PinAction.Pin -> ActionRow(MessageActionText.PIN, Icons.Pin) {
                        onClose()
                        if (id != null) actions.onPin(id)
                    }
                    PinAction.Unpin -> ActionRow(MessageActionText.UNPIN, Icons.PinOff) {
                        onClose()
                        if (id != null) actions.onUnpin(id)
                    }
                    null -> Unit
                }
                if (model.seeReactions && id != null) {
                    ActionRow(MessageActionText.SEE_REACTIONS, Icons.Smile) {
                        onClose()
                        actions.onShowPeople(id, null)
                    }
                }
                if (model.canDelete) {
                    ActionRow(MessageActionText.DELETE, Icons.Trash2, danger = true) { onConfirmingChange(true) }
                }
            }
        }
    }
}

@Composable
private fun ActionRow(label: String, icon: ImageVector, danger: Boolean = false, onClick: () -> Unit) {
    ListRow(
        label,
        leading = { Icon(icon, size = IconSize.Md, colour = if (danger) Kit.palette.danger else LocalContentColor.current) },
        onClick = onClick,
    )
}

/** The reaction buttons: pressed for a reaction the reader already has on this message. */
@Composable
private fun QuickReactions(message: ChatMessage, reactions: List<QuickReaction>, onMore: (() -> Unit)?, onPick: (String) -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
        reactions.forEach { reaction ->
            val mine = message.reactions.any { it.key == reaction.emoji && it.mine }
            Button(
                reaction.emoji,
                onClick = { onPick(reaction.emoji) },
                modifier = Modifier.weight(1f).semantics {
                    contentDescription = MessageActionText.react(reaction.name)
                    selected = mine
                },
                variant = if (mine) ButtonVariant.Soft else ButtonVariant.Ghost,
                size = ButtonSize.Sm,
            )
        }
        if (onMore != null) {
            IconButton(Icons.SmilePlus, label = MessageActionText.MORE_REACTIONS, onClick = onMore, variant = IconButtonVariant.Ghost)
        }
    }
}

/** The second step of Delete: the question, with Delete (danger) first and Cancel at the end edge. */
@Composable
private fun ColumnScope.DeleteQuestion(
    message: ChatMessage,
    confirmShownAt: Long,
    /** A moderator's removal: the reason so far (null: the reader's own message, no reason). */
    reason: String?,
    onReason: (String) -> Unit,
    onCancel: () -> Unit,
    onConfirm: () -> Unit,
) {
    Text(
        if (message.replyCount > 0) MessageActionText.confirmReplies(message.replyCount) else MessageActionText.CONFIRM_LINE,
        tone = TextTone.Secondary,
    )
    if (reason != null) {
        Text(MessageActionText.REMOVAL_LINE, tone = TextTone.Secondary)
        ReasonField(reason, onReason)
    }
    val fits = reason == null || reasonError(reason) == null
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm, Alignment.End)) {
        Button(
            MessageActionText.CONFIRM_DELETE,
            onClick = {
                // The tap that opened the question (a double tap on Delete) must not answer it.
                if (fits && SystemClock.uptimeMillis() - confirmShownAt >= ViewConfiguration.getDoubleTapTimeout()) onConfirm()
            },
            variant = ButtonVariant.Danger,
            enabled = fits,
        )
        Button(MessageActionText.CANCEL, onClick = onCancel, variant = ButtonVariant.Soft)
    }
}

/**
 * Who has seen the reader's own newest message in a group DM (desktop's "Seen by" tooltip, the
 * web's `SeenByTooltip`): each reader by name, earliest first, then "and N more". Read-only.
 */
@Composable
internal fun SeenBySheet(seen: SeenByModel?, onClose: () -> Unit) {
    Sheet(open = seen != null, onClose = onClose, title = seen?.let(ChatText::seenTitle) ?: "") {
        if (seen == null) return@Sheet
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            seen.readers.forEach { person ->
                ListRow(person.name, leading = { Avatar(person.name, colour = personColour(person.id), size = AvatarSize.Sm, decorative = true, picture = person.avatarFileId) })
            }
            if (seen.more > 0) Text(MessageActionText.more(seen.more), tone = TextTone.Secondary)
        }
    }
}

/**
 * Who reacted (the web's `ReactionPeopleSheet`): one group for each reaction, the asked one first,
 * its people by name and then "and N more". Read-only.
 */
@Composable
internal fun ReactionPeopleSheet(people: ReactionPeopleModel?, onClose: () -> Unit) {
    Sheet(open = people != null, onClose = onClose, title = MessageActionText.REACTIONS_TITLE) {
        if (people == null) return@Sheet
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            if (people.groups.isEmpty()) Text(MessageActionText.NO_REACTIONS, tone = TextTone.Secondary)
            people.groups.forEach { group ->
                Column {
                    if (group.customFileId != null) {
                        // The picture says nothing to a screen reader: the group is named by the emoji's name.
                        Row(
                            Modifier.semantics(mergeDescendants = true) {
                                contentDescription = "${group.label}, ${group.count}"
                                heading()
                            },
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                        ) {
                            EmojiImage(group.customFileId, Tokens.Icon.Md, fallback = group.emoji)
                            Text("· ${group.count}", variant = TextVariant.Section)
                        }
                    } else {
                        Text("${group.emoji} · ${group.count}", variant = TextVariant.Section, heading = true)
                    }
                    group.people.forEach { person ->
                        ListRow(person.name, leading = { Avatar(person.name, colour = personColour(person.id), size = AvatarSize.Sm, decorative = true, picture = person.avatarFileId) })
                    }
                    if (group.more > 0) Text(MessageActionText.more(group.more), tone = TextTone.Secondary)
                }
            }
        }
    }
}

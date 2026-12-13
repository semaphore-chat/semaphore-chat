// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitSurface
import app.semaphorechat.android.kit.LocalKitSurface
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** The room the list keeps under its last row for the typing line (`TYPING_LINE_HEIGHT`). */
val TypingLineHeight = Tokens.Space.TwoXl

/**
 * Who is typing (the web kit's `TypingLine`): [text] is the FFI's `typing_text`, empty for nobody.
 * Always as tall, so the list above doesn't jump when someone starts or stops. Announced politely.
 */
@Composable
fun TypingLine(text: String, modifier: Modifier = Modifier) {
    Box(
        modifier.fillMaxWidth().height(TypingLineHeight).padding(horizontal = Tokens.Space.Md),
        contentAlignment = Alignment.CenterStart,
    ) {
        if (text.isNotEmpty()) {
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                Text(text, variant = TextVariant.Small, tone = TextTone.Secondary, truncate = true)
            }
        }
    }
}

/**
 * "Jump to latest" (the web kit's `JumpToLatest`): [text] and [name] are the FFI's `jump_text`.
 * With a count of new messages it is drawn in the accent.
 */
@Composable
fun JumpToLatest(text: String, name: String, counted: Boolean, onJump: () -> Unit, modifier: Modifier = Modifier) {
    Button(
        text,
        onClick = onJump,
        modifier = modifier.semantics { contentDescription = name },
        variant = if (counted) ButtonVariant.Primary else ButtonVariant.Soft,
        size = ButtonSize.Sm,
        startIcon = Icons.ChevronDown,
    )
}

/** [UnreadBar]'s button. */
const val UNREAD_BAR_MARK_READ = "Mark as read"

/** What a tap on [UnreadBar] does, for accessibility. */
const val UNREAD_BAR_JUMP = "Jump to the first unread message"

/**
 * The bar across the top of a message list while the first unread message is above the screen
 * (the web kit's `UnreadBar`, Discord's "new messages since" bar): [text] ("12 new messages since
 * 3:42 PM") in the accent, a tap on it goes to the first unread ([onJump]), and its button marks
 * the conversation read ([onMarkRead]). The list places it, a small gap below its top edge.
 */
@Composable
fun UnreadBar(
    text: String,
    onJump: () -> Unit,
    onMarkRead: () -> Unit,
    modifier: Modifier = Modifier,
    markReadText: String = UNREAD_BAR_MARK_READ,
) {
    val palette = Kit.palette
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = Kit.density.controlMd)
            .clip(RoundedCornerShape(Tokens.Radius.Md))
            .background(palette.accent)
            .clickable(role = Role.Button, onClickLabel = UNREAD_BAR_JUMP, onClick = onJump)
            .padding(start = Tokens.Space.Md, end = Tokens.Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        CompositionLocalProvider(LocalContentColor provides palette.onAccent, LocalKitSurface provides KitSurface.Accent) {
            Text(text, variant = TextVariant.Small, truncate = true, modifier = Modifier.weight(1f))
            Button(markReadText, onClick = onMarkRead, variant = ButtonVariant.Soft, size = ButtonSize.Sm)
        }
    }
}

/** [SeenLine]'s test tag. */
const val SEEN_LINE_TAG = "seen-by"

/** What a tap on [SeenLine] does, for accessibility. */
const val SEEN_LINE_SHOW = "Show who has seen it"

/**
 * "Seen by" under the reader's own newest message (desktop's `seen::SeenLine` and `render_seen`,
 * the web's `SeenByTooltip`): an eye, [names] ("Seen by Ava, Ben", cut with an ellipsis when it
 * doesn't fit) and [more] ("+3", never cut), in small secondary text. [label] is what TalkBack
 * reads. With [onShow] a tap lists everyone (desktop shows them on hover).
 */
@Composable
fun SeenLine(
    names: String,
    more: String?,
    modifier: Modifier = Modifier,
    label: String = listOfNotNull(names, more).joinToString(" "),
    onShow: (() -> Unit)? = null,
) {
    val tone = Kit.palette.textSecondary
    val tap = if (onShow != null) {
        Modifier.clickable(role = Role.Button, onClickLabel = SEEN_LINE_SHOW, onClick = onShow)
    } else {
        Modifier
    }
    Row(
        modifier
            .then(tap)
            // Its own node, not merged into the message row (whose long press merges its words).
            .semantics(mergeDescendants = true) {}
            .clearAndSetSemantics {
                testTag = SEEN_LINE_TAG
                contentDescription = label
                if (onShow != null) {
                    role = Role.Button
                    onClick(SEEN_LINE_SHOW) { onShow(); true }
                }
            },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        Icon(Icons.Eye, size = IconSize.Xs, colour = tone)
        Text(names, variant = TextVariant.Small, tone = TextTone.Secondary, truncate = true, modifier = Modifier.weight(1f, fill = false))
        if (more != null) Text(more, variant = TextVariant.Small, tone = TextTone.Secondary)
    }
}

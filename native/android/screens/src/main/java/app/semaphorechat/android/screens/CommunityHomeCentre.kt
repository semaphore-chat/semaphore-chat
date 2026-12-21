// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** The community home's centre texts, shared with the tests. */
object CommunityHomeCentreText {
    const val PICK_CHANNEL = "Pick a channel on the left."
    const val PICK_CHANNEL_OR_ROOM = "Pick a channel or a room on the left."
    const val PICK_ROOM = "No text channels yet. Pick a room on the left to talk."
}

/**
 * The centre island of a community with no channel open (the desktop's community home): its name
 * as the heading, one line, and Members. Seen while the community or its channels load or fail,
 * and for a community with no text channel; the app opens the last-viewed or the first text
 * channel as soon as the list is in. A phone shows the list instead, so it is never its pane.
 * With no community ([home] null) it is empty.
 */
@Composable
fun CommunityHomeCentre(home: CommunityHomeModel?, onOpenMembers: (() -> Unit)?, onRetry: () -> Unit) {
    if (home == null) return
    Column(
        modifier = Modifier.fillMaxSize().padding(Tokens.Space.Lg),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(home.community.name, variant = TextVariant.Title, heading = true, truncate = true)
        when (val channels = home.channels) {
            Load.Loading -> {
                // Bars the width of a dialog at most: across a wide centre they read as a page of text.
                Skeleton(SkeletonShape.TextLines(), Modifier.widthIn(max = Tokens.Layout.DialogSm))
                Skeleton(SkeletonShape.TextLines(), Modifier.widthIn(max = Tokens.Layout.DialogSm))
            }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                title = LoungeText.CHANNELS_FAILED,
                message = channels.message,
                action = AlertAction(LoungeText.TRY_AGAIN, onRetry),
            )
            is Load.Ready -> {
                val (text, voice) = channels.value
                val line = when {
                    text.isNotEmpty() && voice.isNotEmpty() -> CommunityHomeCentreText.PICK_CHANNEL_OR_ROOM
                    text.isNotEmpty() -> CommunityHomeCentreText.PICK_CHANNEL
                    voice.isNotEmpty() -> CommunityHomeCentreText.PICK_ROOM
                    else -> LoungeText.NO_CHANNELS
                }
                Text(line, tone = TextTone.Secondary)
            }
        }
        if (onOpenMembers != null) {
            Button(
                home.online?.let(MembersText::around) ?: MembersText.OPEN,
                onClick = onOpenMembers,
                variant = ButtonVariant.Soft,
                startIcon = Icons.Users,
            )
        }
    }
}

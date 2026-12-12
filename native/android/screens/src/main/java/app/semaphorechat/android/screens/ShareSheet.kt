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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

/** Where shared content can go: a direct message (or group), or a community's text channel. */
sealed interface ShareTarget {
    /** The recent list's key and the direct-share shortcut's conversation. */
    val key: String

    data class Dm(val id: String) : ShareTarget {
        override val key: String get() = "dm:$id"
    }

    data class Channel(val communityId: String, val channelId: String) : ShareTarget {
        override val key: String get() = "channel:$communityId:$channelId"
    }

    companion object {
        /** The target a [key] names, or null for anything else (a stored key is untrusted input). */
        fun fromKey(key: String): ShareTarget? {
            val parts = key.split(':')
            return when {
                parts.size == 2 && parts[0] == "dm" && parts[1].isNotEmpty() -> Dm(parts[1])
                parts.size == 3 && parts[0] == "channel" && parts[1].isNotEmpty() && parts[2].isNotEmpty() -> Channel(parts[1], parts[2])
                else -> null
            }
        }
    }
}

/** How a row's leading picture is drawn. */
sealed interface ShareRowLook {
    /** One person: their avatar. */
    data class Person(val userId: String, val pictureFileId: String? = null) : ShareRowLook

    /** A group conversation. */
    data object Group : ShareRowLook

    data class Channel(val icon: ChannelIcon) : ShareRowLook
}

/** One conversation in the picker. [detail] is the channel's community, or null for a DM. */
data class ShareRow(val target: ShareTarget, val name: String, val look: ShareRowLook, val detail: String? = null)

/** A titled run of rows ("Recent", "Direct messages", a community's name). */
data class ShareSection(val title: String, val rows: List<ShareRow>)

/**
 * The "Share to" picker: what is being shared ([summary]), whether its files are still being
 * copied in ([copied] of [total]), why some or all of it can't be shared ([problem]), the search
 * [query] and the [sections] it matches. [loading]: the lists haven't arrived yet.
 */
data class ShareSheetModel(
    val summary: String,
    val copying: Boolean = false,
    val copied: Int = 0,
    val total: Int = 0,
    val problem: String? = null,
    val query: String = "",
    val sections: List<ShareSection> = emptyList(),
    val loading: Boolean = false,
)

class ShareSheetActions(
    val onQuery: (String) -> Unit = {},
    val onPick: (ShareTarget) -> Unit = {},
    val onClose: () -> Unit = {},
)

object ShareText {
    const val TITLE = "Share to"
    const val FIND = "Search conversations"
    const val RECENT = "Recent"
    const val DIRECT_MESSAGES = "Direct messages"
    const val NO_MATCH = "No conversations match"
    const val NOTHING = "No conversations yet"
    const val LOADING = "Loading conversations"
    const val RESULTS_TAG = "share-results"

    /** What is shared, in a line: "Photo.jpg", "3 files", or the start of the text. */
    fun summary(text: String?, fileNames: List<String>): String {
        val files = when (fileNames.size) {
            0 -> null
            1 -> fileNames[0]
            else -> "${fileNames.size} files"
        }
        val words = text?.lineSequence()?.firstOrNull { it.isNotBlank() }?.trim()
        return when {
            files != null && words != null -> "$files and text"
            files != null -> files
            words != null -> words
            else -> "Nothing to share"
        }
    }

    fun preparing(copied: Int, total: Int): String = if (total == 1) "Preparing the file…" else "Preparing files: $copied of $total"

    fun noMatch(query: String): String = "Nothing called \"$query\""
}

/**
 * Where to share what another app sent: a search field and the conversations, recent first. A
 * row opens that conversation with the text and files in its composer, unsent (#1178). Rows wait
 * while the files are still being copied in.
 */
@Composable
fun ShareSheet(open: Boolean, model: ShareSheetModel, actions: ShareSheetActions) {
    Sheet(open = open, onClose = actions.onClose, title = ShareText.TITLE) {
        Text(model.summary, variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
        if (model.copying) {
            Row(
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Spinner()
                Text(ShareText.preparing(model.copied, model.total), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
        model.problem?.let { Alert(AlertSeverity.Warning, it) }
        TextField(
            value = model.query,
            onValueChange = actions.onQuery,
            label = ShareText.FIND,
            labelHidden = true,
            placeholder = ShareText.FIND,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
        )
        Column(Modifier.weight(1f, fill = false)) {
            Targets(model, actions)
        }
    }
}

@Composable
private fun Targets(model: ShareSheetModel, actions: ShareSheetActions) {
    when {
        model.sections.isNotEmpty() -> LazyColumn(
            Modifier.fillMaxWidth().testTag(ShareText.RESULTS_TAG),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            model.sections.forEachIndexed { index, section ->
                item(key = "section-$index") {
                    Box(Modifier.padding(top = Tokens.Space.Sm, bottom = Tokens.Space.Xs).semantics { heading() }) {
                        Text(section.title, variant = TextVariant.Section, tone = TextTone.Secondary)
                    }
                }
                items(section.rows, key = { "$index-${it.target.key}" }) { row ->
                    ListRow(
                        row.name,
                        secondary = row.detail,
                        size = ListRowSize.Lg,
                        leading = { RowPicture(row) },
                        enabled = !model.copying,
                        onClick = { actions.onPick(row.target) },
                    )
                }
            }
        }
        model.loading -> Column(
            Modifier.semantics { contentDescription = ShareText.LOADING },
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            repeat(4) {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                    Skeleton(SkeletonShape.TextLines(), Modifier.weight(1f))
                }
            }
        }
        model.query.isNotBlank() -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Text(ShareText.NO_MATCH, variant = TextVariant.Section, heading = true)
            Text(ShareText.noMatch(model.query), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        else -> Text(ShareText.NOTHING, tone = TextTone.Secondary)
    }
}

@Composable
private fun RowPicture(row: ShareRow) {
    when (val look = row.look) {
        is ShareRowLook.Person -> Avatar(row.name, colour = personColour(look.userId), decorative = true, picture = look.pictureFileId)
        ShareRowLook.Group -> Icon(Icons.Users, size = IconSize.Md)
        is ShareRowLook.Channel -> Icon(
            when (look.icon) {
                ChannelIcon.Hash -> Icons.Hash
                ChannelIcon.Lock -> Icons.Lock
                ChannelIcon.Megaphone -> Icons.Megaphone
            },
            size = IconSize.Md,
        )
    }
}

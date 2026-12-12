// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.Sheet

/**
 * A channel's notification level as its menu shows it: the channel's own choice ([own], null when
 * it follows the default) and the reader's default for channels.
 */
data class ChannelLevelModel(val own: ChannelLevel?, val defaultLevel: ChannelLevel) {
    /** What applies: the channel's own level, or else the default. */
    val effective: ChannelLevel get() = own ?: defaultLevel
}

/**
 * The channel sheet (Discord's channel sheet; the web header's More menu): opened from the chat
 * header's title or "Channel options", and by a long press on a channel row.
 */
data class ChannelMenuModel(
    val name: String,
    /** The channel has unread messages: Mark as read is enabled. */
    val unread: Boolean = false,
    /** The level; null while it loads (the Notifications row waits). */
    val level: ChannelLevelModel? = null,
    /** The level couldn't be loaded: "Couldn't load" and Try again, in place of a guess. */
    val levelLoadFailed: Boolean = false,
    /** The server refused the last level change (core has put the old one back). */
    val levelFailed: Boolean = false,
    /** Mark as read is on its way. */
    val markingRead: Boolean = false,
    /** Mark as read failed. */
    val markFailed: Boolean = false,
    /** How many messages are pinned, for "Pinned messages (3)"; null when not known. */
    val pinnedCount: Int? = null,
)

/** What the channel sheet asks of the app. Null entries are rows the sheet leaves out. */
class ChannelMenuActions(
    val onMarkRead: () -> Unit = {},
    /** A level for this channel, or null: follow the default. */
    val onSetLevel: (ChannelLevel?) -> Unit = {},
    /** Try loading the level again after it failed. */
    val onRetryLevel: () -> Unit = {},
    /** Close the error alert. */
    val onDismissError: () -> Unit = {},
    /** "Search messages" (#1171); null: no row. */
    val onSearch: (() -> Unit)? = null,
    /** "Pinned messages" (#1161); null: no row. */
    val onPins: (() -> Unit)? = null,
    /** "Copy link" (#1177): the channel's web link to the clipboard; null: no row. */
    val onCopyLink: (() -> Unit)? = null,
)

object ChannelMenuText {
    const val OPEN = "Channel options"
    const val SEARCH = "Search messages"
    const val PINNED = "Pinned messages"
    fun pinned(count: Int?) = if (count != null && count > 0) "$PINNED ($count)" else PINNED
    const val MARK_READ = "Mark as read"
    const val COPY_LINK = "Copy link"
    const val LINK_COPIED = "Link copied"
    const val NOTIFICATIONS = "Notifications"
    const val LOADING = "Loading"
    const val LOAD_FAILED = "Couldn't load"
    const val LOAD_FAILED_LONG = "Couldn't load this channel's notification level."
    const val TRY_AGAIN = "Try again"
    fun title(name: String) = "#$name"
    fun levelLine(level: ChannelLevelModel): String =
        if (level.own == null) "${level.effective.label} (default)" else level.effective.label
    fun defaultOption(defaultLevel: ChannelLevel) = "Default (${defaultLevel.label})"
    const val LEVEL_FAILED = "Couldn't change the notification level. Try again."
    const val MARK_FAILED = "Couldn't mark the channel as read. Try again."
    const val DEFAULT_VALUE = "default"
    const val SHEET_TAG = "channel-menu"
}

/**
 * The channel sheet: the actions, and with [levelsOpen] the notification levels as its second
 * page (its Back arrow and the system Back return to the actions; Close closes the sheet). A level applies at once and the page stays, as
 * Discord's; a refusal shows under the choices. Mark as read closes the sheet once it is done
 * (the host's job), or says it failed.
 */
@Composable
fun ChannelMenuSheet(
    open: Boolean,
    model: ChannelMenuModel?,
    levelsOpen: Boolean,
    onLevelsOpenChange: (Boolean) -> Unit,
    actions: ChannelMenuActions,
    onClose: () -> Unit,
) {
    val shown = open && model != null
    val title = when {
        model == null -> ChannelMenuText.OPEN
        levelsOpen -> ChannelMenuText.NOTIFICATIONS
        else -> ChannelMenuText.title(model.name)
    }
    Sheet(
        open = shown,
        onClose = onClose,
        title = title,
        modifier = Modifier.testTag(ChannelMenuText.SHEET_TAG),
        onBack = if (levelsOpen) ({ onLevelsOpenChange(false) }) else null,
    ) {
        if (model == null) return@Sheet
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            if (levelsOpen) Levels(model, actions) else Actions(model, actions) { onLevelsOpenChange(true) }
        }
    }
}

@Composable
private fun Actions(model: ChannelMenuModel, actions: ChannelMenuActions, onOpenLevels: () -> Unit) {
    if (model.markFailed) {
        Alert(AlertSeverity.Danger, ChannelMenuText.MARK_FAILED, onClose = actions.onDismissError)
    }
    Column {
        actions.onSearch?.let { search ->
            ListRow(ChannelMenuText.SEARCH, leading = { Icon(Icons.Search, size = IconSize.Md) }, onClick = search)
        }
        actions.onPins?.let { pins ->
            ListRow(ChannelMenuText.pinned(model.pinnedCount), leading = { Icon(Icons.Pin, size = IconSize.Md) }, onClick = pins)
        }
        actions.onCopyLink?.let { copy ->
            ListRow(ChannelMenuText.COPY_LINK, leading = { Icon(Icons.Link, size = IconSize.Md) }, onClick = copy)
        }
        ListRow(
            ChannelMenuText.MARK_READ,
            leading = { Icon(Icons.Check, size = IconSize.Md) },
            enabled = model.unread && !model.markingRead,
            busy = model.markingRead,
            onClick = { if (model.unread && !model.markingRead) actions.onMarkRead() },
        )
        val level = model.level
        val failed = model.levelLoadFailed && level == null
        ListRow(
            ChannelMenuText.NOTIFICATIONS,
            secondary = when {
                level != null -> ChannelMenuText.levelLine(level)
                failed -> ChannelMenuText.LOAD_FAILED
                else -> ChannelMenuText.LOADING
            },
            leading = { Icon(if (level?.effective == ChannelLevel.Nothing) Icons.BellOff else Icons.Bell, size = IconSize.Md) },
            trailing = if (failed) {
                { Button(ChannelMenuText.TRY_AGAIN, onClick = actions.onRetryLevel, variant = ButtonVariant.Soft, size = ButtonSize.Sm) }
            } else {
                null
            },
            enabled = level != null || failed,
            busy = level == null && !failed,
            chevron = level != null,
            // A button (disabled while it loads); after a failed load the row only says so, beside Try again.
            onClick = if (failed) null else ({ if (level != null) onOpenLevels() }),
        )
    }
}

@Composable
private fun Levels(model: ChannelMenuModel, actions: ChannelMenuActions) {
    val level = model.level
    if (level == null && model.levelLoadFailed) {
        Alert(
            AlertSeverity.Danger,
            ChannelMenuText.LOAD_FAILED_LONG,
            title = ChannelMenuText.LOAD_FAILED,
            action = AlertAction(ChannelMenuText.TRY_AGAIN, actions.onRetryLevel),
        )
        return
    }
    val options = buildList {
        add(RadioOption(ChannelMenuText.DEFAULT_VALUE, ChannelMenuText.defaultOption(level?.defaultLevel ?: ChannelLevel.Mentions)))
        ChannelLevel.entries.forEach { add(RadioOption(it.name, it.label)) }
    }
    RadioGroup(
        label = ChannelMenuText.NOTIFICATIONS,
        labelHidden = true,
        value = level?.own?.name ?: ChannelMenuText.DEFAULT_VALUE,
        onValueChange = { value ->
            actions.onSetLevel(if (value == ChannelMenuText.DEFAULT_VALUE) null else ChannelLevel.valueOf(value))
        },
        options = options,
        enabled = level != null,
    )
    if (model.levelFailed) {
        Alert(AlertSeverity.Danger, ChannelMenuText.LEVEL_FAILED, onClose = actions.onDismissError)
    }
}

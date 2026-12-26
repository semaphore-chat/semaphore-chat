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
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.SubcomposeLayout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.LocalSheetWatch
import kotlinx.coroutines.delay

// The most the replay card takes of the height beside the system bars and the keyboard, the least
// it is given, and the height under which it says its short form (counted in text sizes: at a
// large font there is less room for it).
private const val NOTICE_SHARE = 1f / 3
private val NOTICE_LEAST = 64.dp
private val SHORT_ROOM = 480.dp

// The most of the height left beside the system bars and the keyboard that the rows take: less
// with the keyboard up, when there is little and the page needs its header and composer.
private const val ROWS_SHARE = 1f / 2
private const val ROWS_SHARE_OVER_KEYBOARD = 1f / 3

/**
 * The page with the app-wide rows ([urgent]: a ringing call, a join error; then [chrome]: the call
 * bar, the update row, notices) above it, so they never cover its header. While there is a row, the
 * rows take the status bar's inset and the page is told it is used up; with none, the page is laid
 * out as if this were not here. Past their share of the height the rows scroll, so the page keeps
 * its header and composer. While the page has a fullscreen overlay up ([LocalSheetWatch]), only
 * [urgent] shows, drawn over the page so what is fullscreen keeps its size; it has all the height.
 *
 * [bar] (the call bar) stands right under [urgent] and is hidden with [chrome]. [notice] (the
 * replay card, also shown over a fullscreen overlay) comes after both, so it can never push the
 * bar's buttons out of view: it gets what they leave of the rows' share, and is told when height
 * is short (the keyboard is up, or there is little of it).
 *
 * [over] (the app's sheets) is drawn over everything and composed after the page, so its Back
 * handlers come after the page's and win.
 */
@Composable
fun TopChromeLayout(
    chrome: @Composable () -> Unit,
    urgent: @Composable () -> Unit = {},
    over: @Composable () -> Unit = {},
    bar: @Composable () -> Unit = {},
    notice: @Composable (short: Boolean) -> Unit = {},
    insets: WindowInsets = WindowInsets.safeDrawing,
    keyboard: WindowInsets = WindowInsets.ime,
    content: @Composable () -> Unit,
) {
    // Read while composing: an overlay up from the first frame registers during the first measure.
    val overlaid = (LocalSheetWatch.current?.fullscreen ?: 0) > 0
    SubcomposeLayout { constraints ->
        val gap = Tokens.Space.Sm.roundToPx()
        val left = insets.getLeft(this, layoutDirection) + gap
        val right = insets.getRight(this, layoutDirection) + gap
        val share = when {
            overlaid -> 1f
            keyboard.getBottom(this) > 0 -> ROWS_SHARE_OVER_KEYBOARD
            else -> ROWS_SHARE
        }
        val room = (constraints.maxHeight - insets.getTop(this) - insets.getBottom(this)).coerceAtLeast(0)
        val limit = (room * share).toInt()
        val short = keyboard.getBottom(this) > 0 || room / fontScale < SHORT_ROOM.toPx()
        val rows = subcompose(TopSlot.Chrome) {
            RowsAroundNotice(
                limit = limit,
                most = (room * NOTICE_SHARE).toInt(),
                modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                above = {
                    urgent()
                    if (!overlaid) bar()
                },
                notice = { notice(short) },
                below = { if (!overlaid) chrome() },
            )
        }.map {
            it.measure(
                Constraints(
                    maxWidth = (constraints.maxWidth - left - right).coerceAtLeast(0),
                    maxHeight = limit,
                ),
            )
        }
        val height = rows.maxOfOrNull { it.height } ?: 0
        val top = if (height > 0) insets.getTop(this) + gap else 0
        val below = if (height > 0 && !overlaid) top + height else 0
        val page = subcompose(TopSlot.Page) {
            val used = if (below > 0) Modifier.consumeWindowInsets(insets.only(WindowInsetsSides.Top)) else Modifier
            Box(used, propagateMinConstraints = true) { content() }
        }.map {
            it.measure(
                constraints.copy(
                    minHeight = (constraints.minHeight - below).coerceAtLeast(0),
                    maxHeight = (constraints.maxHeight - below).coerceAtLeast(0),
                ),
            )
        }
        // After the page is measured: whatever it composes while measuring is older than this.
        val sheets = subcompose(TopSlot.Over, over).map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
        layout(constraints.maxWidth, constraints.maxHeight) {
            page.forEach { it.place(0, below) }
            if (height > 0) rows.forEach { it.place(left, top) }
            sheets.forEach { it.place(0, 0) }
        }
    }
}

/**
 * The rows, one under the other, with [notice] held to what [above] leaves of [limit] (and to
 * [most]), so a tall card never pushes what is above it, or itself, out of the rows' share.
 */
@Composable
private fun RowsAroundNotice(
    limit: Int,
    most: Int,
    modifier: Modifier,
    above: @Composable () -> Unit,
    notice: @Composable () -> Unit,
    below: @Composable () -> Unit,
) {
    Layout(contents = listOf(above, notice, below), modifier = modifier) { (first, card, rest), constraints ->
        val gap = Tokens.Space.Sm.roundToPx()
        val loose = constraints.copy(minHeight = 0)
        val placeables = first.map { it.measure(loose) }.toMutableList()
        val used = placeables.sumOf { if (it.height > 0) it.height + gap else 0 }
        val cap = minOf(limit - used, most).coerceAtLeast(NOTICE_LEAST.roundToPx())
        placeables += card.map { it.measure(loose.copy(maxHeight = cap)) }
        placeables += rest.map { it.measure(loose) }
        val shown = placeables.filter { it.height > 0 }
        val height = shown.sumOf { it.height } + gap * (shown.size - 1).coerceAtLeast(0)
        layout(constraints.maxWidth, height) {
            var y = 0
            shown.forEach {
                it.place(0, y)
                y += it.height + gap
            }
        }
    }
}

private enum class TopSlot { Chrome, Page, Over }

/**
 * The connection as a screen without a chat of its own says it on [route]: chats and threads draw
 * the line themselves, and the screens before sign-in have none.
 */
fun shellConnection(route: Route, connection: ChatConnection): ChatConnection = when (route) {
    is Route.Channel, is Route.Dm, is Route.Thread,
    Route.Start, Route.Connect, Route.SignIn, Route.Register, Route.ForgotPassword, Route.ResetPassword,
    -> ChatConnection.Live
    else -> connection
}

/** How long a reconnect goes unmentioned: most are over sooner, and the line moves the page. */
const val RECONNECTING_SHOWN_AFTER_MS = 2_000L

/** [connection], with a reconnect said only once it has lasted [RECONNECTING_SHOWN_AFTER_MS]. */
@Composable
fun settledConnection(connection: ChatConnection): ChatConnection {
    var overdue by remember(connection) { mutableStateOf(false) }
    LaunchedEffect(connection) {
        delay(RECONNECTING_SHOWN_AFTER_MS)
        overdue = true
    }
    return if (connection == ChatConnection.Reconnecting && !overdue) ChatConnection.Live else connection
}

/** The chat's "You're offline" or "Reconnecting" line, for [TopChromeLayout]'s rows. */
@Composable
fun ShellConnectionLine(connection: ChatConnection) = ConnectionLine(connection)

object AccountNoticeText {
    const val REVIEW = "Review sessions"
    const val DISMISS = "Dismiss"
    const val SIGN_IN_NOT_SAVED =
        "Semaphore Chat can't save your sign-in on this device, so you'll need to sign in each time you open the app."
}

/** This account was signed in to on another device: core's [message], with a way to the sessions list. */
@Composable
fun NewSignInNotice(message: String, onReview: () -> Unit, onDismiss: () -> Unit) {
    Alert(
        AlertSeverity.Warning,
        message,
        action = AlertAction(AccountNoticeText.REVIEW, onReview),
        secondaryAction = AlertAction(AccountNoticeText.DISMISS, onDismiss),
    )
}

/** The device can't keep the session; [onClose] null on the sign-in screen, where it stays. */
@Composable
fun SignInNotSavedNotice(onClose: (() -> Unit)? = null) {
    Alert(AlertSeverity.Warning, AccountNoticeText.SIGN_IN_NOT_SAVED, onClose = onClose)
}

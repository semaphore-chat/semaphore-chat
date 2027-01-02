// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens

/** The dialog's width (`size="sm"` on the web: 400); a narrower screen keeps the page gutter. */
private val DIALOG_WIDTH = 400.dp

/** The least height scrolling content is given: enough to read what an action is about. */
private val CONTENT_MIN = 160.dp

/**
 * A box over the screen that asks for a decision (the web kit's `Dialog`): the scrim, then a
 * centred panel with the [title] (the heading), an optional [description], the [content] (a field,
 * an error), and the [actions]. On a phone the actions are stacked, full width, in the order
 * given, so the safe one comes first (design/guide, Dialog).
 *
 * The parent decides whether it closes: [onClose] is the system Back and a tap on the scrim, and
 * the dialog stays while [open]. It is drawn over the whole [OverlayFrame] when there is one, else
 * in place (then draw it last in the screen's root); either way it is above the sheet it opens from
 * and takes the Back first.
 */
@Composable
fun Dialog(
    open: Boolean,
    onClose: () -> Unit,
    title: String,
    modifier: Modifier = Modifier,
    description: String? = null,
    content: (@Composable ColumnScope.() -> Unit)? = null,
    /**
     * [content] scrolls in what the title and the actions leave, for one that can outgrow the
     * screen (a list, large text). Not for content that scrolls by itself.
     */
    scroll: Boolean = false,
    /** On the scrim, before it takes a tap: for one that has to see where a press begins. */
    scrimModifier: Modifier = Modifier,
    /** Counted in [SheetWatch.dialogs]; false for the one that waits for the others. */
    watched: Boolean = true,
    actions: @Composable ColumnScope.() -> Unit,
) {
    // Nothing registered while closed: a closed dialog must not hold a Back callback under a sheet
    // that opens after it (the newest callback wins, so the sheet would take Back from the dialog).
    if (!open) return
    val watch = LocalSheetWatch.current.takeIf { watched }
    DisposableEffect(watch) {
        watch?.let { it.dialogs++ }
        onDispose { watch?.let { it.dialogs-- } }
    }
    Overlay { DialogBody(onClose, title, modifier, description, content, scroll, scrimModifier, actions) }
}

@Composable
private fun DialogBody(
    onClose: () -> Unit,
    title: String,
    modifier: Modifier,
    description: String?,
    content: (@Composable ColumnScope.() -> Unit)?,
    scroll: Boolean,
    scrimModifier: Modifier,
    actions: @Composable ColumnScope.() -> Unit,
) {
    BackHandler(onBack = onClose)
    val palette = Kit.palette
    Box(modifier = modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Box(
            Modifier
                .fillMaxSize()
                .background(palette.scrim)
                .clearAndSetSemantics { }
                .then(scrimModifier)
                .clickable(remember { MutableInteractionSource() }, indication = null, onClick = onClose),
        )
        val shape = RoundedCornerShape(Tokens.Radius.Island)
        val panel = Modifier
            .safeDrawingPadding()
            .padding(horizontal = Tokens.Space.Lg)
            .widthIn(max = DIALOG_WIDTH)
            .fillMaxWidth()
            .background(palette.surface, shape)
            .border(Tokens.Border.Hairline, if (palette.edged) palette.edge else palette.hairline, shape)
            // Swallow taps so they don't reach the scrim.
            .clickable(remember { MutableInteractionSource() }, indication = null, onClick = {})
            .semantics { paneTitle = title }
        val head: @Composable ColumnScope.() -> Unit = {
            Text(title, variant = TextVariant.Title, heading = true)
            if (description != null) Text(description, tone = TextTone.Secondary)
        }
        val foot: @Composable () -> Unit = {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) { actions() }
        }
        CompositionLocalProvider(
            LocalKitSurface provides KitSurface.Surface,
            LocalContentColor provides palette.text,
        ) {
            if (scroll && content != null) {
                ScrollingPanel(panel, head, content, foot)
            } else {
                Column(panel.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    head()
                    content?.invoke(this)
                    foot()
                }
            }
        }
    }
}

/**
 * [content] scrolls between [head] and [foot], which stay put. It never gets less than
 * [CONTENT_MIN]: where the screen is too low for that, the whole panel scrolls, so that no action
 * stands under content that can't be read.
 */
@Composable
private fun ScrollingPanel(
    modifier: Modifier,
    head: @Composable ColumnScope.() -> Unit,
    content: @Composable ColumnScope.() -> Unit,
    foot: @Composable () -> Unit,
) {
    BoxWithConstraints(modifier) {
        val room = constraints.maxHeight
        Box(Modifier.verticalScroll(rememberScrollState()).padding(Tokens.Space.Lg)) {
            Layout(
                contents = listOf(
                    { Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md), content = head) },
                    {
                        Column(
                            Modifier.verticalScroll(rememberScrollState()),
                            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
                            content = content,
                        )
                    },
                    foot,
                ),
            ) { (heads, bodies, feet), constraints ->
                val gap = Tokens.Space.Md.roundToPx()
                val free = constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity)
                val top = heads.first().measure(free)
                val bottom = feet.first().measure(free)
                val left = room - Tokens.Space.Lg.roundToPx() * 2 - top.height - bottom.height - gap * 2
                val body = bodies.first().measure(free.copy(maxHeight = maxOf(left, CONTENT_MIN.roundToPx())))
                layout(constraints.maxWidth, top.height + body.height + bottom.height + gap * 2) {
                    top.placeRelative(0, 0)
                    body.placeRelative(0, top.height + gap)
                    bottom.placeRelative(0, top.height + body.height + gap * 2)
                }
            }
        }
    }
}

/** What a confirm dialog's main action does: a [Destructive] one is the danger button. */
enum class ConfirmTone { Neutral, Destructive }

/**
 * A typed confirmation for a [ConfirmDialog] whose loss is large (delete a community): the user
 * types [phrase] (the thing's name) into a field labelled [label] before the confirm button
 * works. The caller holds what is typed ([typed], [onTyped]) and clears it when the dialog closes.
 */
class ConfirmPhrase(
    val phrase: String,
    val typed: String,
    val onTyped: (String) -> Unit,
    val label: String,
)

/**
 * [typed] confirms [phrase]: the same text, case and accents included; spaces around either
 * don't count. An empty phrase is never confirmed. The same rule in every client (desktop's
 * `confirms_phrase`).
 */
fun confirmsPhrase(typed: String, phrase: String): Boolean {
    val wanted = trimPhrase(phrase)
    return wanted.isNotEmpty() && trimPhrase(typed) == wanted
}

/** One set of edge spaces in every client: Unicode White_Space and U+FEFF (`trim` differs). */
private fun trimPhrase(text: String): String = text.trim { it in PHRASE_EDGE_SPACES }

private const val PHRASE_EDGE_SPACES =
    "\u0009\u000A\u000B\u000C\u000D\u0020\u0085\u00A0\u1680\u2000\u2001\u2002\u2003\u2004\u2005" +
        "\u2006\u2007\u2008\u2009\u200A\u2028\u2029\u202F\u205F\u3000\uFEFF"

/** The typed confirmation's field, for tests. */
const val CONFIRM_PHRASE_TAG = "confirm-dialog-phrase"

/**
 * The dialog that asks before something that can't be undone (the web kit's `ConfirmDialog`):
 * Cancel first, then the [confirmLabel] button, which stays the same on retry. While [busy] the
 * confirm button spins and Cancel, Back and the scrim do nothing, so the answer can't be
 * withdrawn halfway. A failure stays in the dialog as [error], for the same button to try again.
 * Name what is lost in [title] or [description] ("Leave Launch crew?"), never a bare "Are you sure?".
 * With [phrase], the confirm button waits until the phrase is typed (see [ConfirmPhrase]).
 */
@Composable
fun ConfirmDialog(
    open: Boolean,
    title: String,
    description: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
    busy: Boolean = false,
    error: String? = null,
    tone: ConfirmTone = ConfirmTone.Destructive,
    cancelLabel: String = "Cancel",
    phrase: ConfirmPhrase? = null,
) {
    val confirmed = phrase == null || confirmsPhrase(phrase.typed, phrase.phrase)
    val content: (@Composable ColumnScope.() -> Unit)? = if (error == null && phrase == null) {
        null
    } else {
        {
            error?.let { Alert(AlertSeverity.Danger, it) }
            if (phrase != null) {
                Text("Type \u201c${trimPhrase(phrase.phrase)}\u201d to confirm.")
                TextField(
                    phrase.typed,
                    phrase.onTyped,
                    label = phrase.label,
                    enabled = !busy,
                    imeAction = ImeAction.Done,
                    onImeAction = { if (confirmed && !busy) onConfirm() },
                    modifier = Modifier.testTag(CONFIRM_PHRASE_TAG),
                )
            }
        }
    }
    Dialog(
        open = open,
        onClose = { if (!busy) onCancel() },
        title = title,
        description = description,
        modifier = modifier,
        content = content,
    ) {
        Button(cancelLabel, onClick = { if (!busy) onCancel() }, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !busy)
        Button(
            confirmLabel,
            onClick = { if (confirmed) onConfirm() },
            variant = if (tone == ConfirmTone.Destructive) ButtonVariant.Danger else ButtonVariant.Primary,
            fullWidth = true,
            loading = busy,
            enabled = confirmed || busy,
        )
    }
}

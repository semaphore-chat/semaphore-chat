// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.WidthRange

/**
 * How many sheets are open, for what one may hide: the chat marks nothing read under a sheet
 * (#1415). A [Sheet] counts itself in the watch provided around it, so none can be forgotten.
 * Menus and dialogs are not sheets and don't count. It also counts the fullscreen [Overlay]s, for
 * what must not take room from them.
 */
class SheetWatch {
    var open by mutableIntStateOf(0)
    val covering: Boolean get() = open > 0

    /** How many dialogs are up, for one that must not open over another. */
    var dialogs by mutableIntStateOf(0)

    /** How many fullscreen overlays (a shared screen, the media viewer) are up. */
    var fullscreen by mutableIntStateOf(0)
}

val LocalSheetWatch = staticCompositionLocalOf<SheetWatch?> { null }

/**
 * A bottom sheet over the screen (the web kit's `Sheet` below the phone breakpoint): the scrim,
 * then a surface panel with rounded top corners, a title and a close button. While [open], the
 * system Back closes it before anything under it (design/behaviour/overlay-stack, rule 20); so
 * do a tap on the scrim and the close button. Inside an [OverlayFrame] it covers the whole frame,
 * not the pane that holds it; without one it is drawn in place (draw it last in the screen's root
 * box). With [onBack] the sheet is on a second page: a Back arrow before the title and
 * the system Back go to the previous page, while Close and the scrim still close the sheet.
 */
@Composable
fun Sheet(
    open: Boolean,
    onClose: () -> Unit,
    title: String,
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    // Nothing registered while closed: a closed sheet must not hold a Back callback under a page
    // that composes after it (the newest callback wins, so Back would go to that page).
    if (!open) return
    val watch = LocalSheetWatch.current
    DisposableEffect(watch) {
        watch?.let { it.open++ }
        onDispose { watch?.let { it.open-- } }
    }
    Overlay { SheetBody(onClose, title, modifier, onBack, content) }
}

@Composable
private fun SheetBody(
    onClose: () -> Unit,
    title: String,
    modifier: Modifier,
    onBack: (() -> Unit)?,
    content: @Composable ColumnScope.() -> Unit,
) {
    BackHandler(onBack = onBack ?: onClose)
    val palette = Kit.palette
    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val maxSheet = maxHeight * 0.85f
        // design/guide: a panel in the middle above the phone width (at most layout.dialogMd wide),
        // a bottom sheet below it. The window's range, not this box's width: a phone on its side
        // (under phoneHeight high) is a phone whatever its width, and a Sheet in a pane is not narrow.
        val panel = LocalWidthRange.current != WidthRange.Phone
        Box(
            Modifier
                .fillMaxSize()
                .background(palette.scrim)
                .clearAndSetSemantics { }
                .clickable(remember { MutableInteractionSource() }, indication = null, onClick = onClose),
        )
        val shape = if (panel) {
            RoundedCornerShape(Tokens.Radius.Island)
        } else {
            RoundedCornerShape(topStart = Tokens.Radius.Island, topEnd = Tokens.Radius.Island)
        }
        Column(
            modifier = Modifier
                .align(if (panel) Alignment.Center else Alignment.BottomCenter)
                .then(if (panel) Modifier.widthIn(max = Tokens.Layout.DialogMd) else Modifier)
                .fillMaxWidth()
                .heightIn(max = maxSheet)
                .clip(shape)
                .background(palette.surface)
                .islandEdge(palette, shape)
                // Swallow taps so they don't reach the scrim.
                .clickable(remember { MutableInteractionSource() }, indication = null, onClick = {})
                .semantics { paneTitle = title }
                .navigationBarsPadding()
                // Over the keyboard, for a sheet with a field in it.
                .imePadding()
                .padding(Tokens.Space.Lg),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            CompositionLocalProvider(
                LocalKitSurface provides KitSurface.Surface,
                LocalContentColor provides palette.text,
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    if (onBack != null) IconButton(Icons.ArrowLeft, label = KitText.BACK, onClick = onBack)
                    Box(Modifier.weight(1f)) { Text(title, variant = TextVariant.Title, heading = true, truncate = true) }
                    IconButton(Icons.X, label = KitText.CLOSE, onClick = onClose)
                }
                content()
            }
        }
    }
}

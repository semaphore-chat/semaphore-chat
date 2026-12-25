// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.currentCompositionLocalContext
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import app.semaphorechat.android.kit.layout.LocalInPane

/** What [Overlay] hands its content to: the frame that draws it over everything. */
internal class OverlayHost {
    class Entry(val fullscreen: Boolean, val content: @Composable () -> Unit)

    val entries = mutableStateListOf<Entry>()
}

internal val LocalOverlayHost = compositionLocalOf<OverlayHost?> { null }

/**
 * A frame whose overlays (see [Overlay]) are drawn over all of it, in the order they opened: the
 * newest on top. A [content] that is a row of panes (the Lounge, the settings screen) uses it so
 * that a sheet or dialog of one pane covers the window and not that pane's island.
 */
@Composable
fun OverlayFrame(modifier: Modifier = Modifier.fillMaxSize(), content: @Composable () -> Unit) {
    val host = remember { OverlayHost() }
    val fullscreen = host.entries.any { it.fullscreen }
    Box(modifier) {
        // A fullscreen viewer or share covers the frame: screen readers must not reach what is
        // behind it.
        Box(Modifier.fillMaxSize().then(if (fullscreen) Modifier.clearAndSetSemantics { } else Modifier)) {
            CompositionLocalProvider(LocalOverlayHost provides host) { content() }
        }
        host.entries.forEach { entry -> key(entry) { entry.content() } }
    }
}

/**
 * Draws [content] over the whole [OverlayFrame], not inside the pane that asks: a sheet or dialog
 * of a list or a page fills the window as it does on a phone. Outside a frame it is drawn where it
 * is asked for. [Sheet], [Dialog] and [ConfirmDialog] do this themselves, while open. Its state
 * stays with the caller; so do the composition locals, except that it is never a pane
 * ([LocalInPane]). [fullscreen] also hides the frame behind it from accessibility while it is up, and is counted
 * in the [SheetWatch] around it.
 */
@Composable
fun Overlay(fullscreen: Boolean = false, content: @Composable () -> Unit) {
    if (fullscreen) {
        val watch = LocalSheetWatch.current
        DisposableEffect(watch) {
            watch?.let { it.fullscreen++ }
            onDispose { watch?.let { it.fullscreen-- } }
        }
    }
    val host = LocalOverlayHost.current
    if (host == null) {
        content()
        return
    }
    val latest by rememberUpdatedState(content)
    // The entry is composed at the frame: it brings the locals of the place that asked.
    val locals by rememberUpdatedState(currentCompositionLocalContext)
    val entry = remember(host, fullscreen) {
        OverlayHost.Entry(fullscreen) {
            CompositionLocalProvider(locals) {
                CompositionLocalProvider(LocalInPane provides false) { latest() }
            }
        }
    }
    DisposableEffect(host, entry) {
        host.entries.add(entry)
        onDispose { host.entries.remove(entry) }
    }
}

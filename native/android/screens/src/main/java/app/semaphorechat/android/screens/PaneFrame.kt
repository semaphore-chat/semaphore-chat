// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.


package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.layout.LocalInPane

/*
 * A Lounge screen's own frame (the safe area, the gutter and the island) when it is the whole
 * window, and none when it sits in a [app.semaphorechat.android.kit.layout.ThreeIslands] pane,
 * which has drawn them. A phone showing a detail draws its panes bare, so each screen frames
 * itself there as it always did.
 */

/** [content] with the screen's outer frame: the safe area and the gutter, or nothing in a pane. */
@Composable
internal fun PaneColumn(
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (LocalInPane.current) {
        Column(Modifier.fillMaxSize(), verticalArrangement = verticalArrangement, content = content)
    } else {
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Space.Sm),
            verticalArrangement = verticalArrangement,
            content = content,
        )
    }
}

/** [PaneColumn]'s twin for a screen whose frame is a box (it has things over the island). */
@Composable
internal fun PaneBox(modifier: Modifier = Modifier, content: @Composable BoxScope.() -> Unit) {
    if (LocalInPane.current) {
        Box(modifier.fillMaxSize(), content = content)
    } else {
        Box(modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Space.Sm), content = content)
    }
}

/** An island with [padding], or in a pane (which is an island already) just the padding. */
@Composable
internal fun PaneIsland(
    modifier: Modifier = Modifier,
    padding: SurfacePadding = SurfacePadding.Lg,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (LocalInPane.current) {
        Column(modifier.fillMaxSize().padding(padding.value), content = content)
    } else {
        Island(modifier, padding, content)
    }
}

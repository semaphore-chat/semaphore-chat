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
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.KitText
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextVariant

/** The side panel's title row, as a Sheet's: a heading and Close. */
@Composable
internal fun PanelHeader(title: String, onClose: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Box(Modifier.weight(1f)) { Text(title, variant = TextVariant.Title, heading = true, truncate = true) }
        IconButton(Icons.X, label = KitText.CLOSE, onClick = onClose)
    }
}

/**
 * [content] as a Sheet, or with [inPanel] in the Wide window's side panel under the same title and
 * Close. The panel covers nothing, so it is not counted as a sheet: the chat beside it is read.
 */
@Composable
internal fun SheetOrPanel(
    inPanel: Boolean,
    open: Boolean,
    title: String,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (!inPanel) {
        Sheet(open = open, onClose = onClose, title = title, modifier = modifier, content = content)
    } else if (open) {
        Column(modifier.fillMaxSize().padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            PanelHeader(title, onClose)
            content()
        }
    }
}

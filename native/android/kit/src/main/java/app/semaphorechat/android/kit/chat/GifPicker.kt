// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.pressedColour
import app.semaphorechat.android.kit.standOutFill

/** The GIF picker's texts, shared with the tests (desktop's `gifs/mod.rs` and the web's `GifPicker`). */
object GifPickerText {
    const val TAB = "GIFs"
    const val SEARCH = "Search GIFs"
    const val GIF = "GIF"
    const val NOTICE = "GIFs load from Giphy, which sees your address."
    const val NOTICE_HINT = "This also loads link-preview images."
    const val NOTICE_HINT_2 = "You can turn it off in Settings > Privacy."
    const val ALLOW = "Allow"
    const val ALLOW_WAITING = "Waiting for your settings"
    const val ALLOW_READ_FAILED = "Couldn't load your settings"
    const val FAILED = "Couldn't load GIFs"
    const val TRY_AGAIN = "Try again"
    const val MORE_FAILED = "Couldn't load more GIFs"
    const val EMPTY = "No GIFs found"
    const val ATTRIBUTION = "Powered by GIPHY"
    const val GRID_TAG = "gif-grid"
    const val PANEL_TAG = "gif-panel"
}

/** One result: what the cell draws (its preview) and what a pick sends (the app keeps the rest). */
data class GifItem(val id: String, val title: String, val previewUrl: String)

/** Whether the notice's Allow can save the switch (desktop's `AllowState`, from the Privacy setting). */
enum class GifAllow { Ready, Saving, Waiting, ReadFailed }

/** What the picker shows under its search field. */
sealed interface GifPanel {
    /** Pictures from other sites are off: the notice and its Allow, and nothing is asked for. */
    data class Notice(val allow: GifAllow) : GifPanel
    data object Loading : GifPanel
    data class Failed(val message: String?) : GifPanel
    /**
     * The results (empty: "No GIFs found"); [more] pages wait, [loadingMore] one is on its way, and
     * [moreFailed] the last one didn't load: the footer offers Try again, and nothing asks by itself.
     */
    data class Results(
        val items: List<GifItem>,
        val more: Boolean = false,
        val loadingMore: Boolean = false,
        val moreFailed: Boolean = false,
    ) : GifPanel
}

/** A cell's shape: wide, the previews cropped to fit (PickerGrid's `media` variant). */
private const val CELL_RATIO = 4f / 3f
private val CELL_MIN = 140.dp
/** Ask for the next page this many cells before the end. */
private const val LOAD_AHEAD = 4

/**
 * The GIF picker (desktop's `GifPicker`, the web's `GifPicker`): a search field over a grid of
 * previews, two or more to a row, cropped to fit. [query] is the field's text; the owner waits
 * before searching. A tap calls [onPick]. With pictures from other sites off ([GifPanel.Notice])
 * it shows desktop's notice and its Allow instead of a grid, and loads nothing; Allow is off
 * while the settings aren't read, or a save is on its way. Previews load only through
 * [LocalRemotePictures], the one gate, and play where Android can (their first frame otherwise).
 */
@Composable
fun GifPicker(
    panel: GifPanel,
    query: String,
    onQueryChange: (String) -> Unit,
    onPick: (GifItem) -> Unit,
    onLoadMore: () -> Unit,
    onRetry: () -> Unit,
    onAllow: () -> Unit,
    modifier: Modifier = Modifier,
    focusRequester: FocusRequester? = null,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        if (panel !is GifPanel.Notice) {
            TextField(
                value = query,
                onValueChange = onQueryChange,
                label = GifPickerText.SEARCH,
                labelHidden = true,
                placeholder = GifPickerText.SEARCH,
                shape = TextFieldShape.Round,
                type = TextFieldType.Search,
                startIcon = Icons.Search,
                focusRequester = focusRequester,
            )
        }
        when (panel) {
            is GifPanel.Notice -> GifNotice(panel.allow, onAllow)
            GifPanel.Loading -> Box(Modifier.fillMaxWidth().weight(1f), contentAlignment = Alignment.Center) { Spinner(label = GifPickerText.TAB) }
            is GifPanel.Failed -> Column(
                Modifier.fillMaxWidth().padding(vertical = Tokens.Space.Sm).semantics { liveRegion = LiveRegionMode.Polite },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                Text(GifPickerText.FAILED, variant = TextVariant.BodyStrong)
                panel.message?.takeIf { it.isNotBlank() }?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
                Button(GifPickerText.TRY_AGAIN, onClick = onRetry, variant = ButtonVariant.Soft)
            }
            is GifPanel.Results -> if (panel.items.isEmpty()) {
                Text(GifPickerText.EMPTY, variant = TextVariant.BodyStrong, modifier = Modifier.padding(vertical = Tokens.Space.Sm))
            } else {
                GifGrid(panel, onPick, onLoadMore, Modifier.weight(1f))
            }
        }
    }
}

/** Desktop's notice while pictures from other sites are off: why, Allow, and where to turn it off. */
@Composable
private fun GifNotice(allow: GifAllow, onAllow: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(GifPickerText.NOTICE, variant = TextVariant.Body)
        Button(
            GifPickerText.ALLOW,
            onClick = onAllow,
            variant = ButtonVariant.Primary,
            enabled = allow == GifAllow.Ready,
            loading = allow == GifAllow.Saving,
        )
        val reason = when (allow) {
            GifAllow.Waiting -> GifPickerText.ALLOW_WAITING
            GifAllow.ReadFailed -> GifPickerText.ALLOW_READ_FAILED
            else -> null
        }
        reason?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(GifPickerText.NOTICE_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            Text(GifPickerText.NOTICE_HINT_2, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}

@Composable
private fun GifGrid(panel: GifPanel.Results, onPick: (GifItem) -> Unit, onLoadMore: () -> Unit, modifier: Modifier) {
    val grid = rememberLazyGridState()
    val count by rememberUpdatedState(panel.items.size)
    val nearEnd by remember(grid) { derivedStateOf { (grid.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1) >= count - LOAD_AHEAD } }
    val busy by rememberUpdatedState(panel.loadingMore || panel.moreFailed)
    // The end coming into view asks for the next page; so does a page landing while it already is
    // (a short first page). The loading flag going back is not a reason: a page that failed is asked
    // for again only by the footer's Try again, never in a loop.
    LaunchedEffect(nearEnd, panel.items.size, panel.more) {
        if (nearEnd && panel.more && !busy) onLoadMore()
    }
    LazyVerticalGrid(
        columns = GridCells.Adaptive(CELL_MIN),
        state = grid,
        modifier = modifier.fillMaxWidth().testTag(GifPickerText.GRID_TAG).semantics { contentDescription = GifPickerText.TAB },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        items(panel.items, key = { it.id }) { item -> GifCell(item) { onPick(item) } }
        item(key = "footer", span = { GridItemSpan(maxLineSpan) }) {
            Column(Modifier.fillMaxWidth().padding(vertical = Tokens.Space.Sm), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                if (panel.loadingMore) {
                    Spinner()
                } else if (panel.moreFailed) {
                    Text(GifPickerText.MORE_FAILED, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                    Button(GifPickerText.TRY_AGAIN, onClick = onLoadMore, variant = ButtonVariant.Soft)
                }
                Text(GifPickerText.ATTRIBUTION, variant = TextVariant.Small, tone = TextTone.Secondary)
            }
        }
    }
}

/** One preview, cropped to the cell; a fill while it loads, the GIF icon when it won't. */
@Composable
private fun GifCell(item: GifItem, onPick: () -> Unit) {
    val interaction = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Tokens.Radius.Md)
    val palette = Kit.palette
    val pictures = LocalRemotePictures.current
    Box(
        Modifier
            .fillMaxWidth()
            .aspectRatio(CELL_RATIO)
            .focusRing(interaction, shape)
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .clickable(interaction, indication = null, role = Role.Button, onClick = onPick)
            .semantics(mergeDescendants = true) { contentDescription = item.title.ifBlank { GifPickerText.GIF } },
        contentAlignment = Alignment.Center,
    ) {
        if (pictures != null) {
            val flow = remember(pictures, item.previewUrl) { pictures.picture(item.previewUrl, RemoteKind.Gif) }
            val picture by flow.collectOnMain()
            when (val ready = picture) {
                RemotePicture.Loading -> Unit
                RemotePicture.Failed -> Icon(Icons.ImagePlay, size = IconSize.Md, colour = palette.textSecondary)
                is RemotePicture.Still -> Image(ready.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                is RemotePicture.Animated -> {
                    val maxSide = with(LocalDensity.current) { CELL_MIN.roundToPx() * 2 }
                    AnimatedPicture(ready, maxSide, Modifier.fillMaxSize(), ContentScale.Crop)
                }
            }
        }
        // The press shows over the picture.
        Box(Modifier.fillMaxSize().background(pressedColour(interaction, Color.Transparent, Tokens.State.Pressed)))
    }
}

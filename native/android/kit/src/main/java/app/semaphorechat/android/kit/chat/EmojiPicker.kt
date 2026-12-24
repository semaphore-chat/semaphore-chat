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
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.pressedColour
import app.semaphorechat.android.kit.standOutFill
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The picker's texts, shared with the tests (the web Lounge's `EmojiPickerSheet`). */
object EmojiPickerText {
    const val ADD_REACTION = "Add reaction"
    const val ADD_EMOJI = "Add emoji"
    const val SEARCH = "Search emoji"
    const val TABS = "Emoji categories"
    const val EMPTY_TITLE = "No emoji found"
    const val EMPTY_LINE = "Try a different word."
    const val GRID_TAG = "emoji-grid"
    const val PANEL_TAG = "emoji-panel"
    const val CUSTOM = "Custom"
    const val RECENT = "Recently used"
}

/**
 * The recent list's rules (the web's `useEmojiPicker`): newest first, no repeats, at most
 * [RECENT_EMOJI_MAX]. Each entry is a pick's [reactionKey]: the character, or `custom:<id>`.
 */
const val RECENT_EMOJI_MAX = 16

/** [tokens] with [token] moved (or added) to the front, cut to [RECENT_EMOJI_MAX]. */
fun noteRecentEmoji(tokens: List<String>, token: String): List<String> =
    if (token.isEmpty()) tokens else (listOf(token) + tokens.filter { it != token }).take(RECENT_EMOJI_MAX)

/** A stored list made safe: blanks and repeats dropped, at most [RECENT_EMOJI_MAX]. */
fun cleanRecentEmoji(tokens: List<String>): List<String> =
    tokens.filter { it.isNotEmpty() }.distinct().take(RECENT_EMOJI_MAX)

/** One cell of the picker: a built-in character, or one of the community's emoji. */
sealed interface EmojiCell {
    /** What a screen reader says: "thumbs up", or a custom emoji's name. */
    val label: String

    /** [label] is the character's first name (or the character itself when it has none). */
    data class Unicode(val emoji: String, override val label: String) : EmojiCell

    /** [fileId] is the emoji's image, loaded like any other file. */
    data class Custom(val id: String, val name: String, val fileId: String) : EmojiCell {
        override val label: String get() = name
    }
}

/** What a pick reacts with: the character, or the `custom:<id>` the server stores for a community emoji. */
fun EmojiCell.reactionKey(): String = when (this) {
    is EmojiCell.Unicode -> emoji
    is EmojiCell.Custom -> "$CUSTOM_PREFIX$id"
}

/** What the composer inserts for a pick (the web's `pickText`): the character, or `:name:`. */
fun EmojiCell.insertText(): String = when (this) {
    is EmojiCell.Unicode -> emoji
    is EmojiCell.Custom -> ":$name:"
}

/** One built-in category, in the web picker's order. */
data class EmojiCategory(val name: String, val emoji: List<String>)

/**
 * The picker's data: the built-in [categories] and a [search] over everything it can show, the
 * community's emoji first and then the built-in ones in category order (core's `search_emoji`).
 * A blank query returns everything.
 */
class EmojiData(
    val categories: List<EmojiCategory>,
    val search: (String) -> List<EmojiCell>,
    /** Changes when the community's emoji did (they load after the first read): the grid searches again. */
    val version: StateFlow<Int> = MutableStateFlow(0),
    /**
     * Given, the sections for a query computed on the composition's thread: the picker draws them on
     * its first frame instead of searching off the main thread. The stories pass it, so a shot never
     * races the search; the app's data (core's `search_emoji`) does not.
     */
    val sections: ((String) -> List<EmojiSection>)? = null,
    /** The reader's recent picks, newest first ([noteRecentEmoji]'s entries): "Recently used" on top. */
    val recent: StateFlow<List<String>> = MutableStateFlow(emptyList()),
    /** A cell was picked: the app records it in [recent]. */
    val noteUsed: (EmojiCell) -> Unit = {},
)

/**
 * [tokens] as cells, in order, from a blank search's [hits]: a built-in character with its label
 * (the character itself if the catalogue doesn't know it), a `custom:<id>` only when it is one of
 * this community's emoji (another community's, or a deleted one, is left out, as the web does).
 */
fun recentEmojiCells(tokens: List<String>, hits: List<EmojiCell>): List<EmojiCell> {
    if (tokens.isEmpty()) return emptyList()
    val byKey = hits.associateBy { it.reactionKey() }
    return tokens.mapNotNull { token ->
        byKey[token] ?: if (token.startsWith(CUSTOM_PREFIX)) null else EmojiCell.Unicode(token, token)
    }
}

private const val CUSTOM_PREFIX = "custom:"

/** A titled run of cells: the community's emoji, or one category (or what matched in it). */
data class EmojiSection(val id: String, val title: String, val cells: List<EmojiCell>)

private fun slug(name: String): String =
    name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-')

/**
 * The picker's sections for [query]: with a blank query the [recent] picks first ("Recently used",
 * when there are any), then the community's emoji ("Custom"), then each category with what
 * matched in it, in the category order. A blank query shows every category whole; with
 * a query a category's title carries its count ("Smileys (3)"), as desktop's does, and one with
 * nothing left is dropped. Empty when nothing matched.
 */
fun emojiSections(data: EmojiData, query: String, recent: List<String> = data.recent.value): List<EmojiSection> {
    val searching = query.isNotBlank()
    val hits = data.search(query)
    val custom = hits.filterIsInstance<EmojiCell.Custom>()
    val byEmoji = hits.filterIsInstance<EmojiCell.Unicode>().associateBy { it.emoji }
    val sections = ArrayList<EmojiSection>()
    if (!searching) {
        val recentCells = recentEmojiCells(recent, hits)
        if (recentCells.isNotEmpty()) sections += EmojiSection("recent", EmojiPickerText.RECENT, recentCells)
    }
    if (custom.isNotEmpty()) sections += EmojiSection("custom", EmojiPickerText.CUSTOM, custom)
    val placed = HashSet<String>()
    for (category in data.categories) {
        val cells = category.emoji.distinct().mapNotNull { emoji -> byEmoji[emoji]?.also { placed += emoji } }
        if (cells.isEmpty()) continue
        sections += EmojiSection(slug(category.name), if (searching) "${category.name} (${cells.size})" else category.name, cells)
    }
    // A hit no category lists (the data should never produce one) is still shown, never dropped.
    val rest = byEmoji.values.filter { it.emoji !in placed }
    if (rest.isNotEmpty()) sections += EmojiSection("other", "Other", rest)
    return sections
}

/** A community emoji's picture at [size], from the app's loader; loading draws nothing, failing draws [fallback]. */
@Composable
fun EmojiImage(fileId: String, size: Dp, modifier: Modifier = Modifier, fallback: String = ReactionText.CUSTOM_EMOJI) {
    val images = LocalAttachmentImages.current
    val flow = remember(images, fileId) { images.image(fileId, false, null) }
    val load by flow.collectOnMain()
    when (val state = load) {
        is ImageLoad.Ready -> Image(state.image, contentDescription = null, contentScale = ContentScale.Fit, modifier = modifier.size(size))
        ImageLoad.Loading -> Box(modifier.size(size))
        ImageLoad.Failed -> BasicText(
            fallback,
            modifier = modifier,
            style = kitTextStyle(TextVariant.Meta).copy(fontSize = (size.value * 0.8f).sp, fontWeight = FontWeight.Normal),
        )
    }
}

/** The cell's side: the touch target minimum. */
private val CELL = 48.dp
private val GLYPH = 28.sp
private val PICTURE = 32.dp

@Composable
private fun EmojiCellButton(cell: EmojiCell, onPick: () -> Unit) {
    val interaction = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Tokens.Radius.Md)
    val background = pressedColour(interaction, Color.Transparent, Tokens.State.Pressed)
    Box(
        Modifier
            .fillMaxWidth()
            .height(CELL)
            .focusRing(interaction, shape)
            .clip(shape)
            .background(background)
            .clickable(interaction, indication = null, role = Role.Button, onClick = onPick)
            .semantics(mergeDescendants = true) { contentDescription = cell.label },
        contentAlignment = Alignment.Center,
    ) {
        when (cell) {
            is EmojiCell.Unicode -> BasicText(cell.emoji, style = kitTextStyle(TextVariant.Body).copy(fontSize = GLYPH, fontWeight = FontWeight.Normal))
            is EmojiCell.Custom -> EmojiImage(cell.fileId, PICTURE)
        }
    }
}

/** The grid's rows: a section's title across the width, then its cells. */
private sealed interface GridEntry {
    val key: String
    data class Header(val section: EmojiSection) : GridEntry { override val key get() = "h:${section.id}" }
    data class Cell(val section: String, val cell: EmojiCell) : GridEntry {
        override val key get() = "c:$section:${cell.reactionKey()}"
    }
}

/**
 * The emoji picker (the web Lounge's `EmojiPickerSheet` body): a search field, category tabs (when
 * not searching), and a lazy grid of large cells, the community's emoji first. Search answers as
 * the user types; with nothing found it says so. A tap calls [onPick] with the cell. Sized by the
 * caller ([modifier]): a sheet gives it the room it has, the composer a panel under the field.
 */
@Composable
fun EmojiPicker(
    data: EmojiData,
    onPick: (EmojiCell) -> Unit,
    modifier: Modifier = Modifier,
    /** What the search holds at the start (a story's). */
    initialQuery: String = "",
    /** With it, the caller moves focus here (the composer panel does when it opens). */
    focusRequester: FocusRequester? = null,
) {
    var query by rememberSaveable { mutableStateOf(initialQuery) }
    val version by data.version.collectOnMain()
    // The recent picks as the picker opened: a pick while it stays open (the composer panel) doesn't
    // move the cells under the finger; the next opening shows it.
    val recent = remember(data) { data.recent.value }
    val synchronous = data.sections
    // The search runs over core's FFI (`search_emoji`): off the main thread, and nothing is drawn
    // until the first result is in, so a new query never flashes "No emoji found". Data with its own
    // sections (the stories') computes them here instead, so its first frame already has the grid.
    val sections: List<EmojiSection>? = if (synchronous != null) {
        remember(data, query, version, recent) { synchronous(query) }
    } else {
        val searched by produceState<List<EmojiSection>?>(null, data, query, version, recent) {
            value = null
            // The whole wait on the main thread, not only the write: see UiEffect.
            withContext(UiDispatcher) { value = withContext(Dispatchers.Default) { emojiSections(data, query, recent) } }
        }
        searched
    }
    val searching = query.isNotBlank()
    val grid = rememberLazyGridState()
    // A new search starts at the top.
    LaunchedEffect(query) { grid.scrollToItem(0) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        TextField(
            value = query,
            onValueChange = { query = it },
            label = EmojiPickerText.SEARCH,
            labelHidden = true,
            placeholder = EmojiPickerText.SEARCH,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
            focusRequester = focusRequester,
        )
        val shown = sections ?: return@Column
        if (shown.isEmpty()) {
            Column(Modifier.padding(vertical = Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(EmojiPickerText.EMPTY_TITLE, variant = TextVariant.BodyStrong)
                Text(EmojiPickerText.EMPTY_LINE, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            return@Column
        }
        val entries = remember(shown) {
            shown.flatMap { section -> listOf<GridEntry>(GridEntry.Header(section)) + section.cells.map { GridEntry.Cell(section.id, it) } }
        }
        val scope = rememberCoroutineScope()
        if (!searching && shown.size > 1) {
            val starts = remember(entries) { shown.associate { section -> section.id to entries.indexOfFirst { it is GridEntry.Header && it.section.id == section.id } } }
            val current by remember(grid, entries) {
                derivedStateOf {
                    val entry = entries.getOrNull(grid.firstVisibleItemIndex)
                    when (entry) {
                        is GridEntry.Header -> entry.section.id
                        is GridEntry.Cell -> entry.section
                        null -> shown.first().id
                    }
                }
            }
            Tabs(
                tabs = shown.map { TabItem(it.id, it.title) },
                value = current,
                onChange = { id -> scope.launch { grid.animateScrollToItem(starts.getValue(id)) } },
                label = EmojiPickerText.TABS,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        LazyVerticalGrid(
            columns = GridCells.Adaptive(CELL),
            state = grid,
            modifier = Modifier.fillMaxSize().testTag(EmojiPickerText.GRID_TAG),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
        ) {
            items(
                entries,
                key = { it.key },
                span = { entry -> if (entry is GridEntry.Header) GridItemSpan(maxLineSpan) else GridItemSpan(1) },
                contentType = { it::class },
            ) { entry ->
                when (entry) {
                    is GridEntry.Header -> Text(
                        entry.section.title,
                        variant = TextVariant.Section,
                        heading = true,
                        modifier = Modifier.padding(top = Tokens.Space.Sm, bottom = Tokens.Space.Xs),
                    )
                    is GridEntry.Cell -> EmojiCellButton(entry.cell) {
                        data.noteUsed(entry.cell)
                        onPick(entry.cell)
                    }
                }
            }
        }
    }
}

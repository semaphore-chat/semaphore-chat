// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.layout.LocalInPane
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.personColour

private const val SKELETON_ROWS = 4

/** Results this close to the end of the list ask for the next page. */
private const val PAGE_AHEAD = 5

/** Where a search looks: the conversation it was opened from, or all of its community's channels. */
enum class SearchWhere { Here, AllChannels }

/** One search result as its row shows it. */
data class SearchItem(
    val messageId: String,
    /** The thread's parent when the result is a reply in one: a jump opens the thread. */
    val parentMessageId: String?,
    val authorId: String,
    val author: String,
    val authorAvatarFileId: String? = null,
    val sentAtMs: Long,
    /** The words on one line ([previewLine]); empty for a message of files only. */
    val text: String,
    val files: Int = 0,
    /** The channel it is in, shown for an "All channels" result. */
    val channelName: String? = null,
)

/** What the results area shows. */
sealed interface SearchFace {
    /** Nothing typed: the hint. */
    data object Idle : SearchFace
    /** Typed and not yet answered (the debounce, or the first page on its way). */
    data object Searching : SearchFace
    data class Failed(val message: String) : SearchFace
    data class Results(val items: List<SearchItem>) : SearchFace
}

/**
 * The search screen (the web Lounge's `SearchPanel` at phone width, desktop's search panel,
 * Discord mobile's search): a field, for a channel "This channel" or "All channels", and the
 * results, newest first, a page at a time. [conversationName] names where "Here" looks ("#general",
 * or a DM's name); [inChannel] false is a DM, which has no channels to choose from.
 */
data class SearchModel(
    val query: String = "",
    val where: SearchWhere = SearchWhere.Here,
    val inChannel: Boolean = true,
    val face: SearchFace = SearchFace.Idle,
    /** The server has another page. */
    val more: Boolean = false,
    val loadingMore: Boolean = false,
    /** The last page couldn't be read: Try again reads it again. */
    val moreFailed: Boolean = false,
)

class SearchActions(
    val onBack: () -> Unit = {},
    val onQueryChange: (String) -> Unit = {},
    val onWhere: (SearchWhere) -> Unit = {},
    val onRetry: () -> Unit = {},
    val onLoadMore: () -> Unit = {},
    /** A result was tapped: its message, in its conversation or thread. */
    val onOpen: (SearchItem) -> Unit = {},
)

object SearchText {
    const val OPEN = "Search messages"
    const val TITLE = "Search"
    const val BACK = "Back"
    const val FIELD = "Search"
    const val HERE = "This channel"
    const val ALL = "All channels"
    const val WHERE = "Where to search"
    const val PLACEHOLDER_CHANNEL = "Search this channel"
    const val PLACEHOLDER_DM = "Search this conversation"
    const val PLACEHOLDER_ALL = "Search all channels"
    const val IDLE = "Type to search messages."
    const val SEARCHING = "Searching"
    const val NONE = "No messages found."
    const val SEARCH_ALL = "Search all channels"
    const val FAILED = "Couldn't search messages"
    const val MORE_FAILED = "Couldn't load more results."
    const val LOADING_MORE = "Loading more results"
    const val TRY_AGAIN = "Try again"
    const val FILES = "Files"
    const val NO_TEXT = "No text"
    const val LIST_TAG = "search-results"
    fun placeholder(model: SearchModel) = when {
        model.where == SearchWhere.AllChannels -> PLACEHOLDER_ALL
        model.inChannel -> PLACEHOLDER_CHANNEL
        else -> PLACEHOLDER_DM
    }

    /**
     * A result's second line: where (for "All channels") and its words. The first line is the
     * author alone, its time beside it, so a long name is cut and never the channel or the time.
     */
    fun secondary(item: SearchItem) = listOfNotNull(item.channelName?.let { "#$it" }, words(item)).joinToString(" · ")

    /** A result's second line: its words, else "Files", else "No text" (desktop's `result_words`). */
    fun words(item: SearchItem) = when {
        item.text.isNotEmpty() -> item.text
        item.files > 0 -> FILES
        else -> NO_TEXT
    }

    /** A result's spoken name, as desktop's. */
    fun label(item: SearchItem): String = buildString {
        append("Show the message from ${item.author}")
        item.channelName?.let { append(" in #$it") }
        if (item.parentMessageId != null) append(", from a thread")
        append(": ${words(item)}")
    }
}

/**
 * Where a search's results are scrolled to, and the words and scope they are scrolled for. Whoever
 * outlives the screen keeps it, so coming back finds the list where it was.
 */
class SearchPlace(val list: LazyListState = LazyListState()) {
    var searched: Pair<String, SearchWhere>? = null
}

@Composable
fun SearchScreen(
    model: SearchModel,
    format: ChatFormat,
    actions: SearchActions,
    place: SearchPlace = remember { SearchPlace() },
    focusRequester: FocusRequester = remember { FocusRequester() },
    /** Put focus in the field on the first draw (just opened). */
    focusOnOpen: Boolean = true,
    /** In the Wide window's side panel: a heading and Close, in place of Back. */
    inPanel: Boolean = false,
) {
    LaunchedEffect(Unit) { if (focusOnOpen) runCatching { focusRequester.requestFocus() } }
    // A new search starts at its newest result, not where the last one was scrolled to.
    val searched = model.query.trim() to model.where
    val listState = place.list
    LaunchedEffect(searched) {
        if (place.searched == searched) return@LaunchedEffect
        if (listState.firstVisibleItemIndex > 0 || listState.firstVisibleItemScrollOffset > 0) listState.goTo(0)
        place.searched = searched
    }
    // In a pane (Compact and Wide) the template has drawn the safe area; a phone's search is bare.
    val framed = if (LocalInPane.current) Modifier else Modifier.safeDrawingPadding().imePadding()
    // Search draws straight on the page: the ground, not a theme's frame.
    val page = if (LocalInPane.current) Modifier else Modifier.background(Kit.palette.ground)
    Column(Modifier.fillMaxSize().then(page).then(framed).padding(Tokens.Space.Sm)) {
        if (inPanel) PanelHeader(SearchText.TITLE, actions.onBack)
        Row(
            Modifier.fillMaxWidth().padding(bottom = Tokens.Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            if (!inPanel) IconButton(Icons.ArrowLeft, label = SearchText.BACK, onClick = actions.onBack)
            TextField(
                value = model.query,
                onValueChange = actions.onQueryChange,
                label = SearchText.FIELD,
                labelHidden = true,
                placeholder = SearchText.placeholder(model),
                shape = TextFieldShape.Round,
                startIcon = Icons.Search,
                imeAction = ImeAction.Search,
                focusRequester = focusRequester,
                modifier = Modifier.weight(1f),
            )
        }
        if (model.inChannel) {
            Tabs(
                tabs = listOf(TabItem(SearchWhere.Here.name, SearchText.HERE), TabItem(SearchWhere.AllChannels.name, SearchText.ALL)),
                value = model.where.name,
                onChange = { actions.onWhere(SearchWhere.valueOf(it)) },
                label = SearchText.WHERE,
                variant = TabsVariant.Segmented,
                fullWidth = true,
                modifier = Modifier.padding(bottom = Tokens.Space.Sm),
            )
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when (val face = model.face) {
                SearchFace.Idle -> Text(SearchText.IDLE, tone = TextTone.Secondary, modifier = Modifier.padding(Tokens.Space.Sm))
                SearchFace.Searching -> Column(
                    Modifier.semantics { contentDescription = SearchText.SEARCHING },
                    verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
                ) {
                    repeat(SKELETON_ROWS) { Skeleton(SkeletonShape.TextLines(), Modifier.padding(Tokens.Space.Xs)) }
                }
                is SearchFace.Failed -> Alert(
                    AlertSeverity.Danger,
                    title = SearchText.FAILED,
                    message = face.message,
                    action = AlertAction(SearchText.TRY_AGAIN, actions.onRetry),
                )
                is SearchFace.Results -> if (face.items.isEmpty()) {
                    Column(
                        Modifier.padding(Tokens.Space.Sm),
                        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                    ) {
                        Text(SearchText.NONE, tone = TextTone.Secondary)
                        if (model.inChannel && model.where == SearchWhere.Here) {
                            Button(SearchText.SEARCH_ALL, onClick = { actions.onWhere(SearchWhere.AllChannels) }, size = ButtonSize.Sm)
                        }
                    }
                } else {
                    Results(face.items, model, format, actions, listState)
                }
            }
        }
    }
}

@Composable
private fun Results(items: List<SearchItem>, model: SearchModel, format: ChatFormat, actions: SearchActions, listState: LazyListState) {
    val loadMore by rememberUpdatedState(actions.onLoadMore)
    // Near the end with more to read: the next page (the store ignores a second ask while one is out).
    val nearEnd by remember(listState) {
        derivedStateOf {
            val last = listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1
            last >= listState.layoutInfo.totalItemsCount - 1 - PAGE_AHEAD
        }
    }
    LaunchedEffect(nearEnd, model.more, model.loadingMore, model.moreFailed, items.size) {
        if (nearEnd && model.more && !model.loadingMore && !model.moreFailed) loadMore()
    }
    LazyColumn(
        Modifier.fillMaxSize().testTag(SearchText.LIST_TAG),
        state = listState,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        items(items, key = { it.messageId }) { item ->
            ListRow(
                item.author,
                primaryColour = authorColour(item.authorId),
                modifier = Modifier.semantics { contentDescription = SearchText.label(item) },
                secondary = SearchText.secondary(item),
                trailingLabel = format.listTime(item.sentAtMs),
                size = ListRowSize.Lg,
                leading = {
                    Avatar(item.author, colour = personColour(item.authorId), decorative = true, picture = item.authorAvatarFileId)
                },
                onClick = { actions.onOpen(item) },
            )
        }
        if (model.loadingMore) {
            item(key = "more-loading") {
                Box(Modifier.fillMaxWidth().padding(Tokens.Space.Md), contentAlignment = Alignment.Center) {
                    Spinner(label = SearchText.LOADING_MORE)
                }
            }
        } else if (model.moreFailed) {
            item(key = "more-failed") {
                Alert(
                    AlertSeverity.Danger,
                    SearchText.MORE_FAILED,
                    action = AlertAction(SearchText.TRY_AGAIN, actions.onLoadMore),
                )
            }
        }
    }
}

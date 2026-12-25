// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.SearchPlace
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchFace
import app.semaphorechat.android.screens.SearchItem
import app.semaphorechat.android.screens.SearchModel
import app.semaphorechat.android.screens.SearchWhere
import app.semaphorechat.android.screens.previewLine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.SearchHit
import uniffi.semaphore.SearchResultsView
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The web's `useDebounce(query, 300)`, as desktop's. */
const val MESSAGE_SEARCH_DEBOUNCE_MS = 300L

/** The calls a search makes on core; a fake in the unit tests. */
interface MessageSearchBackend {
    /** The pages read so far for [query] in [scope] (the first is fetched on the first read). */
    fun results(scope: SearchScope, query: String): SearchResultsView
    /** The next page, when the results say `more`. */
    suspend fun loadMore(scope: SearchScope, query: String)
}

/** [MessageSearchBackend] over core. */
class CoreMessageSearch(private val core: SemaphoreCoreInterface) : MessageSearchBackend {
    override fun results(scope: SearchScope, query: String) = core.searchResults(scope, query)
    override suspend fun loadMore(scope: SearchScope, query: String) = core.loadMoreSearch(scope, query)
}

/** A result as its row shows it, or null for one with no id (it can't be jumped to). */
fun searchItem(hit: SearchHit, withChannel: Boolean, plainText: PlainText = NativePlainText): SearchItem? {
    val row = hit.row
    val id = row.id ?: return null
    return SearchItem(
        messageId = id,
        parentMessageId = hit.parentMessageId,
        authorId = row.webhook?.id ?: row.author.id,
        author = row.authorName,
        authorAvatarFileId = row.author.avatarFileId.takeIf { row.webhook == null },
        sentAtMs = row.sentAtMs,
        text = if (row.removed) "" else previewLine(plainText(row.display, row.segs)),
        files = if (row.removed) 0 else row.attachments.size,
        channelName = hit.channelName?.takeIf { withChannel },
    )
}

/**
 * One conversation's search ([route]: a channel, with "All channels" its community, or a DM): what
 * is typed, where it looks, and core's pages for the search last asked. A change of text asks
 * after [debounceMs] (an empty field shows the hint at once); a change of where asks at once.
 * Core caches each search's pages, so asking again for one already read shows it at once. Kept for
 * the session by [CoreStore], so a search opened again shows what was last typed, as the web's.
 */
class SearchStore(
    val route: Route.Search,
    private val backend: MessageSearchBackend,
    private val scope: CoroutineScope,
    private val debounceMs: Long = MESSAGE_SEARCH_DEBOUNCE_MS,
    private val plainText: PlainText = NativePlainText,
) {
    private val lock = Any()
    private val state = MutableStateFlow(SearchModel(inChannel = route.channelId != null))
    /** The search last asked, whose pages the screen shows. Under [lock]. */
    private var asked: Pair<SearchScope, String>? = null
    /** The hits behind the rows, for a jump. Under [lock]. */
    private var hits: Map<String, SearchHit> = emptyMap()
    private var pending: Job? = null

    val model: StateFlow<SearchModel> = state

    /** The results' scroll position, which outlives the screen: a thread opened over it comes back here. */
    val place = SearchPlace()
    /** The field takes focus the next time the search is drawn ([AppModel.openSearch] sets it). */
    @Volatile
    var focusPending = true

    private fun scopeOf(where: SearchWhere): SearchScope? =
        if (where == SearchWhere.AllChannels) {
            route.communityId?.let { SearchScope.Community(it) }
        } else {
            route.channelId?.let { SearchScope.Channel(it) } ?: route.dmId?.let { SearchScope.DirectMessage(it) }
        }

    fun onQueryChange(text: String) {
        val wait = synchronized(lock) {
            pending?.cancel()
            val query = text.trim()
            if (query.isEmpty()) {
                asked = null
                hits = emptyMap()
                state.value = state.value.copy(query = text, face = SearchFace.Idle, more = false, loadingMore = false, moreFailed = false)
                return
            }
            val same = asked?.second == query && asked?.first == scopeOf(state.value.where)
            state.value = state.value.copy(query = text, face = if (same) state.value.face else SearchFace.Searching)
            !same
        }
        if (wait) {
            pending = scope.launch {
                delay(debounceMs)
                ask()
            }
        } else {
            // Back to the search last asked (another one typed and undone inside the pause): its
            // pages again, not the "Searching" the other one showed.
            read()
        }
    }

    fun onWhere(where: SearchWhere) {
        synchronized(lock) {
            pending?.cancel()
            state.value = state.value.copy(where = where)
        }
        ask()
    }

    /** Asks for what is typed now, where the screen says. */
    private fun ask() {
        synchronized(lock) {
            val query = state.value.query.trim()
            val target = scopeOf(state.value.where)
            asked = if (query.isEmpty() || target == null) null else target to query
            if (asked == null) {
                hits = emptyMap()
                state.value = state.value.copy(face = SearchFace.Idle, more = false, loadingMore = false, moreFailed = false)
                return
            }
            state.value = state.value.copy(moreFailed = false)
        }
        read()
    }

    /** Numbers the reads (the UI's and the collector's can overlap). Under [lock]. */
    private var reads = 0L
    /** The newest read written. Under [lock]. */
    private var written = 0L

    /** Reads the asked search's pages from core (and asks core for the first, the first time). */
    fun read() {
        val (ticket, searched) = synchronized(lock) { asked?.let { ++reads to it } } ?: return
        val (target, query) = searched
        val view = backend.results(target, query)
        synchronized(lock) {
            // A search the user has moved on from writes nothing.
            if (asked != searched) return
            // A read that finished after a newer one is older news: it never puts a search the
            // newer one showed finished back to loading.
            if (ticket < written) return
            written = ticket
            val withChannel = target is SearchScope.Community
            val face = when (val load = view.state) {
                LoadState.Loading -> SearchFace.Searching
                is LoadState.Failed -> SearchFace.Failed(viewErrorText(load.error))
                LoadState.Ready -> {
                    val shown = view.hits.mapNotNull { hit -> searchItem(hit, withChannel, plainText)?.let { it to hit } }
                    hits = shown.associate { (item, hit) -> item.messageId to hit }
                    SearchFace.Results(shown.map { it.first })
                }
            }
            state.value = state.value.copy(face = face, more = view.more, loadingMore = view.loadingMore)
        }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val (target, query) = synchronized(lock) { asked } ?: return
        if (requested || views.any { it is ViewKey.Search && it.scope == target && it.query == query }) read()
    }

    /** The next page, when there is one and none is on its way. A failure says so, with Try again. */
    fun loadMore() {
        val target = synchronized(lock) {
            val now = state.value
            if (!now.more || now.loadingMore) return
            state.value = now.copy(moreFailed = false)
            asked
        } ?: return
        scope.launch {
            try {
                backend.loadMore(target.first, target.second)
            } catch (error: CoreException) {
                synchronized(lock) {
                    if (asked == target) state.value = state.value.copy(moreFailed = true, loadingMore = false)
                }
            }
        }
    }

    /** The hit behind a row, for its jump. */
    fun hit(messageId: String): SearchHit? = synchronized(lock) { hits[messageId] }
}

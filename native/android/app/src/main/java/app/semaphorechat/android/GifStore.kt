// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.GifAllow
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.screens.PrivacyModel
import app.semaphorechat.android.screens.errorText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.GifResultsView
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface

/**
 * The composer's GIF tab (#1060): whether the server offers GIFs, and while the tab is shown, core's
 * `gifs(query)` as the picker draws it.
 *
 * **Nothing is read while the tab is hidden**: `gifs` starts the fetch of the featured list or a
 * search, so it is called only between [show] and [hide]. Core itself reads nothing while pictures
 * from other sites are off (`needs_permission`): the tab then shows desktop's notice.
 *
 * The search waits [debounceMs] after the last keystroke, as the web's and desktop's do; the field
 * shows what was typed at once. Closing the tab clears the search, as Discord's phone app does, so
 * the field and the results always agree and a search never follows the reader to another
 * conversation. A page of more results that fails is remembered ([GifPanel.Results.moreFailed]):
 * it is asked for again only by the grid's Try again, never in a loop. [refresh] runs on CoreStore's collector after each burst.
 * Thread: the lock guards core's reads too, so a read never lands after a newer one.
 */
class GifStore(
    private val core: SemaphoreCoreInterface,
    private val scope: CoroutineScope,
    private val debounceMs: Long = SEARCH_DEBOUNCE_MS,
) {
    /**
     * The tab's state: [enabled] says whether it is offered; [query] is what was typed and
     * [searched] what was last read (they differ while typing pauses); [panel] is null until shown.
     */
    data class Model(val enabled: Boolean = false, val query: String = "", val searched: String = "", val panel: GifPanel? = null)

    private val lock = Any()
    private var shown = false
    /** The query being searched (what was typed, once it settled). */
    private var active = ""
    private var typed = ""
    private var waiting: Job? = null
    /** The query whose next page failed to load, until a retry, a new query or a close. */
    private var moreFailedFor: String? = null
    /** The last view read, for [pick]. Under [lock]. */
    private var view: GifResultsView? = null
    private val stateFlow = MutableStateFlow(Model())
    val state: StateFlow<Model> = stateFlow

    /** The tab was opened: read the list for the current query. */
    fun show() = synchronized(lock) {
        shown = true
        read()
    }

    /** The tab closed (or the panel did): nothing more is read, and the search starts afresh. */
    fun hide() = synchronized(lock) {
        shown = false
        waiting?.cancel()
        typed = ""
        active = ""
        moreFailedFor = null
        publish(null)
    }

    /** The search field changed: shown now, searched once typing has paused. */
    fun setQuery(query: String) {
        synchronized(lock) {
            typed = query
            publish(stateFlow.value.panel)
            waiting?.cancel()
            waiting = scope.launch {
                delay(debounceMs)
                synchronized(lock) {
                    active = typed.trim()
                    if (moreFailedFor != active) moreFailedFor = null
                    if (shown) read() else publish(null)
                }
            }
        }
    }

    /** The grid's end came into view, or its Try again was tapped after a failed page. */
    fun loadMore() {
        val query = synchronized(lock) {
            active.takeIf { shown && view?.more == true && view?.loadingMore == false }?.also {
                moreFailedFor = null
                read()
            }
        } ?: return
        scope.launch {
            val failed = runCatching { core.loadMoreGifs(query) }.isFailure
            synchronized(lock) {
                if (failed && active == query) moreFailedFor = query
                if (shown) read()
            }
        }
    }

    /** What a pick sends: the medium rendition when the server names one, as desktop does (`pick_draft`). */
    fun urlOf(item: GifItem): String? = synchronized(lock) {
        view?.results?.firstOrNull { it.id == item.id }?.let { it.mediumUrl ?: it.url }
    }

    /**
     * After a burst of core's events (and after the Privacy gate followed it): whether the server
     * offers GIFs, and the shown list again. Reading a shown list is cheap: core answers from what it
     * holds and fetches only what it doesn't have (a GIF list doesn't age), and its answer follows
     * the Privacy switch, which no view change announces.
     */
    fun refresh() = synchronized(lock) {
        if (shown) read() else publish(null)
    }

    /** Signed out: back to the start. */
    fun reset() = synchronized(lock) {
        shown = false
        waiting?.cancel()
        active = ""
        typed = ""
        moreFailedFor = null
        view = null
        stateFlow.value = Model()
    }

    /** Reads core's view for [active]. Under [lock]. */
    private fun read() {
        val read = runCatching { core.gifs(active) }.getOrNull()
        view = read
        publish(read?.let { panelOf(it, moreFailed = moreFailedFor == active) } ?: GifPanel.Failed(null))
    }

    private fun publish(panel: GifPanel?) {
        stateFlow.value = Model(enabled = offered(), query = typed, searched = active, panel = if (shown) panel else null)
    }

    private fun offered(): Boolean = runCatching { core.serverInfo()?.gifSearch == true }.getOrDefault(false)

    companion object {
        /** `useDebounce(query, 300)` on the web; desktop's `SEARCH_DEBOUNCE`. */
        const val SEARCH_DEBOUNCE_MS = 300L
    }
}

/** The notice's Allow, from the Privacy setting (desktop's `AllowState::from_privacy`). */
fun gifAllow(privacy: PrivacyModel): GifAllow = when {
    privacy.failedRead -> GifAllow.ReadFailed
    !privacy.ready -> GifAllow.Waiting
    privacy.saving -> GifAllow.Saving
    else -> GifAllow.Ready
}

/**
 * Core's view as the picker draws it; the notice's Allow is set by the screen ([gifAllow]).
 * [moreFailed]: the last page asked for didn't load (core keeps no such state).
 */
fun panelOf(view: GifResultsView, moreFailed: Boolean = false): GifPanel = when {
    view.needsPermission -> GifPanel.Notice(GifAllow.Ready)
    view.results.isNotEmpty() -> GifPanel.Results(
        view.results.map { GifItem(it.id, it.title, it.previewUrl) },
        more = view.more,
        loadingMore = view.loadingMore,
        moreFailed = moreFailed && !view.loadingMore && view.more,
    )
    else -> when (val state = view.state) {
        is LoadState.Loading -> GifPanel.Loading
        is LoadState.Failed -> GifPanel.Failed(errorText(state.error.code, state.error.message))
        is LoadState.Ready -> GifPanel.Results(emptyList())
    }
}

// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.screens.LocalAuthorColours
import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_BLUE
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_GREEN
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.SearchText
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.SearchActions
import app.semaphorechat.android.screens.SearchFace
import app.semaphorechat.android.screens.SearchItem
import app.semaphorechat.android.screens.SearchModel
import app.semaphorechat.android.screens.SearchScreen
import app.semaphorechat.android.screens.SearchWhere

/** Friday 18 September 2026, 20:30 UTC. */
private const val NOW = 1_789_763_400_000L
private val FORMAT = ChatFormat.fixed(NOW)
private const val HOUR = 3_600_000L
private const val DAY = 24 * HOUR

private val HITS = listOf(
    SearchItem("m1", null, "u-ana", "Ana Lima", sentAtMs = NOW - HOUR, text = "Are we doing friday or not? I need to book the room."),
    SearchItem("m2", "p1", "u-kofi", "Kofi", sentAtMs = NOW - DAY, text = "Friday works for me, after lunch"),
    SearchItem("m3", null, "u-mei", "Mei", sentAtMs = NOW - 9 * DAY, text = "", files = 2),
    SearchItem("m4", null, "u-ana", "Ana Lima", sentAtMs = NOW - 400 * DAY, text = "Last friday's notes"),
    SearchItem("m5", null, "u-bo", "Bo", sentAtMs = NOW - 401 * DAY, text = ""),
)

private val LONG = SearchItem(
    "long",
    null,
    "u-long",
    "Someone with a display name that will not fit on any phone screen at all",
    sentAtMs = NOW - 2 * HOUR,
    text = "A long message about friday that goes on and on about the release plan, the freeze, who signs off, " +
        "and what to do when the build breaks at midnight, well past the width of the row.",
    channelName = "a-channel-name-that-is-also-far-too-long",
)

@Composable
private fun Search(model: SearchModel) = SearchScreen(model, FORMAT, SearchActions(), focusOnOpen = false)

private val TYPED = SearchModel(query = "friday")

val SEARCH_STORIES: List<Story> = listOf(
    Story("screen-search-role-colours") {
        WithRoleColours {
            CompositionLocalProvider(LocalAuthorColours provides mapOf("u-ana" to STORY_PINK, "u-kofi" to STORY_GREEN, "u-long" to STORY_BLUE)) {
                Search(TYPED.copy(face = SearchFace.Results(listOf(LONG) + HITS)))
            }
        }
    },
    Story("screen-search-idle") { Search(SearchModel()) },
    Story("screen-search-searching") { Search(TYPED.copy(face = SearchFace.Searching)) },
    Story("screen-search-results") { Search(TYPED.copy(face = SearchFace.Results(HITS))) },
    Story("screen-search-all-channels") {
        Search(TYPED.copy(where = SearchWhere.AllChannels, face = SearchFace.Results(HITS.map { it.copy(channelName = "design") })))
    },
    Story("screen-search-none") { Search(TYPED.copy(face = SearchFace.Results(emptyList()))) },
    Story("screen-search-none-all") { Search(TYPED.copy(where = SearchWhere.AllChannels, face = SearchFace.Results(emptyList()))) },
    Story("screen-search-failed") { Search(TYPED.copy(face = SearchFace.Failed("The server answered with an error. Try again in a moment."))) },
    Story("screen-search-loading-more") { Search(TYPED.copy(face = SearchFace.Results(HITS), more = true, loadingMore = true)) },
    Story("screen-search-more-failed") { Search(TYPED.copy(face = SearchFace.Results(HITS), more = true, moreFailed = true)) },
    Story("screen-search-long") { Search(TYPED.copy(where = SearchWhere.AllChannels, face = SearchFace.Results(listOf(LONG) + HITS))) },
    Story("screen-search-dm") { Search(SearchModel(query = "lunch", inChannel = false, face = SearchFace.Results(HITS.take(2)))) },
    Story("screen-search-dm-idle") { Search(SearchModel(inChannel = false)) },
)

/** The search beside the chat at Wide; below, it is its own page in the centre. */
internal val PANEL_SEARCH_STORIES: List<Story> = listOf(
    Story("screen-panel-search", ALL_STORY_SIZES) { PanelSearch(TYPED.copy(face = SearchFace.Results(listOf(LONG) + HITS))) },
    Story("screen-panel-search-none", ALL_STORY_SIZES) { PanelSearch(TYPED.copy(face = SearchFace.Results(emptyList()))) },
)

@Composable
private fun PanelSearch(model: SearchModel) {
    val wide = LocalWidthRange.current == WidthRange.Wide
    val search: @Composable () -> Unit = { SearchScreen(model, FORMAT, SearchActions(), focusOnOpen = false, inPanel = wide) }
    WideLounge(
        selectedChannelId = WIDE_CHANNEL,
        phonePane = PhonePane.Centre,
        centre = if (wide) ({ WideChat(listShown = false) }) else search,
        right = if (wide) search else null,
        rightLabel = SearchText.TITLE,
    )
}

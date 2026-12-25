// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.runBlocking
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The search screen: its field and scope, each face, a result's tap, paging, and the DM header's Search. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class SearchScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    /** Friday 18 September 2026, 20:30 UTC. */
    private val format = ChatFormat.fixed(1_789_763_400_000L)

    private val hit = SearchItem("m1", "p1", "u-ana", "Ana", sentAtMs = 1_789_763_400_000L - 3_600_000L, text = "friday plans", channelName = "design")

    private fun screen(model: SearchModel, actions: SearchActions = SearchActions()) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { SearchScreen(model, format, actions, focusOnOpen = false) } }
    }

    @Test
    fun typingAndTheScopeReachTheStore() {
        val typed = mutableListOf<String>()
        val where = mutableListOf<SearchWhere>()
        screen(SearchModel(), SearchActions(onQueryChange = { typed += it }, onWhere = { where += it }))
        rule.onNodeWithText(SearchText.IDLE).assertExists()
        rule.onNodeWithText(SearchText.PLACEHOLDER_CHANNEL).performTextInput("fri")
        assertEquals(listOf("fri"), typed)
        rule.onNodeWithText(SearchText.ALL, useUnmergedTree = true).performClick()
        assertEquals(listOf(SearchWhere.AllChannels), where)
    }

    @Test
    fun aDmHasNoScopeAndItsOwnPlaceholder() {
        screen(SearchModel(inChannel = false))
        rule.onNodeWithText(SearchText.PLACEHOLDER_DM).assertExists()
        rule.onNodeWithText(SearchText.ALL).assertDoesNotExist()
    }

    @Test
    fun aResultSaysWhoWhereAndWhatAndOpens() {
        val opened = mutableListOf<SearchItem>()
        screen(SearchModel(query = "friday", face = SearchFace.Results(listOf(hit))), SearchActions(onOpen = { opened += it }))
        rule.onNodeWithContentDescription(SearchText.label(hit)).performClick()
        assertEquals(listOf(hit), opened)
        assertEquals("Show the message from Ana in #design, from a thread: friday plans", SearchText.label(hit))
        assertEquals("#design · friday plans", SearchText.secondary(hit))
        assertEquals("friday plans", SearchText.secondary(hit.copy(channelName = null)))
        rule.onNodeWithText("Ana", useUnmergedTree = true).assertExists()
        rule.onNodeWithText(format.listTime(hit.sentAtMs), useUnmergedTree = true).assertExists()
    }

    @Test
    fun noResultsOffersAllChannels() {
        val where = mutableListOf<SearchWhere>()
        screen(SearchModel(query = "x", face = SearchFace.Results(emptyList())), SearchActions(onWhere = { where += it }))
        rule.onNodeWithText(SearchText.NONE).assertExists()
        rule.onNodeWithText(SearchText.SEARCH_ALL).performClick()
        assertEquals(listOf(SearchWhere.AllChannels), where)
    }

    @Test
    fun aFailureAndAFailedPageOfferTryAgain() {
        var retried = 0
        screen(SearchModel(query = "x", face = SearchFace.Failed("Service Unavailable (503)")), SearchActions(onRetry = { retried++ }))
        rule.onNodeWithText(SearchText.FAILED).assertExists()
        rule.onNodeWithText(SearchText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun theEndOfTheListAsksForMore() {
        var asked = 0
        screen(SearchModel(query = "x", face = SearchFace.Results(listOf(hit)), more = true), SearchActions(onLoadMore = { asked++ }))
        rule.waitForIdle()
        assertTrue("a short list is its own end", asked >= 1)
    }

    @Test
    fun aFailedPageSaysSoAndTriesAgain() {
        var asked = 0
        screen(SearchModel(query = "x", face = SearchFace.Results(listOf(hit)), more = true, moreFailed = true), SearchActions(onLoadMore = { asked++ }))
        rule.onNodeWithText(SearchText.MORE_FAILED).assertExists()
        assertEquals("not asked again by itself", 0, asked)
        rule.onNodeWithText(SearchText.TRY_AGAIN).performClick()
        assertEquals(1, asked)
    }

    @Test
    fun theSecondLineNamesFilesOrNoText() {
        assertEquals(SearchText.FILES, SearchText.words(hit.copy(text = "", files = 2)))
        assertEquals(SearchText.NO_TEXT, SearchText.words(hit.copy(text = "")))
    }

    @Test
    fun aDmsDetailsOpenSearch() {
        var opened = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    DmDetailsSheet(
                        open = true,
                        model = DmDetailsModel(name = "Priya", isGroup = false, members = emptyList()),
                        actions = DmDetailsActions(onSearch = { opened++ }),
                    )
                }
            }
        }
        rule.onNodeWithText(SearchText.OPEN).performClick()
        assertEquals(1, opened)
    }

    @Test
    fun aNewQueryOrScopeStartsAtTheTop() {
        val many = (1..40).map { hit.copy(messageId = "m$it") }
        var model by mutableStateOf(SearchModel(query = "friday", face = SearchFace.Results(many)))
        val place = SearchPlace()
        val list = place.list
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { SearchScreen(model, format, SearchActions(), place = place, focusOnOpen = false) } }
        }
        rule.runOnIdle { runBlocking { list.scrollToItem(30) } }
        rule.waitForIdle()
        assertTrue(list.firstVisibleItemIndex > 0)
        model = model.copy(query = "friday plans")
        rule.waitForIdle()
        assertEquals("a new query", 0, list.firstVisibleItemIndex)
        rule.runOnIdle { runBlocking { list.scrollToItem(30) } }
        model = model.copy(where = SearchWhere.AllChannels)
        rule.waitForIdle()
        assertEquals("a new scope", 0, list.firstVisibleItemIndex)
        // The same search, its next page landing: where it was.
        rule.runOnIdle { runBlocking { list.scrollToItem(30) } }
        model = model.copy(face = SearchFace.Results(many + hit.copy(messageId = "m41")))
        rule.waitForIdle()
        assertEquals(30, list.firstVisibleItemIndex)
    }

    @Test
    fun comingBackFindsTheListWhereItWasUnlessTheSearchChanged() {
        val many = (1..40).map { hit.copy(messageId = "m$it") }
        var model by mutableStateOf(SearchModel(query = "friday", face = SearchFace.Results(many)))
        var onScreen by mutableStateOf(true)
        val place = SearchPlace()
        val list = place.list
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { if (onScreen) SearchScreen(model, format, SearchActions(), place = place, focusOnOpen = false) }
            }
        }
        rule.runOnIdle { runBlocking { list.scrollToItem(30) } }
        rule.waitForIdle()
        onScreen = false
        rule.waitForIdle()
        onScreen = true
        rule.waitForIdle()
        assertEquals("where it was", 30, list.firstVisibleItemIndex)
        // Other words while it was away: the newest result.
        onScreen = false
        rule.waitForIdle()
        model = model.copy(query = "plans")
        onScreen = true
        rule.waitForIdle()
        assertEquals(0, list.firstVisibleItemIndex)
    }
}

// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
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
        assertEquals("Ana · #design · 7:30 PM", SearchText.primary(hit, "7:30 PM"))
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
    fun aDmHeaderOpensSearch() {
        var opened = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ChatScreen(
                        ChatHeaderModel("Priya", dm = DmHeaderModel(isGroup = false, people = emptyList()), search = true),
                        ChatModel(face = ChatFace.Ready, atStart = true),
                        format,
                        ChatActions(onOpenSearch = { opened++ }),
                    )
                }
            }
        }
        rule.onNodeWithContentDescription(SearchText.OPEN).performClick()
        assertEquals(1, opened)
    }
}

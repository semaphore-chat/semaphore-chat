// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeLayout
import app.semaphorechat.android.screens.MembersText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchText
import app.semaphorechat.android.screens.sidePanelOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberList
import uniffi.semaphore.MemberView
import uniffi.semaphore.MessageRow
import uniffi.semaphore.SearchHit
import uniffi.semaphore.SearchResultsView
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SendState
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock

/**
 * The real panel contents ([rememberPanelContents], over core's answers) moving between the Wide
 * side panel and the centre page or a sheet: what was typed and the scroll place go with them.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w1280dp-h800dp-xhdpi")
class SidePanelMovesRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun row(n: Int) = MessageRow(
        seq = n.toLong(), id = "m$n", clientNonce = null, author = UserView("u$n", "user$n", null, null), sentAtMs = 1_000,
        edited = false, mine = false, editPending = false, removed = false, removedBy = null, removedReason = null,
        display = "found $n", segs = emptyList(), attachments = emptyList(), reactions = emptyList(), replyCount = 0u,
        lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null, pinned = false,
        pinnedBy = null, pinnedAtMs = null, webhook = null, sendState = SendState.Sent, pendingAttachments = 0u,
        uploads = emptyList(), revision = 0u, authorName = "user$n", mentionsMe = false,
    )

    private val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun searchResults(scope: SearchScope, query: String) = SearchResultsView(
            LoadState.Ready,
            scope,
            query,
            (0 until HITS).map { SearchHit(row(it), Conversation.Channel("general"), null, "general") },
            false,
            false,
        )

        override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))

        override fun membersPresence(): LoadState = LoadState.Ready

        override fun members(communityId: String) = MemberList(
            (0 until HITS).map {
                MemberView(UserView("p$it", "person%02d".format(it), null, null), status = null, online = true, idle = false, displayRole = null, colour = null, roles = emptyList(), joinedAtMs = null)
            },
            truncated = false,
            onlineTotal = null,
            onlineTruncated = false,
        )
    }

    private val width = mutableStateOf(WidthRange.Wide)
    private val sheets = SheetWatch()
    private var membersAsked by mutableStateOf(false)
    private val storeScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val store = CoreStore(core, storeScope, EventPipe().events)
    private val model = AppModel(
        core,
        store,
        storeScope,
        object : LastCommunity {
            override fun get(server: String): String? = null
            override fun set(server: String, communityId: String) = Unit
        },
        null,
    )

    @Composable
    private fun Lounge() {
        val stack by model.navigator.stack.collectAsState()
        val range by width
        val shown = rememberOpenSheets(Route.Community("c1"), "me")
        val contents = rememberPanelContents(
            model,
            shown,
            closeList = {},
            openProfile = {},
        )
        val panel = sidePanelOf(range, stack, listOpen = true, asked = false, pinsFor = null)
        CompositionLocalProvider(LocalWidthRange provides range, LocalSheetWatch provides sheets) {
            LoungeLayout(
                communities = Load.Ready(emptyList()),
                current = "c1",
                inboxCurrent = false,
                inboxCount = 0,
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenInbox = {},
                onOpenAll = {},
                onCloseAll = {},
                leftLabel = "Channels",
                left = { Text("the channel list") },
                centre = {
                    val top = stack.last()
                    if (top is Route.Search && range != WidthRange.Wide) contents.search(top, false) else Text("the chat")
                },
                onRetry = {},
                phonePane = PhonePane.Centre,
                right = panel?.let { shownPanel -> { SidePanelContent(shownPanel, contents) } },
                rightLabel = panel?.let(::sidePanelLabel).orEmpty(),
            )
            // The members asked for below Wide: their sheet.
            if (membersAsked && panel == null) contents.members("c1", null, false)
        }
    }

    @Test
    fun theSearchKeepsItsTextAndScrollPlaceAsItMovesBetweenPanelAndPage() {
        model.navigator.replace(Route.Community("c1"), Route.Channel("c1", "general"), Route.Search("c1", "general"))
        val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
        try {
            rule.setContent { SemaphoreTheme(palette) { KitRoot { Lounge() } } }
            rule.onNode(hasSetTextAction()).performTextInput("found")
            // The debounce runs on the store's own scope, and its answer hops to the main looper.
            val deadline = System.nanoTime() + 10_000_000_000L
            while (rule.onAllNodesWithTag(SearchText.LIST_TAG).fetchSemanticsNodes().isEmpty()) {
                check(System.nanoTime() < deadline) { "no results: ${store.search(Route.Search("c1", "general")).model.value}" }
                rule.runOnIdle {}
                rule.mainClock.advanceTimeByFrame()
                Thread.sleep(10)
            }
            rule.onNodeWithText("the chat").assertIsDisplayed()
            rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, SearchText.TITLE)).assertExists()
            rule.onNodeWithContentDescription("Close").assertExists()
            assertFalse("a pane is not a sheet", sheets.covering)
            rule.onNodeWithTag(SearchText.LIST_TAG).performScrollToIndex(HITS / 2)
            rule.onNodeWithText("found ${HITS / 2}", useUnmergedTree = true).assertIsDisplayed()

            for (range in listOf(WidthRange.Compact, WidthRange.Phone, WidthRange.Wide)) {
                rule.runOnIdle { width.value = range }
                rule.waitForIdle()
                rule.onNodeWithText("found", useUnmergedTree = true).assertExists()
                rule.onNodeWithText("found ${HITS / 2}", useUnmergedTree = true).assertIsDisplayed()
            }

            // Its Close takes the search off the stack, and the members come back.
            rule.onNodeWithContentDescription("Close").performClick()
            rule.waitForIdle()
            assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), model.navigator.stack.value)
        } finally {
            storeScope.cancel()
        }
    }

    @Test
    fun theMembersKeepTheirScrollPlaceAsTheyMoveBetweenPanelAndSheet() {
        model.navigator.replace(Route.Community("c1"))
        val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
        try {
            rule.setContent { SemaphoreTheme(palette) { KitRoot { Lounge() } } }
            waitFor(MembersText.LIST_TAG)
            assertFalse("a pane is not a sheet", sheets.covering)
            rule.onNodeWithTag(MembersText.LIST_TAG).performScrollToIndex(HITS / 2)
            rule.onNodeWithText("person30", useUnmergedTree = true).assertIsDisplayed()

            rule.runOnIdle {
                membersAsked = true
                width.value = WidthRange.Compact
            }
            rule.waitForIdle()
            assertTrue("a sheet over the chat", sheets.covering)
            rule.onNodeWithText("person30", useUnmergedTree = true).assertIsDisplayed()

            rule.runOnIdle { width.value = WidthRange.Wide }
            rule.waitForIdle()
            assertFalse(sheets.covering)
            rule.onNodeWithText("person30", useUnmergedTree = true).assertIsDisplayed()
        } finally {
            storeScope.cancel()
        }
    }

    private fun waitFor(tag: String) {
        val deadline = System.nanoTime() + 10_000_000_000L
        while (rule.onAllNodesWithTag(tag).fetchSemanticsNodes().isEmpty()) {
            check(System.nanoTime() < deadline) { "nothing tagged $tag" }
            rule.runOnIdle {}
            rule.mainClock.advanceTimeByFrame()
            Thread.sleep(10)
        }
    }

    private companion object {
        const val HITS = 60
    }
}

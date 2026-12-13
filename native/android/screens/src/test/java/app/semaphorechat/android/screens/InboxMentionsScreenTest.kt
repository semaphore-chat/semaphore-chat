// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasText
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalKitStill
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The Mentions tab's end (a page on its way, a failed page with Try again, the next page asked
 * for near the end) and a mention's options (long press or its button; Mark as read while unread,
 * Dismiss, a refusal's words).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class InboxMentionsScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val log = mutableListOf<String>()

    private fun mention(id: String, read: Boolean = false) =
        MentionItem(id, "Noor in #design", "words $id", DmPerson("u-noor", "Noor"), NOW - id.length, read = read, isMention = true)

    private val actions = InboxActions(
        onLoadMore = { log += "more" },
        onMentionOptions = { log += "options $it" },
        onCloseOptions = { log += "close" },
        onMarkRead = { log += "read $it" },
        onDismiss = { log += "dismiss $it" },
    )

    private fun show(model: InboxModel) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                // Still: the end row's spinner would otherwise keep the test from idling.
                KitRoot { CompositionLocalProvider(LocalKitStill provides true) {
                    InboxScreen(
                        communities = Load.Ready(emptyList()),
                        inbox = model,
                        format = ChatFormat.fixed(NOW),
                        actions = actions,
                        allOpen = false,
                        sheetQuery = "",
                        onSheetQuery = {},
                        onOpenCommunity = {},
                        onOpenAll = {},
                        onCloseAll = {},
                    )
                } }
            }
        }
        rule.waitForIdle()
    }

    private fun mentions(rows: List<MentionItem>, tab: InboxTab = InboxTab.Mentions) =
        InboxModel(tab = tab, dms = Load.Ready(emptyList()), mentions = Load.Ready(rows))

    @Test
    fun theEndOfAListWithMoreAsksForTheNextPage() {
        show(mentions(listOf(mention("a"))).copy(hasMore = true))
        assertEquals(listOf("more"), log)
        rule.onAllNodesWithContentDescription(InboxText.LOADING_MORE).fetchSemanticsNodes().let { assertEquals(1, it.size) }
    }

    @Test
    fun aLongListAtItsTopDoesNotAskYet() {
        show(mentions((1..30).map { mention("m$it") }).copy(hasMore = true))
        assertEquals(emptyList<String>(), log)
    }

    @Test
    fun theAllTabPagesTooButMessagesDoesNot() {
        show(mentions(listOf(mention("a")), InboxTab.All).copy(hasMore = true))
        assertEquals(listOf("more"), log)
    }

    @Test
    fun theMessagesTabDoesNotPage() {
        show(mentions(listOf(mention("a")), InboxTab.Messages).copy(hasMore = true))
        assertEquals(emptyList<String>(), log)
    }

    @Test
    fun noMoreMeansNoAskAndNoEndRow() {
        show(mentions(listOf(mention("a"))))
        assertEquals(emptyList<String>(), log)
        assertEquals(0, rule.onAllNodesWithContentDescription(InboxText.LOADING_MORE).fetchSemanticsNodes().size)
    }

    @Test
    fun anEmptyFirstPageWithMoreLoadsInsteadOfSayingEmpty() {
        show(mentions(emptyList()).copy(hasMore = true))
        assertEquals(listOf("more"), log)
        assertEquals(0, textCount(InboxText.emptyTitle(InboxTab.Mentions)))
    }

    @Test
    fun aFailedPageWaitsForTryAgain() {
        show(mentions(listOf(mention("a"))).copy(hasMore = true, moreFailed = "Service Unavailable (503)"))
        assertEquals(emptyList<String>(), log)
        rule.onNodeWithText(InboxText.MORE_FAILED).assertIsDisplayed()
        rule.onNodeWithText("Service Unavailable (503)").assertIsDisplayed()
        rule.onNodeWithText(InboxText.TRY_AGAIN).performClick()
        assertEquals(listOf("more"), log)
    }

    @Test
    fun aLongPressOrTheOptionsButtonOpensTheSheet() {
        show(mentions(listOf(mention("a"))))
        rule.onNodeWithText("words a").performTouchInput { longClick() }
        rule.onAllNodesWithContentDescription(InboxText.OPTIONS).fetchSemanticsNodes().let { assertEquals(1, it.size) }
        rule.onAllNodesWithContentDescription(InboxText.OPTIONS)[0].performClick()
        assertEquals(listOf("options a", "options a"), log)
    }

    @Test
    fun theSheetOffersMarkAsReadWhileUnreadAndDismiss() {
        show(mentions(listOf(mention("a"))).copy(options = MentionOptions("a")))
        rule.onNodeWithText(InboxText.MARK_READ).performClick()
        rule.onNodeWithText(InboxText.DISMISS).performClick()
        assertEquals(listOf("read a", "dismiss a"), log)
    }

    @Test
    fun aReadMentionsSheetHasDismissOnly() {
        show(mentions(listOf(mention("a", read = true))).copy(options = MentionOptions("a")))
        assertEquals(0, textCount(InboxText.MARK_READ))
        rule.onNodeWithText(InboxText.DISMISS).assertIsDisplayed()
    }

    @Test
    fun aBusySheetTakesNoSecondTap() {
        show(
            mentions(listOf(mention("a"))).copy(
                options = MentionOptions("a", busy = MentionAction.Dismiss, failed = null, error = null),
            ),
        )
        rule.onNodeWithText(InboxText.MARK_READ).performClick()
        assertEquals(emptyList<String>(), log)
    }

    @Test
    fun aRefusedDismissSaysSo() {
        show(
            mentions(listOf(mention("a"))).copy(
                options = MentionOptions("a", failed = MentionAction.Dismiss, error = "You can't do that"),
            ),
        )
        rule.onNodeWithText(InboxText.DISMISS_FAILED).assertIsDisplayed()
        rule.onNodeWithText("You can't do that").assertIsDisplayed()
    }

    @Test
    fun aSheetForAMentionNoLongerListedIsClosed() {
        show(mentions(listOf(mention("a"))).copy(options = MentionOptions("gone")))
        assertEquals(0, textCount(InboxText.DISMISS))
    }

    private fun textCount(text: String) = rule.onAllNodes(hasText(text)).fetchSemanticsNodes().size

    private companion object {
        /** Friday 18 September 2026, 20:30 UTC: the stories' "now". */
        const val NOW = 1_789_763_400_000L
    }
}

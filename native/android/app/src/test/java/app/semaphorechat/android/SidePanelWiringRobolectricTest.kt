// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.hasSetTextAction
import app.semaphorechat.android.screens.ChatFormat
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import uniffi.semaphore.CommunityRow
import uniffi.semaphore.ViewKey
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SidePanel
import app.semaphorechat.android.screens.anchorOf
import app.semaphorechat.android.screens.sidePanelOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.DmList
import uniffi.semaphore.DmRow
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock

/**
 * What MainActivity and SheetsHost do with the side panel ([SidePanelWiring] and the channel menu's
 * actions), over the real open-sheet state, which resets when the page under the sheets changes.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w1280dp-h800dp-xhdpi")
class SidePanelWiringRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))

        override fun dmList() = DmList(
            LoadState.Ready,
            listOf(
                DmRow(
                    id = "g1", name = "trip", isGroup = true,
                    members = listOf(UserView("u-sam", "sam", null, null)),
                    lastMessage = null, unread = 0u, mentions = 0u, online = false, idle = false,
                ),
            ),
        )
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val store = CoreStore(core, scope, EventPipe().events)
    private val model = AppModel(
        core,
        store,
        scope,
        object : LastCommunity {
            override fun get(server: String): String? = null
            override fun set(server: String, communityId: String) = Unit
        },
        null,
    )

    private var range by mutableStateOf(WidthRange.Wide)
    private lateinit var shown: OpenSheets
    private lateinit var side: SidePanelWiring
    private var menuOver: String? = null
    private var showDm by mutableStateOf(false)
    private var account by mutableStateOf("server|u-me")

    @Before
    fun clearPrefs() {
        rule.activity.getSharedPreferences(SidePanelPrefs.FILE, 0).edit().clear().commit()
    }

    @After
    fun stop() {
        scope.cancel()
    }

    private fun show(vararg stack: Route, content: (@Composable () -> Unit) -> Unit = { rule.setContent(it) }) {
        model.navigator.replace(*stack)
        val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
        val prefs = SidePanelPrefs(rule.activity)
        content {
            SemaphoreTheme(palette) {
                KitRoot {
                    val routes by model.navigator.stack.collectAsState()
                    shown = rememberOpenSheets(anchorOf(routes), account)
                    side = SidePanelWiring(model, shown, prefs, range, routes)
                    menuOver = memberMenuOver(model, shown, side.panel, "c1")
                    if (showDm) {
                        DmSheetsHost(
                            model,
                            "g1",
                            shown.dmSheet,
                            onSheet = { shown.dmSheet = it },
                            inPanel = side.panel is SidePanel.Details,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    private fun act(change: () -> Unit) {
        rule.runOnIdle(change)
        rule.waitForIdle()
    }

    private val home = Route.Community("c1")
    private val general = Route.Channel("c1", "general")

    @Test
    fun theMembersButtonShowsAndHidesThePanelAndOpensASheetBelowWide() {
        show(home, general)
        assertTrue(side.listBeside)
        assertEquals(SidePanel.Members("c1", "general"), side.panel)
        act { side.openMembers() }
        assertNull(side.panel)
        assertFalse(SidePanelPrefs(rule.activity).listOpen)
        act { side.openMembers() }
        assertEquals(SidePanel.Members("c1", "general"), side.panel)
        act { side.closeList() }

        act { range = WidthRange.Compact }
        assertFalse(side.listBeside)
        act { side.openMembers() }
        assertTrue(shown.members)
    }

    @Test
    fun theDetailsButtonShowsAndHidesADmsPanel() {
        show(Route.Inbox, Route.Dm("g1"))
        assertEquals(SidePanel.Details("g1"), side.panel)
        act { side.openDmDetails() }
        assertNull(side.panel)
        act { side.openDmDetails() }
        assertEquals(SidePanel.Details("g1"), side.panel)
    }

    @Test
    fun pinsFromAnotherChannelsSearchPageStillOpen() {
        range = WidthRange.Compact
        val other = Route.Search("c1", "design")
        show(home, general, other)
        act { openPinsFromMenu(model, shown, "design") }
        assertEquals("design", shown.pinsFor)
        assertEquals(listOf(home, general, other), model.navigator.stack.value)
    }

    @Test
    fun pinsFromTheChannelsOwnSearchCloseTheSearchFirst() {
        show(home, general, Route.Search("c1", "general"))
        act { openPinsFromMenu(model, shown, "general") }
        assertEquals(listOf(home, general), model.navigator.stack.value)
        assertEquals(SidePanel.Pins("c1", "general"), side.panel)
    }

    @Test
    fun searchFromTheMenuReplacesThePinsAndAnySearch() {
        show(home, general)
        act { openPinsFromMenu(model, shown, "general") }
        act { openSearchFromMenu(model, shown, "c1", "general") }
        assertNull(shown.pinsFor)
        assertEquals(listOf(home, general, Route.Search("c1", "general")), model.navigator.stack.value)
        act { openSearchFromMenu(model, shown, "c1", "design") }
        assertEquals(listOf(home, general, Route.Search("c1", "design")), model.navigator.stack.value)
    }

    @Test
    fun theRingBannerKnowsTheDmIsShowingBesideItsSearch() {
        show(Route.Inbox, Route.Dm("g1"), Route.Search(dmId = "g1"))
        assertFalse("the DM's own prompt is on screen", incomingBannerVisible(side.ringRoute, "g1"))
        act { range = WidthRange.Compact }
        assertTrue("the search covers the DM", incomingBannerVisible(side.ringRoute, "g1"))
    }

    @Test
    fun aMembersActionsOpenedInThePanelSurviveTheWindowNarrowing() {
        show(home, general)
        act { store.moderation.openMenu(TargetKey("c1", "u-sam"), "sam") }
        assertEquals("c1", menuOver)
        act { range = WidthRange.Compact }
        assertEquals("c1", menuOver)
        assertTrue("its list is under it", shown.members)
        // The list going takes them.
        act { side.closeList() }
        assertNull(store.moderation.menu.value)
    }

    @Test
    fun closingAddPeopleGoesBackToWhereItWasOpened() {
        store.watchInbox()
        showDm = true
        show(Route.Inbox, Route.Dm("g1"))
        rule.waitUntil(5_000L) { rule.onAllNodesWithText(PeopleText.ADD_PEOPLE).fetchSemanticsNodes().isNotEmpty() }
        // From the panel, open by the device's memory: no sheet is asked for afterwards.
        rule.onNodeWithText(PeopleText.ADD_PEOPLE).performClick()
        rule.waitForIdle()
        assertEquals(DmSheet.AddPeople, shown.dmSheet)
        back()
        assertEquals(DmSheet.None, shown.dmSheet)

        // From the sheet: the sheet again.
        act {
            range = WidthRange.Compact
            shown.dmSheet = DmSheet.Details
        }
        rule.onNodeWithText(PeopleText.ADD_PEOPLE).performClick()
        rule.waitForIdle()
        back()
        assertEquals(DmSheet.Details, shown.dmSheet)
    }

    /**
     * A killed process: the new one starts on the start screen, and opens the saved place once the
     * session is back. The sheets' saved state is restored over the start screen.
     */
    private fun afterProcessDeath(vararg stack: Route, signedInAs: String = account, open: () -> Unit) {
        val tester = StateRestorationTester(rule)
        show(*stack) { screen ->
            tester.setContent {
                screen()
                DisposableEffect(Unit) { onDispose { model.navigator.replace(Route.Start) } }
            }
        }
        act(open)
        tester.emulateSavedInstanceStateRestore()
        account = signedInAs
        act { model.navigator.replace(Route.Community(null)) }
        act { model.navigator.replace(*stack) }
    }

    @Test
    fun pinsComeBackAfterAProcessDeath() {
        afterProcessDeath(home, general) { openPinsFromMenu(model, shown, "general") }
        assertEquals(SidePanel.Pins("c1", "general"), side.panel)
    }

    @Test
    fun aProfileComesBackAfterAProcessDeath() {
        afterProcessDeath(home, general) { shown.profileUser = "u-sam" }
        assertEquals("u-sam", shown.profileUser)
        assertNull(shown.profileFromCall)
    }

    @Test
    fun aProfileOpenedFromACallComesBackWithTheCallsCommunity() {
        afterProcessDeath(home, general) { shown.openCallProfile("u-sam", "c2") }
        assertEquals("u-sam", shown.profileUser)
        assertEquals("c2", shown.profileFromCall)
    }

    @Test
    fun membersComeBackAfterAProcessDeath() {
        range = WidthRange.Compact
        afterProcessDeath(home, general) { side.openMembers() }
        assertTrue(shown.members)
    }

    @Test
    fun dmDetailsComeBackAfterAProcessDeath() {
        range = WidthRange.Compact
        afterProcessDeath(Route.Inbox, Route.Dm("g1")) { side.openDmDetails() }
        assertEquals(DmSheet.Details, shown.dmSheet)
    }

    @Test
    fun theNewMessagePickerComesBackAfterAProcessDeath() {
        afterProcessDeath(Route.Inbox) { shown.composing = true }
        assertTrue(shown.composing)
    }

    @Test
    fun addFriendComesBackAfterAProcessDeath() {
        afterProcessDeath(Route.Inbox, Route.Friends) { shown.addingFriend = true }
        assertTrue(shown.addingFriend)
    }

    @Test
    fun anotherAccountDoesNotGetTheSheetsAfterAProcessDeath() {
        afterProcessDeath(Route.Inbox, Route.Friends, signedInAs = "server|u-other") {
            shown.profileUser = "u-sam"
            shown.addingFriend = true
        }
        assertNull(shown.profileUser)
        assertFalse(shown.addingFriend)
    }

    @Test
    fun signingOutDropsAnOpenSheet() {
        show(Route.Inbox, Route.Friends)
        act { shown.profileUser = "u-sam" }
        act { model.navigator.replace(Route.SignIn) }
        act { model.navigator.replace(Route.Inbox, Route.Friends) }
        assertNull(shown.profileUser)
    }

    @Test
    fun theChannelMenuStaysClosedAfterAProcessDeath() {
        afterProcessDeath(home, general) { shown.channelMenuFor = "general" }
        assertNull(shown.channelMenuFor)
    }

    @Test
    fun pinsCloseOnAnotherChannelAndStayClosed() {
        show(home, general)
        act { openPinsFromMenu(model, shown, "general") }
        act { model.navigator.replace(home, Route.Channel("c1", "design")) }
        assertNull(shown.pinsFor)
        act { model.navigator.replace(home, general) }
        assertNull(shown.pinsFor)
    }

    @Test
    fun backFromAThreadOpenedFromASearchResultReturnsToTheSearch() {
        val search = Route.Search("c1", "general")
        show(home, general, search)
        // Beside the chat (Wide), then as a phone's page; the second result is in another channel.
        for ((beside, channel) in listOf(true to "general", false to "design")) {
            act { model.openMessage("c1", Conversation.Channel(channel), "m2", "p1", besideChat = beside, fromSearch = true) }
            assertEquals(listOf(home, general, search, Route.Thread("p1", "c1", channel)), model.navigator.stack.value)
            act { model.back(range) }
            assertEquals(listOf(home, general, search), model.navigator.stack.value)
        }
    }

    @Test
    fun backFromADmThreadOpenedFromASearchResultReturnsToTheSearch() {
        val stack = listOf(Route.Inbox, Route.Dm("g1"), Route.Search(dmId = "g1"))
        show(*stack.toTypedArray())
        act { model.openMessage(null, Conversation.DirectMessage("g1"), "m2", "p1", fromSearch = true) }
        assertEquals(stack + Route.Thread("p1", dmId = "g1"), model.navigator.stack.value)
        act { model.back(range) }
        assertEquals(stack, model.navigator.stack.value)
    }

    @Test
    fun aPinnedThreadReplyOverAnotherChannelsSearchGoesToItsChannel() {
        show(home, general, Route.Search("c1", "design"))
        act { model.openMessage("c1", Conversation.Channel("design"), "m2", "p1") }
        val design = Route.Channel("c1", "design")
        assertEquals(listOf(home, design, Route.Thread("p1", "c1", "design")), model.navigator.stack.value)
    }

    @Test
    fun aSecondTapOnAThreadResultKeepsTheSearchUnderTheThread() {
        val search = Route.Search("c1", "general")
        show(home, general, search)
        val stack = listOf(home, general, search, Route.Thread("p1", "c1", "general"))
        act {
            model.openMessage("c1", Conversation.Channel("general"), "m2", "p1", fromSearch = true)
            model.openMessage("c1", Conversation.Channel("general"), "m2", "p1", fromSearch = true)
            // Another reply in that thread moves there, over the same stack.
            model.openMessage("c1", Conversation.Channel("general"), "m3", "p1", fromSearch = true)
        }
        assertEquals(stack, model.navigator.stack.value)
    }

    @Test
    fun aSecondTapOnADmThreadResultKeepsTheSearchUnderTheThread() {
        val stack = listOf(Route.Inbox, Route.Dm("g1"), Route.Search(dmId = "g1"))
        show(*stack.toTypedArray())
        act {
            model.openMessage(null, Conversation.DirectMessage("g1"), "m2", "p1", fromSearch = true)
            model.openMessage(null, Conversation.DirectMessage("g1"), "m2", "p1", fromSearch = true)
        }
        assertEquals(stack + Route.Thread("p1", dmId = "g1"), model.navigator.stack.value)
    }

    @Test
    fun aSearchFocusesItsFieldOnlyWhenItOpens() {
        var onScreen by mutableStateOf(true)
        val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
        model.openSearch(communityId = "c1", channelId = "general")
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot { if (onScreen) SearchHost(model, Route.Search("c1", "general"), ChatFormat.fixed(0L)) }
            }
        }
        rule.waitForIdle()
        rule.onNode(hasSetTextAction()).assertIsFocused()
        // Under a thread, and back.
        act { onScreen = false }
        act { onScreen = true }
        rule.onNode(hasSetTextAction()).assertIsNotFocused()
        // Opened again from the header.
        act { onScreen = false }
        act {
            model.openSearch(communityId = "c1", channelId = "general")
            onScreen = true
        }
        rule.onNode(hasSetTextAction()).assertIsFocused()
    }

    /** The communities are ready before the saved place opens: no home is shown on the way to it. */
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun aRestoredPlaceOpensWithNoCommunityHomeBeforeIt() {
        val ready = object : SemaphoreCoreInterface by core {
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun communities() = listOf(CommunityRow("c1", "Lumen", null, 0u, 0u))
        }
        val dispatcher = StandardTestDispatcher()
        val restoreScope = CoroutineScope(SupervisorJob() + dispatcher)
        val restored = AppModel(ready, CoreStore(ready, restoreScope, EventPipe().events), restoreScope, NoLast, null)
        val seen = mutableListOf<List<Route>>()
        CoroutineScope(Dispatchers.Unconfined + restoreScope.coroutineContext[Job]!!).launch(Dispatchers.Unconfined) {
            restored.navigator.stack.collect { seen += it }
        }
        restored.restorePlace(SavedPlace(restored.connect.value.url, "u-me", listOf(home, Route.Settings())).encode())
        dispatcher.scheduler.runCurrent()
        restoreScope.cancel()
        assertEquals(listOf(home, Route.Settings()), seen.last())
        assertFalse("a frame of $home alone drops the page's pins: $seen", listOf<Route>(home) in seen)
    }

    private object NoLast : LastCommunity {
        override fun get(server: String): String? = null
        override fun set(server: String, communityId: String) = Unit
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    /** A killed process comes back without the search; the panel is what the device remembers. */
    @Test
    fun theOpenPanelAfterAProcessDeath() {
        val saved = SavedPlace("https://s.example", "u-me", listOf(home, general, Route.Search("c1", "general"))).encode()
        val routes = SavedPlace.decode(saved)!!.routes
        assertEquals(listOf(home, general), routes)
        fun restored() = sidePanelOf(WidthRange.Wide, routes, SidePanelPrefs(rule.activity).listOpen, asked = false, pinsFor = null)
        assertEquals(SidePanel.Members("c1", "general"), restored())
        SidePanelPrefs(rule.activity).listOpen = false
        assertNull(restored())
    }
}

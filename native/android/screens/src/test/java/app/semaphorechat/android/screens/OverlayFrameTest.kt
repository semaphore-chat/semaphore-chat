// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.LocalInPane
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Sheets and dialogs of a pane draw over the whole frame, in the order they opened: the real
 * settings pages in [SettingsLayout] at each width, and sheets of the Lounge's two panes. The
 * three subclasses below run the same cases at Phone, Compact and Wide.
 */
@RunWith(RobolectricTestRunner::class)
abstract class OverlayFrameCases(private val range: WidthRange) {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var pageBacks = 0
    private var cancels = 0
    private var confirms = 0
    private var closeOnCancel = false

    private fun titled(title: String) = SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, title)

    private fun inPanel(title: String, text: String) = rule.onNode(hasText(text) and hasAnyAncestor(titled(title)))

    private fun themed(content: @Composable () -> Unit) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { CompositionLocalProvider(LocalWidthRange provides range) { content() } }
            }
        }
        rule.waitForIdle()
    }

    private fun settings(page: @Composable () -> Unit) = themed {
        SettingsLayout(
            nav = { Text("Sections") },
            navLabel = "Sections",
            content = {
                // A page's own Back (the navigator's), composed in the pane before its dialogs.
                BackHandler { pageBacks++ }
                page()
            },
            contentLabel = "Page",
            phonePane = PhonePane.Centre,
            phoneContentBare = true,
            phonePaneTitles = false,
        )
    }

    private fun systemBack() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    /** The button is on screen with a real size and a tap on it works. */
    private fun assertTappable(button: SemanticsNodeInteraction) {
        button.assertIsDisplayed()
        val bounds = button.getUnclippedBoundsInRoot()
        assertTrue("the button has a real size: $bounds", bounds.height > 20.dp && bounds.width > 20.dp)
    }

    /** A tap at each corner of the window lands on the scrim, which asks the dialog to close. */
    private fun assertScrimCoversTheWindow(expectedBefore: Int, bottomCorners: Boolean = true) {
        val size = rule.onRoot().fetchSemanticsNode().size
        val top = listOf(Offset(2f, 2f), Offset(size.width - 2f, 2f))
        val bottom = listOf(Offset(2f, size.height - 2f), Offset(size.width - 2f, size.height - 2f))
        val corners = if (bottomCorners) top + bottom else top
        corners.forEachIndexed { i, at ->
            rule.onRoot().performTouchInput { click(at) }
            rule.waitForIdle()
            assertEquals("a tap at $at is the scrim's", expectedBefore + i + 1, cancels)
        }
    }

    // ----- Sessions ---------------------------------------------------------------------------

    private val sessions = listOf(
        SessionItem("s1", "Pixel 8 · Semaphore Android", "Active 5 minutes ago", current = true),
        SessionItem("s2", "Firefox on Linux", "Active 5 minutes ago"),
    )
    private var sessionsModel by mutableStateOf(SessionsModel(Load.Ready(sessions), SessionConfirm.One("s2", "Firefox on Linux")))

    private fun showSessions() = settings {
        SessionsScreen(
            sessionsModel,
            SessionsActions(
                onConfirm = { confirms++ },
                onCancel = {
                    cancels++
                    if (closeOnCancel) sessionsModel = sessionsModel.copy(confirm = null)
                },
            ),
            onBack = {},
        )
    }

    @Test
    fun sessionsQuestionShowsWithARealSizeAndItsButtonWorks() {
        showSessions()
        val title = SettingsText.revokeTitle("Firefox on Linux")
        assertTappable(inPanel(title, SettingsText.SIGN_OUT))
        inPanel(title, SettingsText.SIGN_OUT).performClick()
        assertEquals(1, confirms)
    }

    @Test
    fun sessionsScrimCoversTheWholeWindow() {
        showSessions()
        assertScrimCoversTheWindow(0)
        assertEquals(0, pageBacks)
    }

    @Test
    fun theFirstBackClosesTheSessionsQuestionAndNotThePage() {
        closeOnCancel = true
        showSessions()
        systemBack()
        assertEquals("the question took it", 1, cancels)
        assertEquals(0, pageBacks)
        rule.onNode(hasText(SettingsText.SIGN_OUT) and hasAnyAncestor(titled(SettingsText.revokeTitle("Firefox on Linux")))).assertDoesNotExist()
        systemBack()
        assertEquals("then the page", 1, pageBacks)
    }

    // ----- Invites ----------------------------------------------------------------------------

    private val invite = inviteRow(
        InviteItem("aB3x9Q", 2, 10, 1_800_000_000_000L + 86_400_000L, false, 1_800_000_000_000L, "Ada Moreno", deletable = true),
        InviteStatus.Active,
        "https://chat.lumen.example/#/join/aB3x9Q",
        1_800_000_000_000L,
        ZoneOffset.UTC,
    )
    private var invitesModel by mutableStateOf(InvitesPageModel(Load.Ready(listOf(invite)), open = invite))

    private fun showInvites(actions: InvitesPageActions = InvitesPageActions()) = settings {
        InvitesScreen(invitesModel, actions, onBack = {})
    }

    @Test
    fun anInviteRowSheetShowsOverTheWholeWindowAndItsRowWorks() {
        var copied: String? = null
        showInvites(InvitesPageActions(onCopy = { copied = it }, onOpen = { cancels++ }))
        assertTappable(inPanel(invite.code, InviteText.COPY))
        // A phone's sheet sits at the bottom, over its corners.
        assertScrimCoversTheWindow(0, bottomCorners = range != WidthRange.Phone)
        inPanel(invite.code, InviteText.COPY).performClick()
        assertEquals("https://chat.lumen.example/#/join/aB3x9Q", copied)
    }

    @Test
    fun theFirstBackClosesTheRowSheetAndNotThePage() {
        showInvites(InvitesPageActions(onOpen = { cancels++; invitesModel = invitesModel.copy(open = null) }))
        systemBack()
        assertEquals(1, cancels)
        assertEquals(0, pageBacks)
    }

    @Test
    fun theInviteDeleteQuestionShowsOverTheWholeWindow() {
        invitesModel = InvitesPageModel(Load.Ready(listOf(invite)), confirmDelete = invite)
        var deleted = 0
        showInvites(InvitesPageActions(onConfirmDelete = { deleted++ }, onCancelDelete = { cancels++ }))
        assertTappable(inPanel(InviteText.DELETE_TITLE, InviteText.DELETE))
        assertScrimCoversTheWindow(0)
        inPanel(InviteText.DELETE_TITLE, InviteText.DELETE).performClick()
        assertEquals(1, deleted)
    }

    @Test
    fun theSheetThenTheQuestionNestAndBackClosesTheNewerFirst() {
        // The row's Delete closes the sheet and asks; here both are open at once, the question
        // opened later: it is on top, and Back goes to it before the sheet.
        invitesModel = InvitesPageModel(Load.Ready(listOf(invite)), open = invite, confirmDelete = invite)
        var sheetCloses = 0
        showInvites(
            InvitesPageActions(
                onOpen = { sheetCloses++ },
                onCancelDelete = { cancels++; invitesModel = invitesModel.copy(confirmDelete = null) },
            ),
        )
        assertTappable(inPanel(InviteText.DELETE_TITLE, InviteText.DELETE))
        systemBack()
        assertEquals("the question first", 1, cancels)
        assertEquals(0, sheetCloses)
        assertEquals(0, pageBacks)
        systemBack()
        assertEquals("then the sheet", 1, sheetCloses)
        assertEquals(0, pageBacks)
    }

    // ----- An instance admin page -------------------------------------------------------------

    @Test
    fun anInstanceAdminPagesQuestionShowsOverTheWholeWindow() {
        val role = InstanceRoleRow("r1", "Moderator", listOf("READ_INSTANCE_STATS"), isDefault = false, editable = true, deletable = true)
        val page = InstanceRolesPage(Load.Ready(listOf(role)), confirmDelete = "r1")
        settings {
            InstanceRolesScreen(page, InstanceRights(rolesWrite = true), RolesActions(onConfirmDelete = { confirms++ }, onCancelDelete = { cancels++ }), onBack = {})
        }
        val title = InstanceAdminText.roleDeleteTitle("Moderator")
        assertTappable(inPanel(title, InstanceAdminText.ROLE_DELETE))
        assertScrimCoversTheWindow(0)
        inPanel(title, InstanceAdminText.ROLE_DELETE).performClick()
        assertEquals(1, confirms)
    }

    // ----- The Lounge -------------------------------------------------------------------------

    @Composable
    private fun Lounge(left: @Composable () -> Unit, centre: @Composable () -> Unit) = LoungeLayout(
        communities = Load.Ready(listOf(CommunitySummary("c1", "Lumen Studio"))),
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
        leftLabel = LoungePaneText.CHANNELS,
        left = left,
        centre = centre,
        onRetry = {},
        phonePane = PhonePane.Left,
    )

    @Test
    fun aSheetInTheLoungesCentrePaneCoversTheWindow() {
        var inPane: Boolean? = null
        themed {
            Lounge(left = { Text("Left") }, centre = {
                Sheet(open = true, onClose = { cancels++ }, title = "Centre sheet") {
                    inPane = LocalInPane.current
                    Button("Do it", onClick = { confirms++ })
                }
            })
        }
        if (range == WidthRange.Phone) return
        assertTappable(inPanel("Centre sheet", "Do it"))
        assertFalse("a sheet is not a pane", inPane == true)
        assertScrimCoversTheWindow(0)
        inPanel("Centre sheet", "Do it").performClick()
        assertEquals(1, confirms)
    }

    @Test
    fun aSheetInTheLoungesLeftPaneCoversTheWindowAndBackClosesIt() {
        var open by mutableStateOf(true)
        themed {
            Lounge(left = {
                Sheet(open = open, onClose = { open = false }, title = "Left sheet") { Button("Do it", onClick = { confirms++ }) }
            }, centre = { Text("Centre") })
        }
        assertTappable(inPanel("Left sheet", "Do it"))
        if (range != WidthRange.Phone) {
            val sheet = rule.onNode(titled("Left sheet")).getUnclippedBoundsInRoot()
            val root = rule.onRoot().getUnclippedBoundsInRoot()
            val offset = kotlin.math.abs((sheet.left + sheet.right).value - root.right.value)
            assertTrue("centred over the window, not in the list's island: $sheet", offset < 2f)
        }
        systemBack()
        assertFalse(open)
    }

    @Test
    fun aDialogOpenedFromASheetIsOnTopAndBackClosesItFirst() {
        var sheet by mutableStateOf(true)
        var dialog by mutableStateOf(false)
        themed {
            Lounge(left = { Text("Left") }, centre = {
                Sheet(open = sheet, onClose = { sheet = false }, title = "Menu") {
                    Button("Ask", onClick = { dialog = true })
                }
                ConfirmDialog(
                    open = dialog,
                    title = "Sure?",
                    description = "It cannot be undone.",
                    confirmLabel = "Yes",
                    onConfirm = { confirms++ },
                    onCancel = { dialog = false },
                )
            })
        }
        inPanel("Menu", "Ask").performClick()
        rule.waitForIdle()
        assertTappable(inPanel("Sure?", "Yes"))
        systemBack()
        assertFalse("the dialog closed first", dialog)
        assertTrue("the sheet is still open", sheet)
        inPanel("Menu", "Ask").assertIsDisplayed()
        systemBack()
        assertFalse(sheet)
    }
}

@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class OverlayFramePhoneTest : OverlayFrameCases(WidthRange.Phone)

@Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
class OverlayFrameCompactTest : OverlayFrameCases(WidthRange.Compact)

@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class OverlayFrameWideTest : OverlayFrameCases(WidthRange.Wide)

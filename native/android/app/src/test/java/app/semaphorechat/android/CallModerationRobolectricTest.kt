// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import uniffi.semaphore.ViewKey
import uniffi.semaphore.ErrorView
import uniffi.semaphore.CommunityPermissionsView
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasAnyAncestor
import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.ModAction
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationText
import app.semaphorechat.android.screens.ParticipantActions
import app.semaphorechat.android.screens.ParticipantSheet
import app.semaphorechat.android.screens.ParticipantSheetState
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.VoiceCallModel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.AdminOp
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreException
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.ModerationTargetView
import uniffi.semaphore.NotAllowed
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock

/**
 * Moderating someone from their sheet in a call ([callModerationExtras], as MainActivity fills
 * it): the call's community, core's rights, and nothing for yourself or in a DM call. And where a
 * profile opened from a call gets its community ([profileCommunityOf]).
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h2000dp-xhdpi")
class CallModerationRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private var rights = rights(kick = true, timeout = true, ban = true)
    private var refusal: String? = null
    private var mayAssign = false
    private var retried = 0
    private val kicked = mutableListOf<String>()
    private val asked = mutableListOf<String>()

    private val real = SemaphoreCore(Clock, Quiet)

    private val core = object : SemaphoreCoreInterface by real {
        override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))

        override fun moderationTarget(communityId: String, userId: String): ModerationTargetView {
            asked += "$communityId $userId"
            return rights.copy(userId = userId)
        }

        override suspend fun kickMember(communityId: String, userId: String, reason: String?) {
            kicked += "$communityId $userId"
            refusal?.let { throw CoreException.Refused("FORBIDDEN", it) }
        }

        override fun communityPermissions(communityId: String): CommunityPermissionsView {
            val view = real.communityPermissions(communityId)
            return view.copy(state = LoadState.Ready, caps = view.caps.copy(assignRoles = mayAssign && communityId == "c-call"))
        }

        override fun retryFailed() {
            retried++
        }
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

    private var callCommunity by mutableStateOf<String?>("c-call")
    private var sheetOn by mutableStateOf("u-bob")
    private var closed = 0

    @After
    fun stop() {
        scope.cancel()
    }

    private fun rights(
        kick: Boolean = false,
        timeout: Boolean = false,
        ban: Boolean = false,
        why: NotAllowed? = NotAllowed.MISSING,
    ) = ModerationTargetView(
        state = LoadState.Ready,
        userId = "",
        canBan = ban,
        canKick = kick,
        canTimeout = timeout,
        canRemoveTimeout = false,
        canChangeRoles = false,
        notAllowed = why.takeIf { !kick && !timeout && !ban },
        banNotAllowed = why.takeIf { !ban },
        kickNotAllowed = why.takeIf { !kick },
        timeoutNotAllowed = why.takeIf { !timeout },
        rolesNotAllowed = why,
        op = AdminOp(false, null, null, null, emptyList(), emptyList()),
        timedOutUntilMs = null,
    )

    private fun show() {
        val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
        val people = listOf(VoiceParticipant("u-me", "Me", self = true), VoiceParticipant("u-bob", "Bob"))
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    val extras = callModerationExtras(model, callCommunity, rememberChatFormat(rule.activity), { closed++ })
                    ParticipantSheet(
                        VoiceCallModel("Lounge", CallStatus.Connected, people, sheet = ParticipantSheetState(sheetOn)),
                        ParticipantActions(extras = extras),
                    )
                    ModerationDialogHost(model)
                }
            }
        }
        rule.waitForIdle()
    }

    private fun rows() = ModAction.entries.filter { rule.onAllNodesWithTag(ModerationText.rowTag(it)).fetchSemanticsNodes().isNotEmpty() }

    private fun press(action: ModAction) {
        rule.onNodeWithTag(ModerationText.rowTag(action)).performScrollTo().performClick()
        rule.waitForIdle()
    }

    @Test
    fun theRowsAreTheCallCommunitysRights() {
        rights = rights(kick = true, timeout = true)
        show()
        assertEquals(listOf(ModAction.Kick, ModAction.Timeout), rows())
        assertEquals(listOf("c-call u-bob"), asked.distinct())
    }

    @Test
    fun someoneWhoOutranksYouHasTheirRowsOff() {
        rights = rights(why = NotAllowed.RANK)
        show()
        rule.onNodeWithTag(ModerationText.rowTag(ModAction.Kick)).assertIsNotEnabled()
        rule.onNodeWithTag(ModerationText.rowTag(ModAction.Ban)).assertIsNotEnabled()
    }

    @Test
    fun withoutRightsThereAreNoRows() {
        rights = rights()
        show()
        assertEquals(emptyList<ModAction>(), rows())
        rule.onAllNodesWithText(ModerationText.SECTION).fetchSemanticsNodes().let { assertEquals(0, it.size) }
    }

    @Test
    fun yourOwnSheetHasNoneAndAsksNothing() {
        sheetOn = "u-me"
        show()
        assertEquals(emptyList<ModAction>(), rows())
        assertEquals(emptyList<String>(), asked)
    }

    @Test
    fun aDmCallHasNone() {
        callCommunity = null
        show()
        assertEquals(emptyList<ModAction>(), rows())
        assertEquals(emptyList<String>(), asked)
    }

    /** A member's actions open for another community's list: each acts on its own person. */
    @Test
    fun theSheetActsOnTheCallsPersonWhileAListedMembersActionsAreOpen() {
        show()
        rule.runOnIdle { store.moderation.openMenu(TargetKey("c-listed", "u-sam"), "sam") }
        press(ModAction.Kick)
        val dialog = store.moderation.dialog.value!!
        assertEquals(TargetKey("c-call", "u-bob"), dialog.key)
        assertEquals("Bob", dialog.model.name)
        assertNull(store.moderation.menu.value)
    }

    @Test
    fun aRefusedActionShowsTheServersWords() {
        refusal = "You can only kick someone you outrank"
        show()
        press(ModAction.Kick)
        rule.onNode(hasText("Kick") and hasClickAction() and hasAnyAncestor(hasTestTag(ModerationText.DIALOG_TAG))).performClick()
        rule.waitUntil(5_000L) {
            rule.onAllNodesWithText("You can only kick someone you outrank", substring = true).fetchSemanticsNodes().isNotEmpty()
        }
        assertEquals(ModerationDialogKind.Kick, store.moderation.dialog.value!!.model.kind)
        assertEquals(listOf("c-call u-bob"), kicked)
    }

    private fun reread() {
        rule.runOnIdle {
            store.moderation.refresh(setOf(ViewKey.CommunityPermissions("c-call")), requested = false, signedIn = true)
        }
        rule.waitForIdle()
    }

    private fun shown(text: String) = rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    @Test
    fun rightsLostWhileTheSheetIsOpenTakeTheRows() {
        show()
        assertEquals(listOf(ModAction.Kick, ModAction.Timeout, ModAction.Ban), rows())
        rights = rights()
        reread()
        assertEquals(emptyList<ModAction>(), rows())
    }

    @Test
    fun nothingWhileTheCheckRunsAndAFailedOneOffersTryAgain() {
        rights = rights().copy(state = LoadState.Loading)
        show()
        assertEquals(emptyList<ModAction>(), rows())
        assertEquals(false, shown(ModerationText.SECTION))
        rights = rights().copy(state = LoadState.Failed(ErrorView("UNAVAILABLE", "No server", true, null)))
        reread()
        assertEquals(true, shown(ModerationText.CHECK_FAILED))
        rule.onNodeWithText(ModerationText.TRY_AGAIN).performScrollTo().performClick()
        rule.waitUntil(5_000L) { retried > 0 }
    }

    @Test
    fun manageRolesClosesTheSheetAndOpensTheCallCommunitysRolesPage() {
        mayAssign = true
        rights = rights(kick = true).copy(canChangeRoles = true)
        show()
        rule.onNodeWithTag(ModerationText.MANAGE_ROLES_TAG).performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(1, closed)
        assertEquals(Route.MemberRoles("c-call", "u-bob"), model.navigator.top)
    }

    @Test
    fun aProfileOpenedFromACallShowsTheCallsCommunityNotTheListedOne() {
        lateinit var shown: OpenSheets
        rule.setContent { shown = rememberOpenSheets(Route.Voice("c-call", "voice"), "me") }
        rule.runOnIdle { shown.openCallProfile("u-bob", "c-call") }
        rule.runOnIdle {
            assertEquals("c-call", profileCommunityOf(shown.profileFromCall, "c-listed", Route.Voice("c-call", "voice")))
            // From a DM call: no community, whatever list is beside it.
            shown.openCallProfile("u-bob", null)
        }
        rule.runOnIdle {
            assertNull(profileCommunityOf(shown.profileFromCall, "c-listed", Route.DmCall("g1")))
            // Opened any other way after it: the listed community again.
            shown.profileUser = "u-sam"
        }
        rule.runOnIdle {
            assertEquals("c-listed", profileCommunityOf(shown.profileFromCall, "c-listed", Route.Voice("c-call", "voice")))
        }
    }
}

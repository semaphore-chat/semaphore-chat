// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeRecoveryAction
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SignOutChoice
import app.semaphorechat.android.screens.SignOutPhase
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.E2eeOlder
import uniffi.semaphore.E2eePhase
import uniffi.semaphore.E2eeRecovery
import uniffi.semaphore.E2eeRecoveryOlder
import uniffi.semaphore.E2eeStopped
import uniffi.semaphore.E2eeView
import uniffi.semaphore.ViewKey

private val NONE = aView(recovery = E2eeRecovery.None(offer = true))
private val ON = aView(recovery = E2eeRecovery.On("rk", E2eeRecoveryOlder.ALL, canAddOlder = true))
private val GONE = aView(recovery = E2eeRecovery.Unavailable)

@OptIn(ExperimentalCoroutinesApi::class)
class E2eeRecoveryStoreTest {
    private val backend = FakeE2ee()

    private fun TestScope.store(view: E2eeView): E2eeStore {
        backend.view = view
        return E2eeStore(backend, this) { 0L }.also { it.refresh(emptySet(), requested = true) }
    }

    private fun E2eeStore.read(view: E2eeView) {
        backend.view = view
        refresh(setOf(ViewKey.E2ee), requested = false)
    }

    private val E2eeStore.dialog: E2eeDialog? get() = ui.value.section?.dialog
    private val E2eeStore.said: List<String> get() = ui.value.said.map { it.text }
    private val E2eeStore.actions: List<E2eeRecoveryAction> get() = ui.value.section!!.recovery!!.buttons.map { it.action }

    private fun TestScope.shown(store: E2eeStore) {
        store.recovery(E2eeRecoveryAction.Make)
        runCurrent()
        assertTrue("${store.dialog}", store.dialog is E2eeDialog.KeyShown)
    }

    private fun TestScope.checking(store: E2eeStore) {
        shown(store)
        store.wroteKey()
        backend.gate = CompletableDeferred()
        store.confirmKey("2345-6789")
        runCurrent()
    }

    private fun TestScope.answer() {
        backend.gate?.complete(Unit)
        runCurrent()
    }

    private val cancels get() = backend.calls.filter { it.startsWith("cancel:") }

    @Test
    fun theSectionsStatesAndButtonsAreCores() = runTest {
        val store = store(GONE)
        assertNull(store.ui.value.section!!.recovery)
        store.read(NONE)
        var block = store.ui.value.section!!.recovery!!
        assertEquals("recoveryWhat", block.line)
        assertEquals("lossWarning", block.warning)
        assertEquals(listOf(E2eeRecoveryAction.Make, E2eeRecoveryAction.Later), store.actions)
        store.read(aView(recovery = E2eeRecovery.None(offer = false)))
        assertNull(store.ui.value.section!!.recovery!!.warning)
        assertEquals(listOf(E2eeRecoveryAction.Make), store.actions)
        store.read(aView(recovery = E2eeRecovery.TurningOn))
        assertEquals("recoveryTurningOn", store.ui.value.section!!.recovery!!.line)
        assertEquals(emptyList<E2eeRecoveryAction>(), store.actions)
        store.read(aView(recovery = E2eeRecovery.Saving("rk")))
        assertEquals("recoverySaving", store.ui.value.section!!.recovery!!.line)
        assertEquals(listOf(E2eeRecoveryAction.MakeNew, E2eeRecoveryAction.Remove), store.actions)
        store.read(ON)
        assertEquals("recoveryOn", store.ui.value.section!!.recovery!!.line)
        assertEquals(listOf(E2eeRecoveryAction.AddOlder, E2eeRecoveryAction.MakeNew, E2eeRecoveryAction.Remove), store.actions)
        store.read(aView(recovery = E2eeRecovery.On("rk", E2eeRecoveryOlder.SOME_MISSING, false)))
        assertEquals("recoverySomeMissing", store.ui.value.section!!.recovery!!.line)
        store.read(aView(recovery = E2eeRecovery.On("rk", E2eeRecoveryOlder.UNKNOWN, false)))
        block = store.ui.value.section!!.recovery!!
        assertEquals("haveRecoveryKey", block.line)
    }

    @Test
    fun aNewKeyIsAskedFirstWhereItReplacesOneOrOlderMessagesAreMissing() = runTest {
        val store = store(ON)
        store.recovery(E2eeRecoveryAction.MakeNew)
        runCurrent()
        assertEquals(E2eeDialog.KeyWarning(replaces = true, olderFirst = false), store.dialog)
        assertFalse("make" in backend.calls)
        store.makeKey()
        runCurrent()
        assertTrue(store.dialog is E2eeDialog.KeyShown)
        store.close()
        store.read(aView(recovery = E2eeRecovery.None(false), older = E2eeOlder.NeedsRecoveryKey))
        store.recovery(E2eeRecoveryAction.Make)
        runCurrent()
        assertEquals(E2eeDialog.KeyWarning(replaces = false, olderFirst = true), store.dialog)
    }

    @Test
    fun theKeyIsInTheDialogAloneAndNothingPrintsIt() = runTest {
        val store = store(NONE)
        shown(store)
        assertEquals(NEW_KEY, (store.dialog as E2eeDialog.KeyShown).key.reveal())
        assertFalse(NEW_KEY in "${store.ui.value}")
        assertFalse("ABCD" in "${E2eeSecret(NEW_KEY)}")
        store.close()
        assertNull(store.dialog)
        assertEquals(listOf("cancel:7"), cancels)
        // The person closed it: nothing is said.
        assertEquals(emptyList<String>(), store.said)
    }

    @Test
    fun aKeyThatLeavesTheScreenByItselfIsSaidNotToCount() = runTest {
        val leaves = listOf<(E2eeStore) -> Unit>({ it.leave() }, { it.hide() }, { it.read(GONE) })
        for (leave in leaves) {
            val store = store(NONE)
            backend.calls.clear()
            shown(store)
            leave(store)
            runCurrent()
            assertNull(store.dialog)
            assertEquals(listOf("cancel:7"), cancels)
            assertEquals(listOf("recoveryNotTurnedOn"), store.said)
        }
    }

    /** Core may have dropped the draft before the view that closes the dialog is read. */
    @Test
    fun aKeyNeverSentDoesNotCountAlsoWhereCoreDroppedItFirst() = runTest {
        backend.cancelAnswer = E2eeAnswer.Stale
        val off = aView(phase = E2eePhase.Off)
        val leaves = listOf<(E2eeStore) -> Unit>({ it.leave() }, { it.hide() }, { it.read(GONE) }, { it.read(off) })
        for (leave in leaves) {
            for (check in listOf(false, true)) {
                val store = store(NONE)
                shown(store)
                if (check) store.wroteKey()
                leave(store)
                runCurrent()
                assertNull(store.dialog)
                assertEquals(listOf("recoveryNotTurnedOn"), store.said)
            }
        }
        // Closed by the person: nothing to say.
        val store = store(NONE)
        shown(store)
        store.close()
        assertEquals(emptyList<String>(), store.said)
    }

    @Test
    fun thatAKeyDoesNotCountOutlastsTheSessionsEnd() = runTest {
        for (answer in listOf(E2eeAnswer.Stale, E2eeAnswer.Taken)) {
            backend.cancelAnswer = answer
            val store = store(NONE)
            shown(store)
            store.reset()
            // Reset again by every read without a session.
            store.reset()
            assertEquals("recoveryNotTurnedOn", store.takeLost())
            assertNull(store.takeLost())
        }
        assertNull(store(NONE).also { it.reset() }.takeLost())
    }

    @Test
    fun theLastGroupsStepGoesTheSameWay() = runTest {
        val store = store(NONE)
        shown(store)
        store.wroteKey()
        store.leave()
        assertEquals(listOf("cancel:7"), cancels)
        assertEquals(listOf("recoveryNotTurnedOn"), store.said)
    }

    @Test
    fun theSessionsEndCancelsTheDraft() = runTest {
        val store = store(NONE)
        shown(store)
        store.reset()
        assertEquals(listOf("cancel:7"), cancels)
        assertNull(store.ui.value.section)
    }

    @Test
    fun aScreenBuiltAnewKeepsTheNewKeyButNotATypedOne() = runTest {
        val store = store(NONE)
        shown(store)
        store.hide(recreating = true)
        assertTrue(store.dialog is E2eeDialog.KeyShown)
        assertEquals(emptyList<String>(), cancels)
    }

    @Test
    fun aKeyThatArrivesForAClosedDialogIsDroppedInCore() = runTest {
        val store = store(NONE)
        backend.gate = CompletableDeferred()
        store.recovery(E2eeRecoveryAction.Make)
        runCurrent()
        assertEquals(E2eeDialog.KeyMaking, store.dialog)
        store.hide()
        answer()
        assertNull(store.dialog)
        assertEquals(listOf("cancel:7"), cancels)
    }

    @Test
    fun aKeyThatArrivesAfterTheSessionEndedIsDroppedToo() = runTest {
        val store = store(NONE)
        backend.gate = CompletableDeferred()
        store.recovery(E2eeRecoveryAction.Make)
        runCurrent()
        store.reset()
        answer()
        assertEquals(listOf("cancel:7"), cancels)
    }

    @Test
    fun noKeyIsSaidInTheDialog() = runTest {
        val store = store(NONE)
        backend.made = RecoveryMade.No(E2eeAnswer.Underway)
        store.recovery(E2eeRecoveryAction.Make)
        runCurrent()
        assertEquals(E2eeDialog.KeyFailed("line ${E2eeAnswer.Underway}"), store.dialog)
    }

    @Test
    fun confirmingClosesTheDialogThoughTheViewChangedFirst() = runTest {
        val store = store(NONE)
        checking(store)
        backend.viewOnAnswer = "confirm" to aView(recovery = E2eeRecovery.Saving("rk"))
        backend.seen = { store.read(it) }
        answer()
        assertNull(store.dialog)
        assertEquals(emptyList<String>(), cancels)
        assertEquals(emptyList<String>(), store.said)
        assertTrue("confirm:7:2345-6789" in backend.calls)
    }

    @Test
    fun otherGroupsLeaveTheCheckOpenAndBackShowsTheKeyAgain() = runTest {
        val store = store(NONE)
        backend.answers["confirm"] = E2eeAnswer.Mismatch
        shown(store)
        store.wroteKey()
        store.confirmKey("nope")
        runCurrent()
        assertEquals("line ${E2eeAnswer.Mismatch}", (store.dialog as E2eeDialog.KeyCheck).line)
        store.backToKey()
        assertEquals(NEW_KEY, (store.dialog as E2eeDialog.KeyShown).key.reveal())
    }

    @Test
    fun anUnknownOutcomeSaysToKeepWhatWasWritten() = runTest {
        val store = store(NONE)
        backend.answers["confirm"] = E2eeAnswer.Underway
        checking(store)
        answer()
        assertEquals(E2eeDialog.KeySent, store.dialog)
    }

    @Test
    fun aDraftThatIsGoneIsSaidNotToCount() = runTest {
        val store = store(NONE)
        backend.answers["confirm"] = E2eeAnswer.Stale
        checking(store)
        answer()
        assertNull(store.dialog)
        assertEquals(listOf("line ${E2eeAnswer.Stale}", "recoveryNotTurnedOn"), store.said)
    }

    @Test
    fun cancelWhileTheKeyIsSentSaysThatItWasSent() = runTest {
        val store = store(NONE)
        checking(store)
        backend.cancelAnswer = E2eeAnswer.Underway
        store.close()
        assertEquals(listOf("recoverySent"), store.said)
        answer()
    }

    @Test
    fun aKeyTurnedOnAfterCancelIsSaid() = runTest {
        val store = store(NONE)
        checking(store)
        // Core had settled the draft already.
        backend.cancelAnswer = E2eeAnswer.Stale
        store.close()
        answer()
        assertEquals(listOf("recoverySent"), store.said)
    }

    @Test
    fun aFailedCheckOfAKeyThatCanNoLongerBeMadeIsSaid() = runTest {
        val store = store(NONE)
        backend.answers["confirm"] = E2eeAnswer.Failed
        checking(store)
        backend.viewOnAnswer = "confirm" to GONE
        answer()
        assertNull(store.dialog)
        assertEquals(listOf("cancel:7"), cancels)
        assertEquals(listOf("recoveryNotTurnedOn", "line ${E2eeAnswer.Failed}"), store.said)
    }

    @Test
    fun removingAsksFirstAndTakesTheKeyCoreNamed() = runTest {
        val store = store(ON)
        store.recovery(E2eeRecoveryAction.Remove)
        runCurrent()
        assertEquals(E2eeDialog.KeyRemove("rk", olderFirst = false, rest = 500), store.dialog)
        assertFalse(backend.calls.any { it.startsWith("removeKey") })
        backend.viewOnAnswer = "removeKey" to NONE
        backend.gate = CompletableDeferred()
        backend.seen = { store.read(it) }
        store.removeKey()
        store.removeKey()
        answer()
        assertEquals(listOf("removeKey:rk"), backend.calls.filter { it.startsWith("removeKey") })
        assertNull(store.dialog)
        assertEquals(emptyList<String>(), store.said)
    }

    @Test
    fun laterAndAddingOlderMessagesGoToCore() = runTest {
        val store = store(NONE)
        backend.gate = CompletableDeferred()
        store.recovery(E2eeRecoveryAction.Later)
        runCurrent()
        assertTrue(store.ui.value.section!!.recovery!!.buttons[1].busy)
        answer()
        store.read(ON)
        store.recovery(E2eeRecoveryAction.AddOlder)
        runCurrent()
        assertEquals(listOf("later", "sendOlder:rk"), backend.calls)
    }

    // ----- signing out ---------------------------------------------------------------------------

    private class FakeSettings(private val calls: MutableList<String>) : SettingsBackend by SettingsStoreTest.FakeBackend() {
        var fails = false
        override suspend fun signOut() {
            calls += "signOut"
            if (fails) throw uniffi.semaphore.CoreException.Server("OFFLINE", 503u, "no", false, null)
        }
    }

    private val flags = mutableListOf<String>()

    private fun TestScope.signOut(view: E2eeView = aView(), kept: () -> Boolean = { false }, keys: SignOutKeys = store(view)): SignOutStore {
        return SignOutStore(
            FakeSettings(backend.calls),
            this,
            onSigningOut = { flags += "deliberate" },
            keys = keys,
            keysLook = { kept },
        )
    }

    private fun TestScope.ask(store: SignOutStore) {
        store.ask()
        store.confirm()
        runCurrent()
    }

    private val SignOutStore.now get() = phase.value

    @Test
    fun withEncryptedChatsOffSigningOutIsOneCall() = runTest {
        val store = signOut(aView(phase = E2eePhase.Off))
        ask(store)
        assertEquals(listOf("signOut"), backend.calls)
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun coreIsAskedFirstAndThenTheSessionEnds() = runTest {
        val store = signOut()
        ask(store)
        assertEquals(listOf("signOut:ASK", "signOut"), backend.calls)
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun theLastDeviceIsAskedAndNothingIsRecordedBeforeTheChoice() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.LastDevice
        ask(store)
        val asked = store.now as SignOutPhase.Keys
        assertEquals("lastDeviceWarning", asked.warning)
        assertNull(asked.notReady)
        assertEquals("signOutKeep", asked.keep)
        assertEquals(emptyList<String>(), flags)
        assertFalse(store.underWay)
        store.cancel()
        assertEquals(SignOutPhase.Idle, store.now)
        assertEquals(listOf("signOut:ASK"), backend.calls)
    }

    @Test
    fun theReasonForTheQuestionIsCores() = runTest {
        backend.answers["signOut"] = E2eeAnswer.LastDevice
        var store = signOut(aView(phase = E2eePhase.Stopped(E2eeStopped.FORKED)))
        ask(store)
        assertEquals("mayHoldOnlyKeys", (store.now as SignOutPhase.Keys).warning)
        store = signOut(aView(recovery = E2eeRecovery.Saving("rk")))
        ask(store)
        assertEquals("recoveryNotReady", (store.now as SignOutPhase.Keys).notReady)
        backend.answers["signOut"] = E2eeAnswer.SendingHistory
        store = signOut()
        ask(store)
        assertEquals("olderStillSending", (store.now as SignOutPhase.Keys).warning)
        backend.answers["signOut"] = E2eeAnswer.Failed
        store = signOut()
        ask(store)
        assertEquals("line ${E2eeAnswer.Failed}", (store.now as SignOutPhase.Keys).line)
    }

    @Test
    fun keepAndDeleteAreSentOnceAndAFailureChangesNothing() = runTest {
        for ((choice, sent, line) in listOf(
            Triple(SignOutChoice.Keep, "signOut:KEEP", "line ${E2eeAnswer.Failed}"),
            Triple(SignOutChoice.Delete, "signOut:DELETE", "keysNotDeleted"),
        )) {
            backend.calls.clear()
            backend.answers.clear()
            backend.answers["signOut"] = E2eeAnswer.LastDevice
            val store = signOut()
            ask(store)
            backend.answers["signOut"] = E2eeAnswer.Failed
            store.choose(choice)
            store.choose(choice)
            store.cancel()
            runCurrent()
            assertEquals(listOf("signOut:ASK", sent), backend.calls)
            assertEquals(line, (store.now as SignOutPhase.Keys).line)
        }
        assertEquals(emptyList<String>(), flags)
    }

    @Test
    fun coreKeepingTheKeysIsSaid() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.KeptKeys
        ask(store)
        assertEquals(SignOutPhase.Said("keysKept", "done"), store.now)
        assertTrue("signOut" in backend.calls)
        store.cancel()
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun underwayAfterAskShowsProgressOnlyUntilCoreIsDone() = runTest {
        val store = signOut()
        backend.queued["signOut"] = ArrayDeque(listOf(E2eeAnswer.Underway, E2eeAnswer.Underway))
        ask(store)
        assertEquals(SignOutPhase.Deleting("keysBeingDeleted"), store.now)
        assertTrue(store.underWay)
        store.cancel()
        store.choose(SignOutChoice.Keep)
        store.ask()
        store.confirm()
        store.tryAgain()
        assertEquals(SignOutPhase.Deleting("keysBeingDeleted"), store.now)
        assertFalse("signOut" in backend.calls)
        advanceTimeBy(4_100)
        runCurrent()
        assertEquals(listOf("signOut:ASK", "signOut:ASK", "signOut:ASK", "signOut"), backend.calls)
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun tryAgainIsOfferedAfterHalfAMinuteAndSendsDelete() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.Underway
        ask(store)
        advanceTimeBy(29_000)
        assertNull((store.now as SignOutPhase.Deleting).tryAgain)
        advanceTimeBy(1_100)
        assertEquals("tryAgain", (store.now as SignOutPhase.Deleting).tryAgain)
        store.tryAgain()
        assertNull((store.now as SignOutPhase.Deleting).tryAgain)
        backend.calls.clear()
        backend.answers["signOut"] = E2eeAnswer.Taken
        advanceTimeBy(2_100)
        runCurrent()
        assertEquals(listOf("signOut:DELETE", "signOut"), backend.calls)
        assertEquals(SignOutPhase.Idle, store.now)
    }

    /** The session ends while core is asked: what became of the keys is said, and nothing else sent. */
    @Test
    fun aSessionThatEndedMeanwhileIsToldTheTruthAboutTheKeys() = runTest {
        for ((choice, said) in listOf(SignOutChoice.Delete to "keysNotDeleted", SignOutChoice.Keep to "keysKept")) {
            backend.calls.clear()
            backend.over = false
            backend.answers["signOut"] = E2eeAnswer.LastDevice
            val store = signOut()
            ask(store)
            backend.answers["signOut"] = E2eeAnswer.Failed
            backend.gate = CompletableDeferred()
            store.choose(choice)
            runCurrent()
            backend.over = true
            store.sessionEnded()
            answer()
            assertEquals(SignOutPhase.Said(said, "done"), store.now)
            assertFalse("signOut" in backend.calls)
            backend.gate = null
        }
        assertEquals(emptyList<String>(), flags)
    }

    @Test
    fun aSessionThatEndedDuringTheDeletionEndsTheWait() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.Underway
        ask(store)
        backend.over = true
        advanceTimeBy(2_100)
        runCurrent()
        assertEquals(SignOutPhase.Idle, store.now)
        assertEquals(listOf("signOut:ASK"), backend.calls)
    }

    /** What is left of a deletion that core will not finish is looked at and said. */
    @Test
    fun aDeletionCutShortByTheSessionsEndSaysThatTheKeysAreStillHere() = runTest {
        for ((kept, then) in listOf(true to SignOutPhase.Said("keysNotDeleted", "done"), false to SignOutPhase.Idle)) {
            // The end is seen by the wait, or comes with the first answer.
            for (first in listOf(false, true)) {
                backend.calls.clear()
                backend.over = false
                backend.answers["signOut"] = E2eeAnswer.Underway
                backend.gate = CompletableDeferred()
                val store = signOut(kept = { kept })
                ask(store)
                if (first) backend.over = true
                answer()
                backend.over = true
                advanceTimeBy(2_100)
                runCurrent()
                assertEquals(then, store.now)
                assertFalse("signOut" in backend.calls)
            }
        }
    }

    @Test
    fun encryptedChatsTurnedOffEndTheWait() = runTest {
        var kept = true
        val keys = store(aView())
        val store = signOut(kept = { kept }, keys = keys)
        backend.answers["signOut"] = E2eeAnswer.Underway
        ask(store)
        keys.read(aView(phase = E2eePhase.Off))
        advanceTimeBy(2_100)
        runCurrent()
        assertEquals(SignOutPhase.Said("keysNotDeleted", "done"), store.now)
        assertEquals(listOf("signOut:ASK", "signOut"), backend.calls)
    }

    /** A new sign-in before the next look: the wait goes with the session it began in. */
    @Test
    fun theWaitSendsNothingToALaterSession() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.Underway
        ask(store)
        // Ended, and signed in again: core says that there is a session.
        store.sessionEnded()
        advanceTimeBy(6_000)
        runCurrent()
        assertEquals(listOf("signOut:ASK"), backend.calls)
        assertEquals(SignOutPhase.Idle, store.now)
    }

    /** "Try again" as the wait ends: the progress does not come back. */
    @Test
    fun tryingAgainAsTheWaitEndsLeavesTheSignOutDone() = runTest {
        val real = store(aView())
        var meanwhile: (() -> Unit)? = null
        val keys = object : SignOutKeys by real {
            override fun deleting(tryAgain: Boolean): SignOutPhase.Deleting {
                if (!tryAgain) meanwhile?.also { meanwhile = null }?.invoke()
                return real.deleting(tryAgain)
            }
        }
        val store = signOut(keys = keys)
        backend.answers["signOut"] = E2eeAnswer.Underway
        ask(store)
        advanceTimeBy(30_100)
        runCurrent()
        assertTrue((store.now as SignOutPhase.Deleting).tryAgain != null)
        meanwhile = {
            backend.answers["signOut"] = E2eeAnswer.Taken
            advanceTimeBy(2_100)
            runCurrent()
        }
        store.tryAgain()
        runCurrent()
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun aStandingQuestionGoesWithItsSession() = runTest {
        val store = signOut()
        backend.answers["signOut"] = E2eeAnswer.LastDevice
        ask(store)
        store.sessionEnded()
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun aSignOutThatCoreCannotDoIsSaidAndCanBeTriedAgain() = runTest {
        val settings = FakeSettings(backend.calls).apply { fails = true }
        val store = SignOutStore(settings, this, keys = store(aView()))
        ask(store)
        assertTrue(store.now is SignOutPhase.Failed)
        assertFalse(store.underWay)
        settings.fails = false
        store.confirm()
        runCurrent()
        assertEquals(SignOutPhase.Idle, store.now)
    }

    @Test
    fun leavingTheSessionsPageDropsTheKey() = runTest {
        val keys = store(NONE)
        val settings = SettingsStore(SettingsStoreTest.FakeBackend(), this, { "me" }, { "UTC" }, e2ee = keys)
        shown(keys)
        settings.hide(SettingsSection.Sessions, recreating = true)
        assertTrue(keys.dialog is E2eeDialog.KeyShown)
        settings.close(SettingsSection.Sessions)
        assertNull(keys.dialog)
        assertEquals(listOf("recoveryNotTurnedOn"), keys.said)
    }
}

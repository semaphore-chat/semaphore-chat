// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.E2eeSection
import app.semaphorechat.android.screens.E2eeStartStage
import app.semaphorechat.android.screens.E2eeWay
import app.semaphorechat.android.screens.Route
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.E2eeDevice
import uniffi.semaphore.E2eeNotice
import uniffi.semaphore.E2eeOlder
import uniffi.semaphore.E2eePhase
import uniffi.semaphore.E2eeQuestion
import uniffi.semaphore.E2eeRecovery
import uniffi.semaphore.E2eeRole
import uniffi.semaphore.E2eeSignOut
import uniffi.semaphore.E2eeStep
import uniffi.semaphore.E2eeStopped
import uniffi.semaphore.E2eeView
import uniffi.semaphore.E2eeWaiting
import uniffi.semaphore.E2eeAsk
import uniffi.semaphore.E2eeUnavailable
import uniffi.semaphore.E2eeWayOut
import uniffi.semaphore.E2eeWords
import uniffi.semaphore.ViewKey

/** Each word is its own name, so a test says which one was used. */
internal val E2EE_WORDS = E2eeWords(
    rowAsk = "rowAsk",
    answer = "answer",
    canRead = "canRead",
    thisWaits = "thisWaits",
    signedOutDevice = "signedOutDevice",
    remove = "remove",
    removedDevice = "removedDevice",
    mayHoldOnlyKeys = "mayHoldOnlyKeys",
    keysNotDeleted = "keysNotDeleted",
    lastDeviceWarning = "lastDeviceWarning",
    signOutKeep = "signOutKeep",
    signOutDelete = "signOutDelete",
    noDevices = "noDevices",
    startOverTitle = "startOverTitle",
    cantBeBroughtBack = "cantBeBroughtBack",
    startOver = "startOver",
    clockWrong = "clockWrong",
    sendOlder = "sendOlder",
    sendingOlder = "sendingOlder",
    olderStillSending = "olderStillSending",
    lossWarning = "lossWarning",
    recoveryKey = "recoveryKey",
    recoveryWhat = "recoveryWhat",
    recoveryMake = "recoveryMake",
    recoveryMakeNew = "recoveryMakeNew",
    later = "later",
    recoveryWriteDown = "recoveryWriteDown",
    recoveryHouseKey = "recoveryHouseKey",
    recoveryWroteIt = "recoveryWroteIt",
    recoveryCheck = "recoveryCheck",
    recoveryMismatch = "recoveryMismatch",
    recoveryTurningOn = "recoveryTurningOn",
    recoverySaving = "recoverySaving",
    recoveryOn = "recoveryOn",
    recoveryReplaces = "recoveryReplaces",
    haveRecoveryKey = "haveRecoveryKey",
    removeRecoveryKey = "removeRecoveryKey",
    recoveryRemoveAsk = "recoveryRemoveAsk",
    recoveryLostToo = "recoveryLostToo",
    recoverySomeMissing = "recoverySomeMissing",
    recoveryAddOlder = "recoveryAddOlder",
    recoverySent = "recoverySent",
    recoveryOlderFirst = "recoveryOlderFirst",
    someNotSent = "someNotSent",
    recoveryUse = "recoveryUse",
    recoveryType = "recoveryType",
    recoveryTypo = "recoveryTypo",
    recoveryReplaced = "recoveryReplaced",
    recoveryFull = "recoveryFull",
    olderComing = "olderComing",
    olderTypeAgain = "olderTypeAgain",
    olderBack = "olderBack",
    olderSomeMissing = "olderSomeMissing",
    thatWasMe = "thatWasMe",
    wasntMe = "wasntMe",
    wasntMeDo = "wasntMeDo",
    useServerDevices = "useServerDevices",
    useServerDevicesAsk = "useServerDevicesAsk",
    setUpAgain = "setUpAgain",
    setUpAgainAsk = "setUpAgainAsk",
    setUpAgainDeletes = "setUpAgainDeletes",
    startOverInBrowser = "startOverInBrowser",
    olderMoving = "olderMoving",
    olderMoveWaits = "olderMoveWaits",
    recoveryNotReady = "recoveryNotReady",
    changed = "changed",
    wrongPassword = "wrongPassword",
    signedOutSomeListed = "signedOutSomeListed",
    tryAgain = "tryAgain",
    cancel = "cancel",
    password = "password",
    checking = "checking",
    disagree = "disagree",
    done = "done",
    recoveryNotTurnedOn = "recoveryNotTurnedOn",
    copy = "copy",
    recoveryCopied = "recoveryCopied",
    back = "back",
    signingOutHere = "signingOutHere",
    keysKept = "keysKept",
    keysBeingDeleted = "keysBeingDeleted",
    removeServerKeepsKeys = "removeServerKeepsKeys",
)

internal fun aView(
    phase: E2eePhase = E2eePhase.Listed,
    devices: List<E2eeDevice> = emptyList(),
    waiting: List<E2eeWaiting> = emptyList(),
    question: E2eeQuestion? = null,
    notices: List<E2eeNotice> = emptyList(),
    line: String? = null,
    canRetry: Boolean = false,
    older: E2eeOlder? = null,
    waysOut: List<E2eeWayOut> = emptyList(),
    doubt: String? = null,
    recovery: E2eeRecovery = E2eeRecovery.Unavailable,
) = E2eeView(phase, "me", devices, waiting, question, notices, line, canRetry, recovery, older, waysOut, doubt)

private fun device(id: String, session: String? = "s-$id", thisDevice: Boolean = false, note: String? = null, canSend: Boolean = false) =
    E2eeDevice(id, session, "Device $id", null, E2eeRole.APP, thisDevice, "me", false, note, false, canSend)

internal const val NEW_KEY = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789"

internal fun question(revision: Int = 1, older: Boolean = true) = E2eeQuestion(
    "new", revision.toULong(), "title", "Phone", null, true, null, "older".takeIf { older }, null,
    "yes", "no", null, null, null, null, E2eeStep.ASK,
)

internal class FakeE2ee : E2eeBackend {
    var view = aView()
    val calls = mutableListOf<String>()
    val answers = mutableMapOf<String, E2eeAnswer>()
    var gate: CompletableDeferred<Unit>? = null

    /** Run once, after [view] has been read and before it is handed over. */
    var whileReading: (() -> Unit)? = null

    /** What the view is once a call is answered: core changes it before it answers. */
    var viewOnAnswer: Pair<String, E2eeView>? = null
    var seen: ((E2eeView) -> Unit)? = null
    var over = false
    var cancelAnswer: E2eeAnswer = E2eeAnswer.Taken
    var made: RecoveryMade = RecoveryMade.Shown(7, E2eeSecret(NEW_KEY), replaces = false)

    /** Answers for the calls of one name, in order, before [answers]. */
    val queued = mutableMapOf<String, ArrayDeque<E2eeAnswer>>()

    private suspend fun run(call: String): E2eeAnswer {
        calls += call
        gate?.await()
        val name = call.substringBefore(':')
        viewOnAnswer?.let { (on, next) ->
            if (on == name) {
                view = next
                viewOnAnswer = null
                seen?.invoke(next)
            }
        }
        return queued[name]?.removeFirstOrNull() ?: answers[name] ?: E2eeAnswer.Taken
    }

    override fun view(): E2eeView {
        val read = view
        whileReading?.also { whileReading = null }?.invoke()
        return read
    }
    override fun words() = E2EE_WORDS
    override fun answerLine(answer: E2eeAnswer) = answer.takeUnless { it == E2eeAnswer.Taken }?.let { "line $it" }
    override fun isTypo(typed: String) = typed == "typo"
    override fun signedOutStillListed(name: String) = "still listed $name"
    override fun answerFor(name: String) = name
    override fun sendOlderTo(name: String) = name
    override fun sendingOlderTo(name: String) = name
    override fun pressGuardMs() = 500L
    override fun retry() { calls += "retry" }
    override fun refetchSessions() { calls += "refetch" }
    override suspend fun yes(device: String, revision: Long, older: Boolean) = run("yes:$device:$revision:$older")
    override suspend fun no(device: String) = run("no:$device")
    override suspend fun ask(device: String) = run("ask:$device")
    override suspend fun closeQuestion(device: String, revision: Long) = run("close:$device:$revision")
    override suspend fun sendOlder(device: String) = run("sendOlder:$device")
    override suspend fun dismiss(key: String) = run("dismiss:$key")
    override suspend fun recover(typed: String, remove: String?) = run("recover:$typed:$remove")
    override suspend fun olderSeen() = run("olderSeen")
    override suspend fun thatWasMe() = run("thatWasMe")
    override suspend fun useServerDevices(doubt: String) = run("useServerDevices:$doubt")
    override suspend fun setUpAgain() = run("setUpAgain")
    override suspend fun startOver(password: String?) = run("startOver:$password")
    override suspend fun recoveryMake(): RecoveryMade {
        calls += "make"
        gate?.await()
        return made
    }
    override suspend fun recoveryConfirm(draft: Long, lastGroups: String) = run("confirm:$draft:$lastGroups")
    override fun recoveryCancel(draft: Long): E2eeAnswer {
        calls += "cancel:$draft"
        return cancelAnswer
    }
    override suspend fun recoveryLater() = run("later")
    override suspend fun recoveryRemove(id: String) = run("removeKey:$id")
    override suspend fun signOut(choice: E2eeSignOut) = run("signOut:$choice")
    override fun signedOut() = over
}

@OptIn(ExperimentalCoroutinesApi::class)
class E2eeStoreTest {
    private val backend = FakeE2ee()

    private fun TestScope.store(view: E2eeView): E2eeStore {
        backend.view = view
        return E2eeStore(backend, this) { 0L }.also { it.refresh(emptySet(), requested = true) }
    }

    private fun E2eeStore.read(view: E2eeView) {
        backend.view = view
        refresh(setOf(ViewKey.E2ee), requested = false)
    }

    private val E2eeStore.section: E2eeSection get() = ui.value.section!!
    private val E2eeStore.dialog: E2eeDialog? get() = ui.value.section?.dialog

    private val waiting = aView(phase = E2eePhase.Waiting, waysOut = listOf(E2eeWayOut.UseRecoveryKey, E2eeWayOut.StartOver))

    @Test
    fun offAddsNothing() = runTest {
        val store = store(aView(phase = E2eePhase.Off))
        assertEquals(E2eeUi(), store.ui.value)
    }

    @Test
    fun aWayOutIsCalledByWhereTheDeviceStands() = runTest {
        val store = store(waiting)
        assertEquals(listOf("recoveryUse", "startOver"), store.section.ways.map { it.label })
        store.read(aView(phase = E2eePhase.Waiting, waysOut = listOf(E2eeWayOut.StartOver)))
        assertEquals(listOf("noDevices"), store.section.ways.map { it.label })
        store.read(
            aView(
                phase = E2eePhase.Stopped(E2eeStopped.STARTED_OVER),
                waysOut = listOf(E2eeWayOut.ThatWasMe, E2eeWayOut.StartOver),
            ),
        )
        assertEquals(listOf("thatWasMe", "wasntMe"), store.section.ways.map { it.label })
        store.read(aView(phase = E2eePhase.Unavailable(E2eeUnavailable.KEYS_MISSING), waysOut = listOf(E2eeWayOut.SetUpAgain(true))))
        assertEquals(listOf("setUpAgain"), store.section.ways.map { it.label })
        store.read(aView(waysOut = listOf(E2eeWayOut.UseServerDevices), doubt = "d"))
        assertEquals("disagree", store.section.state!!.text)
        store.read(aView(older = E2eeOlder.Back(someMissing = true)))
        assertEquals("olderBack olderSomeMissing", store.section.older!!.text)
        assertTrue(store.section.older!!.closable)
    }

    @Test
    fun aTypoStaysToBeMendedAndATakenKeyClosesTheDialog() = runTest {
        val store = store(waiting)
        store.way(E2eeWay.UseRecoveryKey)
        assertFalse(store.submitKey("typo"))
        assertEquals(E2eeDialog.Recover(line = "recoveryTypo"), store.dialog)
        assertTrue(backend.calls.isEmpty())
        backend.answers["recover"] = E2eeAnswer.Replaced
        assertTrue(store.submitKey("key"))
        assertFalse("a second press while it runs", store.submitKey("key"))
        runCurrent()
        assertEquals(E2eeDialog.Recover(line = "line ${E2eeAnswer.Replaced}"), store.dialog)
        assertEquals(listOf("recover:key:null"), backend.calls)
        backend.answers["recover"] = E2eeAnswer.Taken
        assertTrue(store.submitKey("key"))
        runCurrent()
        assertNull(store.dialog)
    }

    @Test
    fun aFullListAsksWhichDeviceGoesAndSendsTheKeyWithIt() = runTest {
        val store = store(waiting.copy(devices = listOf(device("a"), device("b"))))
        store.way(E2eeWay.UseRecoveryKey)
        backend.answers["recover"] = E2eeAnswer.Full
        store.submitKey("key")
        runCurrent()
        val choose = store.dialog as E2eeDialog.Choose
        assertEquals(listOf("a", "b"), choose.devices.map { it.id })
        store.removeAndRecover()
        assertEquals("nothing is chosen", 1, backend.calls.size)
        store.choose("b")
        backend.answers["recover"] = E2eeAnswer.Taken
        store.removeAndRecover()
        store.removeAndRecover()
        runCurrent()
        assertEquals("recover:key:b", backend.calls.last())
        assertEquals(2, backend.calls.size)
        assertNull(store.dialog)
    }

    @Test
    fun leavingThePageDropsTheChoiceThatHoldsTheKey() = runTest {
        val store = store(waiting.copy(devices = listOf(device("a"))))
        store.way(E2eeWay.UseRecoveryKey)
        backend.answers["recover"] = E2eeAnswer.Full
        store.submitKey("key")
        runCurrent()
        store.hide()
        assertNull(store.dialog)
        store.choose("a")
        store.removeAndRecover()
        assertEquals(1, backend.calls.size)
    }

    @Test
    fun anAnswerAfterTheDialogWasClosedIsStillSaid() = runTest {
        val store = store(waiting)
        store.way(E2eeWay.UseRecoveryKey)
        backend.gate = CompletableDeferred()
        backend.answers["recover"] = E2eeAnswer.Failed
        store.submitKey("key")
        runCurrent()
        store.close()
        assertNull(store.dialog)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertNull(store.dialog)
        assertEquals("line ${E2eeAnswer.Failed}", store.ui.value.said.single().text)
        store.closeSaid(store.ui.value.said.single())
        assertTrue(store.ui.value.said.isEmpty())
    }

    @Test
    fun startingOverAsksForThePasswordAndSaysWhatWouldBeLost() = runTest {
        val store = store(waiting)
        backend.answers["startOver"] = E2eeAnswer.NeedsProof(true)
        store.way(E2eeWay.StartOver)
        assertEquals(E2eeDialog.StartOver(E2eeStartStage.Checking), store.dialog)
        runCurrent()
        assertEquals(E2eeDialog.StartOver(E2eeStartStage.Password("recoveryLostToo")), store.dialog)
        assertFalse(store.submitPassword(""))
        backend.gate = CompletableDeferred()
        backend.answers["startOver"] = E2eeAnswer.WrongPassword
        assertTrue(store.submitPassword("pw"))
        assertFalse(store.submitPassword("pw"))
        store.close()
        assertNotNull("sent: it can't be taken back", store.dialog)
        backend.gate!!.complete(Unit)
        runCurrent()
        val stage = (store.dialog as E2eeDialog.StartOver).stage as E2eeStartStage.Password
        assertEquals("line ${E2eeAnswer.WrongPassword}", stage.line)
        assertFalse(stage.busy)
        assertEquals(listOf("startOver:null", "startOver:pw"), backend.calls)
        backend.answers["startOver"] = E2eeAnswer.Taken
        store.submitPassword("pw")
        runCurrent()
        assertNull(store.dialog)
    }

    @Test
    fun anAccountWithoutAPasswordStartsOverInTheBrowser() = runTest {
        val store = store(waiting)
        backend.answers["startOver"] = E2eeAnswer.StartOverInBrowser
        store.way(E2eeWay.StartOver)
        runCurrent()
        assertEquals(E2eeDialog.StartOver(E2eeStartStage.Browser), store.dialog)
    }

    @Test
    fun aDialogWhoseWayOutIsGoneCloses() = runTest {
        val store = store(waiting)
        store.way(E2eeWay.UseRecoveryKey)
        store.read(aView())
        assertNull(store.dialog)
    }

    @Test
    fun setUpAgainThatIsStaleClosesAndSaysSo() = runTest {
        val store = store(aView(phase = E2eePhase.Unavailable(E2eeUnavailable.KEYS_MISSING), waysOut = listOf(E2eeWayOut.SetUpAgain(true))))
        store.way(E2eeWay.SetUpAgain)
        assertEquals(E2eeDialog.SetUp(deletesKeys = true), store.dialog)
        backend.answers["setUpAgain"] = E2eeAnswer.Stale
        store.setUpAgain()
        store.setUpAgain()
        runCurrent()
        assertEquals(listOf("setUpAgain"), backend.calls)
        assertNull(store.dialog)
        assertEquals("line ${E2eeAnswer.Stale}", store.ui.value.said.single().text)
    }

    @Test
    fun theServersDevicesAreHandedBackAsShownAndAChangeIsSaid() = runTest {
        val doubted = aView(devices = listOf(device("me", thisDevice = true), device("a")), waysOut = listOf(E2eeWayOut.UseServerDevices), doubt = "one")
        val store = store(doubted)
        store.way(E2eeWay.UseServerDevices)
        assertEquals(listOf("me", "a"), (store.dialog as E2eeDialog.ServerDevices).devices.map { it.id })
        store.read(doubted.copy(devices = listOf(device("me", thisDevice = true)), doubt = "two"))
        val dialog = store.dialog as E2eeDialog.ServerDevices
        assertEquals("changed", dialog.line)
        assertEquals(listOf("me"), dialog.devices.map { it.id })
        store.useServerDevices("two")
        runCurrent()
        assertEquals(listOf("useServerDevices:two"), backend.calls)
    }

    @Test
    fun theQuestionTakesOneAnswerWithTheSwitchAsItStands() = runTest {
        val store = store(aView(question = question()))
        backend.gate = CompletableDeferred()
        store.setOlder(false)
        store.yes("new", 2)
        store.yes("new", 1)
        store.yes("new", 1)
        store.no("new")
        runCurrent()
        assertEquals(listOf("yes:new:1:false"), backend.calls)
        assertTrue(store.ui.value.asking!!.saying)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertFalse(store.ui.value.asking!!.saying)
    }

    @Test
    fun withNoSwitchNothingOlderIsAskedFor() = runTest {
        val store = store(aView(question = question(older = false)))
        store.yes("new", 1)
        runCurrent()
        assertEquals(listOf("yes:new:1:false"), backend.calls)
    }

    @Test
    fun anAnswerForAQuestionThatIsGoneIsSaid() = runTest {
        val store = store(aView(question = question()))
        backend.gate = CompletableDeferred()
        backend.answers["no"] = E2eeAnswer.Underway
        store.no("new")
        runCurrent()
        store.read(aView())
        backend.gate!!.complete(Unit)
        runCurrent()
        assertNull(store.ui.value.asking)
        assertEquals("line ${E2eeAnswer.Underway}", store.ui.value.said.single().text)
    }

    @Test
    fun answerOnARowOpensTheQuestionWhateverElseIsGoingOn() = runTest {
        val entry = E2eeWaiting("new", "s2", "Phone", null, E2eeAsk.ASK, "x")
        val store = store(aView(waiting = listOf(entry), question = question()))
        assertFalse(store.ui.value.asked)
        store.answer("new")
        runCurrent()
        assertTrue(store.ui.value.asked)
        assertTrue(store.section.devices.single().waiting)
    }

    @Test
    fun theQuestionNeverOpensOverACallsPages() {
        val call = Route.DmCall("d")
        assertFalse(e2eeQuestionShown(call, asked = true, inCall = false, ringing = false, covered = false))
        val page = Route.Inbox
        assertTrue(e2eeQuestionShown(page, asked = false, inCall = false, ringing = false, covered = false))
        assertFalse(e2eeQuestionShown(page, asked = false, inCall = true, ringing = false, covered = false))
        assertFalse(e2eeQuestionShown(page, asked = false, inCall = false, ringing = true, covered = false))
        assertFalse(e2eeQuestionShown(page, asked = false, inCall = false, ringing = false, covered = true))
        assertTrue(e2eeQuestionShown(page, asked = true, inCall = true, ringing = false, covered = false))
        assertFalse(e2eeQuestionShown(page, asked = true, inCall = false, ringing = false, covered = true))
    }

    @Test
    fun removingADeviceSaysEachAnswer() = runTest {
        val store = store(aView(devices = listOf(device("a", note = "moving"))))
        backend.gate = CompletableDeferred()
        store.remove("a")
        store.remove("a")
        runCurrent()
        assertEquals(listOf("no:a"), backend.calls)
        assertTrue(store.section.devices.single().busy)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals("removedDevice", store.ui.value.said.single().text)
        backend.answers["no"] = E2eeAnswer.StillMoving
        store.remove("a")
        runCurrent()
        assertEquals("moving", store.ui.value.said.single().text)
        backend.answers["no"] = E2eeAnswer.SessionOnly
        store.remove("a")
        runCurrent()
        assertEquals("line ${E2eeAnswer.Failed}", store.ui.value.said.single().text)
    }

    @Test
    fun aNoticeIsDismissedOnce() = runTest {
        val store = store(aView(notices = listOf(E2eeNotice("k", "text", null, true))))
        assertTrue(store.ui.value.notices.single().danger)
        store.dismiss("k")
        store.dismiss("k")
        runCurrent()
        assertEquals(listOf("dismiss:k"), backend.calls)
        assertTrue(store.ui.value.notices.isEmpty())
    }

    @Test
    fun nothingOfAnEndedSessionIsKeptOrSaid() = runTest {
        val store = store(waiting)
        store.way(E2eeWay.UseRecoveryKey)
        backend.gate = CompletableDeferred()
        backend.answers["recover"] = E2eeAnswer.Failed
        store.submitKey("key")
        runCurrent()
        store.reset()
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals(E2eeUi(), store.ui.value)
        // A process that starts again reads core and opens nothing by itself.
        assertNull(E2eeStore(backend, this).also { it.refresh(emptySet(), requested = true) }.ui.value.section!!.dialog)
    }

    // The view changes before a tap's answer arrives, as core does it.

    @Test
    fun startOverTakesOnlyItsOwnAnswer() = runTest {
        val store = store(waiting)
        store.way(E2eeWay.UseRecoveryKey)
        val first = CompletableDeferred<Unit>()
        backend.gate = first
        backend.answers["recover"] = E2eeAnswer.Failed
        store.submitKey("key")
        runCurrent()
        store.close()
        backend.gate = CompletableDeferred()
        backend.answers["startOver"] = E2eeAnswer.NeedsProof(false)
        store.way(E2eeWay.StartOver)
        runCurrent()
        first.complete(Unit)
        runCurrent()
        assertEquals(E2eeDialog.StartOver(E2eeStartStage.Checking), store.dialog)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals(E2eeDialog.StartOver(E2eeStartStage.Password(null)), store.dialog)
    }

    private val doubted = aView(
        devices = listOf(device("me", thisDevice = true), device("a")),
        waysOut = listOf(E2eeWayOut.UseServerDevices),
        doubt = "one",
    )

    @Test
    fun aRefusedListIsReadAgainSoTheNextPressHandsOverTheNewDoubt() = refused(E2eeAnswer.Doubt)

    @Test
    fun aStaleListIsReadAgainTheSameWay() = refused(E2eeAnswer.Stale)

    private fun refused(refusal: E2eeAnswer) = runTest {
        val store = store(doubted)
        store.way(E2eeWay.UseServerDevices)
        backend.answers["useServerDevices"] = refusal
        backend.gate = CompletableDeferred()
        store.useServerDevices("one")
        runCurrent()
        // Not read by the collector yet when the answer lands.
        backend.view = doubted.copy(devices = listOf(device("me", thisDevice = true)), doubt = "two")
        backend.gate!!.complete(Unit)
        runCurrent()
        val dialog = store.dialog as E2eeDialog.ServerDevices
        assertEquals("two", dialog.doubt)
        assertEquals(listOf("me"), dialog.devices.map { it.id })
        assertEquals("line $refusal", dialog.line)
        backend.answers["useServerDevices"] = E2eeAnswer.Taken
        store.useServerDevices(dialog.doubt)
        runCurrent()
        assertEquals("useServerDevices:two", backend.calls.last())
        assertNull(store.dialog)
    }

    @Test
    fun theDoubtHandedOverIsTheOneTheButtonWasDrawnWith() = runTest {
        val store = store(doubted)
        store.way(E2eeWay.UseServerDevices)
        store.read(doubted.copy(doubt = "two"))
        store.useServerDevices("one")
        runCurrent()
        assertEquals(listOf("useServerDevices:one"), backend.calls)
    }

    @Test
    fun anEntryCoreKeepsCannotBeChosenAndSaysWhy() = runTest {
        val listed = waiting.copy(devices = listOf(device("a", note = "olderMoveWaits"), device("b", note = "someNotSent")))
        val store = store(listed)
        store.way(E2eeWay.UseRecoveryKey)
        backend.answers["recover"] = E2eeAnswer.Full
        store.submitKey("key")
        runCurrent()
        val choose = store.dialog as E2eeDialog.Choose
        assertEquals(listOf("olderMoveWaits", "someNotSent"), choose.devices.map { it.note })
        assertEquals(listOf(false, true), choose.devices.map { it.pickable })
        store.choose("a")
        store.removeAndRecover()
        assertEquals(1, backend.calls.size)
        // Chosen, and then kept: the choice goes.
        store.choose("b")
        store.read(listed.copy(devices = listOf(device("a"), device("b", note = "olderMoving"))))
        assertNull((store.dialog as E2eeDialog.Choose).selected)
    }

    @Test
    fun aFailedAnswerIsSaidWhenTheQuestionWasReplaced() = runTest {
        val store = store(aView(question = question()))
        backend.gate = CompletableDeferred()
        backend.answers["yes"] = E2eeAnswer.Failed
        store.yes("new", 1)
        runCurrent()
        backend.view = aView(
            question = E2eeQuestion(
                "other", 2uL, "title", "Laptop", null, false, null, null, null,
                "yes", "no", null, null, null, null, E2eeStep.ASK,
            ),
        )
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals("line ${E2eeAnswer.Failed}", store.ui.value.said.single().text)
        assertFalse("the next question is not busy with this one", store.ui.value.asking!!.saying)
    }

    @Test
    fun closingTheOlderLineTwiceSaysNothing() = runTest {
        val store = store(aView(older = E2eeOlder.Back(someMissing = false)))
        store.olderSeen()
        backend.answers["olderSeen"] = E2eeAnswer.Stale
        store.olderSeen()
        runCurrent()
        assertEquals(listOf("olderSeen"), backend.calls)
        assertNull(store.section.older)
        assertTrue(store.ui.value.said.isEmpty())
    }

    @Test
    fun messagesAboutDifferentDevicesStandSideBySide() = runTest {
        val store = store(aView(devices = listOf(device("a"), device("b"))))
        backend.answers["no"] = E2eeAnswer.Failed
        store.remove("a")
        store.remove("b")
        store.remove("a")
        runCurrent()
        store.remove("a")
        runCurrent()
        assertEquals(listOf("b", "a"), store.ui.value.said.map { it.about })
    }

    @Test
    fun thatWasMeShowsItIsUnderWay() = runTest {
        val store = store(aView(phase = E2eePhase.Stopped(E2eeStopped.STARTED_OVER), waysOut = listOf(E2eeWayOut.ThatWasMe)))
        backend.gate = CompletableDeferred()
        store.way(E2eeWay.ThatWasMe)
        runCurrent()
        assertTrue(store.section.ways.single().busy)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertFalse(store.section.ways.single().busy)
    }

    @Test
    fun leavingThePageWhileTheKeyIsCheckedKeepsNoKey() = runTest {
        val store = store(waiting.copy(devices = listOf(device("a"))))
        store.way(E2eeWay.UseRecoveryKey)
        backend.gate = CompletableDeferred()
        backend.answers["recover"] = E2eeAnswer.Full
        store.submitKey("key")
        runCurrent()
        store.hide()
        assertNull(store.dialog)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertNull(store.dialog)
        assertEquals("line ${E2eeAnswer.Full}", store.ui.value.said.single().text)
        store.choose("a")
        store.removeAndRecover()
        assertEquals(1, backend.calls.size)
    }

    @Test
    fun aFailedAnswerIsSaidWhenThePersonClosedTheQuestionFirst() = runTest {
        val store = store(aView(question = question()))
        backend.gate = CompletableDeferred()
        backend.answers["yes"] = E2eeAnswer.Failed
        store.yes("new", 1)
        store.closeQuestion("new", 1)
        runCurrent()
        // Core answers the yes before it closes: the view still has the question.
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals("line ${E2eeAnswer.Failed}", store.ui.value.said.single().text)
    }

    @Test
    fun anAnswerPressedAfterAClosedQuestionIsTheQuestionsToSayAgain() = runTest {
        val store = store(aView(question = question()))
        store.closeQuestion("new", 1)
        backend.answers["yes"] = E2eeAnswer.Failed
        store.yes("new", 1)
        runCurrent()
        assertTrue(store.ui.value.said.isEmpty())
    }

    @Test
    fun anOlderViewNeverReplacesANewerOne() = runTest {
        val store = store(aView(line = "first"))
        var later: Thread? = null
        backend.view = aView(line = "older")
        backend.whileReading = {
            backend.view = aView(line = "newer")
            // Another reader, while this one still holds what it read.
            later = Thread { store.refresh(setOf(ViewKey.E2ee), requested = false) }.also {
                it.start()
                it.join(500)
            }
        }
        store.refresh(setOf(ViewKey.E2ee), requested = false)
        later!!.join()
        assertEquals("newer", store.section.state!!.text)
    }

    @Test
    fun answerIsForgottenOnceTheQuestionWasClosedOrTheAskFailed() = runTest {
        val entry = E2eeWaiting("new", "s2", "Phone", null, E2eeAsk.ASK, "x")
        val open = aView(waiting = listOf(entry), question = question())
        val store = store(open)
        store.answer("new")
        runCurrent()
        store.closeQuestion("new", 1)
        assertFalse(store.ui.value.asked)
        store.read(aView(waiting = listOf(entry)))
        store.read(open)
        assertFalse("a later question waits like any other", store.ui.value.asked)
        backend.answers["ask"] = E2eeAnswer.Failed
        store.answer("new")
        runCurrent()
        assertFalse(store.ui.value.asked)
    }

    @Test
    fun aNoticeThatComesAgainUnderItsKeyIsShownAgain() = runTest {
        val with = aView(notices = listOf(E2eeNotice("k", "ready", null, false)))
        val store = store(with)
        store.dismiss("k")
        runCurrent()
        store.read(aView())
        store.read(with)
        assertEquals(listOf("k"), store.ui.value.notices.map { it.key })
        store.dismiss("k")
        runCurrent()
        assertEquals(listOf("dismiss:k", "dismiss:k"), backend.calls)
    }

    @Test
    fun aDeviceBeingRemovedSaysSoOnItsRow() = runTest {
        val store = store(aView(devices = listOf(device("a").copy(removing = true))))
        assertTrue(store.section.devices.single().removing)
    }
}

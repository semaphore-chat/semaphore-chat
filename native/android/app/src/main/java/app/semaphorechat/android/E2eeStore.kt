// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.E2eeAsking
import app.semaphorechat.android.screens.E2eeDeviceChoice
import app.semaphorechat.android.screens.E2eeDeviceRow
import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeNoticeItem
import app.semaphorechat.android.screens.E2eeOlderLine
import app.semaphorechat.android.screens.E2eeRecoveryAction
import app.semaphorechat.android.screens.E2eeRecoveryBlock
import app.semaphorechat.android.screens.E2eeRecoveryButton
import app.semaphorechat.android.screens.E2eeSaid
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.E2eeSection
import app.semaphorechat.android.screens.E2eeSendOlder
import app.semaphorechat.android.screens.E2eeStartStage
import app.semaphorechat.android.screens.E2eeStateLine
import app.semaphorechat.android.screens.E2eeText
import app.semaphorechat.android.screens.E2eeWay
import app.semaphorechat.android.screens.E2eeWayButton
import app.semaphorechat.android.screens.SignOutPhase
import app.semaphorechat.android.screens.distanceAgo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.E2eeBusy
import uniffi.semaphore.E2eeDevice
import uniffi.semaphore.E2eeOlder
import uniffi.semaphore.E2eePhase
import uniffi.semaphore.E2eeRecovery
import uniffi.semaphore.E2eeRecoveryMade
import uniffi.semaphore.E2eeRecoveryOlder
import uniffi.semaphore.E2eeRole
import uniffi.semaphore.E2eeSignOut
import uniffi.semaphore.E2eeStep
import uniffi.semaphore.E2eeStopped
import uniffi.semaphore.E2eeView
import uniffi.semaphore.E2eeWayOut
import uniffi.semaphore.E2eeWords
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.ViewKey
import uniffi.semaphore.e2eeAnswerFor
import uniffi.semaphore.e2eeAnswerLine
import uniffi.semaphore.e2eeIsTypo
import uniffi.semaphore.e2eePressGuardMs
import uniffi.semaphore.e2eeSendOlderTo
import uniffi.semaphore.e2eeSendingOlderTo
import uniffi.semaphore.e2eeSignedOutStillListed
import uniffi.semaphore.e2eeWords

/** Core's encrypted chats, as [E2eeStore] uses them; tests fake it. */
interface E2eeBackend {
    fun view(): E2eeView
    fun words(): E2eeWords
    fun answerLine(answer: E2eeAnswer): String?
    fun isTypo(typed: String): Boolean
    fun signedOutStillListed(name: String): String
    fun answerFor(name: String): String
    fun sendOlderTo(name: String): String
    fun sendingOlderTo(name: String): String
    fun pressGuardMs(): Long
    fun retry()
    fun refetchSessions()
    suspend fun yes(device: String, revision: Long, older: Boolean): E2eeAnswer
    suspend fun no(device: String): E2eeAnswer
    suspend fun ask(device: String): E2eeAnswer
    suspend fun closeQuestion(device: String, revision: Long): E2eeAnswer
    suspend fun sendOlder(device: String): E2eeAnswer
    suspend fun dismiss(key: String): E2eeAnswer
    suspend fun recover(typed: String, remove: String?): E2eeAnswer
    suspend fun olderSeen(): E2eeAnswer
    suspend fun thatWasMe(): E2eeAnswer
    suspend fun useServerDevices(doubt: String): E2eeAnswer
    suspend fun setUpAgain(): E2eeAnswer
    suspend fun startOver(password: String?): E2eeAnswer
    suspend fun recoveryMake(): RecoveryMade
    suspend fun recoveryConfirm(draft: Long, lastGroups: String): E2eeAnswer

    /** Does not wait for the engine. */
    fun recoveryCancel(draft: Long): E2eeAnswer
    suspend fun recoveryLater(): E2eeAnswer
    suspend fun recoveryRemove(id: String): E2eeAnswer
    suspend fun signOut(choice: E2eeSignOut): E2eeAnswer

    /** There is no session anymore. */
    fun signedOut(): Boolean
}

/** What making a recovery key came to; the key is given this once. */
sealed interface RecoveryMade {
    class Shown(val draft: Long, val key: E2eeSecret, val replaces: Boolean) : RecoveryMade
    data class No(val answer: E2eeAnswer) : RecoveryMade
}

class CoreE2ee(private val core: SemaphoreCoreInterface) : E2eeBackend {
    override fun view() = core.e2ee()
    override fun words() = e2eeWords()
    override fun answerLine(answer: E2eeAnswer) = e2eeAnswerLine(answer)
    override fun isTypo(typed: String) = e2eeIsTypo(typed)
    override fun signedOutStillListed(name: String) = e2eeSignedOutStillListed(name)
    override fun answerFor(name: String) = e2eeAnswerFor(name)
    override fun sendOlderTo(name: String) = e2eeSendOlderTo(name)
    override fun sendingOlderTo(name: String) = e2eeSendingOlderTo(name)
    override fun pressGuardMs() = e2eePressGuardMs().toLong()
    override fun retry() = core.e2eeRetry()
    override fun refetchSessions() = core.e2eeRefetchSessions()
    override suspend fun yes(device: String, revision: Long, older: Boolean) = core.e2eeYes(device, revision.toULong(), older)
    override suspend fun no(device: String) = core.e2eeNo(device)
    override suspend fun ask(device: String) = core.e2eeAsk(device)
    override suspend fun closeQuestion(device: String, revision: Long) = core.e2eeCloseQuestion(device, revision.toULong())
    override suspend fun sendOlder(device: String) = core.e2eeSendOlder(device)
    override suspend fun dismiss(key: String) = core.e2eeDismiss(key)
    override suspend fun recover(typed: String, remove: String?) = core.e2eeRecover(typed, remove)
    override suspend fun olderSeen() = core.e2eeOlderSeen()
    override suspend fun thatWasMe() = core.e2eeThatWasMe()
    override suspend fun useServerDevices(doubt: String) = core.e2eeUseServerDevices(doubt)
    override suspend fun setUpAgain() = core.e2eeSetUpAgain()
    override suspend fun startOver(password: String?) = core.e2eeStartOver(password)

    override suspend fun recoveryMake(): RecoveryMade = when (val made = core.e2eeRecoveryMake()) {
        is E2eeRecoveryMade.Shown -> {
            // Read once and closed at once: core wipes its copy as it gives it.
            val text = made.key.use { it.text() }
            if (text == null) {
                core.e2eeRecoveryCancel(made.draft)
                RecoveryMade.No(E2eeAnswer.Failed)
            } else {
                RecoveryMade.Shown(made.draft.toLong(), E2eeSecret(text), made.replaces)
            }
        }
        is E2eeRecoveryMade.No -> RecoveryMade.No(made.answer)
    }

    override suspend fun recoveryConfirm(draft: Long, lastGroups: String) = core.e2eeRecoveryConfirm(draft.toULong(), lastGroups)
    override fun recoveryCancel(draft: Long) = core.e2eeRecoveryCancel(draft.toULong())
    override suspend fun recoveryLater() = core.e2eeRecoveryLater()
    override suspend fun recoveryRemove(id: String) = core.e2eeRecoveryRemove(id)
    override suspend fun signOut(choice: E2eeSignOut) = core.e2eeSignOut(choice)
    override fun signedOut() = core.session() is SessionState.SignedOut
}

/** What signing a session out asks of encrypted chats: its device comes off the list first. */
interface ListedDevices {
    /** The listed device of a session, if it has one. */
    fun deviceOf(sessionId: String): String?

    /** Every listed device but this one. */
    fun others(): List<String>
    suspend fun take(device: String): E2eeAnswer
    fun refetchSessions()
    fun line(answer: E2eeAnswer): String?
    fun stillMoving(device: String): String
    fun signedOutStillListed(name: String): String
    val someStillListed: String
}

/** What signing out of this device asks of encrypted chats. */
interface SignOutKeys {
    /** Whether core has a say: encrypted chats are on for a session that is signed in. */
    fun asks(): Boolean

    /** Core tells what it does to this device's keys. */
    suspend fun signOut(choice: E2eeSignOut): E2eeAnswer

    /** There is no session anymore. */
    fun over(): Boolean

    /** Why [answer] to the first ask leaves the choice to the person, with its buttons. */
    fun question(answer: E2eeAnswer): SignOutPhase.Keys

    /** [question] after a choice that came to nothing. */
    fun failed(asked: SignOutPhase.Keys, choice: E2eeSignOut): SignOutPhase.Keys
    fun deleting(tryAgain: Boolean): SignOutPhase.Deleting
    fun kept(): SignOutPhase.Said
    fun notDeleted(): SignOutPhase.Said
}

/** What is drawn of the encrypted chats; all empty where the server has them off. */
data class E2eeUi(
    val section: E2eeSection? = null,
    val asking: E2eeAsking? = null,
    /** The person pressed "Answer" for [asking]: it opens whatever else is going on. */
    val asked: Boolean = false,
    val notices: List<E2eeNoticeItem> = emptyList(),
    /** One line for each device or matter: a later one replaces only its own. */
    val said: List<E2eeSaid> = emptyList(),
    val guardMs: Long = 0,
)

/**
 * This server session's encrypted chats: core's view, the dialog the person opened and the taps
 * under way. A new recovery key is held only by the dialog that shows and checks it, a typed one
 * only while the list is full and a device is being chosen; a password never. A draft whose
 * dialog goes is canceled in core with it.
 */
class E2eeStore(
    private val backend: E2eeBackend,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
) : ListedDevices, SignOutKeys {
    /** The dialog that is open: [id] tells a tap's answer whether it still is. */
    private class Own(val id: Int, var dialog: E2eeDialog)

    private val lock = Any()
    private val state = MutableStateFlow(E2eeUi())
    private var view: E2eeView? = null
    private var own: Own? = null

    /** The key, only while [E2eeDialog.Choose] is open. */
    private var held: CharArray? = null
    private var older = true
    private var questionOf: String? = null
    /** The question's button that was pressed, until its answer is here. */
    private var pressed: Pair<String, E2eeBusy>? = null

    /** "Your older messages are back" was closed, and the view does not say so yet. */
    private var olderClosed = false
    private val running = mutableSetOf<String>()
    private val told = mutableSetOf<String>()
    private val asked = mutableSetOf<String>()

    /** Devices whose question the person closed since they last answered it. */
    private val closedQuestions = mutableSetOf<String>()
    private var said: List<E2eeSaid> = emptyList()

    /** That a new key does not count, said as the session ended: for the sign-in screen. */
    private var lost: String? = null
    private var ids = 0

    /** Goes up on [reset]: an answer to the ended session's tap says nothing. */
    private var session = 0

    val ui: StateFlow<E2eeUi> = state

    private val words by lazy { backend.words() }
    private val text by lazy {
        words.let {
            E2eeText(
                rowAsk = it.rowAsk,
                answer = it.answer,
                canRead = it.canRead,
                sendOlder = it.sendOlder,
                sendingOlder = it.sendingOlder,
                signedOutDevice = it.signedOutDevice,
                remove = it.remove,
                recoveryUse = it.recoveryUse,
                recoveryType = it.recoveryType,
                recoveryFull = it.recoveryFull,
                startOverTitle = it.startOverTitle,
                startOver = it.startOver,
                startOverInBrowser = it.startOverInBrowser,
                wasntMeDo = it.wasntMeDo,
                setUpAgain = it.setUpAgain,
                setUpAgainAsk = it.setUpAgainAsk,
                setUpAgainDeletes = it.setUpAgainDeletes,
                useServerDevices = it.useServerDevices,
                useServerDevicesAsk = it.useServerDevicesAsk,
                tryAgain = it.tryAgain,
                cancel = it.cancel,
                done = it.done,
                password = it.password,
                checking = it.checking,
                recoveryKey = it.recoveryKey,
                recoveryMake = it.recoveryMake,
                recoveryMakeNew = it.recoveryMakeNew,
                recoveryReplaces = it.recoveryReplaces,
                recoveryOlderFirst = it.recoveryOlderFirst,
                recoveryWriteDown = it.recoveryWriteDown,
                recoveryHouseKey = it.recoveryHouseKey,
                recoveryWroteIt = it.recoveryWroteIt,
                recoveryCheck = it.recoveryCheck,
                recoverySent = it.recoverySent,
                recoveryRemoveAsk = it.recoveryRemoveAsk,
                removeRecoveryKey = it.removeRecoveryKey,
                copy = it.copy,
                back = it.back,
            )
        }
    }

    /** What is said once a new key is copied. */
    val copiedLine: String get() = words.recoveryCopied

    // ----- reading -------------------------------------------------------------------------------

    /** On the collector, for a signed-in session. */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        if (!requested && ViewKey.E2ee !in views && view != null) return
        // Read under the lock, so that a view never replaces one read after it.
        synchronized(lock) {
            lost = null
            val read = backend.view()
            view = read
            follow(read)
            publish()
        }
    }

    fun reset(): Unit = synchronized(lock) {
        session++
        view = null
        drop()
        // Reset again by each burst without a session: what is held stays until it is taken.
        lost = said.firstOrNull { it.about == RECOVERY && it.text == words.recoveryNotTurnedOn }?.text ?: lost
        older = true
        questionOf = null
        pressed = null
        olderClosed = false
        running.clear()
        told.clear()
        asked.clear()
        closedQuestions.clear()
        said = emptyList()
        state.value = E2eeUi()
    }

    /** What [reset] has for the sign-in screen, given once. */
    fun takeLost(): String? = synchronized(lock) { lost.also { lost = null } }

    /** Closes a dialog whose way out is gone, unless its tap is under way. */
    private fun follow(view: E2eeView) {
        val question = view.question?.device
        if (question != questionOf) {
            if (question != null) older = true
            questionOf = question
        }
        asked.retainAll(view.waiting.map { it.id }.toSet() + listOfNotNull(question))
        if (view.older !is E2eeOlder.Back) olderClosed = false
        // A notice that is gone may come again under the same key, and is then new.
        told.retainAll(view.notices.map { it.key }.toSet())
        val open = own ?: return
        val has = { way: E2eeWayOut -> way in view.waysOut }
        val possible = view.recovery != E2eeRecovery.Unavailable
        val stays = when (val dialog = open.dialog) {
            is E2eeDialog.KeyWarning, is E2eeDialog.KeyShown -> possible
            is E2eeDialog.KeyCheck -> dialog.busy || possible
            E2eeDialog.KeyMaking, is E2eeDialog.KeyFailed, E2eeDialog.KeySent -> true
            is E2eeDialog.KeyRemove -> dialog.busy || keyOf(view.recovery) == dialog.id
            is E2eeDialog.Recover -> dialog.busy || has(E2eeWayOut.UseRecoveryKey)
            is E2eeDialog.Choose -> has(E2eeWayOut.UseRecoveryKey)
            is E2eeDialog.StartOver ->
                (dialog.stage as? E2eeStartStage.Password)?.busy == true || has(E2eeWayOut.StartOver)
            is E2eeDialog.SetUp -> dialog.busy || has(E2eeWayOut.SetUpAgain(dialog.deletesKeys))
            is E2eeDialog.ServerDevices -> dialog.busy || has(E2eeWayOut.UseServerDevices)
        }
        if (view.phase == E2eePhase.Off || !stays) {
            drop()
            return
        }
        // The list changed under the dialog: it is drawn anew, and said to have.
        when (val dialog = open.dialog) {
            is E2eeDialog.KeyWarning -> open.dialog = dialog.copy(olderFirst = olderFirst(view))
            is E2eeDialog.KeyRemove -> open.dialog = dialog.copy(olderFirst = olderFirst(view))
            is E2eeDialog.ServerDevices -> {
                val doubt = view.doubt
                val devices = choices(view, withThis = true)
                if (!dialog.busy && doubt != null && (doubt != dialog.doubt || devices.map { it.id } != dialog.devices.map { it.id })) {
                    open.dialog = dialog.copy(devices = devices, doubt = doubt, line = words.changed)
                }
            }
            is E2eeDialog.Choose -> {
                val devices = choices(view, withThis = false)
                open.dialog = dialog.copy(
                    devices = devices,
                    selected = dialog.selected?.takeIf { id -> devices.any { it.id == id && it.pickable } },
                )
            }
            else -> Unit
        }
    }

    /** The view changes before a tap's answer arrives: read it again before going by it. */
    private fun reread(): E2eeView {
        val read = backend.view()
        view = read
        follow(read)
        return read
    }

    // ----- taps ----------------------------------------------------------------------------------

    /** Runs a tap; [then] is called under the lock, unless the session has ended. */
    private fun tap(call: suspend E2eeBackend.() -> E2eeAnswer, then: (E2eeAnswer) -> Unit) {
        val of = session
        scope.launch {
            val answer = backend.call()
            synchronized(lock) {
                if (of != session) return@launch
                then(answer)
                publish()
            }
        }
    }

    private fun say(line: String?, danger: Boolean = true, about: String = "") {
        if (line != null) said = said.filter { it.about != about } + E2eeSaid(line, danger, about)
    }

    private fun sayAnswer(answer: E2eeAnswer, about: String = "") = say(backend.answerLine(answer), about = about)

    private fun onRow(device: String, call: suspend E2eeBackend.() -> E2eeAnswer, then: (E2eeAnswer) -> Unit): Unit =
        synchronized(lock) {
            if (!running.add(device)) return
            publish()
            tap(call) {
                running.remove(device)
                then(it)
            }
        }

    /** "Answer" on a waiting device's row. */
    fun answer(device: String) {
        synchronized(lock) { asked.add(device) }
        onRow(device, { ask(device) }) {
            if (it != E2eeAnswer.Taken) {
                asked.remove(device)
                sayAnswer(it, device)
            }
        }
    }

    fun sendOlder(device: String) = onRow(device, { sendOlder(device) }) { if (it != E2eeAnswer.Taken) sayAnswer(it, device) }

    /** Removes a listed device that has no session left. */
    fun remove(device: String) = onRow(device, { no(device) }) { answer ->
        when (answer) {
            E2eeAnswer.Taken -> say(words.removedDevice, danger = false, about = device)
            E2eeAnswer.StillMoving -> say(stillMoving(device), about = device)
            E2eeAnswer.SessionOnly -> sayAnswer(E2eeAnswer.Failed, device)
            else -> sayAnswer(answer, device)
        }
    }

    fun retry() = backend.retry()

    fun olderSeen(): Unit = synchronized(lock) {
        if (olderClosed) return
        olderClosed = true
        publish()
        tap({ olderSeen() }) { if (it != E2eeAnswer.Taken && it != E2eeAnswer.Stale) olderClosed = false }
    }

    fun way(way: E2eeWay): Unit = synchronized(lock) {
        val view = view ?: return
        if (own != null) return
        when (way) {
            E2eeWay.UseRecoveryKey -> show(E2eeDialog.Recover())
            E2eeWay.StartOver -> startOver(view)
            E2eeWay.ThatWasMe -> onRow("", { thatWasMe() }) { if (it != E2eeAnswer.Taken) sayAnswer(it) }
            E2eeWay.UseServerDevices -> view.doubt?.let {
                show(
                    E2eeDialog.ServerDevices(
                        choices(view, withThis = true),
                        doubt = it,
                        rest = backend.pressGuardMs(),
                    ),
                )
            }
            E2eeWay.SetUpAgain -> view.waysOut.filterIsInstance<E2eeWayOut.SetUpAgain>().firstOrNull()?.let {
                show(E2eeDialog.SetUp(it.deletesKeys))
            }
        }
        publish()
    }

    private fun show(dialog: E2eeDialog): Own = Own(++ids, dialog).also { own = it }

    private fun drop() {
        discard(byItself = true)
    }

    /**
     * The dialog goes, and with it a key that was not sent, which core drops too. [byItself]: not
     * the person's doing, so a key that may have been written down is said not to count.
     */
    private fun discard(byItself: Boolean) {
        when (val dialog = own?.dialog) {
            is E2eeDialog.KeyShown -> cancelDraft(dialog.draft, byItself, unsent = true)
            is E2eeDialog.KeyCheck -> cancelDraft(dialog.shown.draft, byItself, unsent = !dialog.busy)
            else -> Unit
        }
        own = null
        held?.fill('\u0000')
        held = null
    }

    /** Cancel, Back or the scrim. A start over that was sent can't be taken back. */
    fun close(): Unit = synchronized(lock) {
        val dialog = own?.dialog
        if (((dialog as? E2eeDialog.StartOver)?.stage as? E2eeStartStage.Password)?.busy == true) return
        discard(byItself = false)
        publish()
    }

    /** The page was left, not by the dialog's own buttons. */
    fun leave(): Unit = synchronized(lock) {
        val dialog = own?.dialog
        if (((dialog as? E2eeDialog.StartOver)?.stage as? E2eeStartStage.Password)?.busy == true) return
        drop()
        publish()
    }

    /**
     * The page went off screen without being left: no key stays behind, new, typed, being checked
     * or held for the choice. How a check under way goes is still said. A screen that is only
     * built anew ([recreating]) keeps a new key, which can't be had again; what was typed goes
     * with the old screen.
     */
    fun hide(recreating: Boolean = false): Unit = synchronized(lock) {
        when (own?.dialog) {
            is E2eeDialog.Recover, is E2eeDialog.Choose -> Unit
            E2eeDialog.KeyMaking, is E2eeDialog.KeyShown, is E2eeDialog.KeyCheck -> if (recreating) return
            else -> return
        }
        drop()
        publish()
    }

    // ----- the recovery key ----------------------------------------------------------------------

    private fun keyOf(recovery: E2eeRecovery): String? = when (recovery) {
        is E2eeRecovery.Saving -> recovery.id
        is E2eeRecovery.On -> recovery.id
        else -> null
    }

    private fun olderFirst(view: E2eeView) = view.older == E2eeOlder.NeedsRecoveryKey

    /**
     * [unsent]: the key was never sent, so it does not count whatever core answers; core may
     * have dropped it already.
     */
    private fun cancelDraft(draft: Long, byItself: Boolean, unsent: Boolean) {
        val answer = backend.recoveryCancel(draft)
        when {
            answer == E2eeAnswer.Underway -> say(words.recoverySent, about = RECOVERY)
            // No such draft after a send: the confirm under way says how it went.
            byItself && (unsent || answer == E2eeAnswer.Taken) -> say(words.recoveryNotTurnedOn, about = RECOVERY)
        }
    }

    fun recovery(action: E2eeRecoveryAction): Unit = synchronized(lock) {
        val view = view ?: return
        if (own != null) return
        when (action) {
            E2eeRecoveryAction.Make, E2eeRecoveryAction.MakeNew -> {
                val replaces = keyOf(view.recovery) != null
                if (replaces || olderFirst(view)) {
                    show(E2eeDialog.KeyWarning(replaces, olderFirst(view)))
                    publish()
                } else {
                    requestKey(show(E2eeDialog.KeyMaking))
                }
            }
            E2eeRecoveryAction.Later -> onRow(LATER, { recoveryLater() }) {
                if (it != E2eeAnswer.Taken) sayAnswer(it, RECOVERY)
            }
            E2eeRecoveryAction.AddOlder -> keyOf(view.recovery)?.let(::sendOlder)
            E2eeRecoveryAction.Remove -> keyOf(view.recovery)?.let {
                show(E2eeDialog.KeyRemove(it, olderFirst(view), rest = backend.pressGuardMs()))
                publish()
            }
        }
    }

    /** "Make" on the warning. */
    fun makeKey(): Unit = synchronized(lock) {
        val open = own ?: return
        if (open.dialog !is E2eeDialog.KeyWarning) return
        open.dialog = E2eeDialog.KeyMaking
        requestKey(open)
    }

    private fun requestKey(open: Own) {
        publish()
        val of = session
        scope.launch {
            val made = backend.recoveryMake()
            synchronized(lock) {
                // Nobody will see a key whose dialog is gone: core drops it too.
                val waits = of == session && own === open
                when (made) {
                    is RecoveryMade.Shown -> if (waits) {
                        open.dialog = E2eeDialog.KeyShown(made.draft, made.key, made.replaces, rest = backend.pressGuardMs())
                    } else {
                        backend.recoveryCancel(made.draft)
                    }
                    is RecoveryMade.No -> if (waits) {
                        open.dialog = E2eeDialog.KeyFailed(failed(made.answer))
                    } else if (of == session) {
                        say(failed(made.answer), about = RECOVERY)
                    }
                }
                if (of == session) publish()
            }
        }
    }

    /** "I wrote it down". */
    fun wroteKey(): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.KeyShown ?: return
        open.dialog = E2eeDialog.KeyCheck(dialog)
        publish()
    }

    fun backToKey(): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.KeyCheck ?: return
        if (dialog.busy) return
        open.dialog = dialog.shown
        publish()
    }

    fun confirmKey(lastGroups: String): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.KeyCheck ?: return
        if (dialog.busy || lastGroups.isBlank()) return
        val draft = dialog.shown.draft
        open.dialog = dialog.copy(line = null, busy = true)
        publish()
        tap({ recoveryConfirm(draft, lastGroups) }) { confirmed(open, dialog, it) }
    }

    private fun confirmed(open: Own, dialog: E2eeDialog.KeyCheck, answer: E2eeAnswer) {
        if (own !== open) {
            // Its dialog went while this ran, and the draft was canceled: only news is said. The
            // key may be on all the same.
            when (answer) {
                E2eeAnswer.Stale, E2eeAnswer.Mismatch -> Unit
                E2eeAnswer.Taken, E2eeAnswer.Underway -> say(words.recoverySent, about = RECOVERY)
                else -> sayAnswer(answer, RECOVERY_ANSWER)
            }
            return
        }
        when (answer) {
            // Nothing is left to cancel.
            E2eeAnswer.Taken -> own = null
            E2eeAnswer.Underway -> open.dialog = E2eeDialog.KeySent
            E2eeAnswer.Stale -> {
                own = null
                sayAnswer(answer, RECOVERY_ANSWER)
                say(words.recoveryNotTurnedOn, about = RECOVERY)
            }
            else -> {
                open.dialog = dialog.copy(line = backend.answerLine(answer), busy = false)
                // The view came ahead of the answer.
                reread()
                if (own !== open) sayAnswer(answer, RECOVERY_ANSWER)
            }
        }
    }

    fun removeKey(): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.KeyRemove ?: return
        if (dialog.busy) return
        open.dialog = dialog.copy(line = null, busy = true)
        publish()
        tap({ recoveryRemove(dialog.id) }) { answer ->
            if (own !== open) {
                if (answer != E2eeAnswer.Taken) sayAnswer(answer, RECOVERY_ANSWER)
                return@tap
            }
            if (answer == E2eeAnswer.Taken) {
                own = null
                return@tap
            }
            open.dialog = dialog.copy(line = backend.answerLine(answer), busy = false)
            reread()
            if (own !== open) sayAnswer(answer, RECOVERY_ANSWER)
        }
    }

    private fun recoveryBlock(view: E2eeView): E2eeRecoveryBlock? {
        val recovery = view.recovery
        var offer = false
        val line = when (recovery) {
            E2eeRecovery.Unavailable -> return null
            is E2eeRecovery.None -> words.recoveryWhat.also { offer = recovery.offer }
            E2eeRecovery.TurningOn -> words.recoveryTurningOn
            is E2eeRecovery.Saving -> words.recoverySaving
            is E2eeRecovery.On -> when (recovery.older) {
                E2eeRecoveryOlder.ALL -> words.recoveryOn
                E2eeRecoveryOlder.SOME_MISSING -> words.recoverySomeMissing
                E2eeRecoveryOlder.UNKNOWN -> words.haveRecoveryKey
            }
        }
        val buttons = mutableListOf<E2eeRecoveryButton>()
        fun add(action: E2eeRecoveryAction, label: String, busy: Boolean = false) {
            buttons.add(E2eeRecoveryButton(action, label, busy))
        }
        if (recovery is E2eeRecovery.None) {
            add(E2eeRecoveryAction.Make, words.recoveryMake)
            if (offer) add(E2eeRecoveryAction.Later, words.later, busy = LATER in running)
        }
        if (recovery is E2eeRecovery.On && recovery.canAddOlder) {
            add(E2eeRecoveryAction.AddOlder, words.recoveryAddOlder, busy = recovery.id in running)
        }
        if (keyOf(recovery) != null) {
            add(E2eeRecoveryAction.MakeNew, words.recoveryMakeNew)
            add(E2eeRecoveryAction.Remove, words.removeRecoveryKey)
        }
        return E2eeRecoveryBlock(line, words.lossWarning.takeIf { offer }, buttons)
    }

    // ----- signing this device out ---------------------------------------------------------------

    override fun asks(): Boolean =
        !backend.signedOut() && (synchronized(lock) { view }?.phase.let { it != null && it != E2eePhase.Off } ||
            backend.view().phase != E2eePhase.Off)

    override suspend fun signOut(choice: E2eeSignOut) = backend.signOut(choice)

    override fun over() = backend.signedOut()

    override fun question(answer: E2eeAnswer): SignOutPhase.Keys {
        val read = backend.view()
        val warning = when (answer) {
            // A stopped device may hold the only keys, whatever its list says.
            E2eeAnswer.LastDevice -> when (read.phase) {
                E2eePhase.Stopped(E2eeStopped.STARTED_OVER), E2eePhase.Stopped(E2eeStopped.FORKED) -> words.mayHoldOnlyKeys
                else -> words.lastDeviceWarning
            }
            E2eeAnswer.SendingHistory -> words.olderStillSending
            else -> null
        }
        val notReady = answer == E2eeAnswer.LastDevice &&
            (read.recovery == E2eeRecovery.TurningOn || read.recovery is E2eeRecovery.Saving)
        return SignOutPhase.Keys(
            warning = warning,
            notReady = words.recoveryNotReady.takeIf { notReady },
            line = if (warning == null) backend.answerLine(answer) else null,
            keep = words.signOutKeep,
            delete = words.signOutDelete,
            cancel = words.cancel,
            rest = backend.pressGuardMs(),
        )
    }

    override fun failed(asked: SignOutPhase.Keys, choice: E2eeSignOut) = asked.copy(
        busy = null,
        // Nothing is said to be deleted before core says it is.
        line = if (choice == E2eeSignOut.DELETE) words.keysNotDeleted else backend.answerLine(E2eeAnswer.Failed),
    )

    override fun deleting(tryAgain: Boolean) =
        SignOutPhase.Deleting(words.keysBeingDeleted, words.tryAgain.takeIf { tryAgain })

    override fun kept() = SignOutPhase.Said(words.keysKept, words.done)

    override fun notDeleted() = SignOutPhase.Said(words.keysNotDeleted, words.done)

    private fun startOver(view: E2eeView) {
        val notMe = view.phase == E2eePhase.Stopped(E2eeStopped.STARTED_OVER)
        val opened = show(E2eeDialog.StartOver(E2eeStartStage.Checking, notMe))
        tap({ startOver(null) }) { answer ->
            // Closed meanwhile: whether a password is needed is no news.
            if (own !== opened) return@tap
            val stage = when (answer) {
                is E2eeAnswer.NeedsProof -> E2eeStartStage.Password(lost(answer.warn))
                E2eeAnswer.StartOverInBrowser -> E2eeStartStage.Browser
                E2eeAnswer.Taken, E2eeAnswer.Stale -> null
                else -> E2eeStartStage.Failed(failed(answer))
            }
            if (stage == null) {
                drop()
                if (answer == E2eeAnswer.Stale) sayAnswer(answer)
            } else {
                opened.dialog = E2eeDialog.StartOver(stage, notMe)
            }
        }
    }

    private fun lost(warn: Boolean): String? = when {
        !warn -> null
        view?.waysOut?.contains(E2eeWayOut.UseRecoveryKey) == true -> words.recoveryLostToo
        else -> words.cantBeBroughtBack
    }

    private fun failed(answer: E2eeAnswer): String =
        backend.answerLine(answer) ?: backend.answerLine(E2eeAnswer.Failed).orEmpty()

    /** True: taken, and the field is emptied. */
    fun submitPassword(password: String): Boolean = synchronized(lock) {
        val open = own ?: return false
        val dialog = open.dialog as? E2eeDialog.StartOver ?: return false
        val stage = dialog.stage as? E2eeStartStage.Password ?: return false
        if (stage.busy || password.isEmpty()) return false
        open.dialog = dialog.copy(stage = stage.copy(busy = true, line = null))
        publish()
        tap({ startOver(password) }) { answer ->
            if (own !== open) return@tap sayAnswer(answer)
            when (answer) {
                E2eeAnswer.Taken -> drop()
                E2eeAnswer.Stale -> {
                    drop()
                    sayAnswer(answer)
                }
                else -> open.dialog = dialog.copy(stage = stage.copy(busy = false, line = failed(answer)))
            }
        }
        return true
    }

    /** True: the key was handed on, and the field is emptied; false: it stays, to be mended. */
    fun submitKey(typed: String): Boolean = synchronized(lock) {
        val open = own ?: return false
        val dialog = open.dialog as? E2eeDialog.Recover ?: return false
        if (dialog.busy || typed.isBlank()) return false
        if (backend.isTypo(typed)) {
            open.dialog = E2eeDialog.Recover(line = words.recoveryTypo)
            publish()
            return false
        }
        recover(open, typed, null)
        return true
    }

    private fun recover(open: Own, typed: String, remove: String?) {
        open.dialog = E2eeDialog.Recover(busy = true)
        publish()
        tap({ recover(typed, remove) }) { answer ->
            if (own !== open) {
                if (answer != E2eeAnswer.Taken) sayAnswer(answer)
                return@tap
            }
            when (answer) {
                E2eeAnswer.Taken -> drop()
                E2eeAnswer.Full -> {
                    held = typed.toCharArray()
                    open.dialog = E2eeDialog.Choose(view?.let { choices(it, withThis = false) }.orEmpty())
                }
                else -> open.dialog = E2eeDialog.Recover(line = backend.answerLine(answer))
            }
        }
    }

    fun choose(device: String): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.Choose ?: return
        if (dialog.devices.none { it.id == device && it.pickable }) return
        open.dialog = dialog.copy(selected = device)
        publish()
    }

    fun removeAndRecover(): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.Choose ?: return
        val device = dialog.selected ?: return
        if (dialog.devices.none { it.id == device && it.pickable }) return
        val key = held ?: return
        val typed = String(key)
        key.fill('\u0000')
        held = null
        recover(open, typed, device)
    }

    fun setUpAgain(): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.SetUp ?: return
        if (dialog.busy) return
        open.dialog = dialog.copy(busy = true, line = null)
        publish()
        tap({ setUpAgain() }) { answer ->
            if (own !== open) {
                if (answer != E2eeAnswer.Taken) sayAnswer(answer)
                return@tap
            }
            when (answer) {
                E2eeAnswer.Taken -> drop()
                E2eeAnswer.Stale -> {
                    drop()
                    sayAnswer(answer)
                }
                else -> open.dialog = dialog.copy(busy = false, line = backend.answerLine(answer))
            }
        }
    }

    /** [doubt] is the one the pressed button was drawn with. */
    fun useServerDevices(doubt: String): Unit = synchronized(lock) {
        val open = own ?: return
        val dialog = open.dialog as? E2eeDialog.ServerDevices ?: return
        if (dialog.busy) return
        open.dialog = dialog.copy(busy = true, line = null)
        publish()
        tap({ useServerDevices(doubt) }) { answer ->
            if (own !== open) {
                if (answer != E2eeAnswer.Taken) sayAnswer(answer)
                return@tap
            }
            if (answer == E2eeAnswer.Taken) {
                drop()
                return@tap
            }
            // Whatever went wrong, the next press goes by the list as it is now.
            val read = backend.view()
            view = read
            val now = read.doubt
            if (now != null) {
                open.dialog = dialog.copy(
                    devices = choices(read, withThis = true),
                    doubt = now,
                    busy = false,
                    line = backend.answerLine(answer),
                )
            } else {
                drop()
                sayAnswer(answer)
            }
        }
    }

    // ----- the question --------------------------------------------------------------------------

    fun setOlder(on: Boolean): Unit = synchronized(lock) {
        older = on
        publish()
    }

    fun yes(device: String, revision: Long): Unit = synchronized(lock) {
        val question = view?.question ?: return
        if (pressed?.first == device || question.busy != null) return
        if (question.device != device || question.revision.toLong() != revision) return
        val with = older && question.olderLabel != null
        onQuestion(device, E2eeBusy.YES) { yes(device, revision, with) }
    }

    fun no(device: String): Unit = synchronized(lock) {
        val question = view?.question ?: return
        if (pressed?.first == device || question.busy != null || question.device != device) return
        onQuestion(device, E2eeBusy.NO) { no(device) }
    }

    private fun onQuestion(device: String, button: E2eeBusy, call: suspend E2eeBackend.() -> E2eeAnswer) {
        val mine = device to button
        pressed = mine
        closedQuestions.remove(device)
        publish()
        tap(call) { answer ->
            if (pressed == mine) pressed = null
            // The question says its own errors; one closed or replaced meanwhile is said here.
            // Core answers this before it closes the question, so the view may still show it.
            if (answer != E2eeAnswer.Taken && answer != E2eeAnswer.Stale &&
                (device in closedQuestions || reread().question?.device != device)
            ) {
                sayAnswer(answer, device)
            }
        }
    }

    fun closeQuestion(device: String, revision: Long): Unit = synchronized(lock) {
        closedQuestions.add(device)
        asked.remove(device)
        publish()
        tap({ closeQuestion(device, revision) }) {}
    }

    // ----- notices -------------------------------------------------------------------------------

    /** A notice was closed, followed or has been read long enough. */
    fun dismiss(key: String): Unit = synchronized(lock) {
        if (!told.add(key)) return
        publish()
        tap({ dismiss(key) }) {}
    }

    fun closeSaid(line: E2eeSaid): Unit = synchronized(lock) {
        said = said - line
        publish()
    }

    // ----- signing sessions out ------------------------------------------------------------------

    private fun apps(view: E2eeView): List<E2eeDevice> =
        view.devices.filter { it.role == E2eeRole.APP && !it.thisDevice }

    override fun deviceOf(sessionId: String): String? =
        synchronized(lock) { view?.let(::apps)?.firstOrNull { it.sessionId == sessionId }?.id }

    override fun others(): List<String> = synchronized(lock) { view?.let(::apps)?.map { it.id }.orEmpty() }

    override suspend fun take(device: String) = backend.no(device)

    override fun refetchSessions() = backend.refetchSessions()

    override fun line(answer: E2eeAnswer) = backend.answerLine(answer)

    override fun stillMoving(device: String): String = synchronized(lock) {
        view?.devices?.firstOrNull { it.id == device }?.note ?: words.olderMoving
    }

    override fun signedOutStillListed(name: String) = backend.signedOutStillListed(name)

    override val someStillListed: String get() = words.signedOutSomeListed

    // ----- publishing ----------------------------------------------------------------------------

    private companion object {
        /** What [said] lines and [running] taps of the recovery key go by. */
        const val RECOVERY = "recovery"
        const val RECOVERY_ANSWER = "recovery-answer"
        const val LATER = "recovery-later"
    }

    private fun choices(view: E2eeView, withThis: Boolean): List<E2eeDeviceChoice> =
        view.devices.filter { it.role == E2eeRole.APP && (withThis || !it.thisDevice) }.map {
            // Core keeps an entry that older messages are still to be moved from, and says so.
            val kept = !withThis && (it.note == words.olderMoving || it.note == words.olderMoveWaits)
            E2eeDeviceChoice(
                note = it.note.takeUnless { withThis },
                pickable = !kept,
                id = it.id,
                name = it.name,
                detail = it.lastUsedAtMs?.let { at -> "Active ${distanceAgo(now(), at.toLong())}" },
                thisDevice = it.thisDevice,
            )
        }

    private fun mine(device: String): E2eeBusy? = pressed?.takeIf { it.first == device }?.second

    private fun publish() {
        val view = view
        if (view == null || view.phase == E2eePhase.Off) {
            state.value = E2eeUi(said = said)
            return
        }
        val question = view.question
        state.value = E2eeUi(
            section = section(view),
            asking = question?.let {
                E2eeAsking(
                    device = it.device,
                    revision = it.revision.toLong(),
                    title = it.title,
                    name = it.name,
                    signedIn = it.signedIn,
                    phone = it.phone,
                    warning = it.warning,
                    olderLabel = it.olderLabel,
                    olderHint = it.olderHint,
                    older = older,
                    yes = it.yes,
                    no = it.no,
                    done = it.done,
                    note = it.note,
                    noteWarning = it.step == E2eeStep.ASK,
                    error = it.error,
                    // Busy from the press on, before core's view says so.
                    saying = (it.busy ?: mine(it.device)) == E2eeBusy.YES,
                    refusing = (it.busy ?: mine(it.device)) == E2eeBusy.NO,
                )
            },
            asked = question != null && question.device in asked,
            notices = view.notices.filter { it.key !in told }.map { E2eeNoticeItem(it.key, it.text, it.action, it.danger) },
            said = said,
            guardMs = backend.pressGuardMs(),
        )
    }

    private fun section(view: E2eeView): E2eeSection {
        val listed = view.phase == E2eePhase.Listed
        val rows = apps(view).map { device ->
            E2eeDeviceRow(
                id = device.id,
                sessionId = device.sessionId,
                listed = true,
                note = device.note,
                older = when {
                    !listed -> null
                    device.sendingOlder -> E2eeSendOlder(words.sendingOlder, device.name, sending = true)
                    device.canSendOlder -> E2eeSendOlder(words.sendOlder, device.name, sending = false)
                    else -> null
                },
                busy = device.removing || device.id in running,
                removing = device.removing,
            )
        }
        val waiting = view.waiting.filter { entry -> rows.none { it.id == entry.id } }.map {
            E2eeDeviceRow(it.id, it.sessionId, listed = false, waiting = true, busy = it.id in running)
        }
        val line = view.line
        return E2eeSection(
            text = text,
            reads = listed,
            state = when {
                line != null -> E2eeStateLine(line, warning = view.phase != E2eePhase.Waiting)
                listed && E2eeWayOut.UseServerDevices in view.waysOut -> E2eeStateLine(words.disagree, warning = true)
                else -> null
            },
            older = view.older?.takeUnless { olderClosed }?.let(::olderLine),
            retry = view.canRetry,
            ways = view.waysOut.map {
                way(it, view).let { button ->
                    // "That was me" has no dialog: its button shows the tap under way.
                    if (button.way == E2eeWay.ThatWasMe) button.copy(busy = "" in running) else button
                }
            },
            devices = rows + waiting,
            dialog = own?.dialog,
            recovery = recoveryBlock(view),
            answerFor = backend::answerFor,
            sendOlderTo = backend::sendOlderTo,
            sendingOlderTo = backend::sendingOlderTo,
        )
    }

    private fun olderLine(older: E2eeOlder) = when (older) {
        E2eeOlder.NeedsRecoveryKey -> E2eeOlderLine(words.olderTypeAgain, closable = false)
        E2eeOlder.ComingBack -> E2eeOlderLine(words.olderComing, closable = false)
        E2eeOlder.Moving -> E2eeOlderLine(words.olderMoving, closable = false)
        is E2eeOlder.Back -> E2eeOlderLine(
            if (older.someMissing) "${words.olderBack} ${words.olderSomeMissing}" else words.olderBack,
            closable = true,
        )
    }

    private fun way(way: E2eeWayOut, view: E2eeView): E2eeWayButton = when (way) {
        E2eeWayOut.UseRecoveryKey -> E2eeWayButton(E2eeWay.UseRecoveryKey, words.recoveryUse)
        E2eeWayOut.StartOver -> E2eeWayButton(
            E2eeWay.StartOver,
            when {
                view.phase == E2eePhase.Stopped(E2eeStopped.STARTED_OVER) -> words.wasntMe
                // The only way out of the wait, as the web words it.
                view.phase == E2eePhase.Waiting && view.waysOut.size == 1 -> words.noDevices
                else -> words.startOver
            },
        )
        E2eeWayOut.ThatWasMe -> E2eeWayButton(E2eeWay.ThatWasMe, words.thatWasMe)
        E2eeWayOut.UseServerDevices -> E2eeWayButton(E2eeWay.UseServerDevices, words.useServerDevices)
        is E2eeWayOut.SetUpAgain -> E2eeWayButton(E2eeWay.SetUpAgain, words.setUpAgain)
    }
}

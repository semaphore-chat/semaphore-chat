// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.CustomLinkCardState
import app.semaphorechat.android.screens.CustomLinkModel
import app.semaphorechat.android.screens.CustomLinkWords
import app.semaphorechat.android.screens.LinkNameSheet
import app.semaphorechat.android.screens.LinkTurnOffQuestion
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.CoreException
import uniffi.semaphore.CustomLinkView
import uniffi.semaphore.LoadState
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** Core's words for the card: the screen's, and the ones the store puts in the model. */
data class CustomLinkTexts(
    val words: CustomLinkWords,
    val saved: String,
    val turnedOff: String,
    val taken: String,
    val takenCode: String,
    val saveFailed: String,
    val turnOffFailed: String,
)

/** Core's custom link for a community, and whether a save of it is still running. */
data class CustomLinkRead(val view: CustomLinkView, val saving: Boolean = false)

/** The calls the custom link card makes on core; a fake in the unit tests. */
interface CustomLinkBackend {
    fun texts(): CustomLinkTexts
    fun rights(communityId: String): CommunityRights?
    fun read(communityId: String): CustomLinkRead
    /** The full link for [name], or null while the server address isn't known. */
    fun link(name: String): String?
    fun note(allowsSignUp: Boolean): String
    fun joined(uses: UInt): String
    /** What is wrong with a lower-case name, in words; null if it may be used. */
    fun problem(name: String): String?
    fun changeWarning(old: String): String
    fun turnOffText(name: String): String
    suspend fun set(communityId: String, name: String)
    suspend fun remove(communityId: String)
}

/** [CustomLinkBackend] over core. */
class CoreCustomLink(private val core: SemaphoreCoreInterface) : CustomLinkBackend {
    override fun texts(): CustomLinkTexts {
        val w = uniffi.semaphore.customLinkWords()
        return CustomLinkTexts(
            words = CustomLinkWords(
                title = w.title,
                loading = w.loading,
                loadFailed = w.loadFailed,
                set = w.set,
                changeTitle = w.changeTitle,
                field = w.field,
                example = w.example,
                helper = w.helper,
                save = w.save,
                copy = w.copy,
                turnOffTitle = w.turnOffTitle,
                turnOff = w.turnOff,
            ),
            saved = w.saved,
            turnedOff = w.turnedOff,
            taken = w.taken,
            takenCode = w.takenCode,
            saveFailed = w.saveFailed,
            turnOffFailed = w.turnOffFailed,
        )
    }

    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))

    override fun read(communityId: String): CustomLinkRead {
        val invites = core.communityInvites(communityId)
        return CustomLinkRead(
            invites.custom,
            saving = invites.op.actions.any { it.action.kind == AdminActionKind.SET_CUSTOM_LINK && it.busy },
        )
    }

    override fun link(name: String) = core.inviteLink(name)

    override fun note(allowsSignUp: Boolean): String {
        val server = core.serverInfo()
        return uniffi.semaphore.customLinkCardNote(
            allowsSignUp,
            server?.registration ?: RegistrationMode.INVITE_ONLY,
            server?.provider != null,
        )
    }

    override fun joined(uses: UInt) = uniffi.semaphore.customLinkJoined(uses)
    override fun problem(name: String) = uniffi.semaphore.customLinkProblem(name)?.let { uniffi.semaphore.customLinkProblemText(it) }
    override fun changeWarning(old: String) = uniffi.semaphore.customLinkChangeWarning(old)
    override fun turnOffText(name: String) = uniffi.semaphore.customLinkTurnOffText(name)
    override suspend fun set(communityId: String, name: String) = core.setCustomLink(communityId, name)
    override suspend fun remove(communityId: String) = core.removeCustomLink(communityId)
}

/** What the card holds; [notice] is a done change to say once, while the page is there to say it. */
data class CustomLinkState(val model: CustomLinkModel, val notice: String? = null)

/**
 * One community's custom link card: what core says of the link, the set-or-change sheet and the
 * turn-off question. [CoreStore] keeps it while the community's settings are open, so it outlives
 * a layout change or a recreated activity. An answer lands only in the opening that asked.
 */
class CustomLinkStore(
    val communityId: String,
    private val backend: CustomLinkBackend,
    private val scope: CoroutineScope,
) {
    private class Sheet(val openedWith: String) {
        var typed = openedWith
        var pressed = false
        var taken = false
        var failed = false
        var sending = false
    }

    private class TurnOff(val name: String) {
        var busy = false
        var failed = false
    }

    private val texts = backend.texts()
    private val lock = Any()
    private var watched = false
    private var rights: CommunityRights? = null
    private var read: CustomLinkRead? = null
    private var note = ""
    private var sheet: Sheet? = null
    private var turnOff: TurnOff? = null
    private var notice: String? = null
    private val state = MutableStateFlow(CustomLinkState(CustomLinkModel(texts.words)))

    val model: StateFlow<CustomLinkState> = state

    /** The page is on screen: read now and on every burst. An earlier visit's notice goes. */
    fun open() {
        synchronized(lock) {
            watched = true
            notice = null
        }
        read()
    }

    fun hide() = synchronized(lock) { watched = false }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.CommunityPermissions && it.communityId == communityId) ||
                (it is ViewKey.Invites && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    fun read() {
        synchronized(lock) {
            if (!watched) return
            rights = backend.rights(communityId)
            // The server refuses the read without CREATE_INVITE.
            read = if (rights?.createInvite == true) backend.read(communityId) else null
            note = read?.let { backend.note(it.view.allowsSignUp) }.orEmpty()
            // A right lost while a dialog is open closes it; rights not read yet don't.
            if (rights != null && !mayEdit()) {
                sheet = null
                turnOff = null
            }
            publish()
        }
    }

    fun edit() = synchronized(lock) {
        if (!mayEdit()) return@synchronized
        sheet = Sheet(read?.view?.name.orEmpty())
        publish()
    }

    fun type(text: String) = synchronized(lock) {
        val open = sheet ?: return@synchronized
        // The answer on its way is about the name that was sent.
        if (open.sending) return@synchronized
        open.typed = text.lowercase()
        open.taken = false
        open.failed = false
        publish()
    }

    /** Refused while a save is on its way, so the answer has somewhere to land. */
    fun closeSheet() = synchronized(lock) {
        if (sheet?.sending == true) return@synchronized
        sheet = null
        publish()
    }

    fun save() {
        val sent: Sheet
        val name: String
        synchronized(lock) {
            val open = sheet ?: return
            name = open.typed.trim()
            if (!mayEdit() || open.sending || read?.saving == true || name == open.openedWith) return
            open.pressed = true
            open.failed = false
            open.sending = backend.problem(name) == null
            publish()
            if (!open.sending) return
            sent = open
        }
        scope.launch {
            val failure = try {
                backend.set(communityId, name)
                null
            } catch (failure: CoreException) {
                failure
            }
            synchronized(lock) {
                if (sheet !== sent) return@synchronized
                sent.sending = false
                if (failure == null) {
                    sheet = null
                    notice = texts.saved
                } else {
                    val code = (failure as? CoreException.Refused)?.code ?: (failure as? CoreException.Server)?.code
                    sent.taken = code == texts.takenCode
                    sent.failed = !sent.taken
                }
                publish()
            }
            read()
        }
    }

    fun askTurnOff() = synchronized(lock) {
        val name = read?.view?.name ?: return@synchronized
        if (!mayEdit()) return@synchronized
        turnOff = TurnOff(name)
        publish()
    }

    fun cancelTurnOff() = synchronized(lock) {
        if (turnOff?.busy == true) return@synchronized
        turnOff = null
        publish()
    }

    fun confirmTurnOff() {
        val sent: TurnOff
        synchronized(lock) {
            val open = turnOff ?: return
            if (!mayEdit() || open.busy) return
            open.busy = true
            open.failed = false
            publish()
            sent = open
        }
        scope.launch {
            val done = try {
                backend.remove(communityId)
                true
            } catch (_: CoreException) {
                false
            }
            synchronized(lock) {
                if (turnOff !== sent) return@synchronized
                sent.busy = false
                if (done) {
                    turnOff = null
                    notice = texts.turnedOff
                } else {
                    sent.failed = true
                }
                publish()
            }
            read()
        }
    }

    fun noticeShown() = synchronized(lock) {
        notice = null
        publish()
    }

    private fun mayEdit() = rights?.let { it.createInvite && it.updateCommunity } == true

    private fun card(): CustomLinkCardState {
        val current = read ?: return CustomLinkCardState.Hidden
        val view = current.view
        if (view.name == null) {
            if (view.state is LoadState.Failed) return CustomLinkCardState.Failed
            if (view.state !is LoadState.Ready) return CustomLinkCardState.Loading
        }
        val name = view.name
        if (!view.supported || (name == null && !mayEdit())) return CustomLinkCardState.Hidden
        return CustomLinkCardState.Shown(name, view.link, backend.joined(view.uses), note, mayEdit())
    }

    private fun sheetModel(open: Sheet): LinkNameSheet {
        val name = open.typed.trim()
        return LinkNameSheet(
            changing = open.openedWith.isNotEmpty(),
            name = open.typed,
            preview = backend.link(name.ifEmpty { texts.words.example }).orEmpty(),
            error = when {
                open.taken -> texts.taken
                open.pressed -> backend.problem(name)
                else -> null
            },
            warning = open.openedWith.takeIf { it.isNotEmpty() }?.let(backend::changeWarning),
            failed = texts.saveFailed.takeIf { open.failed },
            // An earlier opening's save may still be running.
            saving = open.sending || read?.saving == true,
            sending = open.sending,
            canSave = name != open.openedWith,
        )
    }

    private fun publish() {
        state.value = CustomLinkState(
            CustomLinkModel(
                words = texts.words,
                card = card(),
                sheet = sheet?.let(::sheetModel),
                turnOff = turnOff?.let {
                    LinkTurnOffQuestion(backend.turnOffText(it.name), it.busy, texts.turnOffFailed.takeIf { _ -> it.failed })
                },
            ),
            notice,
        )
    }
}

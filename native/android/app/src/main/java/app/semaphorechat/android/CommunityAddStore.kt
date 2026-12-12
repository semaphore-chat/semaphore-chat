// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityAddField
import app.semaphorechat.android.screens.CommunityAddStart
import app.semaphorechat.android.screens.CommunityAddState
import app.semaphorechat.android.screens.CommunityAddText
import app.semaphorechat.android.screens.InviteCheck
import app.semaphorechat.android.screens.JoinOutcome
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.inviteDetails
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CommunityField as CoreCommunityField
import uniffi.semaphore.CoreException
import uniffi.semaphore.InviteJoin
import uniffi.semaphore.InviteLink
import uniffi.semaphore.InvitePreviewView
import uniffi.semaphore.InviteSkipReason
import uniffi.semaphore.LoadState
import uniffi.semaphore.NewCommunity
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** What "Add a community" asks of core; the JVM test fakes it. */
interface CommunityAddBackend {
    /** True or false once the instance's roles are read; null while they load. */
    fun canCreateCommunity(): Boolean?

    /** Core's check of [code]; `ViewKey.InvitePreview(code)` says when to read again. */
    fun invitePreview(code: String): InvitePreviewView

    /** Fetches again what failed to load (an invite's check among them). */
    fun retryFailed()

    /** Creates the community; its id. */
    suspend fun createCommunity(name: String, description: String?): String

    suspend fun acceptInvite(code: String): InviteJoin
}

/** [CommunityAddBackend] over the exported core. */
class CoreCommunityAdd(private val core: SemaphoreCoreInterface) : CommunityAddBackend {
    override fun canCreateCommunity(): Boolean? {
        val view = core.instancePermissions()
        // A failed read hides Create, as the web does without the permission.
        return if (view.state == LoadState.Loading && !view.canCreateCommunity) null else view.canCreateCommunity
    }

    override fun invitePreview(code: String): InvitePreviewView = core.invitePreview(code)

    override fun retryFailed() = core.retryFailed()

    override suspend fun createCommunity(name: String, description: String?): String =
        core.createCommunity(NewCommunity(name, description)).id

    override suspend fun acceptInvite(code: String): InviteJoin = core.acceptInvite(code)
}

/** Core's form rules, as plain functions so a test can run without the library. */
interface CommunityAddRules {
    fun validate(name: String, description: String): Map<CommunityAddField, String>
    fun readInvite(input: String, server: String?): InviteLink
    fun wrongServer(link: String, server: String): String

    /** An invite's expiry, as the details line says it. */
    fun date(epochMs: Long): String

    object Core : CommunityAddRules {
        private val format = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.getDefault())

        override fun validate(name: String, description: String): Map<CommunityAddField, String> =
            uniffi.semaphore.validateCommunity(name, description).associate {
                when (it.field) {
                    CoreCommunityField.NAME -> CommunityAddField.Name
                    CoreCommunityField.DESCRIPTION -> CommunityAddField.Description
                } to it.message
            }

        override fun readInvite(input: String, server: String?): InviteLink = uniffi.semaphore.inviteFromInput(input, server)

        override fun wrongServer(link: String, server: String): String = uniffi.semaphore.inviteWrongServerMessage(link, server)

        override fun date(epochMs: Long): String = format.format(Instant.ofEpochMilli(epochMs).atZone(ZoneId.systemDefault()))
    }
}

/** A failed call's line: core's (the server's words), else [fallback]. */
private fun failureText(failure: CoreException, fallback: String): String =
    (failure as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: fallback

/**
 * "Add a community": the dock's "+", the sheet's foot, the empty state and invite links. Create
 * opens the new community; Join checks the invite, then joins on the press and opens the first
 * community it joined. [state] null is the sheet closed.
 *
 * Core's reads go through [refresh], on [CoreStore]'s collector; a command's result is applied
 * there too ([onCollector]), after the list changes core sent with it.
 */
class CommunityAddStore(
    private val backend: CommunityAddBackend,
    private val scope: CoroutineScope,
    private val rules: CommunityAddRules = CommunityAddRules.Core,
    private val onCollector: (() -> Unit) -> Unit = { it() },
) {
    private val sheet = MutableStateFlow<CommunityAddState?>(null)
    private val canCreateState = MutableStateFlow(false)

    val state: StateFlow<CommunityAddState?> = sheet

    /** The instance lets this account create communities (false while that loads). */
    val canCreate: StateFlow<Boolean> = canCreateState

    /** The server signed in to, which a pasted web link must be from (AppModel sets it). */
    @Volatile
    var server: String? = null

    /** A community was created or joined, or "Open" was pressed on one you're in: open it. */
    @Volatile
    var onOpenCommunity: (String) -> Unit = {}

    private val noticeFlow = MutableSharedFlow<String>(extraBufferCapacity = 8)

    /**
     * A Create or Join that failed after its form left the screen (closed, or Back): its error,
     * for the app's notice, never another form's.
     */
    val notices: SharedFlow<String> = noticeFlow

    /** The newest Create and Join sent: an older one's result is dropped only once a newer one went. */
    private var createSeq = 0L
    private var joinSeq = 0L

    /** An invite link that came while the sheet held work (a request, typed text): shown once it doesn't. */
    @Volatile
    private var queuedInvite: String? = null

    fun open(start: CommunityAddStart) {
        val canCreate = readCanCreate()
        sheet.value = when (start) {
            CommunityAddStart.Choose -> CommunityAddState.Choose(canCreate)
            // Only someone who may: the empty state shows Create only then, but a stale tap stays harmless.
            CommunityAddStart.Create -> if (canCreate) CommunityAddState.Create() else CommunityAddState.Join()
            CommunityAddStart.Join -> CommunityAddState.Join()
        }
    }

    /**
     * An invite link was opened: its check, with Join to press. Not joined by the link itself, and
     * never over a request in flight or a Create form with text: it waits for those.
     */
    fun openInvite(code: String) {
        if (holdsWork(sheet.value)) {
            queuedInvite = code
            return
        }
        queuedInvite = null
        showPreview(CommunityAddState.Preview(code))
    }

    /** The sheet's close (its X, the scrim, Back at its root). A request in flight still lands. */
    fun close() {
        sheet.value = null
        showQueued()
    }

    /**
     * Back inside the sheet: a form to the choice, a check to the field. While a request is in
     * flight, Back closes the sheet instead (the gesture as the X), and the result still lands:
     * it opens the community, or its error is a notice.
     */
    fun back() {
        if (holdsRequest(sheet.value)) {
            close()
            return
        }
        sheet.update { state ->
            when (state) {
                is CommunityAddState.Preview -> CommunityAddState.Join(state.input, canGoBack = state.joinCanGoBack)
                is CommunityAddState.Create, is CommunityAddState.Join ->
                    if (state.canGoBack) CommunityAddState.Choose(canCreateState.value) else state
                else -> state
            }
        }
        showQueued()
    }

    fun chooseCreate() = sheet.update { if (it is CommunityAddState.Choose && it.canCreate) CommunityAddState.Create(canGoBack = true) else it }

    fun chooseJoin() = sheet.update { if (it is CommunityAddState.Choose) CommunityAddState.Join(canGoBack = true) else it }

    // ----- create --------------------------------------------------------------------------------

    /** Create was pressed once: the field errors follow the typing from then on. */
    private var attempted = false

    fun onName(value: String) = editCreate { it.copy(name = value) }

    fun onDescription(value: String) = editCreate { it.copy(description = value) }

    private fun editCreate(change: (CommunityAddState.Create) -> CommunityAddState.Create) = sheet.update { state ->
        if (state !is CommunityAddState.Create || state.busy) return@update state
        val next = change(state).copy(error = null)
        if (attempted) next.copy(errors = rules.validate(next.name, next.description)) else next
    }

    fun create() {
        val form = sheet.value as? CommunityAddState.Create ?: return
        if (form.busy) return
        attempted = true
        val errors = rules.validate(form.name, form.description)
        if (errors.isNotEmpty()) {
            sheet.value = form.copy(errors = errors, error = null)
            return
        }
        val request = ++createSeq
        sheet.value = form.copy(errors = emptyMap(), busy = true, error = null, request = request)
        scope.launch {
            val result = try {
                Result.success(backend.createCommunity(form.name.trim(), form.description.trim().ifEmpty { null }))
            } catch (failure: CoreException) {
                Result.failure(failure)
            }
            onCollector {
                // A newer Create replaced this one's form: its answer is that one's to give.
                if (request != createSeq) return@onCollector
                val own = (sheet.value as? CommunityAddState.Create)?.takeIf { it.request == request }
                result.fold(
                    onSuccess = { id ->
                        attempted = false
                        if (own != null) sheet.value = null
                        onOpenCommunity(id)
                    },
                    onFailure = { failure ->
                        val message = failureText(failure as CoreException, CommunityAddText.CREATE_FAILED)
                        if (own != null) sheet.value = own.copy(busy = false, error = message) else noticeFlow.tryEmit("${CommunityAddText.CREATE_FAILED}: $message")
                    },
                )
                showQueued()
            }
        }
    }

    // ----- join ----------------------------------------------------------------------------------

    fun onInvite(value: String) = sheet.update { if (it is CommunityAddState.Join) it.copy(input = value, error = null) else it }

    /** Continue: the field read as a link or a code, then its check. */
    fun submitInvite() {
        val form = sheet.value as? CommunityAddState.Join ?: return
        when (val link = rules.readInvite(form.input, server)) {
            is InviteLink.Code -> showPreview(CommunityAddState.Preview(link.code, input = form.input, joinCanGoBack = form.canGoBack))
            is InviteLink.WrongServer -> sheet.value = form.copy(error = rules.wrongServer(link.link, link.server))
            InviteLink.NoServer, InviteLink.NotALink -> sheet.value = form.copy(error = CommunityAddText.NOT_A_LINK)
        }
    }

    /** The check failed to load: ask again. */
    fun retry() {
        val preview = sheet.value as? CommunityAddState.Preview ?: return
        backend.retryFailed()
        showPreview(preview.copy(check = InviteCheck.Loading))
    }

    fun join() {
        val preview = sheet.value as? CommunityAddState.Preview ?: return
        if (preview.busy || preview.check !is InviteCheck.Ready || preview.outcome != null) return
        val request = ++joinSeq
        sheet.value = preview.copy(busy = true, error = null, request = request)
        scope.launch {
            val result = try {
                Result.success(backend.acceptInvite(preview.code))
            } catch (failure: CoreException) {
                Result.failure(failure)
            }
            onCollector {
                if (request != joinSeq) return@onCollector
                val own = (sheet.value as? CommunityAddState.Preview)?.takeIf { it.request == request }
                result.fold(
                    onSuccess = { joined -> joined(own, joined) },
                    onFailure = { failure ->
                        val message = failureText(failure as CoreException, CommunityAddText.JOIN_FAILED)
                        if (own != null) sheet.value = own.copy(busy = false, error = message) else noticeFlow.tryEmit("${CommunityAddText.JOIN_FAILED}: $message")
                    },
                )
                showQueued()
            }
        }
    }

    /** A join's answer: [own] is its check still on screen, or null when the sheet moved on. */
    private fun joined(own: CommunityAddState.Preview?, result: InviteJoin) {
        val first = result.joined.firstOrNull()
        if (first != null) {
            if (own != null) sheet.value = null
            onOpenCommunity(first.id)
            return
        }
        val member = result.skipped.firstOrNull { it.reason == InviteSkipReason.ALREADY_MEMBER }
        val refused = result.skipped.firstOrNull()
        val outcome = when {
            member != null -> JoinOutcome.AlreadyMember(member.id, member.name)
            refused?.reason == InviteSkipReason.BANNED -> JoinOutcome.Refused(CommunityAddText.banned(refused.name))
            refused != null -> JoinOutcome.Refused(CommunityAddText.refused(refused.name))
            else -> JoinOutcome.Refused(CommunityAddText.NOTHING_TO_JOIN)
        }
        if (own != null) {
            sheet.value = own.copy(busy = false, outcome = outcome)
        } else {
            noticeFlow.tryEmit(
                when (outcome) {
                    is JoinOutcome.AlreadyMember -> CommunityAddText.alreadyIn(outcome.name)
                    is JoinOutcome.Refused -> outcome.message
                },
            )
        }
    }

    /** "Open" on a community you're already in. */
    fun openCommunity(id: String) {
        sheet.value = null
        onOpenCommunity(id)
        showQueued()
    }

    /** A request in flight, or a Create form with text: a link doesn't replace it. */
    private fun holdsWork(state: CommunityAddState?): Boolean = holdsRequest(state) ||
        (state is CommunityAddState.Create && (state.name.isNotBlank() || state.description.isNotBlank()))

    private fun holdsRequest(state: CommunityAddState?): Boolean =
        (state as? CommunityAddState.Create)?.busy == true || (state as? CommunityAddState.Preview)?.busy == true

    /** The link that waited, now that nothing holds the sheet. */
    private fun showQueued() {
        val code = queuedInvite ?: return
        if (holdsWork(sheet.value)) return
        queuedInvite = null
        showPreview(CommunityAddState.Preview(code))
    }

    /**
     * Shows [preview] with core's check, then reads the check again on the collector: core's answer
     * can be applied between this read and the write, and then no later event says to (#1053).
     */
    private fun showPreview(preview: CommunityAddState.Preview) {
        sheet.value = check(preview)
        onCollector { refreshPreview(force = true) }
    }

    private fun refreshPreview(force: Boolean) {
        val preview = sheet.value as? CommunityAddState.Preview ?: return
        if (!force && preview.check !is InviteCheck.Loading) return
        val checked = check(preview)
        sheet.update { if (it is CommunityAddState.Preview && it.code == preview.code) it.copy(check = checked.check) else it }
    }

    // ----- core's views --------------------------------------------------------------------------

    /**
     * Re-reads what changed (on the collector): the permission to create, and the invite being
     * checked. Signed out, the sheet closes.
     */
    fun refresh(views: Set<ViewKey>, requested: Boolean, signedIn: Boolean) {
        if (!signedIn) {
            canCreateState.value = false
            attempted = false
            queuedInvite = null
            sheet.value = null
            return
        }
        if (requested || ViewKey.InstancePermissions in views || ViewKey.Session in views) {
            val canCreate = readCanCreate()
            sheet.update { if (it is CommunityAddState.Choose) it.copy(canCreate = canCreate) else it }
        }
        val preview = sheet.value as? CommunityAddState.Preview ?: return
        if (requested || ViewKey.InvitePreview(preview.code) in views || preview.check is InviteCheck.Loading) {
            val checked = check(preview)
            sheet.update { if (it is CommunityAddState.Preview && it.code == preview.code) it.copy(check = checked.check) else it }
        }
    }

    private fun readCanCreate(): Boolean = (backend.canCreateCommunity() == true).also { canCreateState.value = it }

    private fun check(preview: CommunityAddState.Preview): CommunityAddState.Preview {
        val view = backend.invitePreview(preview.code)
        val check = when (val state = view.state) {
            LoadState.Loading -> InviteCheck.Loading
            is LoadState.Failed -> InviteCheck.Failed(errorText(state.error.code, state.error.message))
            LoadState.Ready -> view.invite?.let { invite ->
                InviteCheck.Ready(
                    invitedBy = invite.createdBy,
                    details = inviteDetails(invite.uses.toInt(), invite.maxUses?.toInt(), invite.validUntilMs?.let(rules::date)),
                )
            } ?: InviteCheck.Invalid(view.reason?.takeIf { it.isNotBlank() } ?: CommunityAddText.INVALID)
        }
        return preview.copy(check = check)
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationDialogModel
import app.semaphorechat.android.screens.ModerationTarget
import app.semaphorechat.android.screens.ModerationText
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.reasonError
import app.semaphorechat.android.screens.reasonForSend
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.BanDuration
import uniffi.semaphore.BanRequest
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.ModerationTargetView
import uniffi.semaphore.NotAllowed
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.TimeoutRequest
import uniffi.semaphore.ViewKey

/** One member of one community, as moderation names them. */
data class TargetKey(val communityId: String, val userId: String)

/** The calls moderating a member makes on core; a fake in the unit tests. */
interface ModerationBackend {
    fun target(communityId: String, userId: String): Load<ModerationTarget>
    suspend fun kick(communityId: String, userId: String, reason: String?)
    /** [seconds] null: a permanent ban. */
    suspend fun ban(communityId: String, userId: String, seconds: Int?, reason: String?)
    suspend fun timeout(communityId: String, userId: String, seconds: Int, reason: String?)
    suspend fun removeTimeout(communityId: String, userId: String, reason: String?)
    fun timeoutPresets(): List<Int>
    fun banPresets(): List<Int>
    /** A timeout shown here ran out: the server says nothing, so core reads it again. */
    fun timeoutElapsed(communityId: String)
    fun now(): Long = System.currentTimeMillis()
}

/** [ModerationBackend] over core. */
class CoreModeration(private val core: SemaphoreCoreInterface) : ModerationBackend {
    override fun target(communityId: String, userId: String) = moderationTarget(core.moderationTarget(communityId, userId))
    override suspend fun kick(communityId: String, userId: String, reason: String?) = core.kickMember(communityId, userId, reason)
    override suspend fun ban(communityId: String, userId: String, seconds: Int?, reason: String?) = core.banMember(
        communityId,
        userId,
        BanRequest(reason, seconds?.let { BanDuration.Seconds(it.toUInt()) } ?: BanDuration.Permanent),
    )
    override suspend fun timeout(communityId: String, userId: String, seconds: Int, reason: String?) =
        core.timeoutMember(communityId, userId, TimeoutRequest(seconds.toUInt(), reason))
    override suspend fun removeTimeout(communityId: String, userId: String, reason: String?) = core.removeTimeout(communityId, userId, reason)
    override fun timeoutPresets() = core.timeoutPresetsSeconds().map { it.toInt() }
    override fun banPresets() = core.banPresetsSeconds().map { it.toInt() }
    override fun timeoutElapsed(communityId: String) = core.timeoutElapsed(communityId)
}

private fun blocked(reason: NotAllowed?): Blocked? = when (reason) {
    NotAllowed.MISSING -> Blocked.Missing
    NotAllowed.RANK -> Blocked.Rank
    NotAllowed.SELF_TARGET -> Blocked.SelfTarget
    null -> null
}

/** Core's view of one member as the screens name it. */
fun moderationTarget(view: ModerationTargetView): Load<ModerationTarget> = when (val load = view.state) {
    LoadState.Ready -> Load.Ready(
        ModerationTarget(
            canKick = view.canKick,
            canTimeout = view.canTimeout,
            canRemoveTimeout = view.canRemoveTimeout,
            canBan = view.canBan,
            notAllowed = blocked(view.notAllowed),
            kickNotAllowed = blocked(view.kickNotAllowed),
            timeoutNotAllowed = blocked(view.timeoutNotAllowed),
            banNotAllowed = blocked(view.banNotAllowed),
            timedOutUntilMs = view.timedOutUntilMs,
        ),
    )
    is LoadState.Failed -> Load.Failed(errorText(load.error.code, load.error.message))
    else -> Load.Loading
}

/** The long-press sheet on a member's row: whose it is. */
data class MemberMenu(val key: TargetKey, val name: String)

/** The open moderation dialog and the member it is about. */
data class OpenModerationDialog(val key: TargetKey, val model: ModerationDialogModel)

/**
 * The waits before asking again about a timeout whose end has passed while the server still
 * reports it (a device clock ahead of the server's): 30 s, 2 min, 5 min, then no more.
 */
val TIMEOUT_RECHECK_MS = listOf(30_000L, 120_000L, 300_000L)

/** A watched member's timeout timer: the end it waits for, re-asks used up, and its job. */
private class Timer(val until: Long, val tries: Int, val job: Job?)

/**
 * Moderating members (#1190): what this user may do to each member shown (their profile, their
 * long-press sheet), read now and on core's bursts that name them; the long-press sheet; and the
 * one moderation dialog with its draft. It lives in [CoreStore], so a rotation keeps a half-typed
 * reason and a call on its way.
 *
 * While a member is watched and timed out, a timer waits for the timeout's end and then asks core
 * to read it again ([ModerationBackend.timeoutElapsed]); unwatching (the sheet closing) cancels it.
 * If the server still reports the same end after that (this device's clock runs ahead of the
 * server's), it asks again after [TIMEOUT_RECHECK_MS]'s waits, then gives up: never a loop.
 */
class ModerationStore(private val backend: ModerationBackend, private val scope: CoroutineScope) {
    private val lock = Any()
    private val watchers = HashMap<TargetKey, Int>()
    private val timers = HashMap<TargetKey, Timer>()

    private val targetState = MutableStateFlow<Map<TargetKey, Load<ModerationTarget>>>(emptyMap())
    private val menuState = MutableStateFlow<MemberMenu?>(null)
    private val dialogState = MutableStateFlow<OpenModerationDialog?>(null)
    private val removedFlow = MutableSharedFlow<TargetKey>(extraBufferCapacity = 8)

    /** What the user may do to each watched member. */
    val targets: StateFlow<Map<TargetKey, Load<ModerationTarget>>> = targetState
    val menu: StateFlow<MemberMenu?> = menuState
    val dialog: StateFlow<OpenModerationDialog?> = dialogState

    /** A member kicked or banned from here: their profile has nothing left to show. */
    val removed: SharedFlow<TargetKey> = removedFlow

    /** Starts reading [key] (each call wants an [unwatch]). */
    fun watch(key: TargetKey) {
        synchronized(lock) { watchers[key] = (watchers[key] ?: 0) + 1 }
        read(key)
    }

    fun unwatch(key: TargetKey) {
        synchronized(lock) {
            val left = (watchers[key] ?: return) - 1
            if (left > 0) {
                watchers[key] = left
                return
            }
            watchers -= key
            timers.remove(key)?.job?.cancel()
        }
        targetState.update { it - key }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean, signedIn: Boolean) {
        if (!signedIn) {
            reset()
            return
        }
        val watched = synchronized(lock) { watchers.keys.toList() }
        val all = requested || ViewKey.Session in views || ViewKey.InstancePermissions in views
        watched.filter { key ->
            all || views.any {
                (it is ViewKey.ModerationTarget && it.communityId == key.communityId && it.userId == key.userId) ||
                    (it is ViewKey.CommunityPermissions && it.communityId == key.communityId)
            }
        }.forEach(::read)
    }

    private fun read(key: TargetKey) {
        val target = backend.target(key.communityId, key.userId)
        synchronized(lock) {
            if (key !in watchers) return
            targetState.update { it + (key to target) }
            schedule(key, (target as? Load.Ready)?.value?.timedOutUntilMs)
        }
    }

    /**
     * The timer for [key]'s timeout ending at [until] (null: none). Under [lock].
     *
     * A new end is waited for by this device's clock. The same end read again once its timer has
     * fired means the server still says they are timed out: asked again after the next of
     * [TIMEOUT_RECHECK_MS], and no more once those are used up. An end this clock has already
     * passed when first read starts on those waits too, rather than asking at once.
     */
    private fun schedule(key: TargetKey, until: Long?) {
        val running = timers[key]
        if (until == null) {
            running?.job?.cancel()
            timers -= key
            return
        }
        // Its timer still waiting for this end.
        if (running?.until == until && running.job != null) return
        running?.job?.cancel()
        val fresh = running?.until != until
        val now = backend.now()
        val (wait, tries) = when {
            fresh && until > now -> (until - now) to 0
            else -> {
                val tries = if (fresh) 0 else running!!.tries
                if (tries >= TIMEOUT_RECHECK_MS.size) {
                    timers[key] = Timer(until, tries, job = null)
                    return
                }
                TIMEOUT_RECHECK_MS[tries] to tries + 1
            }
        }
        lateinit var timer: Timer
        val job = scope.launch(start = CoroutineStart.LAZY) {
            delay(wait)
            // Fired: the next read of this end (core's, from the ask below) may set the next wait.
            synchronized(lock) { if (timers[key] === timer) timers[key] = Timer(until, tries, job = null) }
            backend.timeoutElapsed(key.communityId)
        }
        timer = Timer(until, tries, job)
        timers[key] = timer
        job.start()
    }

    private fun reset() {
        synchronized(lock) {
            watchers.clear()
            timers.values.forEach { it.job?.cancel() }
            timers.clear()
        }
        targetState.value = emptyMap()
        menuState.value = null
        dialogState.value = null
    }

    // ----- the long-press sheet --------------------------------------------------------------------

    fun openMenu(key: TargetKey, name: String) {
        menuState.value = MemberMenu(key, name)
    }

    fun closeMenu() {
        menuState.value = null
    }

    // ----- the dialog ----------------------------------------------------------------------------

    /** Opens [kind]'s dialog about [key] ([name] in its title), over whatever asked; the menu closes. */
    fun open(kind: ModerationDialogKind, key: TargetKey, name: String) {
        if (dialogState.value?.model?.busy == true) return
        val presets = when (kind) {
            ModerationDialogKind.Timeout -> backend.timeoutPresets()
            ModerationDialogKind.Ban -> backend.banPresets()
            else -> emptyList()
        }
        menuState.value = null
        dialogState.value = OpenModerationDialog(key, ModerationDialogModel.open(kind, name, presets))
    }

    private fun edit(change: (ModerationDialogModel) -> ModerationDialogModel) =
        dialogState.update { open -> open?.takeIf { !it.model.busy }?.let { it.copy(model = change(it.model)) } ?: open }

    fun setReason(reason: String) = edit { it.copy(reason = reason, error = null) }

    fun setPermanent(permanent: Boolean) = edit { it.copy(permanent = permanent, error = null) }

    fun setSeconds(seconds: Int) = edit { if (seconds in it.presets) it.copy(seconds = seconds, error = null) else it }

    /** Closes the dialog, unless its call is on its way. */
    fun cancel() = dialogState.update { if (it?.model?.busy == true) it else null }

    /** Sends the dialog's action. It closes when the server has it; a failure stays to be read. */
    fun confirm() {
        val open = dialogState.value ?: return
        val model = open.model
        if (model.busy || !model.canConfirm || reasonError(model.reason) != null) return
        if (!dialogState.compareAndSet(open, open.copy(model = model.copy(busy = true, error = null)))) return
        val (communityId, userId) = open.key
        val reason = reasonForSend(model.reason)
        scope.launch {
            val error = try {
                when (model.kind) {
                    ModerationDialogKind.Kick -> backend.kick(communityId, userId, reason)
                    ModerationDialogKind.Ban -> backend.ban(communityId, userId, if (model.permanent) null else model.seconds, reason)
                    ModerationDialogKind.Timeout -> backend.timeout(communityId, userId, model.seconds, reason)
                    ModerationDialogKind.RemoveTimeout -> backend.removeTimeout(communityId, userId, reason)
                }
                null
            } catch (failure: CoreException) {
                failureText(failure, ModerationText.failed(model.kind))
            }
            dialogState.update { current ->
                when {
                    current?.key != open.key || current.model.kind != model.kind -> current
                    error == null -> null
                    else -> current.copy(model = current.model.copy(busy = false, error = error))
                }
            }
            if (error == null) {
                val watched = synchronized(lock) { open.key in watchers }
                if (watched) read(open.key)
                if (model.kind == ModerationDialogKind.Kick || model.kind == ModerationDialogKind.Ban) removedFlow.tryEmit(open.key)
            }
        }
    }
}

/** A failed call's line: core's (the server's words), else [fallback]. */
private fun failureText(failure: CoreException, fallback: String): String =
    (failure as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: fallback

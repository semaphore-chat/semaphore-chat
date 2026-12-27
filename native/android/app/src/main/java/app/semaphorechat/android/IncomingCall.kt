// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import app.semaphorechat.android.telecom.TelecomFeed
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArraySet
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.IncomingCallView
import uniffi.semaphore.PushedCallRing
import uniffi.semaphore.ViewKey

/** How long a ring lasts at most, as core's `RING_MS` (`model/calls.rs`). */
const val RING_MS = 30_000L

/**
 * A DM call ringing for this user, as the app shows it: from core's [IncomingCallView] (the socket's
 * ring, or a push core took in) or straight from a push's [PushedCallRing] when no core runs.
 * [expiresAtMs] is on the wall clock; [declineToken] is the push's, when one came.
 */
data class Ring(
    val dmGroupId: String,
    /** The group's name as the DM list shows it, or the caller's name. */
    val name: String,
    val callerId: String,
    val callerName: String,
    val isGroup: Boolean,
    val startedAtMs: Long,
    val expiresAtMs: Long,
    val declineToken: String? = null,
    /** The caller's avatar file id, for a 1:1 ring core knows of; a push ring has none. */
    val callerAvatarFileId: String? = null,
    /** The name of the other server a call is on, if one is: answering leaves it. */
    val callElsewhere: String? = null,
    /** The id of the server it rings on ([Servers]); null where none is named. */
    val server: String? = null,
) {
    /** What tells this ring from another server's of the same DM id. */
    val key: String get() = ringKey(server, dmGroupId)

    /** The picture the ring shows: the caller's in a 1:1, none for a group (its name is shown). */
    val picture: String? get() = callerAvatarFileId.takeIf { !isGroup }

    /** The push ring core takes in, for a ring the app learned of without core (a cold start). */
    fun toPushed(): PushedCallRing = PushedCallRing(
        dmGroupId = dmGroupId,
        callerId = callerId,
        callerName = callerName,
        isGroup = isGroup,
        startedAtMs = startedAtMs.toULong(),
        expiresAtMs = expiresAtMs.toULong(),
        declineToken = declineToken,
    )

    companion object {
        fun of(view: IncomingCallView, declineToken: String?, server: String? = null): Ring = Ring(
            dmGroupId = view.dmGroupId,
            name = view.groupName,
            callerId = view.caller.id,
            callerName = view.caller.displayName?.takeIf { it.isNotBlank() } ?: view.caller.username,
            isGroup = view.isGroup,
            startedAtMs = view.startedAtMs.toLong(),
            expiresAtMs = view.expiresAtMs.toLong(),
            declineToken = declineToken,
            callerAvatarFileId = view.caller.avatarFileId,
            callElsewhere = view.callElsewhere,
            server = server,
        )

        fun of(push: PushedCallRing, server: String? = null): Ring = Ring(
            dmGroupId = push.dmGroupId,
            name = push.callerName,
            callerId = push.callerId,
            callerName = push.callerName,
            isGroup = push.isGroup,
            startedAtMs = push.startedAtMs.toLong(),
            expiresAtMs = push.expiresAtMs.toLong(),
            declineToken = push.declineToken,
            server = server,
        )
    }
}

/**
 * A DM's ring on [server]: the DM id alone where no server is named. The server always goes in
 * front, whatever the DM id looks like: it comes from a push.
 */
fun ringKey(server: String?, dmGroupId: String): String = server?.let { "$it/$dmGroupId" } ?: dmGroupId

/**
 * How long a ring has left, from its expiry on the server's clock: never more than [RING_MS], so
 * a phone whose clock runs behind can't ring longer; 0 when it is over (a late push).
 */
fun ringRemainingMs(expiresAtMs: Long, nowMs: Long): Long = (expiresAtMs - nowMs).coerceIn(0L, RING_MS)

/**
 * The DM calls a cancel push said are over, or taken elsewhere: an Answer tapped after one (before
 * this process had a core to hear it) joins nothing. A cancel is about the call it names and those
 * before it, never a later one: the caller may ring again at once, which the server doesn't push.
 */
object CancelledRings {
    /** [startedAtMs]: the cancelled call's start; null from a server that doesn't say. */
    private data class Cancelled(val startedAtMs: Long?, val atMs: Long)

    /** By [ringKey]. */
    private val byDm = java.util.concurrent.ConcurrentHashMap<String, Cancelled>()

    fun add(dmGroupId: String, startedAtMs: Long?, nowMs: Long = System.currentTimeMillis(), server: String? = null) {
        byDm.compute(ringKey(server, dmGroupId)) { _, known ->
            // A late cancel of an earlier call doesn't take a later one's place.
            val later = known?.startedAtMs?.takeIf { startedAtMs != null && it > startedAtMs }
            Cancelled(later ?: startedAtMs, nowMs)
        }
    }

    /** A new ring was pushed: a cancel that named no call was about one before it. */
    fun ringPushed(dmGroupId: String, server: String? = null) {
        byDm.computeIfPresent(ringKey(server, dmGroupId)) { _, known -> known.takeIf { it.startedAtMs != null } }
    }

    /**
     * Whether [ring] was cancelled. [heldStartMs]: the start of the ring core holds for the DM now,
     * if any, which may be later than the one tapped. A cancel that named no call yields to it, and
     * lasts only as long as a ring can.
     */
    fun cancelled(ring: Ring, heldStartMs: Long?, nowMs: Long): Boolean {
        val known = byDm[ring.key] ?: return false
        val start = known.startedAtMs ?: return heldStartMs == null && nowMs - known.atMs < RING_MS
        return maxOf(ring.startedAtMs, heldStartMs ?: 0L) <= start
    }

    fun clear() = byDm.clear()
}

/** Where a ring shows: in the app while it is on screen, else as the call notification. */
enum class RingPlace { None, InApp, Notification }

fun ringPlace(ringing: Boolean, foreground: Boolean): RingPlace = when {
    !ringing -> RingPlace.None
    foreground -> RingPlace.InApp
    else -> RingPlace.Notification
}

/** What [IncomingCallController] drives: the notification and the in-app ringer. */
interface RingOutputs {
    /** Posts (or replaces) the ring's call notification; [inCall] picks the quiet channel. */
    fun showNotification(ring: Ring, remainingMs: Long, inCall: Boolean)

    fun withdrawNotification(dmGroupId: String, server: String?)

    /** Rings in the app: the ringtone and vibration, or one short buzz while in another call. */
    fun startRinger(inCall: Boolean)

    fun stopRinger()
}

/** What [IncomingCallController] places: the ring, and where the app is. */
data class RingNow(val ring: Ring?, val foreground: Boolean, val inCall: Boolean)

/**
 * One ring at a time, in one place. Core decides whether a call rings (and stops it on decline,
 * answer, the caller giving up, a cancel push or sign-out); this decides where it shows:
 *
 * - the app on screen: the in-app prompt ([ring]) and [RingOutputs.startRinger], no notification
 *   (the web skips its OS notification while a window is visible too);
 * - the app in the background: the call notification, whose channel rings until it is withdrawn.
 *
 * Going between the two mid-ring moves the ring. Core has no timers, so this calls [expire] at the
 * ring's expiry. Pure Kotlin over [RingOutputs] and a clock, so the JVM test drives it; every call
 * comes on [dispatcher], one at a time.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class IncomingCallController(
    private val outputs: RingOutputs,
    scope: CoroutineScope,
    private val clockMs: () -> Long = System::currentTimeMillis,
    private val expire: () -> Unit = {},
    dispatcher: CoroutineDispatcher = Dispatchers.Default.limitedParallelism(1),
) {
    private val work = scope + dispatcher
    private val ringState = MutableStateFlow<Ring?>(null)

    /** The ring the in-app prompt draws, while the app is where it shows. */
    val ring: StateFlow<Ring?> = ringState.asStateFlow()

    private var current: Ring? = null
    private var place = RingPlace.None
    private var placedInCall = false
    private var expiry: Pair<Long, Job>? = null

    /** The ring core holds now, whether the app is on screen, and whether another call is up. */
    fun update(ring: Ring?, foreground: Boolean, inCall: Boolean) = update { RingNow(ring, foreground, inCall) }

    /**
     * [read] runs here, in turn: state read on the caller's thread could be applied after a newer
     * read of another thread's, leaving a ring that is over ringing.
     */
    fun update(read: () -> RingNow) {
        work.launch { read().let { apply(it.ring, it.foreground, it.inCall) } }
    }

    private fun apply(ring: Ring?, foreground: Boolean, inCall: Boolean) {
        val previous = current
        val next = ringPlace(ring != null, foreground)
        // What was shown, and is not what shows now, goes first.
        if (previous != null && place == RingPlace.Notification &&
            (next != RingPlace.Notification || previous.key != ring?.key)
        ) {
            outputs.withdrawNotification(previous.dmGroupId, previous.server)
        }
        if (place == RingPlace.InApp && (next != RingPlace.InApp || placedInCall != inCall)) {
            outputs.stopRinger()
        }
        when (next) {
            RingPlace.None -> Unit
            RingPlace.InApp -> {
                // A notification for this ring that this didn't post (the push service's, from a
                // process with no core) goes too, now the app shows the ring.
                val withdrawn = previous?.key == ring!!.key && place == RingPlace.Notification
                if (place != RingPlace.InApp && !withdrawn) outputs.withdrawNotification(ring.dmGroupId, ring.server)
                if (place != RingPlace.InApp || placedInCall != inCall) outputs.startRinger(inCall)
            }
            RingPlace.Notification -> if (place != RingPlace.Notification || previous != ring || placedInCall != inCall) {
                outputs.showNotification(ring!!, ringRemainingMs(ring.expiresAtMs, clockMs()), inCall)
            }
        }
        current = ring
        place = next
        placedInCall = inCall
        ringState.value = if (next == RingPlace.InApp) ring else null
        schedule(ring?.expiresAtMs)
    }

    private fun schedule(at: Long?) {
        if (at == expiry?.first) return
        expiry?.second?.cancel()
        expiry = null
        if (at == null) return
        expiry = at to work.launch {
            delay((at - clockMs()).coerceAtLeast(0L))
            expiry = null
            expire()
        }
    }
}

/**
 * Decline tokens from ring pushes, by server and DM group, for the call notification's Decline
 * button: in a process that has died meanwhile, the token is all that can decline. Process-wide, as
 * the push service and the sessions both reach it.
 */
object RingTokens {
    private val tokens = ConcurrentHashMap<String, String>()

    fun put(dmGroupId: String, token: String?, server: String? = null) {
        val key = ringKey(server, dmGroupId)
        if (token == null) tokens.remove(key) else tokens[key] = token
    }

    fun get(dmGroupId: String, server: String? = null): String? = tokens[ringKey(server, dmGroupId)]

    fun clear() = tokens.clear()

    /** A session ended: its server's tokens go, another's stay. */
    fun clearServer(server: String?) {
        // One that names no server goes with any.
        if (server == null) tokens.clear() else tokens.keys.removeAll { key -> Servers.serverOf(key).let { it == null || it == server } }
    }
}

/**
 * The last ring a push posted as a notification for each DM with no signed-in session to hand it
 * to. The app opening later hands its server's to that core once signed in, so the in-app ring and
 * the notification agree. Process-wide, as the push service and the sessions both reach it.
 */
object LastPushedRing {
    /** By [Ring.key], the newest last. */
    private val rings = LinkedHashMap<String, Ring>()

    @Synchronized
    fun put(ring: Ring) {
        rings.remove(ring.key)
        rings[ring.key] = ring
    }

    /** The newest held ring, without taking it (for the tests: whether the session has handled it). */
    val held: Ring? get() = synchronized(this) { rings.values.lastOrNull() }

    @Synchronized
    fun held(dmGroupId: String, server: String?): Ring? = rings[ringKey(server, dmGroupId)]

    /** [server]'s held rings (all with null), oldest first, once: they are cleared as they are taken. */
    @Synchronized
    fun takeAll(server: String? = null): List<Ring> {
        val taken = rings.values.filter { server == null || it.server == null || it.server == server }
        taken.forEach { rings.remove(it.key) }
        return taken
    }

    /** The newest of [takeAll]: the older ones go with it. */
    fun take(server: String? = null): Ring? = takeAll(server).lastOrNull()

    /** The ring for [dmGroupId] stopped (answered, declined, cancelled): nothing to hand over. */
    @Synchronized
    fun clear(dmGroupId: String, server: String? = null) {
        rings.remove(ringKey(server, dmGroupId))
    }

    @Synchronized
    fun clear() = rings.clear()
}

/**
 * Whether a call rings on this phone, on any server: in the app ([Ringer]) or as a call
 * notification ([ActiveRings]); a ring through Telecom goes through one of the two. A sound preview
 * stops for one and doesn't start during one. Each entry ends by itself after [RING_MS], so a ring
 * whose end is never told can't keep previews off.
 */
object PhoneRings {
    /** When each ring is over at the latest, on [System.nanoTime]. */
    private val until = ConcurrentHashMap<Any, Long>()
    private val listeners = CopyOnWriteArraySet<() -> Unit>()

    fun ringing(): Boolean {
        val now = System.nanoTime()
        return until.values.any { it - now > 0 }
    }

    fun started(who: Any) {
        until[who] = System.nanoTime() + RING_MS * 1_000_000
        listeners.forEach { it() }
    }

    fun stopped(who: Any) {
        until.remove(who)
    }

    /** [onRing] runs, on any thread, at each ring that starts, until closed. */
    fun watch(onRing: () -> Unit): AutoCloseable {
        listeners += onRing
        return AutoCloseable { listeners -= onRing }
    }

    fun clear() = until.clear()
}

/**
 * The rings ([Ring.key]) whose call notification is up, so the full-screen ring screen closes when its
 * ring stops (withdrawn, timed out, cancelled, answered elsewhere).
 */
object ActiveRings {
    private val rings = MutableStateFlow<Set<String>>(emptySet())
    val shown: StateFlow<Set<String>> = rings.asStateFlow()

    fun shown(dmGroupId: String) {
        rings.update { it + dmGroupId }
        PhoneRings.started(dmGroupId)
    }

    fun gone(dmGroupId: String) {
        rings.update { it - dmGroupId }
        PhoneRings.stopped(dmGroupId)
    }
}

/**
 * The in-app ring: the phone's ringtone, looping (API 28+), with the ring vibration, as the
 * phone's ringer mode allows (silent: neither; vibrate: the buzz only). In another call it is one
 * short buzz, so the ring doesn't sound into that call. The app's own play-sound setting is for
 * messages, not calls.
 */
class Ringer(context: Context) {
    private val app = context.applicationContext
    private var ringtone: Ringtone? = null
    private var vibrating = false

    fun start(inCall: Boolean) {
        stop()
        // Before the ringtone, and in silent mode too: the call rings on screen all the same.
        PhoneRings.started(this)
        val audio = app.getSystemService(AudioManager::class.java)
        val mode = audio?.ringerMode ?: AudioManager.RINGER_MODE_NORMAL
        val vibrator = app.getSystemService(Vibrator::class.java)?.takeIf { it.hasVibrator() }
        if (inCall) {
            if (mode != AudioManager.RINGER_MODE_SILENT) {
                runCatching { vibrator?.vibrate(VibrationEffect.createWaveform(CALL_WAITING_BUZZ, -1)) }
            }
            return
        }
        if (mode == AudioManager.RINGER_MODE_NORMAL) {
            ringtone = runCatching {
                RingtoneManager.getRingtone(app, RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE))?.apply {
                    audioAttributes = RING_ATTRIBUTES
                    if (Build.VERSION.SDK_INT >= 28) isLooping = true
                    play()
                }
            }.onFailure { AppLog.w(TAG, "no ringtone: ${it.javaClass.simpleName}") }.getOrNull()
        }
        if (mode != AudioManager.RINGER_MODE_SILENT && vibrator != null) {
            runCatching {
                @Suppress("DEPRECATION")
                vibrator.vibrate(VibrationEffect.createWaveform(RING_VIBRATION, 0), RING_ATTRIBUTES)
                vibrating = true
            }
        }
    }

    fun stop() {
        PhoneRings.stopped(this)
        ringtone?.let { runCatching { it.stop() } }
        ringtone = null
        if (vibrating) {
            runCatching { app.getSystemService(Vibrator::class.java)?.cancel() }
            vibrating = false
        }
    }

    companion object {
        private const val TAG = "SemaphoreRing"

        /** A phone ring's rhythm: a second on, a second off. */
        val RING_VIBRATION = longArrayOf(0, 1_000, 1_000)

        /** Two short buzzes, once: a call waiting. */
        val CALL_WAITING_BUZZ = longArrayOf(0, 150, 120, 150)

        val RING_ATTRIBUTES: AudioAttributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
    }
}

/** [RingOutputs] over the call notification and the [Ringer]. */
class AndroidRingOutputs(private val context: Context) : RingOutputs {
    private val ringer = Ringer(context)

    override fun showNotification(ring: Ring, remainingMs: Long, inCall: Boolean) {
        IncomingCallNotification.show(context, ring, remainingMs, inCall)
    }

    override fun withdrawNotification(dmGroupId: String, server: String?) =
        IncomingCallNotification.withdraw(context, dmGroupId, server)

    override fun startRinger(inCall: Boolean) = ringer.start(inCall)

    override fun stopRinger() = ringer.stop()
}

/**
 * The session's ring: reads core's incoming call whenever it changes, and hands it to the
 * [IncomingCallController] with whether the app is on screen and whether another call is up.
 */
class IncomingCalls(
    private val read: () -> IncomingCallView?,
    events: Flow<CoreEvent>,
    calls: StateFlow<*>,
    private val callRoom: () -> CallRoomRef?,
    scope: CoroutineScope,
    outputs: RingOutputs,
    expire: () -> Unit,
    @Volatile private var foreground: Boolean,
    /** Tells Telecom what core holds (#1008); null where there is no Telecom. */
    private val telecom: TelecomFeed? = null,
    /** The call's room, which can change a moment after the call model does: Telecom's call ends on it. */
    rooms: StateFlow<*>? = null,
    /** The ring is answered from a headset, car or watch and waits to be joined: it shows and sounds nowhere. */
    private val answered: (Ring) -> Boolean = { false },
    /** "Notifications on this phone" is off: a ring is for the app on screen only. */
    private val phoneOff: () -> Boolean = { false },
    /** The id of the session's server. */
    private val server: () -> String? = { null },
) {
    val controller = IncomingCallController(outputs, scope, expire = expire)

    /** The ring the in-app prompt draws. */
    val ring: StateFlow<Ring?> get() = controller.ring

    init {
        scope.launch {
            events.filterIsInstance<CoreEvent.ViewChanged>()
                .filter { it.view == ViewKey.IncomingCall }
                .collectMerged { refresh() }
        }
        scope.launch { calls.collect { refresh() } }
        if (rooms != null) scope.launch { rooms.collect { refresh() } }
        refresh()
    }

    fun setForeground(on: Boolean) {
        foreground = on
        refresh()
    }

    fun refresh() = controller.update {
        val view = runCatching { read() }.getOrNull()
        val ring = view?.let { held -> server().let { Ring.of(held, RingTokens.get(held.dmGroupId, it), it) } }
            ?.takeUnless { !foreground && phoneOff() }
        val room = callRoom()
        val inCall = ring?.callElsewhere != null || (room != null && room != DmCallRef(ring?.dmGroupId ?: ""))
        telecom?.push(ring)
        RingNow(ring?.takeUnless(answered), foreground, inCall)
    }
}

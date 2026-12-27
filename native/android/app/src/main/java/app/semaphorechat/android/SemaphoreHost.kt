// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.annotation.SuppressLint
import android.content.Context
import android.os.Build
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.semaphore_mobile.MobileHost

/**
 * Where the sign-in page hands sign in with browser's code back (core's `APP_CALLBACK`): a scheme
 * of the app's own, which only BrowserSignInActivity answers.
 */
const val BROWSER_SIGN_IN_LINK = "app.semaphorechat.android://sign-in"

private const val TAG = "SemaphoreHost"

/**
 * The started host's core, told that nothing is on screen. Core's "focused" is a conversation on
 * screen, which a screen sets when it shows one. It starts as true, so a process with no window
 * would raise no friend request alert.
 */
internal fun unfocusedCore(started: MobileHost) = started.core().also { it.setFocused(false) }

/**
 * The process's way in: the app's lifecycle, what waits for a start, and the [AppHost] with a
 * [ServerSession] per server (one, today). Built on first use and kept for the life of the process,
 * so an activity recreated on a configuration change finds the same ones.
 */
object SemaphoreHost {
    private val lock = Mutex()

    /** The process's, from the first [get] on. It holds the application context only. */
    @SuppressLint("StaticFieldLeak")
    @Volatile
    private var appHost: AppHost? = null

    private val sessions: List<ServerSession> get() = appHost?.sessions.orEmpty()

    /** Guards [state] together with a session being published, so a change is applied exactly once. */
    private val lifecycle = Any()

    /**
     * Whether the app is in the background, whether core is suspended for it, and whether
     * [ConnectionService] or [CallService] keeps it connected. Process-wide, so an activity
     * recreated while in the background still resumes core; see [HostLifecycle] for the
     * transitions.
     */
    private val state = HostLifecycle()

    /** Sends core's current idle state, serialized so a late background send can't overwrite foreground. */
    private val idleSender = IdleSender { synchronized(lifecycle) { state.idle } }

    /** The server on screen, or null before the start: what a screen asks for. */
    fun current(): ServerSession? = sessions.firstOrNull()

    /**
     * The running session of the server [id] names, which a tap, a push, a ring or a
     * notification's action carries; null [id] (an older build's) is the legacy server's. Null:
     * none running, or a server this phone doesn't know.
     */
    fun server(id: String?): ServerSession? {
        val running = sessions
        if (running.isEmpty()) return null
        val app = appHost?.app ?: return null
        val known = Servers.all(app)
        // Nothing listed yet (never signed in): the only session.
        val meant = (if (id == null) known.firstOrNull { it.legacy } else known.firstOrNull { it.id == id })
            ?: return running.singleOrNull().takeIf { id == null }
        return running.firstOrNull { it.serverId == meant.id }
    }

    /** The session holding the call, else the one on screen: what the call's services act on. */
    fun callServer(): ServerSession? = sessions.firstOrNull { it.voice.call.value != null } ?: current()

    /** Every running server: for what asks about all of them. */
    fun servers(): List<ServerSession> = sessions

    /** Whether a notification's Reply or Mark as read is running. */
    internal val actionRunning: Boolean get() = synchronized(lifecycle) { state.actionRunning }

    /** Marks this process's saved place: an activity recreated within it has its screens already. */
    private var processMark = java.util.UUID.randomUUID().toString()

    /** The place a killed process's activity saved, before the core had started. */
    private var pendingPlace: String? = null

    /** The activity is saving its state: where the app is ([AppModel.savedPlace]), or null. */
    fun savedPlace(): String? {
        val place = current()?.model?.savedPlace() ?: synchronized(lifecycle) { pendingPlace } ?: return null
        return "$processMark\n$place"
    }

    /** An activity was created with [saved]: from a killed process, its screens come back. */
    fun restorePlace(saved: String?) {
        val (mark, place) = saved?.split('\n', limit = 2)?.takeIf { it.size == 2 } ?: return
        if (mark == processMark) return
        val started = synchronized(lifecycle) {
            if (current() == null) pendingPlace = place
            current()
        } ?: return
        started.model.restorePlace(place)
    }

    /** As if the process had been killed: what was saved before counts as another's. For the device test. */
    fun newProcessForTest() {
        processMark = java.util.UUID.randomUUID().toString()
    }

    /** A notification tapped before the core had started: opened once it has. */
    private var pendingTap: NotificationTap? = null

    /** The same for a friend request's tap. */
    private var pendingFriends: FriendsTap? = null

    /** A `semaphore://` link opened before the core had started: handed on once it has. */
    private var pendingAppLink: String? = null

    /** A sign-in code's link opened before the core had started: handed on once it has. */
    private var pendingSignInLink: String? = null

    /** A sign-in code came back before a session was up: its attempt is gone (#1170). */
    private var pendingBrowserSignInExpired = false

    /** A ring's notification tapped before the core had started: handled once it has. */
    private var pendingCall: CallTap? = null

    /** The tap held for a core that has not started yet (the tests of who may reach [callTapped]). */
    internal fun pendingCallForTest(): CallTap? = synchronized(lifecycle) { pendingCall }

    internal fun clearPendingCallForTest() = synchronized(lifecycle) { pendingCall = null }

    /**
     * A `semaphore://` link opened the app (MainActivity's `VIEW` intent): its screen or sheet, now
     * or once started (and signed in). Only that scheme: the activity is exported, so another app
     * can name it with any address, and a web address from outside is not ours to read.
     */
    fun openAppLink(link: String) {
        if (!isDeepLink(link)) return
        val started = synchronized(lifecycle) {
            // A link names no server: the one on screen.
            val server = current()
            if (server == null) pendingAppLink = link
            server
        } ?: return
        started.model.openAppLink(link)
    }

    /**
     * The browser came back from sign in with browser (BrowserSignInActivity's link): core checks
     * it against the attempt it waits on. With no session running the attempt died with the
     * process, so the link is dropped. Never logged: it holds the sign-in code and `state`.
     */
    fun finishBrowserSignIn(link: String) {
        if (!isBrowserSignInLink(link)) return
        val running = synchronized(lifecycle) {
            // No session: the attempt died with the process. Only that is kept, never the link,
            // and sign-in says so once the session is up.
            val server = current()
            if (server == null && isBrowserSignInCode(link)) pendingBrowserSignInExpired = true
            server
        }
        running?.model?.auth?.finishBrowserSignIn(link)
    }

    /**
     * A sign-in code's link another app opened (LinkSignInActivity): core asks before it signs in
     * anywhere. Before the start it is held in memory, never written and never logged: it holds
     * the code's secret. The newest replaces an older one.
     */
    fun openSignInLink(link: String) {
        if (!isSignInLink(link)) return
        val running = synchronized(lifecycle) {
            val server = current()
            if (server == null) pendingSignInLink = link
            server
        }
        running?.model?.openSignInLink(link)
    }

    internal fun isSignInLink(link: String): Boolean = link.startsWith("$SIGN_IN_LINK?", ignoreCase = true)

    internal fun pendingSignInLinkForTest(): String? = synchronized(lifecycle) { pendingSignInLink }

    internal fun clearPendingSignInLinkForTest() = synchronized(lifecycle) { pendingSignInLink = null }

    /** The sign-in receiver's scheme and host (core checks the rest). */
    internal fun isBrowserSignInLink(link: String): Boolean =
        link.startsWith("$BROWSER_SIGN_IN_LINK?", ignoreCase = true)

    /**
     * Opens sign in with browser's page; a device test swaps it to catch the page instead of
     * opening a browser (the emulator image has none).
     */
    @Volatile
    var browserOpenerForTest: ((String) -> Unit)? = null

    /** The scanner's camera in a device test, whose frames hold the test's own code. */
    @Volatile
    var cameraForTest: (() -> CameraSource)? = null

    /** A `semaphore://` address, the only kind another app may hand us. */
    internal fun isDeepLink(link: String): Boolean = link.startsWith("semaphore://", ignoreCase = true)

    /** A ring's notification, its Answer or the full-screen ring's Answer (CallIntentActivity's intent). */
    fun callTapped(tap: CallTap) {
        val started = synchronized(lifecycle) {
            if (sessions.isEmpty()) pendingCall = tap
            server(tap.ring.server)
        } ?: return
        started.model.callTapped(tap)
    }

    /** A notification was tapped (MainActivity's intent): opens its conversation, now or once started. */
    fun openTapped(tap: NotificationTap) {
        val started = synchronized(lifecycle) {
            if (sessions.isEmpty()) pendingTap = tap
            server(tap.server)
        } ?: return
        started.model.openLink(tap.link, tap.parentMessageId)
    }

    /** A friend request's notification was tapped: Friends > Pending, now or once started. */
    fun openFriendRequests(tap: FriendsTap) {
        val started = synchronized(lifecycle) {
            if (sessions.isEmpty()) pendingFriends = tap
            server(tap.server)
        } ?: return
        started.model.openFriendRequests(tap)
    }

    /**
     * The server on screen, the app started on first call.
     *
     * The start runs on [Dispatchers.Default], whatever the caller's context. uniffi resumes an
     * awaited Rust future from a Tokio worker, through a JNA callback; a caller whose dispatcher
     * resumes inline (a Compose test's frame clock does) would then run Kotlin, and the next poll,
     * inside that callback, and JNA's detach at its end aborts the process ("attempting to detach
     * while still running code", seen on the emulator). Default's dispatch only enqueues.
     */
    suspend fun get(context: Context): ServerSession {
        current()?.let { return it }
        val app = context.applicationContext
        return withContext(Dispatchers.Default) {
            lock.withLock { current() ?: create(app) }
        }
    }

    private val windows = VisibleWindows()

    /** [window] is on screen (`onStart`): resumes the core if it was suspended. Again for the same one is harmless. */
    fun foregrounded(window: Any) {
        windows.started(window)
        AppLog.d(TAG, "app foreground")
        var resume = false
        val started = synchronized(lifecycle) {
            resume = state.foregrounded() == HostLifecycle.Action.Resume
            sessions
        }
        // A call service start put off while in the background is made now, while visible.
        sessions.forEach { it.voice.foregrounded() }
        // A ring moves from the notification into the app, unless it is only the small window.
        ringOnScreen(readable)
        sessions.forEach { it.uploads.returned() }
        // An unreachable restore tries again now that the app is on screen.
        sessions.forEach { it.model.appForegrounded() }
        if (started.isEmpty()) return
        if (resume) {
            started.forEach {
                it.host.core().resume()
                // The views went stale while the socket was closed; read them again.
                it.model.store.refresh()
            }
        }
        // Back on screen: no longer idle, whether or not the socket was closed meanwhile.
        idleSender.sync { idle -> started.forEach { it.host.core().setIdle(idle) } }
    }

    /**
     * [window] left the screen (`onStop`). When it was the last one, and not for a recreation
     * ([recreating]), the app went to the background: suspends the core, then
     * waits up to [FLUSH_BOUND_MS] for the secret store, on an IO thread. Waiting here, while
     * Android still counts the app as visible, is what lets a just-rotated refresh token land
     * before the process becomes one the OS may end at once.
     */
    fun backgroundedNow(window: Any, recreating: Boolean) {
        if (!windows.stopped(window, recreating)) return
        AppLog.d(TAG, "app background")
        // Before the suspend decision: what is still sending keeps core connected, and the upload
        // service can only be started while the app is leaving the screen.
        sessions.forEach {
            it.uploads.left()
            it.saves.left()
        }
        var suspend = false
        var idle = false
        val started = synchronized(lifecycle) {
            suspend = state.backgrounded() == HostLifecycle.Action.Suspend
            idle = state.idle
            sessions
        }
        if (started.isEmpty()) return
        // No restore retry runs in the background.
        started.forEach { it.model.appBackgrounded() }
        // A ring moves from the app to the call notification.
        started.forEach { it.incoming.setForeground(false) }
        // The call details sheet is live numbers: no refresh loop while nothing shows it.
        started.forEach { it.voice.backgrounded() }
        // No conversation is on screen now, so its messages notify again.
        started.forEach { it.host.core().setFocused(false) }
        // While ConnectionService runs, a call does or something is still sending, the socket stays open and core's
        // notifications arrive. Core connected in the background is idle (a call does not stop it).
        when {
            suspend -> started.forEach { it.host.core().suspend() }
            idle -> idleSender.sync { value -> started.forEach { it.host.core().setIdle(value) } }
        }
        // Side by side: the bound is for all of them, not each.
        runBlocking(Dispatchers.IO) { started.map { async { it.host.flush(FLUSH_BOUND_MS) } }.awaitAll() }
    }

    /**
     * [ConnectionService] started or stopped. Stopped in the background (its Disconnect action),
     * core is suspended as `backgroundedNow` would have; started again while the app is there, it
     * resumes (the service is what keeps the connection then).
     */
    fun keepConnected(on: Boolean) = applyLifecycle { state.keepConnected(on) }

    /**
     * [CallService] started or stopped. Like [keepConnected]: an ending call in the background
     * suspends core unless [ConnectionService] still keeps it connected, and a call that starts
     * while the socket was closed resumes it.
     */
    fun inCall(on: Boolean) = applyLifecycle { state.inCall(on) }

    /** Whose sends are unfinished: one server's settling doesn't settle another's. */
    private val sendingFor = mutableSetOf<Any>()

    /** Something [source] sent is unfinished, or no longer is ([UploadWatch]): like [inCall]. */
    fun sending(source: Any, on: Boolean) = applyLifecycle {
        if (on) sendingFor += source else sendingFor -= source
        state.sending(sendingFor.isNotEmpty())
    }

    /**
     * A notification's Reply or Mark as read started or ended ([NotificationActionService]):
     * like [inCall], core stays connected while one runs and suspends after unless kept.
     */
    fun notificationAction(on: Boolean) {
        applyLifecycle { state.notificationAction(on) }
    }

    private fun applyLifecycle(change: () -> HostLifecycle.Action) {
        var action = HostLifecycle.Action.None
        var idle = false
        val started = synchronized(lifecycle) {
            action = change()
            idle = state.idle
            sessions
        }
        if (started.isEmpty()) return
        fun setIdle() = idleSender.sync { value -> started.forEach { it.host.core().setIdle(value) } }
        when (action) {
            HostLifecycle.Action.Suspend -> started.forEach { it.host.core().suspend() }
            HostLifecycle.Action.Resume -> {
                started.forEach {
                    it.host.core().resume()
                    // The views went stale while the socket was closed; read them again.
                    it.model.store.refresh()
                }
                if (idle) setIdle()
            }
            HostLifecycle.Action.None -> if (idle) setIdle()
        }
    }

    /** Whether going to the background leaves core connected now (for the device test). */
    val keepsConnected: Boolean get() = synchronized(lifecycle) { state.keepsConnected }

    /** Whether the app is in the foreground now (recorded by [foregrounded] and [backgroundedNow]). */
    val inForeground: Boolean get() = synchronized(lifecycle) { state.foreground }

    /** The app is only the call's picture-in-picture window (see [smallWindow]). */
    @Volatile
    private var small = false

    /** Tells the ring whether the app can show it; replaced only by a test. */
    @Volatile
    internal var ringOnScreen: (Boolean) -> Unit = { on -> sessions.forEach { it.incoming.setForeground(on) } }

    /** The call's store, for [smallWindow]; replaced only by a test. */
    @Volatile
    internal var windowVoice: () -> VoiceStore? = { callServer()?.voice }

    /** The app is on screen at full size: it can show a ring or a friend request itself. */
    val readable: Boolean get() = inForeground && !small

    /**
     * The app is only a floating window ([on]), or full size again. Nothing in the window can be
     * read or tapped, so a ring goes to the notification. Core stays connected: the app is visible.
     */
    fun smallWindow(on: Boolean) {
        small = on
        ringOnScreen(readable)
        if (on) {
            // Releases a held talk button and closes the call details sheet.
            windowVoice()?.backgrounded()
            current()?.host?.core()?.setFocused(false)
        }
    }

    /** The User-Agent a push subscription's server sees, as the core sends for its own requests. */
    fun userAgent(context: Context): String =
        "Semaphore-Android/${versionName(context)} (Android ${Build.VERSION.RELEASE})"

    /** Short: `onStop` runs on the main thread. */
    private val FLUSH_BOUND_MS = 300u

    /**
     * Shuts the core down and forgets it, as the process ending would: the next [get] starts a
     * new one, which restores the session from what was stored. For the device test.
     */
    suspend fun shutdownForTest() = withContext(Dispatchers.Default) {
        lock.withLock {
            synchronized(lifecycle) {
                appHost?.let { device ->
                    device.sessions.forEach { it.host.flush(2_000u) }
                    device.close()
                }
                appHost = null
                small = false
                state.ended()
                sendingFor.clear()
                ConnectionDemand.resetForTest()
            }
        }
    }

    private suspend fun create(app: Context): ServerSession {
        NativeLib.init(app)
        // Before any screen: an earlier process's share copies are swept, and its old camera captures.
        ShareStore.get(app)
        // Kept over a start that failed: a retry uses the same engine.
        val device = appHost ?: AppHost(app).also { appHost = it }
        val startedSession = ServerSession.open(device, device.firstServerFiles)
        val core = startedSession.host.core()
        val model = startedSession.model
        // Published with whatever the activity recorded meanwhile: a start that finished in the
        // background is suspended now, and `foregrounded` resumes it.
        var tapped: NotificationTap? = null
        var friends: FriendsTap? = null
        var call: CallTap? = null
        var appLink: String? = null
        var place: String? = null
        var browserSignInExpired = false
        var signInLink: String? = null
        var idle = false
        val suspend = synchronized(lifecycle) {
            device.add(startedSession)
            browserSignInExpired = pendingBrowserSignInExpired
            signInLink = pendingSignInLink
            pendingSignInLink = null
            pendingBrowserSignInExpired = false
            tapped = pendingTap
            pendingTap = null
            friends = pendingFriends
            pendingFriends = null
            appLink = pendingAppLink
            pendingAppLink = null
            call = pendingCall
            pendingCall = null
            place = pendingPlace
            pendingPlace = null
            val suspended = state.started() == HostLifecycle.Action.Suspend
            idle = state.idle
            suspended
        }
        when {
            suspend -> core.suspend()
            idle -> idleSender.sync { core.setIdle(it) }
        }
        startedSession.published()
        // Before the taps: they open over it.
        model.restorePlace(place)
        // Only this server's: one for a server this phone no longer has is dropped.
        tapped?.takeIf { server(it.server) === startedSession }?.let { model.openLink(it.link, it.parentMessageId) }
        friends?.takeIf { server(it.server) === startedSession }?.let(model::openFriendRequests)
        call?.takeIf { server(it.ring.server) === startedSession }?.let(model::callTapped)
        appLink?.let(model::openAppLink)
        if (browserSignInExpired) model.auth.browserSignInExpired()
        signInLink?.let(model::openSignInLink)
        // The foreground as it is now: the activity may have come and gone during the start.
        startedSession.incoming.setForeground(readable)
        return startedSession
    }

    internal fun versionName(app: Context): String =
        runCatching { app.packageManager.getPackageInfo(app.packageName, 0).versionName }
            .getOrNull()
            ?: "0.0.0"
}

/**
 * [LastCommunity] in one small file, one `server<TAB>community` line per server, beside the
 * remembered server (no backups). Written whole through a temp file and a rename.
 */
class FileLastCommunity(private val file: File) : LastCommunity {
    private val lock = Any()

    private fun read(): Map<String, String> = runCatching {
        file.readLines().mapNotNull { line ->
            line.split('\t').takeIf { it.size == 2 }?.let { it[0] to it[1] }
        }.toMap()
    }.getOrDefault(emptyMap())

    override fun get(server: String): String? = synchronized(lock) { read()[server] }

    override fun set(server: String, communityId: String) {
        synchronized(lock) {
            val next = read() + (server to communityId)
            runCatching {
                file.parentFile?.mkdirs()
                val temp = File(file.path + ".tmp")
                temp.writeText(next.entries.joinToString("") { "${it.key}\t${it.value}\n" })
                check(temp.renameTo(file)) { "rename failed" }
            }
        }
    }
}

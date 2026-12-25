// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

/**
 * Whether core runs or is suspended, as the app moves to the background and back and
 * [ConnectionService] starts and stops. Pure and process-wide: [SemaphoreHost] keeps one and does
 * what each answer says to core, so every transition (including a Disconnect in the background)
 * is a JVM test.
 */
class HostLifecycle {
    /** What the caller must do to core now. */
    enum class Action { None, Suspend, Resume }

    private var hasSession = false

    /** The app is in the background. Recorded whether or not the session exists yet. */
    private var backgrounded = false

    /** Core is suspended: the socket is closed until the app (or the service) needs it again. */
    private var suspended = false

    /** [ConnectionService] is running: going to the background leaves core connected. */
    private var connectedKept = false

    /** A call is running: going to the background must not suspend core either. */
    private var callKept = false

    /** Notification actions (Reply, Mark as read) running now: each needs the socket. */
    private var actionsKept = 0

    /** Something sent is unfinished ([UploadWatch]): going to the background must not suspend core. */
    private var sendingKept = false

    /** The window has started at least once in this process (`onStart`). */
    private var windowStarted = false

    /** Any reason core stays connected in the background ([ConnectionService], a call, an action, a send). */
    private val kept: Boolean get() = connectedKept || callKept || sendingKept || actionsKept > 0

    /**
     * A session was published. One that started while in the background, and not for a running
     * service or call, starts suspended.
     */
    fun started(): Action {
        hasSession = true
        if (backgrounded && !kept && !suspended) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /** No session any more (sign-out, shutdown): nothing left to suspend or resume. */
    fun ended() {
        hasSession = false
        suspended = false
        sendingKept = false
    }

    /** The app came to the foreground (`onStart`). */
    fun foregrounded(): Action {
        val resume = suspended && hasSession
        windowStarted = true
        backgrounded = false
        suspended = false
        return if (resume) Action.Resume else Action.None
    }

    /** The app went to the background (`onStop`), unless the service or a call keeps it connected. */
    fun backgrounded(): Action {
        backgrounded = true
        if (hasSession && !kept && !suspended) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /**
     * [ConnectionService] started ([on] true) or stopped. Stopped in the background, core is
     * suspended as [backgrounded] would have; started again while the app is there, it resumes:
     * the service, not the window, is what keeps it connected now.
     */
    fun keepConnected(on: Boolean): Action {
        connectedKept = on
        if (on) {
            if (suspended && hasSession) {
                suspended = false
                return Action.Resume
            }
            return Action.None
        }
        if (backgrounded && hasSession && !suspended && !kept) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /**
     * A call started ([on] true) or ended, like [keepConnected]: an ending call in the background
     * suspends core as [backgrounded] would have unless [ConnectionService] still keeps it
     * connected; a call starting while core was suspended resumes it. While either reason holds,
     * going to the background leaves core connected.
     */
    fun inCall(on: Boolean): Action {
        callKept = on
        if (on) {
            if (suspended && hasSession) {
                suspended = false
                return Action.Resume
            }
            return Action.None
        }
        if (backgrounded && hasSession && !suspended && !kept) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /**
     * Something sent became unfinished ([on] true) or the last of it settled, like [inCall]: push
     * mode's "nothing stays running" waits for what you sent.
     */
    fun sending(on: Boolean): Action {
        sendingKept = on
        if (on) {
            if (suspended && hasSession) {
                suspended = false
                return Action.Resume
            }
            return Action.None
        }
        if (backgrounded && hasSession && !suspended && !kept) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /**
     * A notification action started ([on] true) or ended. While one runs core stays connected,
     * and a suspended core resumes for it. When the last ends, core suspends unless something
     * else keeps it, the app being on screen included. A process the action itself started has
     * never had a window, so its core suspends then too.
     */
    fun notificationAction(on: Boolean): Action {
        if (on) {
            actionsKept++
            if (suspended && hasSession) {
                suspended = false
                return Action.Resume
            }
            return Action.None
        }
        actionsKept = (actionsKept - 1).coerceAtLeast(0)
        val away = backgrounded || !windowStarted
        if (away && hasSession && !suspended && !kept) {
            suspended = true
            return Action.Suspend
        }
        return Action.None
    }

    /** Whether going to the background leaves core connected now. */
    val keepsConnected: Boolean get() = connectedKept

    /** Whether a notification action is running now. */
    val actionRunning: Boolean get() = actionsKept > 0

    /** Whether the app is in the foreground: the window has started and not stopped. */
    val foreground: Boolean get() = windowStarted && !backgrounded

    /**
     * Whether core, if connected, should be marked idle: the app is in the background while a
     * call, the connection service or an action keeps core connected. A suspended core is offline,
     * not idle; the foreground marks core active again.
     */
    val idle: Boolean get() = hasSession && backgrounded && !suspended
}

/**
 * Sends core's current idle state, serialized with every other send. The state is re-read under
 * the caller's lifecycle lock while this sender's own lock is held, so a send delayed behind a
 * foreground transition sends the foreground's value, never a stale background one.
 */
class IdleSender(private val idle: () -> Boolean) {
    private val lock = Any()

    fun sync(send: (Boolean) -> Unit) {
        synchronized(lock) { send(idle()) }
    }
}

/**
 * The activities that count as the app on screen. The next activity starts before the last one
 * stops, so the app leaves the screen only when none is left; and one that is being recreated (a
 * configuration change) comes straight back, so its stop is not leaving.
 */
class VisibleWindows {
    private val windows = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<Any, Boolean>())

    @Synchronized
    fun started(window: Any) {
        windows.add(window)
    }

    /** True when the app left the screen with [window]. */
    @Synchronized
    fun stopped(window: Any, recreating: Boolean): Boolean = windows.remove(window) && windows.isEmpty() && !recreating
}

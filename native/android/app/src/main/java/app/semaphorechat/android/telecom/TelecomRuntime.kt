// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.content.Context
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.IncomingCallNotification
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** What the phone stores about Telecom: whether DM calls go through it. */
object TelecomSwitch {
    const val FILE = "telecom"
    const val KEY = "enabled"

    /**
     * Off unless the person turns it on (Settings > Voice & video), until it has been tried on real
     * phones with headsets and cars (#1008).
     */
    const val DEFAULT = false

    /** Whether DM calls go through Telecom now. Read live: a change counts from the next ring or call. */
    fun isOn(context: Context): Boolean =
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).getBoolean(KEY, DEFAULT)

    /** Telecom takes the next ring or call: registered, and the switch on now. Read live by the feed. */
    fun enabled(context: Context): Boolean = TelecomRuntime.registered && isOn(context)

    /** What the feed reads at each push: [enabled] now, never a value taken once at the session's start. */
    fun feedEnabled(context: Context): () -> Boolean = { enabled(context) }

    /**
     * Stores the choice (Settings > Voice & video). It counts from the next ring or call: a call
     * already in Telecom goes on, and registration is not undone.
     */
    fun setOn(context: Context, on: Boolean) {
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit().putBoolean(KEY, on).apply()
    }
}

/**
 * The process's Telecom: one registration at app start, one coroutine scope that outlives every
 * activity, service and session (`addCall` suspends for a call's life), and the controller of the
 * running session, which the notification's Decline and [app.semaphorechat.android.CallService]
 * reach without holding the session. Refused by the phone, [registered] is false, Settings has no
 * switch, no session gets a controller, and every ring takes the path it took before Telecom.
 * Registered, the session has its controller, and the switch ([TelecomSwitch.isOn]) is read live by
 * the feed: off, no ring or call reaches Telecom; a change counts from the next one, never for one
 * in Telecom.
 */
object TelecomRuntime {
    private const val TAG = "SemaphoreTelecom"

    /** Process-wide: a call's `addCall` runs here until Telecom ends it. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile
    var platform: TelecomPlatform? = null
        private set

    /** Registration succeeded (the switch's own state is [TelecomSwitch.isOn]). */
    @Volatile
    var registered: Boolean = false
        private set

    /** The running session's controller, or null (no session, or Telecom is off). */
    @Volatile
    var controller: TelecomCallController? = null

    /**
     * Registers with Telecom, whatever the switch says, so it can be turned on without a restart
     * ([app.semaphorechat.android.SemaphoreApp]'s `onCreate`, before any session). Never throws: a
     * failure leaves Telecom off.
     */
    fun init(context: Context, make: (Context) -> TelecomPlatform = { CoreTelecomPlatform(it, scope) }) {
        if (platform != null) return
        try {
            val real = make(context)
            platform = real
            registered = real.register()
            if (registered) IncomingCallNotification.createAnsweringChannel(context)
        } catch (failed: Throwable) {
            AppLog.w(TAG, "telecom off: ${failed.javaClass.simpleName}")
            registered = false
        }
    }

    /**
     * Stores the switch and registers afresh, as the app's start does, for the tests: the running
     * session keeps what it was made with, so they change it before one starts.
     */
    internal fun switchForTest(context: Context, on: Boolean, make: ((Context) -> TelecomPlatform)? = null) {
        resetForTest(context)
        context.getSharedPreferences(TelecomSwitch.FILE, Context.MODE_PRIVATE).edit().putBoolean(TelecomSwitch.KEY, on).commit()
        if (make != null) init(context, make) else init(context)
    }

    /** The server of the [controller]'s session. */
    @Volatile
    var serverOfController: () -> String? = { null }

    /** Whether a ring of [server]'s is the [controller]'s to hear of. */
    fun holds(server: String?): Boolean = serverOfController().let { it == null || server == null || it == server }

    /** For tests: no stored choice and nothing registered, as before the app's start. */
    internal fun resetForTest(context: Context) {
        context.getSharedPreferences(TelecomSwitch.FILE, Context.MODE_PRIVATE).edit().remove(TelecomSwitch.KEY).commit()
        platform = null
        registered = false
    }

    /** Whether Telecom holds a call now: [app.semaphorechat.android.CallService] takes the `phoneCall` type for it. */
    fun tracksCall(): Boolean = controller?.tracked?.value?.isNotEmpty() == true

    /** For tests: a running session's controller without starting a session. */
    internal fun controllerForTest(value: TelecomCallController?) {
        controller = value
    }
}

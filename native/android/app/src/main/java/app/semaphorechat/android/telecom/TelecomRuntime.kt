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
     * Off until calls are complete in Telecom (audio routes, hold and the Settings switch: #1008,
     * steps 4 to 6). Until then only the device tests turn it on, or on a debug build a
     * `shared_prefs/telecom.xml` written with `run-as`.
     */
    const val DEFAULT = false

    fun isOn(context: Context): Boolean =
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).getBoolean(KEY, DEFAULT)
}

/**
 * The process's Telecom: one registration at app start, one coroutine scope that outlives every
 * activity, service and session (`addCall` suspends for a call's life), and the controller of the
 * running session, which the notification's Decline and [app.semaphorechat.android.CallService]
 * reach without holding the session. Switched off ([TelecomSwitch]) or refused, [registered] is
 * false, no session gets a controller, and every ring takes the path it took before Telecom.
 */
object TelecomRuntime {
    private const val TAG = "SemaphoreTelecom"

    /** Process-wide: a call's `addCall` runs here until Telecom ends it. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile
    var platform: TelecomPlatform? = null
        private set

    /** Registration succeeded, and the switch is on. */
    @Volatile
    var registered: Boolean = false
        private set

    /** The running session's controller, or null (no session, or Telecom is off). */
    @Volatile
    var controller: TelecomCallController? = null

    /**
     * Registers with Telecom when the switch is on ([app.semaphorechat.android.SemaphoreApp]'s
     * `onCreate`, before any session). Never throws: a failure leaves Telecom off.
     */
    fun init(context: Context, make: (Context) -> TelecomPlatform = { CoreTelecomPlatform(it, scope) }) {
        if (!TelecomSwitch.isOn(context)) return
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
     * Turns the switch on or off and applies it, for the tests: the running session keeps what it
     * was made with, so they change it before one starts.
     */
    internal fun switchForTest(context: Context, on: Boolean, make: ((Context) -> TelecomPlatform)? = null) {
        context.getSharedPreferences(TelecomSwitch.FILE, Context.MODE_PRIVATE).edit().putBoolean(TelecomSwitch.KEY, on).commit()
        platform = null
        registered = false
        if (make != null) init(context, make) else init(context)
    }

    /** Whether Telecom holds a call now: [app.semaphorechat.android.CallService] takes the `phoneCall` type for it. */
    fun tracksCall(): Boolean = controller?.tracked?.value?.isNotEmpty() == true

    /** For tests: a running session's controller without starting a session. */
    internal fun controllerForTest(value: TelecomCallController?) {
        controller = value
    }
}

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
     * Off until the device test has passed (#1008, step 7): a last small change flips it. Until then
     * nothing of Telecom exists unless a choice is stored: the device tests store one
     * ([TelecomRuntime.switchForTest]), or on a debug build a `shared_prefs/telecom.xml` written with
     * `run-as`, and then Settings > Voice & video shows the switch.
     */
    const val DEFAULT = false

    /** Whether DM calls go through Telecom now. Read live: a change counts from the next ring or call. */
    fun isOn(context: Context): Boolean =
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).getBoolean(KEY, DEFAULT)

    /**
     * Whether the feature is offered at all: [DEFAULT] is on, or the person (or a device test)
     * stored a choice. Only then does the process register with Telecom and Settings show the
     * switch; with [DEFAULT] false and nothing stored, nothing of Telecom exists.
     */
    fun offered(context: Context): Boolean =
        DEFAULT || context.getSharedPreferences(FILE, Context.MODE_PRIVATE).contains(KEY)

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
 * reach without holding the session. Not [TelecomSwitch.offered], or refused, [registered] is
 * false, no session gets a controller, and every ring takes the path it took before Telecom.
 * Offered and registered, the session has its controller, and the switch itself ([TelecomSwitch.isOn])
 * is read live by the feed: a change counts from the next ring or call, never for one in Telecom.
 */
object TelecomRuntime {
    private const val TAG = "SemaphoreTelecom"

    /** Process-wide: a call's `addCall` runs here until Telecom ends it. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile
    var platform: TelecomPlatform? = null
        private set

    /** The feature is offered and registration succeeded (the switch's own state is [TelecomSwitch.isOn]). */
    @Volatile
    var registered: Boolean = false
        private set

    /** The running session's controller, or null (no session, or Telecom is off). */
    @Volatile
    var controller: TelecomCallController? = null

    /**
     * Registers with Telecom when the feature is [TelecomSwitch.offered] ([app.semaphorechat.android.SemaphoreApp]'s
     * `onCreate`, before any session). Never throws: a failure leaves Telecom off.
     */
    fun init(context: Context, make: (Context) -> TelecomPlatform = { CoreTelecomPlatform(it, scope) }) {
        if (!TelecomSwitch.offered(context)) return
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
     * Stores the switch and registers when it is on, for the tests: the running session keeps what it
     * was made with, so they change it before one starts. Off stores false and registers nothing.
     */
    internal fun switchForTest(context: Context, on: Boolean, make: ((Context) -> TelecomPlatform)? = null) {
        context.getSharedPreferences(TelecomSwitch.FILE, Context.MODE_PRIVATE).edit().putBoolean(TelecomSwitch.KEY, on).commit()
        platform = null
        registered = false
        if (!on) return
        if (make != null) init(context, make) else init(context)
    }

    /** For tests: removes the stored choice, so the feature is not offered again (off stores false, which counts as offered). */
    internal fun forgetForTest(context: Context) {
        context.getSharedPreferences(TelecomSwitch.FILE, Context.MODE_PRIVATE).edit().remove(TelecomSwitch.KEY).commit()
    }

    /** Whether Telecom holds a call now: [app.semaphorechat.android.CallService] takes the `phoneCall` type for it. */
    fun tracksCall(): Boolean = controller?.tracked?.value?.isNotEmpty() == true

    /** For tests: a running session's controller without starting a session. */
    internal fun controllerForTest(value: TelecomCallController?) {
        controller = value
    }
}

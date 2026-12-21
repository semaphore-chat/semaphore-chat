// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import android.content.Context
import app.semaphorechat.android.AppLog
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/**
 * The process's Telecom: one registration at app start, one coroutine scope that outlives every
 * activity, service and session (`addCall` suspends for a call's life), and the controller of the
 * running session, which the notification's Decline and [app.semaphorechat.android.CallService]
 * reach without holding the session. A refusal leaves [registered] false, and every ring then
 * takes the path it took before Telecom.
 */
object TelecomRuntime {
    private const val TAG = "SemaphoreTelecom"

    /** Process-wide: a call's `addCall` runs here until Telecom ends it. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile
    var platform: TelecomPlatform? = null
        private set

    /** Registration succeeded. */
    @Volatile
    var registered: Boolean = false
        private set

    /** The running session's controller, or null (no session, or Telecom is off). */
    @Volatile
    var controller: TelecomCallController? = null

    /** Registers with Telecom once ([SemaphoreApp.onCreate]). Never throws: a failure leaves Telecom off. */
    fun init(context: Context) {
        if (platform != null) return
        try {
            val real = CoreTelecomPlatform(context, scope)
            platform = real
            registered = real.register()
        } catch (failed: Throwable) {
            AppLog.w(TAG, "telecom off: ${failed.javaClass.simpleName}")
            registered = false
        }
    }

    /** Whether Telecom holds a call now: [app.semaphorechat.android.CallService] takes the `phoneCall` type for it. */
    fun tracksCall(): Boolean = controller?.tracked?.isNotEmpty() == true
}

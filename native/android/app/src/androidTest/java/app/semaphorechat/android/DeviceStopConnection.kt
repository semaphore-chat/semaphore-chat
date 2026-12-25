// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.compose.ui.test.junit4.ComposeTestRule

/** How long the service has to stay down before a teardown believes it: longer than a late start takes. */
private const val STAYS_STOPPED_MS = 2_000L

/**
 * For a teardown: stops [ConnectionService], again each time it runs, until it has stayed stopped.
 * One stop is not enough right after a sign-in: PushController.refresh reads the delivery facts from
 * the server before it starts the service (Push.kt, `applyDelivery`), and that start can come after
 * the stop. Not for a test that checks a stop: it would stop the service for the app.
 */
internal fun stopConnectionForGood(context: Context, compose: ComposeTestRule, timeoutMs: Long = 30_000) {
    val deadline = System.nanoTime() + timeoutMs * 1_000_000
    ConnectionService.stop(context)
    var stoppedSince = System.nanoTime()
    while (System.nanoTime() - stoppedSince < STAYS_STOPPED_MS * 1_000_000) {
        if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for the service to stay stopped")
        if (ConnectionService.running) {
            ConnectionService.stop(context)
            stoppedSince = System.nanoTime()
        }
        Thread.sleep(50)
    }
}

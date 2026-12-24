// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only

package app.semaphorechat.android

import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.fakecontrol.fakeControl
import org.junit.runner.Description
import org.junit.runner.notification.RunListener

/**
 * Every device test leaves the shared fake server as it found it (#1312): after each one, its
 * `reset` control puts the scenario back, so no test sees what an earlier one kicked, renamed or
 * posted. Registered for the whole run (app/build.gradle.kts, the `listener` argument), so a new
 * test class needs nothing for it.
 */
class FakeServerResetListener : RunListener() {
    override fun testFinished(description: Description) {
        val server = InstrumentationRegistry.getArguments().getString("server") ?: return
        fakeControl(server, "reset", "{}")
    }
}

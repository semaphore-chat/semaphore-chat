// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.util.Log

/**
 * Where the call notification's Answer and tap (and the full-screen ring's Answer) land. It is not
 * exported, so only this app's own PendingIntents reach it. It passes the tap to [SemaphoreHost],
 * opens [MainActivity] with nothing in the intent, and closes.
 */
class CallIntentActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val answer = intent?.action == IncomingCallNotification.ACTION_ANSWER
        val show = intent?.action == IncomingCallNotification.ACTION_SHOW
        val ring = if (answer || show) RingExtras.of(intent?.extras) else null
        if (ring != null) {
            // Answered: the ring stops now, before the join (core stops its own as it joins).
            if (answer) IncomingCallNotification.withdraw(this, ring.dmGroupId)
            Log.i("SemaphoreRing", if (answer) "answer tapped" else "ring tapped")
            SemaphoreHost.callTapped(CallTap(ring, answer))
        }
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
        )
        finish()
    }
}

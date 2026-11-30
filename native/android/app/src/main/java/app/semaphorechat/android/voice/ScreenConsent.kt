// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.content.Intent
import java.util.concurrent.atomic.AtomicReference

/**
 * The user's consent to one screen share: the result the system's MediaProjection dialog handed
 * the activity, waiting for the engine to start the share with it.
 *
 * Taken once. Android 14 lets a consent start one projection only, so every share asks again; a
 * consent that is never used is replaced by the next one, and dropped when the share fails, when a
 * start is refused before the engine takes it, and when the call is left or rejoined.
 */
object ScreenConsent {
    private val waiting = AtomicReference<Intent?>(null)

    /** The dialog said yes: [data] is its result intent. */
    fun offer(data: Intent) {
        waiting.set(data)
    }

    /** Whether a consent is waiting. */
    fun waiting(): Boolean = waiting.get() != null

    /** The waiting consent, which no one else can take after this. */
    fun take(): Intent? = waiting.getAndSet(null)

    /** Drops a waiting consent (the call ended before the share started). */
    fun clear() {
        waiting.set(null)
    }
}

// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences

/** How this device shows a call. A device preference, the same for every account. */
interface CallViewStorage {
    /** "Only show people sharing" (Call options). */
    var onlySharing: Boolean
}

/** A [CallViewStorage] that lasts as long as the process (tests, and a platform without one). */
class MemoryCallView : CallViewStorage {
    override var onlySharing = false
}

class PrefsCallView(private val prefs: SharedPreferences) : CallViewStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override var onlySharing: Boolean
        get() = runCatching { prefs.getBoolean(ONLY_SHARING, false) }.getOrDefault(false)
        set(value) {
            prefs.edit().putBoolean(ONLY_SHARING, value).apply()
        }

    companion object {
        const val FILE = "call-view"
        private const val ONLY_SHARING = "onlySharing"
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences

/** Settings > Updates on this phone, and when the last check ran. A device preference. */
interface UpdateStorage {
    var automatic: Boolean
    var lastChecked: Long

    /** The version whose update row was closed. */
    var dismissedVersion: String?
}

class PrefsUpdateStorage(private val prefs: SharedPreferences) : UpdateStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override var automatic: Boolean
        get() = runCatching { prefs.getBoolean(AUTOMATIC, true) }.getOrDefault(true)
        set(value) {
            prefs.edit().putBoolean(AUTOMATIC, value).apply()
        }

    override var lastChecked: Long
        get() = runCatching { prefs.getLong(LAST_CHECKED, 0L) }.getOrDefault(0L)
        set(value) {
            prefs.edit().putLong(LAST_CHECKED, value).apply()
        }

    override var dismissedVersion: String?
        get() = runCatching { prefs.getString(DISMISSED, null) }.getOrNull()
        set(value) {
            prefs.edit().putString(DISMISSED, value).apply()
        }

    companion object {
        const val FILE = "updates"
        const val AUTOMATIC = "automatic"
        const val LAST_CHECKED = "last_checked"
        const val DISMISSED = "dismissed_version"
    }
}

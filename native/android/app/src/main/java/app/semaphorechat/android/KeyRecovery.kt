// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.SystemClock
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import java.io.File
import java.security.InvalidKeyException
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.IllegalBlockSizeException

/** The waits before a failed Keystore call is tried again. */
internal val RETRY_DELAYS_MS = longArrayOf(100, 400)

/** The [KeyFailure.Broken] calls [KeyRecovery] counts to. */
private const val BROKEN_CALLS = 5

/** The least time between two calls it counts. */
private const val BROKEN_GAP_MS = 60L * 60 * 1000

/** What a failed Keystore call says about the key. */
internal enum class KeyFailure {
    /** Android says the key is gone. */
    Gone,

    /** The key didn't work. */
    Broken,

    /** The Keystore didn't answer. */
    Busy,
}

/**
 * Runs [KeystoreSecretStore]'s Keystore calls, and tries a failed one again. [reset] deletes the
 * key. [marker] holds "<calls counted> <time of the last one, since boot>".
 */
internal class KeyRecovery(
    private val marker: File,
    private val reset: () -> Unit,
    private val failureOf: (Throwable) -> KeyFailure? = ::keyFailure,
    private val sinceBootMs: () -> Long = SystemClock::elapsedRealtime,
    private val pause: (Long) -> Unit = Thread::sleep,
) {
    /** Runs [work], which uses the key. */
    fun <T> run(work: () -> T): T {
        var attempt = 0
        while (true) {
            try {
                return work().also { marker.delete() }
            } catch (error: Exception) {
                val failure = failureOf(error) ?: throw error
                if (failure != KeyFailure.Gone) {
                    if (attempt < RETRY_DELAYS_MS.size) {
                        pause(RETRY_DELAYS_MS[attempt++])
                        continue
                    }
                    if (failure == KeyFailure.Busy || !counted()) throw error
                }
                AppLog.e("semaphore", "making a new Keystore key", error)
                reset()
                marker.delete()
                return work()
            }
        }
    }

    /** Counts a [KeyFailure.Broken] call: whether that was the last of [BROKEN_CALLS]. */
    private fun counted(): Boolean {
        val saved = runCatching { marker.readText().trim().split(' ').map(String::toLong) }.getOrNull()?.takeIf { it.size == 2 }
        val now = sinceBootMs()
        val calls = if (saved == null) {
            1
        } else {
            // Time since boot starts over at a reboot.
            val ago = if (now >= saved[1]) now - saved[1] else now
            if (ago < BROKEN_GAP_MS) return false
            saved[0] + 1
        }
        if (calls >= BROKEN_CALLS) return true
        runCatching {
            marker.parentFile?.mkdirs()
            marker.writeText("$calls $now")
        }
        return false
    }
}

/** `KeyStore.getKey`'s message for a [KeyPermanentlyInvalidatedException] (AOSP's `AndroidKeyStoreSpi`). */
private const val INVALIDATED_TEXT = "User changed or deleted their auth credentials"

/** What [error] is, or null when it isn't the Keystore's. */
internal fun keyFailure(error: Throwable): KeyFailure? = when {
    generateSequence(error) { it.cause }.take(8).any { it is KeyPermanentlyInvalidatedException } -> KeyFailure.Gone
    error is UnrecoverableKeyException && error.message == INVALIDATED_TEXT -> KeyFailure.Gone
    // Android 12's BackendBusyException and KeyStoreConnectException are ProviderExceptions; an
    // operation that fails half way ends as IllegalBlockSizeException.
    error is UserNotAuthenticatedException || error is ProviderException || error is IllegalBlockSizeException -> KeyFailure.Busy
    error is InvalidKeyException || error is UnrecoverableKeyException -> KeyFailure.Broken
    else -> null
}

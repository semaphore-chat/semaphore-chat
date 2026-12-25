// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import uniffi.semaphore.KeepAwakeHost

/**
 * Core's sleep inhibitor on Android: a partial wake lock (the CPU stays up; the screen may go) and
 * a Wi-Fi lock (the call keeps its network) while a call runs. Core toggles it when a call starts
 * connecting and when it ends, never twice the same way; both operations are safe to repeat
 * anyway. [UploadService] holds one of its own, under its own [tag].
 *
 * Installed with [uniffi.semaphore.SemaphoreCore.setKeepAwake] where the host builds core.
 */
class KeepAwake(context: Context, private val tag: String = "semaphore:call") : KeepAwakeHost {
    private val power = checkNotNull(context.getSystemService(PowerManager::class.java)) {
        "no PowerManager"
    }
    private val wifi = context.getSystemService(WifiManager::class.java)

    private val guard = Any()
    private var held = false
    private var wake: PowerManager.WakeLock? = null
    private var network: WifiManager.WifiLock? = null

    override fun set(on: Boolean): Boolean = synchronized(guard) {
        if (on == held) return true
        if (on) {
            if (!acquire()) return false
        } else {
            release()
        }
        held = on
        true
    }

    private fun acquire(): Boolean {
        val wakeLock = try {
            power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, tag)
        } catch (failed: RuntimeException) {
            return false
        }
        var wifiLock: WifiManager.WifiLock? = null
        return try {
            wifiLock = wifi?.createWifiLock(
                // LOW_LATENCY only holds while the app is in the foreground with the screen on;
                // HIGH_PERF is the one that keeps a call's network on 29–33 (and below 34).
                if (Build.VERSION.SDK_INT >= 34) {
                    WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                } else {
                    WifiManager.WIFI_MODE_FULL_HIGH_PERF
                },
                tag,
            )
            wakeLock.setReferenceCounted(false)
            wifiLock?.setReferenceCounted(false)
            wakeLock.acquire()
            wifiLock?.acquire()
            wake = wakeLock
            network = wifiLock
            true
        } catch (failed: RuntimeException) {
            runCatching { wakeLock.release() }
            runCatching { wifiLock?.release() }
            false
        }
    }

    private fun release() {
        runCatching { wake?.release() }
        runCatching { network?.release() }
        wake = null
        network = null
    }
}

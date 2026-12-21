// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.ConcurrentHashMap

/**
 * Keeps the process alive while a DM rings through Telecom (#1008). A cached process is frozen
 * within seconds, and a frozen one never gets a headset, car or watch Answer (the Telecom spike:
 * "client failed to complete the [onAnswer] transaction"). A `phoneCall` foreground service is
 * what Telecom expects of a self-managed call.
 *
 * Started when Telecom accepts the ring, stopped when that call is answered, declined or over
 * ([RingService.stop]), and by its own timeout ([MAX_MS]) in any case: a ring lasts 30 seconds.
 * `START_NOT_STICKY`. A start the system refuses is logged and skipped: the ring still shows,
 * the headset Answer then depends on the process being alive.
 */
class RingService : Service() {
    private val handler = Handler(Looper.getMainLooper())
    private val timeout = Runnable { stopSelf() }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stop()
            return START_NOT_STICKY
        }
        AndroidNotifier.createChannels(this)
        val name = intent?.getStringExtra(EXTRA_NAME).orEmpty()
        val notification: Notification = NotificationCompat.Builder(this, NotifyChannels.CONNECTION)
            .setSmallIcon(android.R.drawable.stat_sys_phone_call)
            .setContentTitle(RingText.title(Ring("", name, "", name, false, 0, 0)))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setOngoing(true)
            .setSilent(true)
            .build()
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification,
                if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL else 0,
            )
            AppLog.i(TAG, "ring service running")
        } catch (refused: RuntimeException) {
            AppLog.w(TAG, "ring service not running: ${refused.javaClass.simpleName}")
            rings.clear()
            stopSelf()
            return START_NOT_STICKY
        }
        handler.removeCallbacks(timeout)
        handler.postDelayed(timeout, MAX_MS)
        return START_NOT_STICKY
    }

    private fun stop() {
        handler.removeCallbacks(timeout)
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        handler.removeCallbacks(timeout)
        rings.clear()
        AppLog.i(TAG, "ring service stopped")
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SemaphoreRing"
        private const val NOTIFICATION_ID = 0x5e3c
        private const val ACTION_STOP = "app.semaphorechat.android.action.RING_STOP"
        private const val EXTRA_NAME = "name"

        /** A ring's 30 seconds, and a little over for the answer to land. */
        const val MAX_MS = RING_MS + 15_000L

        private val rings = ConcurrentHashMap.newKeySet<String>()

        /** Whether a ring holds the service (the tests read it). */
        fun holding(): Set<String> = rings.toSet()

        /** A ring of [dmGroupId] was accepted by Telecom: keep the process up for it. */
        fun start(context: Context, dmGroupId: String, name: String) {
            rings.add(dmGroupId)
            try {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, RingService::class.java).putExtra(EXTRA_NAME, name),
                )
            } catch (refused: RuntimeException) {
                rings.remove(dmGroupId)
                AppLog.w(TAG, "ring service not started: ${refused.javaClass.simpleName}")
            }
        }

        /** The ring of [dmGroupId] is over (answered, declined, ended): the service goes with the last one. */
        fun stop(context: Context, dmGroupId: String) {
            if (!rings.remove(dmGroupId) || rings.isNotEmpty()) return
            runCatching { context.startService(Intent(context, RingService::class.java).setAction(ACTION_STOP)) }
                .onFailure { runCatching { context.stopService(Intent(context, RingService::class.java)) } }
        }
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * Runs a message notification's Reply or Mark as read: both go over core's socket, so this
 * starts core if the process was not running (a push woke nothing but the notification), keeps it
 * connected while the action runs ([SemaphoreHost.notificationAction]), and lets it suspend again
 * after. A short foreground service: a notification action may start one from the background, and
 * it outlives a broadcast receiver's ten seconds when the network is slow. Its own notification is
 * silent and, on Android 12+, never shows for an action that ends within ten seconds.
 */
class NotificationActionService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val notifier by lazy { AndroidNotifier(this) }
    private var running = 0
    private var lastStartId = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Foreground first, whatever the intent: a service started as a foreground one must be.
        ServiceCompat.startForeground(
            this,
            NOTIFICATION_ID,
            working(),
            if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE else 0,
        )
        lastStartId = startId
        val action = intent?.let(NotificationActions::parse)
        if (action == null) {
            Log.i(TAG, "ignored an action intent this build does not understand")
            finishIfIdle()
            return START_NOT_STICKY
        }
        running++
        SemaphoreHost.notificationAction(true)
        scope.launch {
            val handler = NotificationActionHandler(
                core = {
                    // Starting core here also starts its session restore (AppModel).
                    runCatching { SemaphoreActionCore(SemaphoreHost.get(applicationContext).host.core()) }.getOrNull()
                },
                notifier = notifier,
            )
            val done = runCatching { handler.handle(action) }.getOrDefault(false)
            Log.i(TAG, "${action.javaClass.simpleName} on a ${action.target.tag.substringBefore(':')}: ${if (done) "done" else "not done"}")
            synchronized(this@NotificationActionService) {
                running--
                SemaphoreHost.notificationAction(false)
                finishIfIdle()
            }
        }
        return START_NOT_STICKY
    }

    private fun finishIfIdle() {
        if (running > 0) return
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf(lastStartId)
    }

    /** The short service's time is up (about three minutes): it must stop now. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.i(TAG, "timed out")
        stopSelf()
    }

    @Deprecated("API 34's form; 35 calls the one with the type")
    override fun onTimeout(startId: Int) {
        Log.i(TAG, "timed out")
        stopSelf()
    }

    override fun onDestroy() {
        scope.cancel()
        // Whatever was still running no longer holds core connected.
        repeat(running) { SemaphoreHost.notificationAction(false) }
        running = 0
        super.onDestroy()
    }

    private fun working(): Notification {
        AndroidNotifier.createChannels(this)
        return NotificationCompat.Builder(this, NotifyChannels.CONNECTION)
            .setSmallIcon(R.drawable.ic_stat_semaphore)
            .setColor(getColor(R.color.brand_accent))
            .setContentTitle(getString(R.string.notify_action_working))
            .setSilent(true)
            .setOngoing(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_DEFERRED)
            .build()
    }

    companion object {
        private const val TAG = "SemaphoreNotifyAction"
        const val NOTIFICATION_ID = 0x5e4d
    }
}

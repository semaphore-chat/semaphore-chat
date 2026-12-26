// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.net.URI
import java.util.concurrent.atomic.AtomicInteger
import org.unifiedpush.android.connector.UnifiedPush

/**
 * A foreground service that keeps core's connection open while the app is in the background, so
 * core's notifications still arrive (no Play Services push on F-Droid; D8's UnifiedPush falls back
 * to this). While it runs, [SemaphoreHost.backgroundedNow] leaves core connected. Its ongoing
 * "Connected to <host>" notification has a Disconnect action, which stops it and suspends core.
 *
 * Started only from the visible activity (`onStart`, or right after sign-in or the permission),
 * never at boot, and `START_NOT_STICKY`: a process the system ends stays ended until the app opens.
 */
open class ConnectionService : Service() {
    /** The command delivered last, for [end]. */
    private var lastStartId = 0

    /** Stopped, but a later command was on its way (see [end]). */
    private var ending = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        when (intent?.action) {
            ACTION_DISCONNECT, ACTION_STOP -> {
                if (ending) {
                    end()
                    return START_NOT_STICKY
                }
                AppLog.i(TAG, if (intent.action == ACTION_DISCONNECT) "disconnect asked" else "stop asked")
                AppLog.d(TAG, "connection service stop reason=${if (intent.action == ACTION_DISCONNECT) "disconnect" else "stop"}")
                stop()
                return START_NOT_STICKY
            }
        }
        ending = false
        val host = intent?.getStringExtra(EXTRA_HOST).orEmpty()
        val servers = intent?.getIntExtra(EXTRA_SERVERS, 1) ?: 1
        AndroidNotifier.createChannels(this)
        val foregroundType = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                connectionNotification(this, host, servers),
                foregroundType,
            )
        } catch (failed: RuntimeException) {
            // POST_NOTIFICATIONS revoked between the check and now, or a start the system no longer
            // allows: a notification that cannot be shown must not end the app.
            AppLog.w(TAG, "not starting: ${failed.javaClass.simpleName}")
            startAnswered()
            end()
            return START_NOT_STICKY
        }
        running = true
        startAnswered()
        SemaphoreHost.keepConnected(true)
        AppLog.i(TAG, "running")
        AppLog.d(TAG, "connection service started")
        AppLog.d(TAG, "connection foreground type set type=$foregroundType")
        AppLog.d(TAG, "notification posted channel=${NotifyChannels.CONNECTION} id=$NOTIFICATION_ID")
        return START_NOT_STICKY
    }

    private fun stop() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        AppLog.d(TAG, "notification cancelled channel=${NotifyChannels.CONNECTION} id=$NOTIFICATION_ID")
        // Stopped as of now: the system's `onDestroy` follows, and `stop` must not send a second
        // command meanwhile.
        running = false
        end()
    }

    /**
     * Ends the service, unless a later command is on its way: that may be a start, which would go
     * down with it. The start then takes over, and any other command ends the service in its turn.
     */
    private fun end() {
        ending = !stopSelfLatest(lastStartId)
    }

    /** `stopSelfResult`, overridable so a test can have a later command on its way. */
    internal open fun stopSelfLatest(startId: Int): Boolean = stopSelfResult(startId)

    override fun onDestroy() {
        running = false
        SemaphoreHost.keepConnected(false)
        AppLog.i(TAG, "stopped")
        AppLog.d(TAG, "connection service stopped")
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SemaphoreConnection"
        const val NOTIFICATION_ID = 0x5e3a
        const val ACTION_DISCONNECT = "app.semaphorechat.android.action.DISCONNECT"
        const val ACTION_STOP = "app.semaphorechat.android.action.STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_SERVERS = "servers"
        const val DISCONNECT = "Disconnect"

        /** Whether the service is started (read by the tests). */
        @Volatile
        var running = false
            private set

        /**
         * Starts asked for whose `startForeground` has not run yet (read by [stop]). A count, and
         * only [startAnswered] takes from it: a stop or an old instance's `onDestroy` can run
         * after the next start was asked for, and must not forget that one.
         */
        private val startsOwed = AtomicInteger()

        /** Held while a command is sent: a stop must not decide on a count another thread's start is changing. */
        private val commands = Any()

        private fun startAnswered() {
            startsOwed.updateAndGet { owed -> maxOf(0, owed - 1) }
        }

        /** For tests: forget a start or run a previous test left (Robolectric keeps statics). */
        internal fun resetForTest() {
            running = false
            startsOwed.set(0)
        }

        /** The host part of a server URL, for the notification ("Connected to chat.example.org"). */
        fun hostOf(server: String?): String =
            server?.let { runCatching { URI(it).host }.getOrNull() }.orEmpty()

        /** The private title: the host, which only the unlocked device sees (see the public version). */
        fun titleOf(host: String, servers: Int = 1): String = when {
            servers > 1 -> "Connected to $servers servers"
            host.isEmpty() -> NotifyText.CONNECTED
            else -> "Connected to $host"
        }

        /**
         * The ongoing notification. Its public version says only that the app is connected: a lock
         * screen, or a notification a guest can see, does not show which server this phone uses.
         */
        fun connectionNotification(context: Context, host: String, servers: Int = 1): Notification {
            val public = NotificationCompat.Builder(context, NotifyChannels.CONNECTION)
                .setSmallIcon(R.drawable.ic_stat_semaphore)
                .setColor(context.getColor(R.color.brand_accent))
                .setContentTitle(NotifyText.APP)
                .setContentText(NotifyText.CONNECTED)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .build()
            val hasDistributor = runCatching { UnifiedPush.getDistributors(context) }
                .getOrDefault(emptyList()).isNotEmpty()
            val bigText = if (hasDistributor) {
                NotifyText.STAYS_CONNECTED
            } else {
                "${NotifyText.STAYS_CONNECTED}\n${NotifyText.INSTALL_DISTRIBUTOR}"
            }
            return NotificationCompat.Builder(context, NotifyChannels.CONNECTION)
                .setSmallIcon(R.drawable.ic_stat_semaphore)
                .setColor(context.getColor(R.color.brand_accent))
                .setContentTitle(titleOf(host, servers))
                .setContentText(NotifyText.STAYS_CONNECTED)
                .setStyle(
                    NotificationCompat.BigTextStyle().bigText(bigText),
                )
                .setOngoing(true)
                .setSilent(true)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setPublicVersion(public)
                .setContentIntent(
                    PendingIntent.getActivity(
                        context,
                        0,
                        Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    ),
                )
                .addAction(
                    0,
                    DISCONNECT,
                    PendingIntent.getService(
                        context,
                        1,
                        Intent(context, ConnectionService::class.java).setAction(ACTION_DISCONNECT),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    ),
                )
                .build()
        }

        /**
         * Starts it, when notifications can be shown: call only while the app is visible (Android
         * refuses a foreground service started from the background). With notifications off it
         * stops a service left running instead: it exists to show them.
         */
        fun start(context: Context, server: String?, servers: Int = 1) {
            val manager = context.getSystemService(NotificationManager::class.java)
            if (!manager.areNotificationsEnabled()) {
                AppLog.i(TAG, "not starting: notifications are off")
                stop(context)
                return
            }
            synchronized(commands) {
                startsOwed.incrementAndGet()
                try {
                    val started = context.startForegroundService(
                        Intent(context, ConnectionService::class.java).putExtra(EXTRA_HOST, hostOf(server))
                            .putExtra(EXTRA_SERVERS, servers),
                    )
                    // Null: the system dropped the start without a word, so none is owed.
                    if (started == null) {
                        startAnswered()
                        AppLog.w(TAG, "not starting: the system dropped the start")
                    }
                } catch (refused: IllegalStateException) {
                    // Android 12+ refuses a start from the background (ForegroundServiceStartNotAllowedException).
                    startAnswered()
                    AppLog.w(TAG, "not starting: ${refused.javaClass.simpleName}")
                }
            }
        }

        /**
         * Stops it (sign-out, notifications turned off, its Disconnect action). While it runs, or a
         * start is still on its way, the stop goes as a command that runs after that start: stopping
         * a service that `startForegroundService` asked for before it called `startForeground` is
         * what Android kills the app for (ForegroundServiceDidNotStartInTimeException), an immediate
         * `stopService` included.
         */
        fun stop(context: Context): Unit = synchronized(commands) {
            val intent = Intent(context, ConnectionService::class.java).setAction(ACTION_STOP)
            if (running || startsOwed.get() > 0) {
                try {
                    context.startService(intent)
                    return
                } catch (refused: IllegalStateException) {
                    // Background start refused (Android 8+): the service is up, so going down is safe.
                    AppLog.w(TAG, "stop not sent as a command: ${refused.javaClass.simpleName}")
                }
            }
            context.stopService(intent)
        }
    }
}

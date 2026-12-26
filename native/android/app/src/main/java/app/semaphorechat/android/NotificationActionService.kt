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
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.cancellation.CancellationException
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
    /** Updates the notification of [server]'s the action was on. */
    private fun notifier(server: String?) = AndroidNotifier(this, server = { server })
    // Stopping the service takes its foreground notification with it. stopSelfResult does nothing
    // when a newer start came in meanwhile, so that start's action keeps the foreground.
    private val runs = ActionRuns(hold = { on -> SemaphoreHost.notificationAction(on) }) { startId -> stopSelfResult(startId) }

    override fun onBind(intent: Intent?): IBinder? = null

    /**
     * Accept and Decline are redelivered if the process dies while one runs (their buttons are
     * gone then). The redelivered start sends nothing: it puts the buttons back.
     */
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val friend = intent?.let { NotificationActions.parseFriend(it.action, it.extras) }
        val redelivered = flags and START_FLAG_REDELIVERY != 0
        // Foreground first, whatever the intent: a service started as a foreground one must be.
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                working(),
                if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE else 0,
            )
            AppLog.d(TAG, "notification posted channel=${NotifyChannels.CONNECTION} id=$NOTIFICATION_ID")
        } catch (refused: IllegalStateException) {
            // A restart in the background may not go foreground; restoring the buttons needs no more.
            if (!redelivered) throw refused
            AppLog.w(TAG, "not in the foreground: ${refused.javaClass.simpleName}")
        }
        if (redelivered && friend != null) {
            notifier(friend.server ?: Servers.byId(this, null)?.id).friendRequestFailed(friend, SHARE_NOT_CONNECTED)
            runs.idle(startId)
            return START_NOT_STICKY
        }
        val action = intent?.takeIf { friend == null }?.let(NotificationActions::parse)
        if (action == null && friend == null) {
            AppLog.i(TAG, "ignored an action intent this build does not understand")
            runs.idle(startId)
            return START_NOT_STICKY
        }
        val kind = when (action) {
            is NotificationAction.Reply -> "reply"
            is NotificationAction.MarkRead -> "mark_read"
            null -> if (friend?.accept == true) "accept_friend" else "decline_friend"
        }
        val tag = action?.target?.tag ?: checkNotNull(friend).tag
        AppLog.d(TAG, "notification action invoked kind=$kind tag=$tag message=${action?.target?.tap?.link?.messageId ?: "none"}")
        // The server the notification came from, whichever is on screen; an older build's names
        // none and is the legacy server's.
        val from = action?.target?.tap?.server ?: friend?.server
        val server = Servers.byId(this, from)?.id ?: from
        val run = runs.begin(startId)
        scope.launch {
            val what = "$kind on a ${tag.substringBefore(':')}"
            try {
                val handler = NotificationActionHandler(
                    core = {
                        // Starting core here also starts its session restore (AppModel).
                        runCatching {
                            SemaphoreHost.get(applicationContext)
                            val session = checkNotNull(SemaphoreHost.server(server))
                            session.model.actionBegan()
                            SemaphoreActionCore(session.host.core())
                        }.getOrNull()
                    },
                    notifier = notifier(server),
                )
                val done = if (action != null) handler.handle(action) else handler.friend(checkNotNull(friend))
                AppLog.i(TAG, "$what: ${if (done) "done" else "not done"}")
            } catch (cancelled: CancellationException) {
                AppLog.i(TAG, "$what: cancelled")
                throw cancelled
            } catch (failed: Exception) {
                AppLog.w(TAG, "$what: ${failed.javaClass.simpleName}")
            } finally {
                run.release()
            }
        }
        return if (friend != null) START_REDELIVER_INTENT else START_NOT_STICKY
    }

    /** The short service's time is up (about three minutes): it must stop now. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        AppLog.i(TAG, "timed out")
        stopSelf()
    }

    @Deprecated("API 34's form; 35 calls the one with the type")
    override fun onTimeout(startId: Int) {
        AppLog.i(TAG, "timed out")
        stopSelf()
    }

    override fun onDestroy() {
        // A Reply still running says "Not sent" with its text (NotificationActionHandler.reply).
        scope.cancel()
        // Whatever was still running no longer holds core connected: released here, once each.
        runs.close()
        AppLog.d(TAG, "notification cancelled channel=${NotifyChannels.CONNECTION} id=$NOTIFICATION_ID")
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

/**
 * The service's running actions. Each holds core connected ([hold] true) from [begin] until its
 * [Run.release], which releases exactly once however often it is called; the count and the last
 * start id change under one lock. When the last one ends, [stop] stops the service with the
 * newest start id, so a start that came in meanwhile isn't stopped under its action. [close] (the
 * service is gone) releases what is still running and never stops again.
 */
class ActionRuns(private val hold: (Boolean) -> Unit, private val stop: (startId: Int) -> Unit) {
    private val lock = Any()
    private val running = mutableSetOf<Run>()
    private var lastStartId = 0
    private var closed = false

    inner class Run internal constructor() {
        private val released = AtomicBoolean(false)

        fun release() {
            if (!released.compareAndSet(false, true)) return
            val stopId = synchronized(lock) {
                running.remove(this)
                hold(false)
                lastStartId.takeIf { running.isEmpty() && !closed }
            }
            stopId?.let(stop)
        }
    }

    fun begin(startId: Int): Run = synchronized(lock) {
        lastStartId = startId
        hold(true)
        Run().also { running += it }
    }

    /** A start with nothing to run: stops the service if nothing else is running. */
    fun idle(startId: Int) {
        val stopId = synchronized(lock) {
            lastStartId = startId
            startId.takeIf { running.isEmpty() && !closed }
        }
        stopId?.let(stop)
    }

    val count: Int get() = synchronized(lock) { running.size }

    fun close() {
        val left = synchronized(lock) {
            closed = true
            running.toList()
        }
        left.forEach { it.release() }
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * A `dataSync` foreground service that keeps the process alive while files upload after the app
 * left the screen (#1622), and shows how far they are. [UploadWatch] says what to show and when
 * to end; the service only ever ends itself, so a stop can't come before `startForeground`.
 * `START_NOT_STICKY`: core can't resume an upload in a new process.
 */
open class UploadService : Service() {
    private val scope = MainScope()
    private var updates: Job? = null
    private var lastStartId = 0
    private var foreground = false
    private var awake: KeepAwake? = null

    override fun onBind(intent: Intent?): IBinder? = null

    /** Every server's, the one the app is on first. */
    internal open fun watches(): List<UploadWatch> =
        (listOfNotNull(SemaphoreHost.current()) + SemaphoreHost.servers()).distinct().map { it.uploads }

    /** Those with something on its way. */
    private fun uploading(): List<UploadWatch> = watches().filter { it.uploading() }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        var watch = uploading().firstOrNull() ?: watches().firstOrNull()
        if (intent?.action == ACTION_CANCEL) {
            AppLog.i(TAG, "cancel asked")
            // Every server's: the one notification stands for them all.
            uploading().forEach { it.cancel() }
            if (!foreground) stopSelfResult(startId)
            return START_NOT_STICKY
        }
        AndroidNotifier.createChannels(this)
        // Android wants the notification even when everything finished in the meantime.
        val notice = watch?.progress?.value ?: UploadText.preparing()
        try {
            enterForeground(UploadNotification.build(this, notice))
        } catch (failed: RuntimeException) {
            AppLog.w(TAG, "not starting: ${failed.javaClass.simpleName}")
            uploading().forEach { it.startRefused() }
            stopSelf()
            return START_NOT_STICKY
        }
        foreground = true
        running = true
        awake = awake ?: KeepAwake(this, "semaphore:upload").also { it.set(true) }
        AppLog.d(TAG, "upload service started")
        if (watch == null) {
            stopSelfResult(startId)
            return START_NOT_STICKY
        }
        updates?.cancel()
        updates = scope.launch {
            var posted = 0L
            val manager = getSystemService(NotificationManager::class.java)
            var following: UploadWatch = watch ?: return@launch
            while (true) {
                val watched = following
                val posting = launch {
                    watched.progress.filterNotNull().collectLatest { notice ->
                        // At most once a second: Android drops a faster one.
                        delay(posted + UPDATE_EVERY_MS - SystemClock.elapsedRealtime())
                        posted = SystemClock.elapsedRealtime()
                        manager.notify(UploadNotification.PROGRESS_ID, UploadNotification.build(this@UploadService, notice))
                    }
                }
                // Until this one has nothing left to show; an update still waiting its turn goes.
                watched.progress.first { it == null }
                posting.cancel()
                // Another server's may still be going, and it asked for this service already.
                following = uploading().firstOrNull { it !== following && it.progress.value != null } ?: break
            }
            stopSelfResult(lastStartId)
        }
        return START_NOT_STICKY
    }

    internal open fun enterForeground(notification: Notification) {
        ServiceCompat.startForeground(
            this,
            UploadNotification.PROGRESS_ID,
            notification,
            if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0,
        )
    }

    /** Android 15's limit on `dataSync` time: the service must end within seconds. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        AppLog.w(TAG, "timed out")
        uploading().forEach { it.timedOut() }
        stopSelf()
    }

    override fun onDestroy() {
        running = false
        scope.cancel()
        awake?.set(false)
        AppLog.d(TAG, "upload service stopped")
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SemaphoreUpload"
        private const val UPDATE_EVERY_MS = 1_000L
        const val ACTION_CANCEL = "app.semaphorechat.android.action.CANCEL_UPLOADS"

        /** Whether the service is in the foreground (read by the tests). */
        @Volatile
        var running = false
            private set

        /** False when Android refuses: from the background, when the network came back late. */
        fun start(context: Context): Boolean =
            try {
                ContextCompat.startForegroundService(context, Intent(context, UploadService::class.java))
                true
            } catch (refused: IllegalStateException) {
                AppLog.w(TAG, "start refused: ${refused.javaClass.simpleName}")
                false
            }
    }
}

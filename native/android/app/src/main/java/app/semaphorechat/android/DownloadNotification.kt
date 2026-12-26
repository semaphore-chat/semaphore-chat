// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/** Downloads' notices: the running one (with Cancel), and one per file that is ready. */
object DownloadNotification {
    /** The running downloads; also [UploadService]'s own while it runs for them. */
    const val ID = 0x5e40

    /** A file in the cache that is ready, and one saved to the phone: tagged with the file's id. */
    const val OPENED_ID = 0x5e41
    const val SAVED_ID = 0x5e42

    /** The Cancel that stands for every download. */
    const val ALL = "*"

    private fun base(context: Context, title: String) = NotificationCompat.Builder(context, NotifyChannels.DOWNLOADS)
        .setSmallIcon(R.drawable.ic_stat_semaphore)
        .setColor(context.getColor(R.color.brand_accent))
        .setContentTitle(title)
        .setSilent(true)
        .setPriority(NotificationCompat.PRIORITY_LOW)

    fun build(context: Context, notice: DownloadNotice): Notification {
        fun running(title: String) = base(context, title)
            .setProgress(100, notice.percent, false)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        val cancel = Intent(context, DownloadCancelReceiver::class.java)
            .setAction(DownloadCancelReceiver.ACTION_CANCEL)
            // Tells one file's PendingIntent from another's.
            .setData(Uri.fromParts("semaphore-download", notice.fileId ?: ALL, null))
        return running(notice.title)
            .setContentText("${notice.percent}%")
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            // The lock screen doesn't name the file.
            .setPublicVersion(running("Downloading a file").build())
            .addAction(0, notice.cancel, PendingIntent.getBroadcast(context, 0, cancel, PendingIntent.FLAG_IMMUTABLE))
            .build()
    }

    private fun ready(context: Context, fileId: String, name: String, open: Intent): Notification =
        base(context, name)
            .setContentText(DownloadText.DONE)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(base(context, "File downloaded").build())
            // Straight to an activity: Android 12+ blocks one started through a receiver.
            .setContentIntent(
                PendingIntent.getActivity(context, fileId.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT),
            )
            .build()

    /** Shows and withdraws the notices; without the permission to post, nothing is shown. */
    fun notices(context: Context): DownloadNotices = object : DownloadNotices {
        private val manager = NotificationManagerCompat.from(context)

        override fun enabled(): Boolean = manager.areNotificationsEnabled() &&
            manager.getNotificationChannelCompat(NotifyChannels.DOWNLOADS)?.importance != NotificationManagerCompat.IMPORTANCE_NONE

        @SuppressLint("MissingPermission") // asked for after sign-in; checked here
        override fun show(notice: DownloadNotice?) {
            if (notice == null) {
                manager.cancel(ID)
            } else if (enabled()) {
                runCatching { manager.notify(ID, build(context, notice)) }
            }
        }

        @SuppressLint("MissingPermission")
        override fun done(fileId: String, name: String, open: Intent, saved: Boolean): Boolean {
            if (!enabled()) return false
            return runCatching {
                manager.notify(fileId, if (saved) SAVED_ID else OPENED_ID, ready(context, fileId, name, open))
            }.isSuccess
        }
    }

    /**
     * At a start: the progress of an earlier process (nothing runs for it now), and ready notices
     * of opened files, which the start deletes. A saved file is still there.
     */
    fun clear(context: Context) = cancel(context, ID, OPENED_ID)

    /** Signed out: every one of them named that account's files. */
    fun forget(context: Context) = cancel(context, ID, OPENED_ID, SAVED_ID)

    private fun cancel(context: Context, vararg ids: Int) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.activeNotifications.filter { it.id in ids }.forEach { manager.cancel(it.tag, it.id) }
    }
}

/** The running notice's Cancel: the file it names, or all of them, whichever server's. */
class DownloadCancelReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_CANCEL) return
        val fileId = intent.data?.schemeSpecificPart ?: return
        val running = downloads()
        running.forEach { if (fileId == DownloadNotification.ALL) it.cancelAll() else it.cancel(fileId) }
        // Nothing runs any more (an earlier process's notice): it goes all the same.
        if (running.all { it.saving.value.isEmpty() }) {
            NotificationManagerCompat.from(context).cancel(DownloadNotification.ID)
        }
    }

    companion object {
        const val ACTION_CANCEL = "app.semaphorechat.android.CANCEL_DOWNLOAD"

        private val servers = { SemaphoreHost.servers().map { it.saves } }

        /** Every server's downloads; a test gives its own. */
        internal var downloads: () -> List<MediaSaves> = servers

        internal fun resetForTest() {
            downloads = servers
        }
    }
}

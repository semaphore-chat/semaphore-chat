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

/** A long download's notice: how far it is, with Cancel. One per file. */
object DownloadNotification {
    const val ID = 0x5e40
    private const val TAG_PREFIX = "download:"

    fun tag(fileId: String) = "$TAG_PREFIX$fileId"

    fun build(context: Context, fileId: String, name: String, percent: Int): Notification {
        fun base(title: String) = NotificationCompat.Builder(context, NotifyChannels.DOWNLOADS)
            .setSmallIcon(R.drawable.ic_stat_semaphore)
            .setColor(context.getColor(R.color.brand_accent))
            .setContentTitle(title)
            .setProgress(100, percent, false)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
        val cancel = Intent(context, DownloadCancelReceiver::class.java)
            .setAction(DownloadCancelReceiver.ACTION_CANCEL)
            // Tells one file's PendingIntent from another's.
            .setData(Uri.fromParts("semaphore-download", fileId, null))
        return base("Downloading $name")
            .setContentText("$percent%")
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            // The lock screen doesn't name the file.
            .setPublicVersion(base("Downloading a file").build())
            .addAction(0, "Cancel", PendingIntent.getBroadcast(context, 0, cancel, PendingIntent.FLAG_IMMUTABLE))
            .build()
    }

    /** Shows and withdraws the notices; without the permission to post, nothing is shown. */
    fun notices(context: Context): DownloadNotices = object : DownloadNotices {
        private val manager = NotificationManagerCompat.from(context)

        @SuppressLint("MissingPermission") // asked for after sign-in; checked here
        override fun progress(fileId: String, name: String, percent: Int) {
            if (!manager.areNotificationsEnabled()) return
            runCatching { manager.notify(tag(fileId), ID, build(context, fileId, name, percent)) }
        }

        override fun end(fileId: String) {
            manager.cancel(tag(fileId), ID)
        }
    }

    /** Withdraws every download's notice (at a start: nothing of an earlier process still runs). */
    fun clear(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.activeNotifications.filter { it.id == ID }.forEach { manager.cancel(it.tag, it.id) }
    }
}

/** The notice's Cancel. */
class DownloadCancelReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_CANCEL) return
        val fileId = intent.data?.schemeSpecificPart ?: return
        val session = SemaphoreHost.current()
        session?.saves?.cancel(fileId)
        // Also when nothing runs for it any more: the notice goes.
        NotificationManagerCompat.from(context).cancel(DownloadNotification.tag(fileId), DownloadNotification.ID)
    }

    companion object {
        const val ACTION_CANCEL = "app.semaphorechat.android.CANCEL_DOWNLOAD"
    }
}

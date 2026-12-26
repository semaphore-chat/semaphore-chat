// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.text.format.Formatter
import androidx.core.app.NotificationCompat
import uniffi.semaphore.OutgoingFileView

/** What an upload's notification says, and what a tap on it opens. */
data class UploadNotice(
    val title: String,
    val text: String,
    /** All the lock screen shows: never a file's name. */
    val publicText: String,
    /** A progress bar, or none for a notice that stays behind. */
    val percent: Int? = null,
    /** The Cancel button's words, on the progress notice. */
    val cancel: String? = null,
    val tap: NotificationTap? = null,
)

/** The words, from core's view of what is unfinished. Pure, so the JVM test reads them. */
object UploadText {
    const val SENDING_FILES = "Sending files"
    const val WAITING = "Waiting for a connection"
    const val CANCEL = "Cancel"
    const val CANCEL_ALL = "Cancel all"
    const val TAP_TO_RETRY = "Tap to open and retry"
    const val FAILED_PUBLIC = "Couldn't send files"
    const val PAUSED = "Upload paused"
    const val OPEN_TO_CONTINUE = "Open Semaphore to continue"

    /** Where the oldest of [files] went (core lists them oldest first). */
    private fun tapOf(files: List<OutgoingFileView>): NotificationTap? =
        files.firstOrNull()?.let { NotificationTap(it.link, it.parentMessageId) }

    /**
     * [files] still on their way. [done] bytes of this batch are attached already, so the bar
     * doesn't go back as files finish. [size] says a byte count.
     */
    fun running(files: List<OutgoingFileView>, done: Long, online: Boolean, size: (Long) -> String): UploadNotice {
        val total = done + files.sumOf { it.sizeBytes.toLong() }
        val sent = done + files.sumOf { it.sentBytes.toLong() }
        val percent = if (total > 0) (sent * 100 / total).toInt().coerceIn(0, 100) else 0
        return UploadNotice(
            title = files.singleOrNull()?.let { "Sending ${it.name}" } ?: "Sending ${files.size} files",
            text = if (online) "$percent% · ${size(sent)} of ${size(total)}" else WAITING,
            publicText = SENDING_FILES,
            percent = percent,
            cancel = if (files.size == 1) CANCEL else CANCEL_ALL,
            tap = tapOf(files),
        )
    }

    /** A send with files core doesn't list yet. */
    fun preparing() = UploadNotice(SENDING_FILES, "", SENDING_FILES, percent = 0)

    /** A send of [files] (their names) that failed before core took it: the draft has it back. */
    fun unsent(files: List<String>, tap: NotificationTap?): UploadNotice {
        val what = when (files.size) {
            0 -> "your message"
            1 -> files.single()
            else -> "${files.size} files"
        }
        return UploadNotice(
            title = "Couldn't send $what",
            text = TAP_TO_RETRY,
            publicText = if (files.isEmpty()) "Couldn't send your message" else FAILED_PUBLIC,
            tap = tap,
        )
    }

    fun failed(files: List<OutgoingFileView>) = UploadNotice(
        title = files.singleOrNull()?.let { "Couldn't send ${it.name}" } ?: "Couldn't send ${files.size} files",
        text = TAP_TO_RETRY,
        publicText = FAILED_PUBLIC,
        tap = tapOf(files),
    )

    /** Android ended the service: a day's `dataSync` time is used up. */
    fun paused(files: List<OutgoingFileView>) = UploadNotice(PAUSED, OPEN_TO_CONTINUE, PAUSED, tap = tapOf(files))
}

object UploadNotification {
    /** The service's own, while it sends. */
    const val PROGRESS_ID = 0x5e3e

    /** The notice that stays: failed or paused. */
    const val ALERT_ID = 0x5e3f

    private const val ACTION_OPEN = "app.semaphorechat.android.action.OPEN_UPLOAD"

    fun size(context: Context): (Long) -> String = { Formatter.formatShortFileSize(context, it) }

    fun build(context: Context, notice: UploadNotice): Notification {
        fun base(title: String) = NotificationCompat.Builder(context, NotifyChannels.UPLOADS)
            .setSmallIcon(R.drawable.ic_stat_semaphore)
            .setColor(context.getColor(R.color.brand_accent))
            .setContentTitle(title)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        val running = notice.percent != null
        val public = base(notice.publicText)
        val open = Intent(context, MainActivity::class.java)
            .setAction(ACTION_OPEN)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        notice.tap?.let { TapExtras.put(open, TapExtras.of(it.link, it.parentMessageId, it.server)) }
        val builder = base(notice.title)
            .setContentText(notice.text)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setContentIntent(
                PendingIntent.getActivity(
                    context,
                    // The two notices keep their own extras.
                    if (running) PROGRESS_ID else ALERT_ID,
                    open,
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
        if (notice.percent != null) {
            public.setProgress(100, notice.percent, false)
            builder.setProgress(100, notice.percent, false)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setCategory(NotificationCompat.CATEGORY_PROGRESS)
                // Android 12+ would hold a short service's notification back for 10 s.
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        } else {
            builder.setAutoCancel(true)
        }
        notice.cancel?.let {
            builder.addAction(
                0,
                it,
                PendingIntent.getService(
                    context,
                    PROGRESS_ID,
                    Intent(context, UploadService::class.java).setAction(UploadService.ACTION_CANCEL),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
        }
        return builder.setPublicVersion(public.build()).build()
    }
}

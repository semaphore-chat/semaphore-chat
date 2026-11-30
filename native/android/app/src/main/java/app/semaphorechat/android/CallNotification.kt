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
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.Person

/**
 * [CallService]'s ongoing notification: the room name on the unlocked device and only "In a voice
 * call" on the lock screen. Its hang-up action is Leave; a mute action appears when the mic is.
 *
 * `CallStyle.forOngoingCall` makes it a call notification where Android supports one (API 31+);
 * below that it is the same content and actions in the standard layout.
 */
object CallNotification {
    private const val REQUEST_OPEN = 0
    private const val REQUEST_LEAVE = 1
    private const val REQUEST_MUTE = 2

    /** The system's call icon: a phone receiver. */
    private val ICON = android.R.drawable.stat_sys_phone_call

    fun build(context: Context, room: String, micAllowed: Boolean, muted: Boolean): Notification {
        val title = room.ifBlank { context.getString(R.string.call_in_progress) }
        val open = PendingIntent.getActivity(
            context,
            REQUEST_OPEN,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val leave = PendingIntent.getService(
            context,
            REQUEST_LEAVE,
            Intent(context, CallService::class.java).setAction(CallService.ACTION_LEAVE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        // The lock screen says only that a call is up: not which room it is.
        val public = NotificationCompat.Builder(context, NotifyChannels.CALLS)
            .setSmallIcon(ICON)
            .setContentTitle(NotifyText.APP)
            .setContentText(context.getString(R.string.call_in_progress))
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .build()

        val builder = NotificationCompat.Builder(context, NotifyChannels.CALLS)
            .setSmallIcon(ICON)
            .setContentTitle(title)
            .setContentText(context.getString(R.string.call_in_progress))
            .setStyle(
                NotificationCompat.CallStyle.forOngoingCall(
                    Person.Builder().setName(title).build(),
                    leave,
                ),
            )
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .setContentIntent(open)

        if (micAllowed) {
            val mute = PendingIntent.getService(
                context,
                REQUEST_MUTE,
                Intent(context, CallService::class.java).setAction(CallService.ACTION_TOGGLE_MUTE),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val label = context.getString(if (muted) R.string.call_unmute else R.string.call_mute)
            builder.addAction(NotificationCompat.Action.Builder(0, label, mute).build())
        }
        if (Build.VERSION.SDK_INT < 31) {
            // Before CallStyle existed the hang-up intent is not drawn: an ordinary action does it.
            builder.addAction(
                0,
                context.getString(R.string.call_leave),
                leave,
            )
        }
        return builder.build()
    }
}

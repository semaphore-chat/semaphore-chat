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
import androidx.core.app.NotificationCompat
import androidx.core.app.Person

/**
 * [CallService]'s ongoing notification: the room name on the unlocked device and only "In a voice
 * call" on the lock screen. Its hang-up action is Leave; a mute action appears when the mic is. While the camera is on the one extra action the style
 * shows is "Turn off camera" instead, and while Telecom holds the call it is "Resume".
 *
 * `CallStyle.forOngoingCall` makes it a call notification and draws the hang-up action on every
 * supported API (it emulates the style below 31), so Leave is never a separate action.
 */
object CallNotification {
    private const val REQUEST_OPEN = 0
    private const val REQUEST_LEAVE = 1
    private const val REQUEST_MUTE = 2
    private const val REQUEST_CAMERA_OFF = 3
    private const val REQUEST_STOP_SHARE = 4
    private const val REQUEST_RESUME = 5

    /**
     * The screen share's notification id. It belongs to the SDK's `ScreenCaptureService` (type
     * `mediaProjection`), which shows it while the share runs and takes it down when it stops.
     */
    const val SHARE_NOTIFICATION_ID = 0x5e3c

    /** The system's call icon: a phone receiver. */
    private val ICON = android.R.drawable.stat_sys_phone_call

    fun build(
        context: Context,
        room: String,
        micAllowed: Boolean,
        muted: Boolean,
        cameraOn: Boolean = false,
        onHold: Boolean = false,
    ): Notification {
        val title = room.ifBlank { context.getString(R.string.call_in_progress) }
        // Said on the lock screen too: it reveals no room, only that the call is held or the camera is on.
        val text = context.getString(
            when {
                onHold -> R.string.call_on_hold
                cameraOn -> R.string.call_in_progress_camera
                else -> R.string.call_in_progress
            },
        )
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
            .setContentText(text)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .build()

        val builder = NotificationCompat.Builder(context, NotifyChannels.CALLS)
            .setSmallIcon(ICON)
            .setContentTitle(title)
            .setContentText(text)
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

        // A call-style notification shows its hang-up action and ONE more (the system drops the
        // rest; seen on API 34): while the call is held, that one is Resume; while the
        // camera is on it is "Turn off camera", since a camera that keeps sending from the
        // background is the control that matters. Mute is one tap away in the app.
        when {
            onHold -> {
                val resume = PendingIntent.getService(
                    context,
                    REQUEST_RESUME,
                    Intent(context, CallService::class.java).setAction(CallService.ACTION_RESUME),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
                builder.addAction(
                    NotificationCompat.Action.Builder(0, context.getString(R.string.call_resume), resume).build(),
                )
            }
            cameraOn -> {
                val cameraOff = PendingIntent.getService(
                    context,
                    REQUEST_CAMERA_OFF,
                    Intent(context, CallService::class.java).setAction(CallService.ACTION_CAMERA_OFF),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
                builder.addAction(
                    NotificationCompat.Action.Builder(0, context.getString(R.string.call_camera_off), cameraOff).build(),
                )
            }
            micAllowed -> addMute(context, builder, muted)
        }
        return builder.build()
    }

    private fun addMute(context: Context, builder: NotificationCompat.Builder, muted: Boolean) {
        val mute = PendingIntent.getService(
            context,
            REQUEST_MUTE,
            Intent(context, CallService::class.java).setAction(CallService.ACTION_TOGGLE_MUTE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val label = context.getString(if (muted) R.string.call_unmute else R.string.call_mute)
        builder.addAction(NotificationCompat.Action.Builder(0, label, mute).build())
    }

    /**
     * The screen share's own notification, beside the call's: that the screen is shared, with
     * "Stop sharing" (handled by [CallService], which asks core). No room name: the lock screen
     * shows it too, and says only that the screen is shared.
     */
    fun buildShare(context: Context): Notification {
        val open = PendingIntent.getActivity(
            context,
            REQUEST_OPEN,
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            context,
            REQUEST_STOP_SHARE,
            Intent(context, CallService::class.java).setAction(CallService.ACTION_STOP_SHARE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        // The calls channel exists: the call's service made it before any share could start.
        AndroidNotifier.createChannels(context)
        return NotificationCompat.Builder(context, NotifyChannels.CALLS)
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .setContentTitle(context.getString(R.string.share_in_progress))
            .setContentText(context.getString(R.string.share_in_progress_text))
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setContentIntent(open)
            .addAction(NotificationCompat.Action.Builder(0, context.getString(R.string.share_stop), stop).build())
            .build()
    }
}

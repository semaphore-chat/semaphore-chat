// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ContentResolver
import android.content.Context
import android.media.AudioAttributes
import android.net.Uri
import android.provider.Settings
import androidx.core.app.NotificationCompat

/**
 * The three message channels and their bundled sounds: the web's and the desktop's
 * (`frontend/public/sounds`, `useSound.ts`): a DM `asc-minor-third`, a mention or thread reply
 * `asc-triad`, a channel message `pluck`.
 *
 * Sound only ever goes through the channel, with a notification usage: the system then plays it
 * in Normal ringer mode only, turns it into the vibration on vibrate, drops both on silent, and
 * applies Do Not Disturb. The app plays no message sound of its own.
 *
 * A channel's sound can't be changed by the app once it exists, so the channels with sounds have
 * new ids, and [create] moves the user's settings over from the old ones ([MIGRATED_FROM]) and
 * deletes those. Never change a sound in place: give the channel a new id here instead.
 */
object MessageChannels {
    /** The channels before their bundled sounds, by the channel that replaces each. */
    val MIGRATED_FROM = mapOf(
        NotifyChannels.DIRECT_MESSAGES to "direct_messages",
        NotifyChannels.MENTIONS to "mentions_replies",
        NotifyChannels.CHANNEL_MESSAGES to "channel_messages",
    )

    /** A notification usage, which the ringer mode and Do Not Disturb govern; never media. */
    val SOUND_ATTRIBUTES: AudioAttributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_NOTIFICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()

    fun soundOf(channel: String): Int = when (channel) {
        NotifyChannels.DIRECT_MESSAGES -> R.raw.notify_dm
        NotifyChannels.MENTIONS -> R.raw.notify_mention
        else -> R.raw.notify_message
    }

    fun soundUri(context: Context, channel: String): Uri = Uri.Builder()
        .scheme(ContentResolver.SCHEME_ANDROID_RESOURCE)
        .authority(context.packageName)
        .appendPath(soundOf(channel).toString())
        .build()

    /**
     * The new channel, as a fresh install gets it, or with the [old] channel's settings when the
     * user had one: importance (blocked stays blocked), vibration and its pattern exactly, lights,
     * badge, lock-screen visibility, Do Not Disturb override, and the sound when the user chose
     * one (or none) instead of the default. The bundled sound only replaces the default.
     */
    fun channel(context: Context, id: String, name: String, old: NotificationChannel?): NotificationChannel {
        val bundled = soundUri(context, id)
        val fresh = NotificationChannel(id, name, old?.importance ?: NotificationManager.IMPORTANCE_HIGH)
        fresh.lockscreenVisibility = NotificationCompat.VISIBILITY_PRIVATE
        if (old == null) {
            fresh.setSound(bundled, SOUND_ATTRIBUTES)
            fresh.enableVibration(true)
            return fresh
        }
        val sound = old.sound
        when {
            sound == null -> fresh.setSound(null, null)
            sound == Settings.System.DEFAULT_NOTIFICATION_URI -> fresh.setSound(bundled, SOUND_ATTRIBUTES)
            else -> fresh.setSound(sound, SOUND_ATTRIBUTES)
        }
        fresh.enableVibration(old.shouldVibrate())
        old.vibrationPattern?.let { fresh.vibrationPattern = it }
        fresh.enableLights(old.shouldShowLights())
        fresh.lightColor = old.lightColor
        fresh.setShowBadge(old.canShowBadge())
        fresh.setBypassDnd(old.canBypassDnd())
        fresh.lockscreenVisibility = old.lockscreenVisibility
        old.description?.let { fresh.description = it }
        return fresh
    }

    /**
     * The message channels, created with their sounds, the old ones' settings moved over once
     * and the old ones deleted. Idempotent: an existing new channel keeps what the user set.
     */
    fun create(context: Context, manager: NotificationManager) {
        val names = mapOf(
            NotifyChannels.DIRECT_MESSAGES to context.getString(R.string.channel_direct_messages),
            NotifyChannels.MENTIONS to context.getString(R.string.channel_mentions),
            NotifyChannels.CHANNEL_MESSAGES to context.getString(R.string.channel_channel_messages),
        )
        val stale = mutableListOf<String>()
        val channels = names.map { (id, name) ->
            val oldId = MIGRATED_FROM.getValue(id)
            val old = manager.getNotificationChannel(oldId)
            if (old != null) stale += oldId
            // Already made: creating it again only refreshes its name, never what the user set.
            val existing = manager.getNotificationChannel(id)
            if (existing != null) NotificationChannel(id, name, existing.importance) else channel(context, id, name, old)
        }
        manager.createNotificationChannels(channels)
        stale.forEach(manager::deleteNotificationChannel)
    }
}

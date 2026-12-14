// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.net.Uri
import android.provider.Settings
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowMediaPlayer
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import java.io.File

/**
 * The message channels' bundled sounds (#1158), the move from the channels before them, and the
 * ringer rule: a message's sound only ever comes from its channel, with a notification usage, so
 * Android plays it in Normal ringer mode only and never on vibrate, silent or Do Not Disturb.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class MessageChannelsRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val messageChannels = listOf(NotifyChannels.DIRECT_MESSAGES, NotifyChannels.MENTIONS, NotifyChannels.CHANNEL_MESSAGES)

    @Before
    fun notificationsOn() {
        shadowOf(manager).setNotificationsEnabled(true)
    }

    private fun raw(id: Int) = Uri.parse("android.resource://${app.packageName}/$id")

    @Test
    fun eachMessageChannelHasItsBundledSoundWithANotificationUsage() {
        AndroidNotifier.createChannels(app)
        val expected = mapOf(
            NotifyChannels.DIRECT_MESSAGES to R.raw.notify_dm,
            NotifyChannels.MENTIONS to R.raw.notify_mention,
            NotifyChannels.CHANNEL_MESSAGES to R.raw.notify_message,
        )
        expected.forEach { (id, sound) ->
            val channel = manager.getNotificationChannel(id)
            assertEquals(id, raw(sound), channel.sound)
            assertEquals(id, AudioAttributes.USAGE_NOTIFICATION, channel.audioAttributes.usage)
            assertEquals(id, AudioAttributes.CONTENT_TYPE_SONIFICATION, channel.audioAttributes.contentType)
            // On, as Discord's: and in vibrate mode the vibration is what's left (DeviceNotificationTest).
            assertTrue("$id vibrates", channel.shouldVibrate())
            assertEquals(NotificationManager.IMPORTANCE_HIGH, channel.importance)
        }
        // No old channel on a fresh install, so none deleted.
        MessageChannels.MIGRATED_FROM.values.forEach { assertNull(manager.getNotificationChannel(it)) }
        assertEquals("the seven channels, nothing else", 7, manager.notificationChannels.size)
    }

    @Test
    fun theBundledSoundsAreTheWebAndDesktopOnes() {
        // The same bytes as frontend/public/sounds (useSound.ts): DM, mention, channel message.
        val root = generateSequence(File("").absoluteFile) { it.parentFile }.firstOrNull { File(it, "frontend/public/sounds").isDirectory }
            ?: return // Not in the repository (a copied test): nothing to compare with.
        val res = File(root, "native/android/app/src/main/res/raw")
        mapOf("notify_dm.wav" to "asc-minor-third.wav", "notify_mention.wav" to "asc-triad.wav", "notify_message.wav" to "pluck.wav")
            .forEach { (bundled, web) ->
                assertArrayEquals(bundled, File(root, "frontend/public/sounds/$web").readBytes(), File(res, bundled).readBytes())
            }
    }

    @Test
    fun theOldChannelsSettingsMoveOverAndTheOldChannelsGo() {
        val ringtone = Uri.parse("content://media/internal/audio/media/42")
        manager.createNotificationChannels(
            listOf(
                // A DM channel the user quietened: low, no vibration, their own sound, no badge.
                NotificationChannel("direct_messages", "Direct messages", NotificationManager.IMPORTANCE_LOW).apply {
                    setSound(ringtone, AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).build())
                    enableVibration(false)
                    setShowBadge(false)
                    enableLights(true)
                    lightColor = 0x00ff00
                },
                // Mentions: silent.
                NotificationChannel("mentions_replies", "Mentions and replies", NotificationManager.IMPORTANCE_HIGH).apply {
                    setSound(null, null)
                },
                // Channel messages: blocked, default sound.
                NotificationChannel("channel_messages", "Channel messages", NotificationManager.IMPORTANCE_NONE),
            ),
        )

        AndroidNotifier.createChannels(app)

        MessageChannels.MIGRATED_FROM.values.forEach { assertNull("$it deleted", manager.getNotificationChannel(it)) }
        val dms = manager.getNotificationChannel(NotifyChannels.DIRECT_MESSAGES)
        assertEquals(NotificationManager.IMPORTANCE_LOW, dms.importance)
        assertEquals("the user's own sound stays", ringtone, dms.sound)
        assertEquals(AudioAttributes.USAGE_NOTIFICATION, dms.audioAttributes.usage)
        // The old channels had no vibration because the app never offered it, not by choice.
        assertTrue("vibration on, as on a fresh install", dms.shouldVibrate())
        assertFalse(dms.canShowBadge())
        assertTrue(dms.shouldShowLights())
        assertEquals(0x00ff00, dms.lightColor)

        val mentions = manager.getNotificationChannel(NotifyChannels.MENTIONS)
        assertNull("no sound stays no sound", mentions.sound)
        assertTrue(mentions.shouldVibrate())

        val messages = manager.getNotificationChannel(NotifyChannels.CHANNEL_MESSAGES)
        assertEquals("blocked stays blocked", NotificationManager.IMPORTANCE_NONE, messages.importance)
        assertEquals("the default becomes the bundled sound", raw(R.raw.notify_message), messages.sound)
        // Nothing it couldn't carry over: no notice.
        assertTrue(shadowOf(manager).allNotifications.isEmpty())

        // Again: nothing changes, and the old channels don't come back.
        AndroidNotifier.createChannels(app)
        MessageChannels.MIGRATED_FROM.values.forEach { assertNull(manager.getNotificationChannel(it)) }
        assertEquals(7, manager.notificationChannels.size)
        assertEquals(NotificationManager.IMPORTANCE_LOW, manager.getNotificationChannel(NotifyChannels.DIRECT_MESSAGES).importance)
    }

    @Test
    fun overrideDoNotDisturbAndTheLockScreenCantMoveSoTheUserIsToldOnce() {
        manager.createNotificationChannels(
            listOf(
                NotificationChannel("direct_messages", "Direct messages", NotificationManager.IMPORTANCE_HIGH).apply {
                    setBypassDnd(true)
                    lockscreenVisibility = android.app.Notification.VISIBILITY_SECRET
                },
                // The app's own default (private): nothing the user changed.
                NotificationChannel("mentions_replies", "Mentions and replies", NotificationManager.IMPORTANCE_HIGH).apply {
                    lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE
                },
            ),
        )

        AndroidNotifier.createChannels(app)

        val dms = manager.getNotificationChannel(NotifyChannels.DIRECT_MESSAGES)
        assertFalse("not claimed: Android resets it on an app's new channel", dms.canBypassDnd())
        val notices = shadowOf(manager).allNotifications
        assertEquals("one notice, for the DM channel", 1, notices.size)
        val notice = notices.single()
        val text = notice.extras.getCharSequence(android.app.Notification.EXTRA_TEXT).toString()
        assertEquals("Notification sounds were updated", notice.extras.getCharSequence(android.app.Notification.EXTRA_TITLE).toString())
        assertTrue(text, text.contains("Turn \"Override Do Not Disturb\" back on for Direct messages in Settings."))
        assertTrue(text, text.contains("lock screen"))
        assertEquals(NotifyChannels.DIRECT_MESSAGES, notice.channelId)
        val settings = shadowOf(notice.contentIntent).savedIntent
        assertEquals(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS, settings.action)
        assertEquals(NotifyChannels.DIRECT_MESSAGES, settings.getStringExtra(Settings.EXTRA_CHANNEL_ID))
        assertEquals(app.packageName, settings.getStringExtra(Settings.EXTRA_APP_PACKAGE))

        // Once: the old channels are gone, so a later start says nothing again.
        manager.cancelAll()
        AndroidNotifier.createChannels(app)
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
    }

    @Test
    fun anOldChannelOnTheSystemDefaultSoundGetsTheBundledOne() {
        val old = NotificationChannel("direct_messages", "Direct messages", NotificationManager.IMPORTANCE_HIGH)
        assertEquals(Settings.System.DEFAULT_NOTIFICATION_URI, old.sound)
        val moved = MessageChannels.channel(app, NotifyChannels.DIRECT_MESSAGES, "Direct messages", old)
        assertEquals(raw(R.raw.notify_dm), moved.sound)
    }

    private fun dm() = OsNotification(
        id = "n-1",
        tag = "dm:0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d01",
        kind = NotificationKind.DIRECT_MESSAGE,
        title = "Ada",
        body = "lunch?",
        link = MessageLink(null, Conversation.DirectMessage("0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d01"), "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d02"),
        parentMessageId = null,
        sound = NotifySound.DM,
    )

    @Test
    fun inEveryRingerModeTheAppPlaysNothingItselfAndTheSoundIsTheChannels() {
        val audio = app.getSystemService(AudioManager::class.java)
        for (mode in listOf(AudioManager.RINGER_MODE_NORMAL, AudioManager.RINGER_MODE_VIBRATE, AudioManager.RINGER_MODE_SILENT)) {
            var players = 0
            ShadowMediaPlayer.setCreateListener { _, _ -> players++ }
            audio.ringerMode = mode
            manager.cancelAll()
            AndroidNotifier(app).show(dm())
            val posted = manager.activeNotifications.first { it.tag == dm().tag }.notification
            assertEquals("mode $mode: no player", 0, players)
            // No sound of its own: the channel's, which the system gates by the ringer mode.
            @Suppress("DEPRECATION")
            assertNull("mode $mode", posted.sound)
            val channel = manager.getNotificationChannel(posted.channelId)
            assertEquals("mode $mode", AudioAttributes.USAGE_NOTIFICATION, channel.audioAttributes.usage)
        }
        ShadowMediaPlayer.setCreateListener(null)
    }

    @Test
    fun noMessageCodePlaysSoundOnTheMediaStream() {
        // A MediaPlayer, SoundPool or ToneGenerator ignores the ringer mode; a Ringtone plays only
        // behind its check (Ringer, for calls). Message sounds are channel sounds only.
        val root = generateSequence(File("").absoluteFile) { it.parentFile }.firstOrNull { File(it, "native/android/app/src/main").isDirectory }
            ?: return
        val sources = File(root, "native/android/app/src/main/java").walk().filter { it.extension == "kt" }
        val forbidden = Regex("""\b(MediaPlayer|SoundPool|ToneGenerator)\b""")
        // VideoPlayback.kt is the image viewer's video player: it plays a video the user opened
        // (holding audio focus, muted when a call is up), never a message's sound. Only its
        // MediaPlayer is allowed; SoundPool and ToneGenerator stay banned there too.
        // CallCues.kt plays core's call cues (#1183) on a SoundPool in the call's own audio
        // (voice-communication usage), never a message's sound: only its SoundPool is allowed.
        // SoundPreview.kt plays a soundboard sound the user tapped Play on in Settings > Soundboard
        // (#1189: a deliberate tap, like a video, so at media volume): only its MediaPlayer is allowed.
        // AudioPlayer.kt plays a chat audio attachment the user tapped Play on (#1176), at media
        // volume with transient focus: a deliberate tap, never a message's notification sound.
        val offenders = sources.filter { file ->
            val text = file.readText()
            val checked = when (file.name) {
                "VideoPlayback.kt" -> text.replace(Regex("""\bMediaPlayer\b"""), "")
                "CallCues.kt" -> text.replace(Regex("""\bSoundPool\b"""), "")
                "SoundPreview.kt" -> text.replace(Regex("""\bMediaPlayer\b"""), "")
                "AudioPlayer.kt" -> text.replace(Regex("""\bMediaPlayer\b"""), "")
                else -> text
            }
            forbidden.containsMatchIn(checked)
        }.map { it.name }.toList()
        assertEquals(emptyList<String>(), offenders)
        val cues = File(root, "native/android/app/src/main/java/app/semaphorechat/android/CallCues.kt").readText()
        assertTrue("the call cues play in the call's audio", cues.contains("USAGE_VOICE_COMMUNICATION"))
        assertFalse("never a media or notification usage", Regex("USAGE_(MEDIA|NOTIFICATION)").containsMatchIn(cues))
        val ringtones = sources.filter { Regex("\\bplay\\(\\)").containsMatchIn(it.readText()) && it.readText().contains("Ringtone") }.map { it.name }.toList()
        assertEquals("only the call ringer, which checks ringerMode", listOf("IncomingCall.kt"), ringtones)
        assertTrue(File(root, "native/android/app/src/main/java/app/semaphorechat/android/IncomingCall.kt").readText().contains("RINGER_MODE_NORMAL"))
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.UserView

/**
 * #1158 and #1179 on the emulator, with the system's own NotificationManagerService deciding:
 *
 * - The ringer rule. A DM is posted in each ringer mode and with Do Not Disturb on, and the
 *   system's `notification_alert` event (key|buzz|beep|blink, written when it alerts) says
 *   whether it made a sound: only in Normal. The lines are logged under [TAG] as evidence.
 * - Reply and Mark as read: the notification's own PendingIntents, fired as the shade would
 *   (Reply with a RemoteInput result), run NotificationActionService against the fake server:
 *   the reply is delivered and shows in the notification, the read mark withdraws it.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceNotificationTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val audio = context.getSystemService(AudioManager::class.java)

    @Before
    fun setUp() {
        NativeLib.init(context)
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        // Setting the ringer to silent, and DND, needs the policy access a user would grant.
        shell("cmd notification allow_dnd ${context.packageName}")
        manager.cancelAll()
    }

    @After
    fun restore() {
        shell("cmd notification set_dnd off")
        audio.ringerMode = AudioManager.RINGER_MODE_NORMAL
        shell("cmd notification disallow_dnd ${context.packageName}")
    }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).let { fd ->
            ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes().toString(Charsets.UTF_8) }
        }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun until(what: String, timeoutMs: Long = 30_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(50)
        }
    }

    private fun dm(group: String, body: String) = OsNotification(
        id = "n-$group",
        tag = dmNotificationTag(group),
        kind = NotificationKind.DIRECT_MESSAGE,
        title = "Priya",
        body = body,
        link = MessageLink(null, Conversation.DirectMessage(group), UUID.randomUUID().toString()),
        parentMessageId = null,
        sound = NotifySound.DM,
        sender = UserView(UUID.randomUUID().toString(), "priya", "Priya", null),
        conversationTitle = null,
        isGroup = false,
    )

    /** The system's alert record for [tag]'s notification, or null if it didn't alert at all. */
    private fun alertFor(tag: String): String? =
        shell("logcat -b events -d -s notification_alert").lines().lastOrNull { it.contains("|$tag|") }

    /** When the last alert was seen in the event log: Android alerts at most once a second per app. */
    private var lastAlertNanos = 0L

    /**
     * Posts a fresh DM in the current mode, once the per-app alert window (1 s, AOSP
     * `AlertRateLimiter`) has passed since the last alert was seen, so a missing alert is this mode's doing
     * and not the rate limit's. Its `notification_alert` line, and whether it beeped and buzzed.
     */
    private fun postInMode(label: String): Triple<String?, Boolean, Boolean> {
        until("$label: the alert rate window") { System.nanoTime() - lastAlertNanos > RATE_WINDOW_NANOS }
        shell("logcat -b events -c")
        val group = UUID.randomUUID().toString()
        AndroidNotifier(context).show(dm(group, "ringer test: $label"))
        val tag = dmNotificationTag(group)
        until("$label: posted") { manager.activeNotifications.any { it.tag == tag } }
        // The alert is decided as the post is enqueued; give the event log a moment to have it.
        var line: String? = null
        val deadline = System.nanoTime() + 3_000_000_000L
        while (System.nanoTime() < deadline) {
            line = alertFor(tag)
            if (line != null) break
            Thread.sleep(100)
        }
        // Seen after the system logged it, so the next post's window is measured from no earlier
        // than the alert itself.
        if (line != null) lastAlertNanos = System.nanoTime()
        // notification_alert: key|buzz|beep|blink
        val fields = line?.substringAfter("[")?.substringBefore("]")?.split(",")
        val buzz = fields?.getOrNull(1)?.trim() == "1"
        val beep = fields?.getOrNull(2)?.trim() == "1"
        Log.i(TAG, "$label: ${line ?: "no notification_alert (no sound, no vibration, no light)"}")
        manager.cancel(tag, 0)
        return Triple(line, beep, buzz)
    }

    private fun ringer(mode: Int) {
        audio.ringerMode = mode
        until("ringer mode $mode") { audio.ringerMode == mode }
    }

    /** A Normal-mode post that must alert: the checks around it aren't passing for want of alerts. */
    private fun control(label: String) {
        val (line, beep, _) = postInMode(label)
        assertTrue("$label: a Normal post alerts with its sound ($line)", beep)
    }

    @Test
    fun aMessageSoundsOnlyInNormalRingerModeAndNeverInDoNotDisturb() {
        AndroidNotifier.createChannels(context)
        val channel = manager.getNotificationChannel(NotifyChannels.DIRECT_MESSAGES)
        Log.i(TAG, "DM channel sound=${channel.sound} usage=${channel.audioAttributes?.usage} vibrate=${channel.shouldVibrate()}")
        assertEquals(android.media.AudioAttributes.USAGE_NOTIFICATION, channel.audioAttributes.usage)

        ringer(AudioManager.RINGER_MODE_NORMAL)
        val (normalLine, normalBeep, normalBuzz) = postInMode("NORMAL")
        assertTrue("Normal: the channel's sound plays ($normalLine)", normalBeep)
        assertTrue("Normal: it vibrates too ($normalLine)", normalBuzz)

        ringer(AudioManager.RINGER_MODE_VIBRATE)
        val (vibrateLine, vibrateBeep, vibrateBuzz) = postInMode("VIBRATE")
        assertTrue("Vibrate: never a sound ($vibrateLine)", !vibrateBeep)
        assertTrue("Vibrate: it buzzes ($vibrateLine)", vibrateBuzz)

        ringer(AudioManager.RINGER_MODE_SILENT)
        val (silentLine, silentBeep, silentBuzz) = postInMode("SILENT")
        assertTrue("Silent: no sound ($silentLine)", !silentBeep)
        assertTrue("Silent: no vibration ($silentLine)", !silentBuzz)

        ringer(AudioManager.RINGER_MODE_NORMAL)
        control("NORMAL control after SILENT")

        shell("cmd notification set_dnd on")
        until("do not disturb") { manager.currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL }
        val (dndLine, dndBeep, dndBuzz) = postInMode("NORMAL+DND")
        assertTrue("Do Not Disturb: no sound ($dndLine)", !dndBeep)
        assertTrue("Do Not Disturb: no vibration ($dndLine)", !dndBuzz)

        shell("cmd notification set_dnd off")
        until("do not disturb off") { manager.currentInterruptionFilter == NotificationManager.INTERRUPTION_FILTER_ALL }
        control("NORMAL control after DND")
    }

    private fun active(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag && it.id == 0 }?.notification

    private fun action(notification: Notification, label: String) =
        checkNotNull(notification.actions?.firstOrNull { it.title.toString() == label }) { "no $label action" }

    @Test
    fun replyAndMarkAsReadRunThroughTheServiceAndCore() {
        val server = argument("server")
        val channel = argument("channel")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        audio.ringerMode = AudioManager.RINGER_MODE_NORMAL

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            // Sign-in lands before the channel lists do.
            until("the channel listed") { core.communities().any { c -> core.channels(c.id).any { it.id == channel } } }
            val community = core.communities().first { c -> core.channels(c.id).any { it.id == channel } }.id
            val tag = scoped("channel:$channel")
            // A message to answer, as core would post it, with a real id of the channel's.
            val chat = session.model.store.conversation(Conversation.Channel(channel), community)
            chat.open()
            until("a message in the channel") { chat.state.value.messages.any { it.id != null } }
            val messageId = chat.state.value.messages.last { it.id != null }.id!!
            // Core's tag names no server: the session's notifier adds its own.
            AndroidNotifier(context, server = { session.serverId }).show(
                OsNotification(
                    id = "n-reply",
                    tag = "channel:$channel",
                    kind = NotificationKind.MENTION,
                    title = "Priya mentioned you in #general",
                    body = "are you around?",
                    link = MessageLink(community, Conversation.Channel(channel), messageId),
                    parentMessageId = null,
                    sound = null,
                    sender = UserView(UUID.randomUUID().toString(), "priya", "Priya", null),
                    conversationTitle = "#general",
                    isGroup = true,
                ),
            )
            until("posted") { active(tag) != null }
            val posted = active(tag)!!
            // The install's first server keeps the bare tag as the conversation's id.
            assertEquals("channel:$channel", posted.shortcutId)

            // Reply, as the shade sends it: the RemoteInput's text in the fill-in intent.
            val reply = action(posted, "Reply")
            val fillIn = Intent()
            RemoteInput.addResultsToIntent(
                reply.remoteInputs.map { RemoteInput.Builder(it.resultKey).build() }.toTypedArray(),
                fillIn,
                Bundle().apply { putCharSequence(NotificationActions.KEY_REPLY, "replied from the shade") },
            )
            reply.actionIntent.send(context, 0, fillIn)
            until("the reply in the notification", 60_000) {
                val now = active(tag) ?: return@until false
                NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(now)
                    ?.messages?.any { it.text.toString() == "replied from the shade" } == true
            }
            Log.i(TAG, "reply delivered and shown in the notification")

            // Mark as read: the notification goes.
            action(active(tag)!!, "Mark as read").actionIntent.send()
            until("the notification withdrawn", 60_000) { active(tag) == null }
            Log.i(TAG, "mark as read withdrew the notification")
        } finally {
            scenario.close()
        }
    }

    companion object {
        const val TAG = "SemaphoreNotifyDevice"

        /** Just over AOSP's per-app alert interval (`AlertRateLimiter.ALLOWED_ALERT_INTERVAL`, 1 s). */
        const val RATE_WINDOW_NANOS = 1_100_000_000L
    }
}

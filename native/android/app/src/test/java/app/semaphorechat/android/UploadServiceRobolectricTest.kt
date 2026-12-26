// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.os.Looper
import kotlinx.coroutines.test.TestScope
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.OutgoingView

/** [UploadService] and its notification over a real [UploadWatch]. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [35], application = Application::class)
class UploadServiceRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val host = FakeUploadHost()
    private val watch = UploadWatch(host, TestScope(), online = true, away = false, size = { "$it B" })

    private fun files(count: Int) {
        host.view = OutgoingView(0u, (1..count).map { outgoingFile(it) })
        watch.changed()
    }

    private fun service() = Robolectric.buildService(Watching::class.java).create().also { it.get().given = watch }

    class Watching : UploadService() {
        var given: UploadWatch? = null
        var other: UploadWatch? = null
        var refuse = false

        override fun watches() = listOfNotNull(given, other)

        var saves = emptyList<MediaSaves>()
        var entered = mutableListOf<Int>()

        override fun downloads() = saves

        override fun enterForeground(notification: Notification, id: Int) {
            if (refuse) throw IllegalStateException("not allowed")
            entered.add(id)
            super.enterForeground(notification, id)
        }
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun title(notification: Notification) = notification.extras.getCharSequence(Notification.EXTRA_TITLE).toString()

    @Test
    fun itRunsInTheForegroundWithTheProgressAndEndsWhenNothingIsLeft() {
        files(1)
        val controller = service()
        val service = controller.get()
        service.onStartCommand(Intent(), 0, 1)
        idle()
        val shown = shadowOf(service).lastForegroundNotification
        assertEquals("Sending holiday.mp4", title(shown))
        assertEquals("Sending files", title(shown.publicVersion))
        assertNull("no name on the lock screen", shown.publicVersion.extras.getCharSequence(Notification.EXTRA_TEXT))
        assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
        assertEquals(NotifyChannels.UPLOADS, shown.channelId)
        assertEquals("Cancel", shown.actions.single().title.toString())
        assertTrue(UploadService.running)
        val open = shadowOf(shown.contentIntent).savedIntent
        assertEquals(UPLOAD_CHANNEL, TapExtras.tapOf(open.extras)!!.link.conversation.let { (it as uniffi.semaphore.Conversation.Channel).id })

        files(0)
        idle()
        assertTrue(shadowOf(service).isStoppedBySelf)
        controller.destroy()
        assertEquals(false, UploadService.running)
    }

    @Test
    fun itGoesOnForAnotherServersUploadsAndCancelReachesBoth() {
        val otherHost = FakeUploadHost()
        val other = UploadWatch(otherHost, TestScope(), online = true, away = false, size = { "$it B" })
        files(1)
        otherHost.view = OutgoingView(0u, (1..2).map { outgoingFile(it) })
        other.changed()
        val controller = service()
        val service = controller.get().also { it.other = other }
        service.onStartCommand(Intent(), 0, 1)
        idle()

        files(0)
        // The next one's notice waits its turn: at most one a second.
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(2))
        assertEquals(false, shadowOf(service).isStoppedBySelf)
        val shown = shadowOf(manager).getNotification(UploadNotification.PROGRESS_ID)
        assertEquals("Sending 2 files", title(shown))

        files(1)
        service.onStartCommand(Intent().setAction(UploadService.ACTION_CANCEL), 0, 2)
        assertEquals(1, host.cancels)
        assertEquals(1, otherHost.cancels)
        controller.destroy()
    }

    @Test
    fun aStartWithNothingLeftStillGoesToTheForegroundAndEnds() {
        val service = service().get()
        service.onStartCommand(Intent(), 0, 1)
        idle()
        assertTrue(shadowOf(service).lastForegroundNotification != null)
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun cancelReachesCore() {
        files(2)
        val service = service().get()
        service.onStartCommand(Intent(), 0, 1)
        val cancel = shadowOf(shadowOf(service).lastForegroundNotification.actions.single().actionIntent).savedIntent
        assertEquals("Cancel all", shadowOf(service).lastForegroundNotification.actions.single().title.toString())
        service.onStartCommand(cancel, 0, 2)
        assertEquals(1, host.cancels)
    }

    @Test
    fun androidsTimeoutEndsItAtOnce() {
        files(1)
        watch.left()
        val service = service().get()
        service.onStartCommand(Intent(), 0, 1)
        service.onTimeout(1, 1)
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertEquals("Upload paused", host.alert!!.title)
    }

    @Test
    fun aRefusedForegroundPausesWhileAway() {
        files(1)
        watch.left()
        val service = service().get()
        service.refuse = true
        service.onStartCommand(Intent(), 0, 1)
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertEquals("Upload paused", host.alert!!.title)
        assertEquals(false, host.sending)
    }

    @Test
    fun aRefusedStartSaysSo() {
        val refusing = object : ContextWrapper(app) {
            override fun startForegroundService(service: Intent): Nothing = throw IllegalStateException("not allowed")
        }
        assertEquals(false, UploadService.start(refusing as Context))
    }

    @Test
    fun withNotificationsDeniedItStillRuns() {
        shadowOf(manager).setNotificationsEnabled(false)
        files(1)
        val service = service().get()
        service.onStartCommand(Intent(), 0, 1)
        idle()
        assertTrue(UploadService.running)
        assertEquals(false, shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun theChannelSaysWhatItIsFor() {
        AndroidNotifier.createChannels(app)
        val channel = manager.getNotificationChannel(NotifyChannels.UPLOADS)
        assertEquals("Uploads", channel.name)
        assertEquals("Progress of files you send", channel.description)
        assertEquals(NotificationManager.IMPORTANCE_LOW, channel.importance)
    }
}

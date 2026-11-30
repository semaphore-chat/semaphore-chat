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
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Looper
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowService

/**
 * [CallService] and [CallNotification]: the foreground type per kind of join, the leave and mute
 * actions through a fake core, the lock screen's public version, starting with notifications off,
 * and stopping when the call ends.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallServiceRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val controls = FakeControls()

    private class FakeControls : CallControls {
        val leaves = mutableListOf<Unit>()
        val mutes = mutableListOf<Boolean>()

        override suspend fun leave() {
            leaves += Unit
        }

        override suspend fun setMuted(muted: Boolean) {
            mutes += muted
        }
    }

    @Before
    fun setUp() {
        CallService.resetForTest()
        CallService.controlsForTest = controls
        AndroidNotifier.createChannels(app)
        shadowOf(manager).setNotificationsEnabled(true)
    }

    @After
    fun tearDown() {
        CallService.resetForTest()
        SemaphoreHost.inCall(false)
    }

    private fun startIntent(micAllowed: Boolean = true) = Intent(app, CallService::class.java)
        .putExtra(CallService.EXTRA_ROOM, "Design standup")
        .putExtra(CallService.EXTRA_MIC_ALLOWED, micAllowed)

    private fun build(): CallService =
        Robolectric.buildService(CallService::class.java, startIntent()).create().get()

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    /** [ShadowService.getForegroundServiceType] is protected: the shadow's record, read here. */
    private fun foregroundType(service: Service): Int {
        val method = ShadowService::class.java.getDeclaredMethod("getForegroundServiceType")
        method.isAccessible = true
        return method.invoke(shadowOf(service)) as Int
    }

    @Test
    fun startsWithMicrophoneType() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        assertTrue(CallService.running)
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            foregroundType(service),
        )
        assertNotNull(shadowOf(service).lastForegroundNotification)
        // Its own channel: visible, and never a sound or a buzz.
        val channel = checkNotNull(manager.getNotificationChannel(NotifyChannels.CALLS))
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, channel.importance)
        assertNull(channel.sound)
        assertFalse(channel.shouldVibrate())
    }

    @Test
    fun listenOnlyUsesMediaPlayback() {
        val service = build()
        val listenOnly = startIntent(micAllowed = false)
        service.onStartCommand(listenOnly, 0, 1)
        assertTrue(CallService.running)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, foregroundType(service))
        // Without a mic there is nothing to mute.
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertTrue(
            shown.actions.none { it.title.toString() == app.getString(R.string.call_mute) },
        )
    }

    @Test
    fun leaveActionLeaves() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        service.onStartCommand(
            Intent(app, CallService::class.java).setAction(CallService.ACTION_LEAVE),
            0,
            2,
        )
        idle()
        assertEquals(1, controls.leaves.size)
        assertFalse(CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun muteActionToggles() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        val toggle = Intent(app, CallService::class.java).setAction(CallService.ACTION_TOGGLE_MUTE)
        service.onStartCommand(toggle, 0, 2)
        idle()
        assertEquals(listOf(true), controls.mutes)
        service.onStartCommand(toggle, 0, 3)
        idle()
        assertEquals(listOf(true, false), controls.mutes)
        assertTrue("toggling does not end the call", CallService.running)
    }

    @Test
    fun publicVersionHidesRoom() {
        val shown = CallNotification.build(app, "Design standup", micAllowed = true, muted = false)
        assertEquals("Design standup", shown.extras.getString(Notification.EXTRA_TITLE))
        assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
        val public = checkNotNull(shown.publicVersion) { "no public version" }
        assertEquals(app.getString(R.string.call_in_progress), public.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        listOf(Notification.EXTRA_TITLE, Notification.EXTRA_TEXT, Notification.EXTRA_BIG_TEXT).forEach {
            assertFalse(it, public.extras.getCharSequence(it)?.contains("Design") == true)
        }
    }

    @Test
    fun startsWithoutNotificationPermission() {
        shadowOf(manager).setNotificationsEnabled(false)
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        assertTrue("the service runs; only the notification is hidden", CallService.running)
        assertFalse(shadowOf(service).isStoppedBySelf)
        assertNotNull(shadowOf(service).lastForegroundNotification)
    }

    @Test
    fun stopsWhenCallEnds() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        service.onStartCommand(
            Intent(app, CallService::class.java).setAction(CallService.ACTION_STOP),
            0,
            2,
        )
        assertFalse(CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertTrue("the notification goes with the call", shadowOf(service).isForegroundStopped)
    }
}

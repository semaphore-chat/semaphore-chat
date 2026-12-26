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
import app.semaphorechat.android.telecom.CoreActions
import app.semaphorechat.android.telecom.FakeTelecomPlatform
import app.semaphorechat.android.telecom.MuteState
import app.semaphorechat.android.telecom.TelecomCallController
import app.semaphorechat.android.telecom.TelecomInputs
import app.semaphorechat.android.telecom.TelecomRuntime
import java.time.Duration
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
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
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowService

/**
 * [CallService] and [CallNotification]: the foreground type per kind of join, the leave and mute
 * actions through a fake core, the lock screen's public version, starting with notifications off,
 * stopping when the call ends, the listen-only fallback when the mic type is refused, and the
 * notification's one Leave action below API 31.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallServiceRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val controls = FakeControls()

    /** Core's side of the controls; [muted] is what core would report from `voice()`. */
    private class FakeControls : CallControls {
        val leaves = mutableListOf<Unit>()
        val mutes = mutableListOf<Boolean>()
        val cameras = mutableListOf<Boolean>()
        var muted = false
        var cameraOn = false

        /** A server that refuses the unmute: core stays muted. */
        var refuseUnmute = false

        /** A leave the test completes, so it can check the service waits for it. */
        var leaveGate: CompletableDeferred<Unit>? = null

        override suspend fun leave() {
            leaves += Unit
            leaveGate?.await()
        }

        var resumes = 0

        override suspend fun resumeHeld() {
            resumes++
        }

        override suspend fun setCamera(on: Boolean): Boolean? {
            cameras += on
            cameraOn = on
            return cameraOn
        }

        override suspend fun toggleMute(): Boolean? {
            val target = !muted
            mutes += target
            if (target || !refuseUnmute) muted = target
            return muted
        }
    }

    /** Refuses the first foreground start (the mic type), as a system that took the mic would. */
    private class ThrowingMicService : CallService() {
        var starts = 0

        override fun startForegroundCompat(id: Int, notification: Notification, type: Int) {
            starts++
            if (starts == 1) throw SecurityException("no microphone")
            super.startForegroundCompat(id, notification, type)
        }
    }

    /** Refuses a foreground type with the camera in it, as a system that denies the camera would. */
    private class NoCameraTypeService : CallService() {
        override fun startForegroundCompat(id: Int, notification: Notification, type: Int) {
            if (type and ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA != 0) throw SecurityException("no camera")
            super.startForegroundCompat(id, notification, type)
        }
    }

    /** Refuses the types in [refused] from when they are set, and everything from [refuseAll]. */
    private class LaterRefusingService : CallService() {
        var refused = 0
        var refuseAll = false

        override fun startForegroundCompat(id: Int, notification: Notification, type: Int) {
            if (refuseAll || type and refused != 0) {
                throw SecurityException("not now")
            }
            super.startForegroundCompat(id, notification, type)
        }
    }

    /** Refuses a foreground type with `phoneCall` in it, as a system without the Telecom call would. */
    private class NoPhoneCallTypeService : CallService() {
        override fun startForegroundCompat(id: Int, notification: Notification, type: Int) {
            if (type and ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL != 0) throw SecurityException("no phone call")
            super.startForegroundCompat(id, notification, type)
        }
    }

    /** Refuses every foreground start. */
    private class RefusedService : CallService() {
        override fun startForegroundCompat(id: Int, notification: Notification, type: Int): Unit =
            throw SecurityException("not now")
    }

    private class NoCoreActions : CoreActions {
        override suspend fun answer(dm: String, video: Boolean, held: Boolean) = Unit
        override suspend fun decline(dm: String, token: String?) = Unit
        override suspend fun leave(dm: String) = Unit
        override suspend fun hold(): MuteState? = null
        override suspend fun resume(before: MuteState) = Unit
        override suspend fun setMuted(muted: Boolean) = Unit
        override fun resumeNotice(dm: String, shown: Boolean) = Unit
        override suspend fun systemAnswered(ring: Ring, video: Boolean) = Unit
        override fun keepAlive(ring: Ring, refused: () -> Unit) = Unit
        override fun release(dm: String) = Unit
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
        TelecomRuntime.controllerForTest(null)
        SemaphoreHost.inCall(false)
    }

    private fun startIntent(
        micAllowed: Boolean = true,
        muted: Boolean = false,
        cameraOn: Boolean = false,
        onHold: Boolean = false,
    ) = Intent(app, CallService::class.java)
        .putExtra(CallService.EXTRA_ROOM, "Design standup")
        .putExtra(CallService.EXTRA_MIC_ALLOWED, micAllowed)
        .putExtra(CallService.EXTRA_MUTED, muted)
        .putExtra(CallService.EXTRA_CAMERA, cameraOn)
        .putExtra(CallService.EXTRA_ON_HOLD, onHold)

    private fun TestScope.trackingController(): Pair<FakeTelecomPlatform, TelecomCallController> {
        val platform = FakeTelecomPlatform()
        val controller = TelecomCallController(
            platform = platform,
            core = NoCoreActions(),
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        TelecomRuntime.controllerForTest(controller)
        return platform to controller
    }

    private fun actionLabels(notification: Notification): List<String?> =
        notification.actions.orEmpty().map { it.title?.toString() }

    private fun hasAction(notification: Notification, action: String): Boolean =
        notification.actions.orEmpty().any { shadowOf(it.actionIntent).savedIntent.action == action }

    private fun actionIntent(action: String) =
        Intent(app, CallService::class.java).setAction(action)

    private fun cameraIntent(cameraOn: Boolean) =
        Intent(app, CallService::class.java)
            .setAction(CallService.ACTION_UPDATE)
            .putExtra(CallService.EXTRA_CAMERA, cameraOn)

    private fun build(): CallService =
        Robolectric.buildService(CallService::class.java, startIntent()).create().get()

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    /** [ShadowService.getForegroundServiceType] is protected: the shadow's record, read here. */
    private fun foregroundType(service: Service): Int {
        val method = ShadowService::class.java.getDeclaredMethod("getForegroundServiceType")
        method.isAccessible = true
        return method.invoke(shadowOf(service)) as Int
    }

    private val muteLabels = listOf(R.string.call_mute, R.string.call_unmute).map(app::getString)

    private fun muteLabel(notification: Notification): String? =
        notification.actions.orEmpty()
            .firstOrNull { it.title.toString() in muteLabels }
            ?.title?.toString()

    private fun resumeLabel(notification: Notification): String? =
        notification.actions.orEmpty()
            .firstOrNull { it.title?.toString() == app.getString(R.string.call_resume) }
            ?.title?.toString()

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
    fun theNotificationSaysAReplayNoticeSilentlyAndWithoutNamesOnALockScreen() {
        val note = "Mike's replay includes voices"
        val shown = CallNotification.build(app, "Design standup", micAllowed = true, muted = false, replayNote = note)
        assertEquals(note, shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(
            app.getString(R.string.call_replay_voices),
            shown.publicVersion.extras.getCharSequence(Notification.EXTRA_TEXT).toString(),
        )
        assertTrue(shown.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
    }

    @Test
    fun aRunningCallsNotificationGainsAndLosesTheReplaySentence() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        fun text() = checkNotNull(manager.activeNotifications.single().notification)
            .extras.getCharSequence(Notification.EXTRA_TEXT).toString()
        fun say(note: String?, startId: Int) {
            CallService.updateReplayNote(app, note)
            service.onStartCommand(checkNotNull(shadowOf(app).nextStartedService), 0, startId)
            idle()
        }
        while (shadowOf(app).nextStartedService != null) Unit
        say("Mike's replay includes voices", 2)
        assertEquals("Mike's replay includes voices", text())
        say(null, 3)
        assertEquals(app.getString(R.string.call_in_progress), text())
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
    fun cameraAddsAndDropsItsForegroundType() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        val base = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        assertEquals(base, foregroundType(service))

        service.onStartCommand(cameraIntent(true), 0, 2)
        idle()
        assertEquals(
            "the camera type joins the mic's while it is on",
            base or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA,
            foregroundType(service),
        )

        service.onStartCommand(cameraIntent(false), 0, 3)
        idle()
        assertEquals("turning it off drops the type", base, foregroundType(service))
        assertTrue("the call stays up", CallService.running)
    }

    @Test
    fun aRestartWhileTheCameraIsOnKeepsTheCameraType() {
        val service = build()
        service.onStartCommand(startIntent(micAllowed = false), 0, 1)
        service.onStartCommand(cameraIntent(true), 0, 2)
        idle()
        // The mic permission came in: the store starts the service again, and says the camera is on.
        val restart = checkNotNull(
            run {
                CallService.start(app, "Design standup", micAllowed = true, muted = false, cameraOn = true)
                shadowOf(app).nextStartedService
            },
        )
        assertTrue(restart.getBooleanExtra(CallService.EXTRA_CAMERA, false))
        service.onStartCommand(restart, 0, 3)
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA,
            foregroundType(service),
        )
    }

    @Test
    fun aRefusedCameraTypeTurnsTheCameraOffThroughCore() {
        val service = Robolectric.buildService(NoCameraTypeService::class.java, startIntent()).create().get()
        service.onStartCommand(startIntent(), 0, 1)
        controls.cameraOn = true

        service.onStartCommand(cameraIntent(true), 0, 2)
        idle()

        assertEquals("core is told, so the camera, the button and the service agree", listOf(false), controls.cameras)
        assertEquals(
            "the call stays up with the type it had",
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            foregroundType(service),
        )
        assertTrue(CallService.running)
        assertEquals(listOf<String>(), cameraActions(checkNotNull(shadowOf(service).lastForegroundNotification)))
    }

    @Test
    fun aRestartThatLosesTheMicTypeKeepsTheCamera() {
        val service = Robolectric.buildService(LaterRefusingService::class.java, startIntent(cameraOn = true)).create().get()
        service.onStartCommand(startIntent(cameraOn = true), 0, 1)
        service.refused = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE

        service.onStartCommand(startIntent(cameraOn = true), 0, 2)
        idle()

        assertEquals("the camera was not what was refused", emptyList<Boolean>(), controls.cameras)
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA,
            foregroundType(service),
        )
        assertTrue("listen-only is said", CallService.micDowngraded.value)
        assertTrue(CallService.running)
    }

    @Test
    fun aRestartThatLosesBothTypesHoldsNoCameraAfterwards() {
        val service = Robolectric.buildService(LaterRefusingService::class.java, startIntent(cameraOn = true)).create().get()
        service.onStartCommand(startIntent(cameraOn = true), 0, 1)
        service.refused = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA

        service.onStartCommand(startIntent(cameraOn = true), 0, 2)
        idle()
        assertEquals(listOf(false), controls.cameras)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, foregroundType(service))
        assertTrue(CallService.micDowngraded.value)

        service.refuseAll = true
        service.onStartCommand(cameraIntent(true), 0, 3)
        idle()
        assertEquals("a camera without its type goes off", listOf(false, false), controls.cameras)
    }

    @Test
    fun aRefusedUpdateLeavesACameraTheServiceAlreadyHoldsOn() {
        val service = Robolectric.buildService(LaterRefusingService::class.java, startIntent(cameraOn = true)).create().get()
        service.onStartCommand(startIntent(cameraOn = true), 0, 1)
        service.refuseAll = true

        service.onStartCommand(cameraIntent(true), 0, 2)
        idle()

        assertEquals(emptyList<Boolean>(), controls.cameras)
        assertEquals(listOf(app.getString(R.string.call_camera_off)), cameraActions(checkNotNull(shadowOf(service).lastForegroundNotification)))
    }

    @Test
    fun aRefusedUpdateStillUpdatesTheNotification() {
        val service = Robolectric.buildService(LaterRefusingService::class.java, startIntent(cameraOn = true)).create().get()
        service.onStartCommand(startIntent(cameraOn = true), 0, 1)
        service.refuseAll = true

        service.onStartCommand(cameraIntent(false), 0, 2)
        idle()

        val shown = shadowOf(app.getSystemService(NotificationManager::class.java)).allNotifications.single()
        assertEquals("no camera left to turn off", emptyList<String>(), cameraActions(shown))
    }

    @Test
    fun theNotificationSaysTheCameraIsOnAndOffersToTurnItOff() {
        val on = CallNotification.build(app, "Design standup", micAllowed = true, muted = false, cameraOn = true)
        assertTrue(on.extras.getCharSequence(Notification.EXTRA_TEXT).toString().contains("Camera on"))
        val public = checkNotNull(on.publicVersion)
        assertTrue(
            "the lock screen says it too",
            public.extras.getCharSequence(Notification.EXTRA_TEXT).toString().contains("Camera on"),
        )
        assertFalse("and still no room name", public.extras.getCharSequence(Notification.EXTRA_TITLE).toString().contains("Design"))
        assertEquals(listOf(app.getString(R.string.call_camera_off)), cameraActions(on))
        // The call style keeps the hang-up and one more action: the camera's, while it is on.
        assertEquals(2, on.actions.size)
        assertNull(muteLabel(on))

        val off = CallNotification.build(app, "Design standup", micAllowed = true, muted = false, cameraOn = false)
        assertFalse(off.extras.getCharSequence(Notification.EXTRA_TEXT).toString().contains("Camera"))
        assertEquals(listOf<String>(), cameraActions(off))
        assertEquals("mute is back with the camera off", app.getString(R.string.call_mute), muteLabel(off))
    }

    @Test
    fun theCameraOffActionTurnsTheCameraOffThroughCore() {
        val service = build()
        service.onStartCommand(startIntent(cameraOn = true), 0, 1)
        controls.cameraOn = true
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        val action = shown.actions.first { it.title.toString() == app.getString(R.string.call_camera_off) }
        assertEquals(CallService.ACTION_CAMERA_OFF, shadowOf(action.actionIntent).savedIntent.action)

        service.onStartCommand(actionIntent(CallService.ACTION_CAMERA_OFF), 0, 2)
        idle()

        assertEquals(listOf(false), controls.cameras)
        assertEquals(
            "the camera type goes",
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            foregroundType(service),
        )
        assertEquals(listOf<String>(), cameraActions(checkNotNull(shadowOf(service).lastForegroundNotification)))
        assertTrue("the call stays up", CallService.running)
    }

    private fun cameraActions(notification: Notification): List<String> =
        notification.actions.orEmpty().map { it.title.toString() }
            .filter { it == app.getString(R.string.call_camera_off) }

    @Test
    fun cameraWithListenOnlyUsesCameraAndMediaPlayback() {
        val service = build()
        service.onStartCommand(startIntent(micAllowed = false), 0, 1)
        service.onStartCommand(cameraIntent(true), 0, 2)
        idle()
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            foregroundType(service),
        )
    }

    @Test
    fun refusedMicTypeFallsBackToMediaPlayback() {
        val service = Robolectric.buildService(ThrowingMicService::class.java, startIntent())
            .create().get()
        service.onStartCommand(startIntent(), 0, 1)
        assertEquals("the mic type, then the listen-only retry", 2, service.starts)
        assertTrue("the call stays up", CallService.running)
        assertFalse(shadowOf(service).isStoppedBySelf)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, foregroundType(service))
        assertTrue("PR 4b can read the downgrade", CallService.micDowngraded.value)
        // Listen-only: no mute action, since there is no mic.
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertNull(muteLabel(shown))
    }

    @Test
    fun everyStartIsAnsweredAndTheRefusalGoesWithTheCall() {
        val before = CallService.startsAnswered.value
        val service = Robolectric.buildService(ThrowingMicService::class.java, startIntent())
            .create().get()
        service.onStartCommand(startIntent(), 0, 1)
        assertEquals(before + 1, CallService.startsAnswered.value)
        assertTrue(CallService.micDowngraded.value)
        service.onStartCommand(actionIntent(CallService.ACTION_STOP), 0, 2)
        assertFalse("the next call starts with no refusal", CallService.micDowngraded.value)
    }

    @Test
    fun aRefusedStartIsSaid() {
        val before = CallService.startsRefused.value
        val service = Robolectric.buildService(RefusedService::class.java, startIntent()).create().get()
        service.onStartCommand(startIntent(), 0, 1)
        assertEquals(before + 1, CallService.startsRefused.value)
        assertFalse(CallService.running)
    }

    @Test
    fun aLateTapOnAStoppedServiceLeavesNothingStarted() {
        for (action in listOf(
            CallService.ACTION_TOGGLE_MUTE,
            CallService.ACTION_RESUME,
            CallService.ACTION_CAMERA_OFF,
        )) {
            val service = build()
            service.onStartCommand(actionIntent(action), 0, 1)
            idle()
            assertTrue(action, shadowOf(service).isStoppedBySelf)
        }
        assertEquals(0, controls.mutes.size + controls.resumes)
    }

    @Test
    fun leaveActionLeaves() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        service.onStartCommand(actionIntent(CallService.ACTION_LEAVE), 0, 2)
        idle()
        assertEquals(1, controls.leaves.size)
        assertFalse(CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun leaveStopsOnlyAfterCoreLeaves() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        val gate = CompletableDeferred<Unit>()
        controls.leaveGate = gate
        service.onStartCommand(actionIntent(CallService.ACTION_LEAVE), 0, 2)
        idle()
        assertEquals(1, controls.leaves.size)
        assertTrue("the service stays up while core leaves", CallService.running)
        assertFalse(shadowOf(service).isStoppedBySelf)

        gate.complete(Unit)
        idle()
        assertFalse(CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun leaveStopsAfterThreeSecondsWhenCoreHangs() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        controls.leaveGate = CompletableDeferred()
        service.onStartCommand(actionIntent(CallService.ACTION_LEAVE), 0, 2)
        idle()
        assertTrue(CallService.running)

        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(2_900))
        assertTrue("not before the timeout", CallService.running)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(200))
        assertFalse("stopped anyway after 3 s", CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun muteActionToggles() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        val toggle = actionIntent(CallService.ACTION_TOGGLE_MUTE)
        service.onStartCommand(toggle, 0, 2)
        idle()
        assertEquals(listOf(true), controls.mutes)
        service.onStartCommand(toggle, 0, 3)
        idle()
        assertEquals(listOf(true, false), controls.mutes)
        assertTrue("toggling does not end the call", CallService.running)
    }

    @Test
    fun mutedStartShowsUnmute() {
        val service = build()
        service.onStartCommand(startIntent(muted = true), 0, 1)
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertEquals(app.getString(R.string.call_unmute), muteLabel(shown))
    }

    @Test
    fun refusedUnmuteKeepsUnmute() {
        controls.muted = true
        controls.refuseUnmute = true
        val service = build()
        service.onStartCommand(startIntent(muted = true), 0, 1)
        service.onStartCommand(actionIntent(CallService.ACTION_TOGGLE_MUTE), 0, 2)
        idle()
        assertEquals("asked to unmute", listOf(false), controls.mutes)
        val shown = shadowOf(manager).allNotifications.single()
        assertEquals(
            "core refused: the label follows core",
            app.getString(R.string.call_unmute),
            muteLabel(shown),
        )
    }

    @Test
    fun updateChangesTheMuteLabel() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        assertEquals(
            app.getString(R.string.call_mute),
            muteLabel(checkNotNull(shadowOf(service).lastForegroundNotification)),
        )

        CallService.update(app, true)
        val sent = checkNotNull(shadowOf(app).nextStartedService)
        assertEquals(CallService.ACTION_UPDATE, sent.action)
        assertTrue(sent.getBooleanExtra(CallService.EXTRA_MUTED, false))

        service.onStartCommand(sent, 0, 2)
        idle()
        val shown = shadowOf(manager).allNotifications.single()
        assertEquals(app.getString(R.string.call_unmute), muteLabel(shown))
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
    @Config(sdk = [30])
    fun oneLeaveActionBelow31() {
        // Listen-only, so the mute action is not there: exactly the call style's hang-up action.
        val shown = CallNotification.build(app, "Design standup", micAllowed = false, muted = false)
        assertEquals(1, shown.actions.size)
        val leave = shown.actions.single()
        assertEquals(CallService.ACTION_LEAVE, shadowOf(leave.actionIntent).savedIntent.action)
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
        service.onStartCommand(actionIntent(CallService.ACTION_STOP), 0, 2)
        assertFalse(CallService.running)
        assertTrue(shadowOf(service).isStoppedBySelf)
        assertTrue("the notification goes with the call", shadowOf(service).isForegroundStopped)
    }

    @Test
    fun aTelecomCallAddsThePhoneCallType() {
        val mic = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        assertEquals(
            mic or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL,
            CallService.foregroundType(micAllowed = true, phoneCall = true, sdk = 34),
        )
        assertEquals(
            mic or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL,
            CallService.foregroundType(micAllowed = true, cameraOn = true, phoneCall = true, sdk = 34),
        )
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL,
            CallService.foregroundType(micAllowed = false, phoneCall = true, sdk = 29),
        )
        assertEquals("no Telecom call, no phoneCall", mic, CallService.foregroundType(micAllowed = true, sdk = 34))
        assertEquals("before Android 10 there are no types", 0, CallService.foregroundType(micAllowed = true, phoneCall = true, sdk = 28))
    }

    @Test
    fun aHeldCallWithItsCameraOnOffersResume() {
        val held = CallNotification.build(
            app, "Design standup", micAllowed = true, muted = true, cameraOn = true, onHold = true,
        )
        assertNotNull(resumeLabel(held))
        assertTrue("one extra action only", cameraActions(held).isEmpty())
    }

    @Test
    fun aHeldCallNotificationSaysOnHoldAndOffersResumeInsteadOfMute() {
        val held = CallNotification.build(
            app, "Design standup", micAllowed = true, muted = true, onHold = true,
        )
        assertEquals("On hold", held.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals("On hold", checkNotNull(held.publicVersion).extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertTrue(hasAction(held, CallService.ACTION_LEAVE))
        assertTrue(hasAction(held, CallService.ACTION_RESUME))
        assertNull("Mute is replaced by Resume", muteLabel(held))
        assertEquals(app.getString(R.string.call_resume), resumeLabel(held))
    }

    @Test
    fun aCallNotOnHoldOffersMuteOrTurnOffCamera() {
        val shown = CallNotification.build(app, "Design standup", micAllowed = true, muted = false)
        assertEquals("In a voice call", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertTrue(hasAction(shown, CallService.ACTION_LEAVE))
        assertTrue(hasAction(shown, CallService.ACTION_TOGGLE_MUTE))
        assertEquals(app.getString(R.string.call_mute), muteLabel(shown))
        assertNull(resumeLabel(shown))

        val camera = CallNotification.build(app, "Design standup", micAllowed = true, muted = false, cameraOn = true)
        assertTrue(cameraActions(camera).isNotEmpty())
        assertNull(muteLabel(camera))
        assertNull(resumeLabel(camera))
    }

    @Test
    fun resumeActionCallsResumeHeld() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        service.onStartCommand(actionIntent(CallService.ACTION_RESUME), 0, 2)
        idle()
        assertEquals(1, controls.resumes)
        assertTrue("the call stays up", CallService.running)
    }

    @Test
    fun aHeldStartShowsResumeAndMuteActionAlsoResumes() {
        val service = build()
        service.onStartCommand(startIntent(onHold = true), 0, 1)
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertEquals("On hold", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertNotNull(resumeLabel(shown))

        // A stale Mute action while held resumes instead of toggling core's mic.
        service.onStartCommand(actionIntent(CallService.ACTION_TOGGLE_MUTE), 0, 2)
        idle()
        assertEquals(1, controls.resumes)
        assertTrue(controls.mutes.isEmpty())
    }

    @Test
    fun aRestartForTheMicWhileHeldKeepsTheCallOnHold() {
        val service = build()
        service.onStartCommand(startIntent(micAllowed = false, muted = true, onHold = true), 0, 1)
        CallService.start(app, "Design standup", micAllowed = true, muted = true, onHold = true)
        val restart = checkNotNull(shadowOf(app).nextStartedService)
        assertTrue(restart.getBooleanExtra(CallService.EXTRA_MIC_ALLOWED, false))
        assertTrue(restart.getBooleanExtra(CallService.EXTRA_ON_HOLD, false))
        service.onStartCommand(restart, 0, 2)

        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertEquals("On hold", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertNotNull(resumeLabel(shown))
    }

    @Test
    fun aRefusedOrTimedOutResumeIsLoggedWithoutTheCall() = runTest {
        val platform = FakeTelecomPlatform()
        val controller = TelecomCallController(
            platform = platform,
            core = NoCoreActions(),
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        val logs = mutableListOf<String>()
        AppLog.installSink { _, _, message -> logs += message }
        try {
            controller.update(
                TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
            )
            runCurrent()
            assertTrue(platform.fireSetInactive("dm-1") == true)
            runCurrent()
            val handle = platform.handle("dm-1")!!

            handle.setActiveResult = false
            controller.resume("dm-1")
            runCurrent()
            handle.hangSetActive = true
            controller.resume("dm-1")
            runCurrent()
            advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
            runCurrent()

            assertEquals(2, logs.count { it.contains("resume") })
            assertTrue(logs.none { it.contains("dm-1") })
        } finally {
            AppLog.installSink(null)
        }
    }

    @Test
    fun updateOnHoldChangesTheNotification() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        CallService.updateOnHold(app, true)
        val sent = checkNotNull(shadowOf(app).nextStartedService)
        assertEquals(CallService.ACTION_UPDATE, sent.action)
        assertTrue(sent.getBooleanExtra(CallService.EXTRA_ON_HOLD, false))

        service.onStartCommand(sent, 0, 2)
        idle()
        val shown = shadowOf(manager).allNotifications.single()
        assertEquals("On hold", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(app.getString(R.string.call_resume), resumeLabel(shown))
    }

    @Test
    fun telecomTrackingAfterTheStartAddsAndRemovesThePhoneCallType() = runTest {
        val (_, controller) = trackingController()
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        idle()
        val base = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        assertEquals(base, foregroundType(service))

        controller.update(TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        runCurrent()
        idle()
        assertEquals(base or ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL, foregroundType(service))

        controller.update(TelecomInputs(room = null))
        runCurrent()
        idle()
        assertEquals("the type goes when Telecom stops tracking", base, foregroundType(service))
        assertTrue(CallService.running)
    }

    @Test
    fun aRefusedPhoneCallTypeWhileTrackingKeepsTheCallGoing() = runTest {
        val (_, controller) = trackingController()
        val service = Robolectric.buildService(NoPhoneCallTypeService::class.java, startIntent()).create().get()
        service.onStartCommand(startIntent(), 0, 1)
        idle()
        val base = ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        assertEquals(base, foregroundType(service))

        controller.update(TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        runCurrent()
        idle()
        assertEquals("kept without the refused type", base, foregroundType(service))
        assertTrue(CallService.running)
        assertFalse(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun withTelecomOffNoTypeOrHoldNotificationChanges() {
        TelecomRuntime.controllerForTest(null)
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        assertEquals(
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            foregroundType(service),
        )
        val shown = checkNotNull(shadowOf(service).lastForegroundNotification)
        assertNotNull(muteLabel(shown))
        assertNull(resumeLabel(shown))

        service.onStartCommand(actionIntent(CallService.ACTION_TOGGLE_MUTE), 0, 2)
        idle()
        assertEquals(listOf(true), controls.mutes)
        assertEquals(0, controls.resumes)
    }

    /** Android's rule for `stopSelfResult`: only the latest command asked for ends the service. */
    private class LatestOnlyService : CallService() {
        var latest = 0
        val ended = mutableListOf<Int>()

        override fun stopSelfLatest(startId: Int): Boolean {
            if (startId != latest) return false
            ended += startId
            return super.stopSelfLatest(startId)
        }
    }

    private fun latestOnly() =
        Robolectric.buildService(LatestOnlyService::class.java, startIntent()).create().get()

    @Test
    fun aCallJoinedRightAfterAnotherEndedKeepsTheService() {
        val service = latestOnly()
        service.latest = 1
        service.onStartCommand(startIntent(), 0, 1)
        // The next call's start is on its way before the last call's stop runs.
        service.latest = 3
        service.onStartCommand(actionIntent(CallService.ACTION_STOP), 0, 2)
        assertEquals("Android kills the app when the service goes now", emptyList<Int>(), service.ended)

        service.onStartCommand(startIntent(), 0, 3)
        assertTrue(CallService.running)
        assertEquals(emptyList<Int>(), service.ended)
        assertFalse(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun aStartAskedForBeforeTheOldServiceIsDestroyedIsStillOwed() {
        val old = Robolectric.buildService(CallService::class.java, startIntent()).create()
        old.get().onStartCommand(startIntent(), 0, 1)
        old.get().onStartCommand(actionIntent(CallService.ACTION_STOP), 0, 2)
        assertTrue(CallService.start(app, "Next", micAllowed = true))
        assertNull(shadowOf(app).nextStartedService.action)
        old.destroy()
        // Not `stopService`, which would take the new start down before its startForeground.
        CallService.stop(app)
        assertEquals(CallService.ACTION_STOP, shadowOf(app).nextStartedService.action)
    }

    @Test
    fun anUpdateBehindTheStopEndsTheServiceInstead() {
        val service = latestOnly()
        service.onStartCommand(startIntent(), 0, 1)
        service.latest = 3
        service.onStartCommand(actionIntent(CallService.ACTION_STOP), 0, 2)
        service.onStartCommand(actionIntent(CallService.ACTION_UPDATE), 0, 3)
        assertEquals("not left behind without a call", listOf(3), service.ended)
        assertFalse(CallService.running)
    }

    @Test
    fun aSlowLeaveDoesNotEndTheCallJoinedMeanwhile() {
        val service = build()
        service.onStartCommand(startIntent(), 0, 1)
        val gate = CompletableDeferred<Unit>()
        controls.leaveGate = gate
        service.onStartCommand(actionIntent(CallService.ACTION_LEAVE), 0, 2)
        idle()
        service.onStartCommand(startIntent(), 0, 3)
        gate.complete(Unit)
        idle()
        assertTrue("the service is the new call's", CallService.running)
        assertFalse(shadowOf(service).isStoppedBySelf)
    }

    /** The small window's Unmute is this intent: with the mic refused it must open nothing. */
    @Test
    fun anUnmuteFromTheWindowOpensNothingWhenAndroidRefusedTheMic() {
        val service = Robolectric.buildService(ThrowingMicService::class.java).create()
        service.get().onStartCommand(startIntent(), 0, 1)
        shadowOf(CallIntents.toggleMute(app)).savedIntent.let { service.get().onStartCommand(it, 0, 2) }
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(emptyList<Boolean>(), controls.mutes)
    }
}

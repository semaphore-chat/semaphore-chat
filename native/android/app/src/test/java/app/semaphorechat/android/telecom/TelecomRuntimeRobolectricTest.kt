// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import android.app.Application
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.IncomingCalls
import app.semaphorechat.android.NativeSharingTestRunner
import app.semaphorechat.android.NotifyChannels
import app.semaphorechat.android.Ring
import app.semaphorechat.android.RingOutputs
import app.semaphorechat.android.RingService
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.IncomingCallView
import uniffi.semaphore.UserView

/** The switch: off, nothing of Telecom exists and a ring takes the path it took before. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomRuntimeRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val platform = FakeTelecomPlatform()

    @After
    fun off() {
        TelecomRuntime.switchForTest(app, on = false)
        TelecomRuntime.forgetForTest(app)
    }

    @Test
    fun itIsOffByDefaultAndThenRegistersNothing() {
        assertFalse(TelecomSwitch.DEFAULT)
        assertFalse(TelecomSwitch.isOn(app))
        TelecomRuntime.init(app) { throw AssertionError("made a platform") }
        assertNull(TelecomRuntime.platform)
        assertFalse(TelecomRuntime.registered)
        assertNull(TelecomRuntime.controller)
        assertFalse(TelecomRuntime.tracksCall())
        assertNull("no channel for it either", manager.getNotificationChannel(NotifyChannels.ANSWERING))
    }

    @Test
    fun nothingStoredMeansNotOfferedAndNothingStoredByTheCheck() {
        assertFalse(TelecomSwitch.offered(app))
        assertFalse(TelecomSwitch.enabled(app))
        assertFalse("reading stores nothing", app.getSharedPreferences(TelecomSwitch.FILE, 0).contains(TelecomSwitch.KEY))
    }

    @Test
    fun aStoredChoiceOffersItAndRegistersEvenWhenOff() {
        TelecomSwitch.setOn(app, false)
        assertTrue(TelecomSwitch.offered(app))
        assertFalse(TelecomSwitch.isOn(app))
        TelecomRuntime.init(app) { platform }
        assertTrue("registered for the Settings row", TelecomRuntime.registered)
        assertFalse("but the switch is off", TelecomSwitch.enabled(app))
    }

    @Test
    fun theSwitchIsReadLiveBetweenTwoCallsAndRegistrationStays() {
        TelecomSwitch.setOn(app, true)
        TelecomRuntime.init(app) { platform }
        assertTrue(TelecomSwitch.enabled(app))
        val sent = mutableListOf<Boolean>()
        // The same function the session's feed is built with (SemaphoreHost).
        val feed = TelecomFeed({ sent += it.enabled }, TelecomSwitch.feedEnabled(app), { true }, { null }, { false }, { 0 })
        feed.push(null)
        TelecomSwitch.setOn(app, false)
        feed.push(null)
        TelecomSwitch.setOn(app, true)
        feed.push(null)
        assertEquals(listOf(true, false, true), sent)
        assertEquals("one registration throughout", listOf("register:true"), platform.log)
    }

    @Test
    fun theFeedsEnabledNeedsRegistrationAndFollowsTheSwitchLive() {
        val enabled = TelecomSwitch.feedEnabled(app)
        assertFalse("not registered, no choice stored", enabled())

        TelecomSwitch.setOn(app, true)
        assertFalse("the switch alone is not enough: Telecom is not registered", enabled())

        TelecomRuntime.init(app) { platform }
        assertTrue(enabled())
        TelecomSwitch.setOn(app, false)
        assertFalse("registered but the switch is off: a read of TelecomRuntime.registered alone would say true", enabled())
        assertTrue(TelecomRuntime.registered)
        TelecomSwitch.setOn(app, true)
        assertTrue(enabled())
    }

    @Test
    fun forgettingTheChoiceTakesTheOfferBack() {
        TelecomRuntime.switchForTest(app, on = false)
        assertTrue("false is a stored choice", TelecomSwitch.offered(app))
        TelecomRuntime.forgetForTest(app)
        assertFalse(TelecomSwitch.offered(app))
    }

    @Test
    fun switchedOnItRegistersOnce() {
        TelecomRuntime.switchForTest(app, on = true) { platform }
        TelecomRuntime.init(app) { throw AssertionError("a second platform") }
        assertTrue(TelecomRuntime.registered)
        assertEquals(listOf("register:true"), platform.log)
        assertNotNull(manager.getNotificationChannel(NotifyChannels.ANSWERING))
    }

    @Test
    fun aRefusedRegistrationLeavesItOff() {
        platform.refuseRegister = true
        TelecomRuntime.switchForTest(app, on = true) { platform }
        assertFalse(TelecomRuntime.registered)
        TelecomRuntime.switchForTest(app, on = true) { throw NoClassDefFoundError("no telecom") }
        assertFalse(TelecomRuntime.registered)
    }

    /** What the ring does on the phone, recorded. */
    private class Outputs : RingOutputs {
        val log = java.util.concurrent.CopyOnWriteArrayList<String>()
        override fun showNotification(ring: Ring, remainingMs: Long, inCall: Boolean) { log += "show" }
        override fun withdrawNotification(dmGroupId: String) { log += "withdraw" }
        override fun startRinger(inCall: Boolean) { log += "ringer" }
        override fun stopRinger() { log += "quiet" }
    }

    /** The ring's controller runs on its own dispatcher, off the test's clock: waits for its work to show. */
    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000
        while (!condition()) {
            if (System.nanoTime() > deadline) throw AssertionError("timed out waiting for $what")
            Thread.sleep(5)
        }
    }

    private val ringing = MutableStateFlow<IncomingCallView?>(
        System.currentTimeMillis().let { now ->
            IncomingCallView("dm-1", "Priya", UserView("u", "priya", "Priya", null), false, now.toULong(), (now + 30_000).toULong())
        },
    )

    @Test
    fun aRingWithNoTelecomIsTheNotificationAndRingerAlone() = runTest {
        val outputs = Outputs()
        val calls = IncomingCalls({ ringing.value }, emptyFlow(), MutableStateFlow(null), { null }, backgroundScope, outputs, {}, foreground = false)
        runCurrent()
        until("the notification") { "show" in outputs.log }
        calls.setForeground(true)
        runCurrent()
        until("the ringer in the app") { "ringer" in outputs.log && calls.ring.value?.dmGroupId == "dm-1" }
        assertTrue(platform.log.isEmpty())
        assertTrue(RingService.holding().isEmpty())
    }

    @Test
    fun anAnsweredRingShowsNowhereWhileTelecomStillHearsOfIt() = runTest {
        val outputs = Outputs()
        var answered = false
        val sent = mutableListOf<TelecomInputs>()
        val feed = TelecomFeed({ sent += it }, { true }, { true }, { null }, { false }, { 0 })
        val calls = IncomingCalls(
            { ringing.value }, emptyFlow(), MutableStateFlow(null), { null }, backgroundScope, outputs, {},
            foreground = false, telecom = feed, answered = { answered },
        )
        runCurrent()
        until("the notification") { "show" in outputs.log }
        answered = true
        calls.refresh()
        runCurrent()
        assertNull(calls.ring.value)
        until("the notification gone") { outputs.log.lastOrNull { it == "show" || it == "withdraw" } == "withdraw" }
        assertEquals("core still rings: that is how a caller who leaves is noticed", "dm-1", sent.last().ring?.dmGroupId)
    }

    @Test
    fun aChangedNumberOfOthersIsPushedToTelecom() = runTest {
        val outputs = Outputs()
        val calls = MutableStateFlow(0)
        var others = 0
        val sent = mutableListOf<TelecomInputs>()
        val feed = TelecomFeed(
            send = { sent += it },
            enabled = { true },
            answerable = { true },
            room = { DmCallRef("dm-1") },
            connected = { true },
            others = { others },
            dmName = { "Priya" },
            dmVideo = { false },
        )
        IncomingCalls(
            { null }, emptyFlow(), calls, { DmCallRef("dm-1") }, backgroundScope, outputs, {},
            foreground = true, telecom = feed, rooms = MutableStateFlow<CallRoomRef?>(DmCallRef("dm-1")),
        )
        runCurrent()
        until("the first push") { sent.isNotEmpty() }
        assertEquals(0, sent.last().othersInRoom)

        others = 1
        calls.value += 1
        runCurrent()
        until("the changed number of others") { sent.last().othersInRoom == 1 }
    }

    /** The queued service intents are for this test's own starts only. */
    private fun drainStarted() {
        while (shadowOf(app).nextStartedService != null) Unit
    }

    @Test
    fun aStopForAnOldRingLeavesTheServiceAndANewerRing() {
        drainStarted()
        val service = Robolectric.buildService(RingService::class.java).create().get()
        RingService.start(app, "dm-old", "Old") {}
        val startOld = shadowOf(app).nextStartedService
        RingService.stop(app, "dm-old")
        val stopOld = shadowOf(app).nextStartedService
        RingService.start(app, "dm-new", "New") {}
        val startNew = shadowOf(app).nextStartedService
        try {
            service.onStartCommand(startOld, 0, 1)
            assertNotNull(shadowOf(service).lastForegroundNotification)
            service.onStartCommand(stopOld, 0, 2)
            assertFalse("the newer ring keeps the service", shadowOf(service).isStoppedBySelf)
            assertEquals(setOf("dm-new"), RingService.holding())

            service.onStartCommand(startNew, 0, 3)
            assertNotNull("its startForegroundService is answered", shadowOf(service).lastForegroundNotification)
            assertFalse(shadowOf(service).isStoppedBySelf)
            assertEquals(setOf("dm-new"), RingService.holding())
        } finally {
            RingService.stop(app, "dm-new")
            drainStarted()
        }
    }

    @Test
    fun aStopWithNothingLeftStopsTheService() {
        drainStarted()
        val service = Robolectric.buildService(RingService::class.java).create().get()
        RingService.start(app, "dm-gone", "Gone") {}
        val start = shadowOf(app).nextStartedService
        RingService.stop(app, "dm-gone")
        val stop = shadowOf(app).nextStartedService
        try {
            service.onStartCommand(start, 0, 1)
            assertTrue(RingService.holding().isEmpty())
            service.onStartCommand(stop, 0, 2)
            assertTrue(shadowOf(service).isStoppedBySelf)
            assertTrue(RingService.holding().isEmpty())
        } finally {
            drainStarted()
        }
    }

    @Test
    fun twoRingsEachReleasedEndsStopped() {
        drainStarted()
        val service = Robolectric.buildService(RingService::class.java).create().get()
        RingService.start(app, "dm-one", "One") {}
        val startOne = shadowOf(app).nextStartedService
        RingService.start(app, "dm-two", "Two") {}
        val startTwo = shadowOf(app).nextStartedService
        try {
            service.onStartCommand(startOne, 0, 1)
            service.onStartCommand(startTwo, 0, 2)
            RingService.stop(app, "dm-one")
            assertNull("no stop while the other rings", shadowOf(app).nextStartedService)
            assertFalse(shadowOf(service).isStoppedBySelf)
            assertEquals(setOf("dm-two"), RingService.holding())

            RingService.stop(app, "dm-two")
            val stop = shadowOf(app).nextStartedService
            service.onStartCommand(stop, 0, 3)
            assertTrue(shadowOf(service).isStoppedBySelf)
            assertTrue(RingService.holding().isEmpty())
        } finally {
            RingService.stop(app, "dm-one")
            RingService.stop(app, "dm-two")
            drainStarted()
        }
    }

    @Test
    fun destroyingTheServiceDoesNotDropRingsOfOthers() {
        drainStarted()
        RingService.start(app, "dm-other", "Other") {}
        shadowOf(app).nextStartedService
        try {
            val service = Robolectric.buildService(RingService::class.java).create().get()
            service.onDestroy()
            assertEquals(setOf("dm-other"), RingService.holding())
        } finally {
            RingService.stop(app, "dm-other")
            drainStarted()
        }
    }

    @Test
    fun aRefusedRingServiceSaysSo() {
        var refused = 0
        // The start itself.
        val strict = object : android.content.ContextWrapper(app) {
            override fun startForegroundService(service: Intent?): ComponentName? = throw IllegalStateException("background")
        }
        RingService.start(strict, "dm-1", "Priya") { refused++ }
        assertEquals(1, refused)
        assertTrue(RingService.holding().isEmpty())
        // A start that is allowed holds the ring until it is over.
        RingService.start(app, "dm-1", "Priya") { refused++ }
        assertEquals(RingService::class.java.name, shadowOf(app).nextStartedService.component?.className)
        assertEquals(setOf("dm-1"), RingService.holding())
        RingService.stop(app, "dm-1")
        assertTrue(RingService.holding().isEmpty())
        assertEquals(1, refused)
    }
}

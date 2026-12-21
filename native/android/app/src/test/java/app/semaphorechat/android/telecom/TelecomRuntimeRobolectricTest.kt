// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import android.app.Application
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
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
    }

    @Test
    fun itIsOffByDefaultAndThenRegistersNothing() {
        assertFalse(TelecomSwitch.DEFAULT)
        assertFalse(TelecomSwitch.isOn(app))
        TelecomRuntime.init(app) { throw AssertionError("made a platform") }
        assertNull(TelecomRuntime.platform)
        assertFalse(TelecomRuntime.registered)
        assertFalse(TelecomRuntime.tracksCall())
        assertNull("no channel for it either", manager.getNotificationChannel(NotifyChannels.ANSWERING))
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

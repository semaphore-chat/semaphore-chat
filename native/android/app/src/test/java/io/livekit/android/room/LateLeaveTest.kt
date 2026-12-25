// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.events.RoomEvent
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.TestData
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.Executors
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import livekit.LivekitModels
import livekit.LivekitRtc
import okhttp3.WebSocket
import okio.ByteString.Companion.toByteString
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.annotation.Config

/**
 * The app has one Room for every call and rejoin, and a `Disconnected` event names no session.
 * This pins what makes that safe: the SDK drops whatever still arrives on a signal socket it has
 * left, so an old session's eviction (the server throwing out a connect we gave up on as a
 * duplicate, or a removal) cannot end the call that replaced it.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class LateLeaveTest : MockE2ETest() {

    /** As in ReconnectPublishTest: the SDK's test base leaves the RTC thread on this case's dispatcher. */
    @get:Rule(order = Int.MIN_VALUE)
    val restoreRtcThread = TestRule { base, _ ->
        object : Statement() {
            override fun evaluate() {
                try {
                    base.evaluate()
                } finally {
                    val rtc = Executors.newSingleThreadExecutor { runnable ->
                        Thread(runnable, "LK_RTC_THREAD_restored").apply { isDaemon = true }
                    }
                    overrideExecutorAndDispatcher(rtc, rtc.asCoroutineDispatcher())
                }
            }
        }
    }

    private val disconnects = mutableListOf<RoomEvent.Disconnected>()

    private fun settle() {
        coroutineRule.dispatcher.scheduler.advanceTimeBy(100)
        coroutineRule.dispatcher.scheduler.runCurrent()
    }

    private fun leave(socket: WebSocket, reason: LivekitModels.DisconnectReason) {
        val response = LivekitRtc.SignalResponse.newBuilder()
            .setLeave(LivekitRtc.LeaveRequest.newBuilder().setReason(reason).setAction(LivekitRtc.LeaveRequest.Action.DISCONNECT))
            .build()
        wsFactory.listener.onMessage(socket, response.toByteArray().toByteString())
        settle()
    }

    private fun watchDisconnects() = coroutineRule.scope.launch {
        room.events.events.collect { if (it is RoomEvent.Disconnected) disconnects += it }
    }

    /** The app's rejoin and its next call both do this: disconnect, then connect the same Room. */
    private suspend fun lateLeave(reason: LivekitModels.DisconnectReason) {
        connect()
        val old = wsFactory.ws
        room.disconnect()
        settle()
        coroutineRule.scope.launch { room.connect(TestData.EXAMPLE_URL, "token") }
        settle()
        assertNotSame(old, wsFactory.ws)
        val watching = watchDisconnects()
        settle()

        // While the replacement is still joining, and again once it is in.
        leave(old, reason)
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.JOIN)
        settle()
        connectPeerConnection()
        settle()
        leave(old, reason)

        assertEquals(emptyList<RoomEvent.Disconnected>(), disconnects)
        assertEquals(Room.State.CONNECTED, room.state)

        // The same message on the current socket does end it, so the case above is a real one.
        leave(wsFactory.ws, reason)
        assertEquals(1, disconnects.size)
        watching.cancel()
    }

    @Test
    fun aDuplicateIdentityForALeftSessionIsDropped() = runTest {
        lateLeave(LivekitModels.DisconnectReason.DUPLICATE_IDENTITY)
    }

    @Test
    fun aRemovalForALeftSessionIsDropped() = runTest {
        lateLeave(LivekitModels.DisconnectReason.PARTICIPANT_REMOVED)
    }
}

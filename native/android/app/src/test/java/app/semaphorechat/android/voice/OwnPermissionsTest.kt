// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.ReconnectType
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.events.EventCollector
import io.livekit.android.test.mock.TestData
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.Executors
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import livekit.LivekitModels
import livekit.LivekitRtc
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.annotation.Config

/**
 * [ownPermissions] on the SDK's own events: the room reports everyone's permission changes the same
 * way, and only ours may move our mic.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class OwnPermissionsTest : MockE2ETest() {

    /** The SDK's test base leaves the RTC thread on this case's dispatcher; see LocalParticipantPatchTest. */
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

    /** The server's update when [participant] may no longer use the mic, but may share video. */
    private fun micTakenFrom(participant: LivekitModels.ParticipantInfo): LivekitRtc.SignalResponse {
        val permission = participant.permission.toBuilder()
            .setCanPublish(true)
            .clearCanPublishSources()
            .addCanPublishSources(LivekitModels.TrackSource.CAMERA)
            .build()
        val muted = participant.toBuilder().setPermission(permission).build()
        return LivekitRtc.SignalResponse.newBuilder()
            .setUpdate(LivekitRtc.ParticipantUpdate.newBuilder().addParticipants(muted))
            .build()
    }

    private suspend fun permissionEventAfter(update: LivekitRtc.SignalResponse): RoomEvent.ParticipantPermissionsChanged {
        val collector = EventCollector(room.events, coroutineRule.scope)
        simulateMessageFromServer(update)
        return collector.stopCollecting().filterIsInstance<RoomEvent.ParticipantPermissionsChanged>().single()
    }

    @Test
    fun someoneElsesMuteIsNotOurs() = runTest {
        connect()
        simulateMessageFromServer(TestData.PARTICIPANT_JOIN)

        val event = permissionEventAfter(micTakenFrom(TestData.REMOTE_PARTICIPANT))

        assertEquals(TestData.REMOTE_PARTICIPANT.identity, event.participant.identity?.value)
        assertNull(ownPermissions(event))
    }

    @Test
    fun ourOwnMuteIsOurs() = runTest {
        connect()

        val granted = ownPermissions(permissionEventAfter(micTakenFrom(TestData.LOCAL_PARTICIPANT)))

        assertFalse("the mic is taken", granted!!.canPublishMicrophone)
        assertTrue("the rest is not", granted.canPublish)
        assertTrue("the camera is allowed", granted.canPublishCamera)
        assertFalse("a source that is not listed is not", granted.canPublishScreen)
    }

    /**
     * A permission changed while the SDK reconnects from scratch arrives in the join response and
     * raises no event: the gateway reads it when the room says Reconnected.
     */
    @Test
    fun aMuteDuringAFullReconnectIsReadNotReported() = runTest {
        room.setReconnectionType(ReconnectType.FORCE_FULL_RECONNECT)
        connect()
        val events = EventCollector(room.events, coroutineRule.scope)
        var mayPublishAtReconnected: List<String>? = null
        val watch = coroutineRule.scope.launch {
            room.events.collect { event ->
                if (event is RoomEvent.Reconnected) {
                    mayPublishAtReconnected = room.localParticipant.permissions?.canPublishSources?.map { it.name }
                }
            }
        }
        val muted = TestData.JOIN.join.participant.toBuilder().setPermission(
            TestData.JOIN.join.participant.permission.toBuilder()
                .clearCanPublishSources()
                .addCanPublishSources(LivekitModels.TrackSource.CAMERA),
        )

        disconnectPeerConnection()
        testScheduler.advanceTimeBy(1000)
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.JOIN.toBuilder().setJoin(TestData.JOIN.join.toBuilder().setParticipant(muted)).build())
        connectPeerConnection()
        testScheduler.advanceUntilIdle()
        watch.cancel()

        val seen = events.stopCollecting()
        assertTrue("reconnected: $seen", seen.any { it is RoomEvent.Reconnected })
        assertTrue("no permission event", seen.none { it is RoomEvent.ParticipantPermissionsChanged })
        assertEquals(listOf("CAMERA"), mayPublishAtReconnected)
    }
}

// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.voice.LiveKitRoomGateway
import io.livekit.android.room.Room
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A room released while the SDK is ending its call on another thread (a leave from the server
 * crossing ours) closes its connections first. Otherwise the process dies, which ends the run.
 */
@RunWith(AndroidJUnit4::class)
class DeviceRoomReleaseTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val roomName = arguments.getString("voiceChannel").orEmpty()
    private val liveKit by lazy {
        LiveKitAdmin(arguments.getString("livekitUrl")!!, arguments.getString("livekitKey")!!, arguments.getString("livekitSecret")!!)
    }

    @Test
    fun theSharersRoomClosesBeforeItIsReleased() {
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", roomName.isNotEmpty())
        repeat(ROUNDS) {
            val sharer = ScreenSharer.start(context, liveKit, roomName)
            endElsewhere(sharer.room)
            sharer.stop()
            settle()
        }
    }

    @Test
    fun theGatewaysRoomClosesBeforeItIsReleased() {
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", roomName.isNotEmpty())
        repeat(ROUNDS) { round ->
            val gateway = LiveKitRoomGateway(context)
            runBlocking {
                gateway.connect(liveKit.url, liveKit.joinToken(roomName, "release-$round", "release-$round"))
                gateway.setMicrophoneEnabled(true)
            }
            endElsewhere(field(gateway, "room") as Room)
            gateway.disconnect()
            gateway.release()
            settle()
        }
    }

    /**
     * Ends the call as the SDK does for a leave from the server, on another thread, held for
     * [HOLD_MS] between marking the engine closed and closing the connections: that step takes
     * this map's monitor.
     */
    private fun endElsewhere(room: Room) {
        val engine = field(room, "engine")
        val closed = engine.javaClass.getDeclaredField("isClosed").apply { isAccessible = true }
        val resolvers = field(engine, "pendingTrackResolvers")
        val held = java.util.concurrent.CountDownLatch(1)
        thread(name = "hold") {
            synchronized(resolvers) {
                held.countDown()
                val until = SystemClock.elapsedRealtime() + 5_000
                while (!closed.getBoolean(engine) && SystemClock.elapsedRealtime() < until) Thread.yield()
                Thread.sleep(HOLD_MS)
            }
        }
        held.await()
        thread(name = "leave") { engine.javaClass.getMethod("close", String::class.java).invoke(engine, "leave") }
        val until = SystemClock.elapsedRealtime() + 5_000
        while (!closed.getBoolean(engine)) check(SystemClock.elapsedRealtime() < until) { "the engine did not close" }
    }

    /** A fault shows up to half a second later, from the SDK's network monitor. */
    private fun settle() = SystemClock.sleep(700)

    private fun field(of: Any, name: String): Any =
        of.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(of)!!

    private companion object {
        const val ROUNDS = 5
        const val HOLD_MS = 100L
    }
}

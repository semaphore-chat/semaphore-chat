// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.os.ParcelFileDescriptor
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.LoungeText
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import uniffi.semaphore.VoiceStatus

/**
 * A real voice call on the emulator: the app joins a voice channel through core's LiveKit engine
 * against the `native/scripts/lk-stack.sh` LiveKit server that
 * `native/scripts/android-device-test.sh` starts, while a second participant publishes audio into
 * the same room with `livekit-cli`. The fake server (next to the emulator) mints real tokens for
 * that server; the room is the voice channel's id.
 *
 * The server's own view is read over LiveKit's Twirp API with an admin token signed with the stack's
 * key, so "published" and "muted" are what LiveKit sees, not what the app believes.
 *
 * The emulator runs with `-no-audio`: when it has no capture device the microphone cannot publish.
 * The tests then assert the same clean failure instead of skipping: the call connects, the mute
 * still reaches core and the UI, and the engine logs why the mic could not start.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceVoiceTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    // `RECORD_AUDIO` and `BLUETOOTH_CONNECT` are granted by native/scripts/android-device-test.sh
    // (`adb shell pm grant`) before Gradle installs over its APK, so the join takes the
    // no-permission-dialog branch the app has when the user has already allowed them.

    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    private val room = arguments.getString("voiceChannel").orEmpty()
    private val identity = arguments.getString("voiceIdentity").orEmpty()
    private val demo = arguments.getString("voiceDemo") ?: "demo"
    private val liveKit = LiveKitAdmin(
        arguments.getString("livekitUrl").orEmpty(),
        arguments.getString("livekitKey").orEmpty(),
        arguments.getString("livekitSecret").orEmpty(),
    )

    @Before
    fun freshStart() {
        // The prompt would cover the screens this drives: it counts as asked already.
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        // A core of this class's own, with no session left by another test: the sign-in goes
        // through the screens, and the Lounge opens on the first community (Squad Up's).
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach {
            File(context.noBackupFilesDir, it).deleteRecursively()
        }
    }

    @Test
    fun joinsRealRoomPublishesAndSubscribes() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            compose.waitUntil(DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)

            // The second participant is in the room, and the app sees them (the engine subscribed
            // the room's participants: the demo publishes a microphone track).
            compose.waitUntil(DeviceSignIn.timeoutMs) {
                core.voice().participants.any { it.identity == demo }
            }
            val fromServer = waitForServerParticipant(identity)
            assertNotNull("LiveKit has our participant", fromServer)

            val mic = LiveKitAdmin.micTrack(fromServer)
            if (mic != null) {
                assertFalse("joining unmuted publishes the microphone unmuted", mic.optBoolean("muted", true))
                assertTrue("the demo participant publishes audio", LiveKitAdmin.micTrack(waitForServerParticipant(demo)) != null)
            } else {
                // No capture device on the emulator: the publish was attempted and the engine
                // reported why, and the call is still a working listen-only call.
                assertTrue("the room lets us publish", core.voice().local.maySpeak)
                val errors = engineErrors()
                assertTrue("the engine reported the mic failure cleanly, not a crash: $errors", errors.contains("mic") || errors.contains("audio"))
            }
        } finally {
            leaveAndClose(scenario)
        }
    }

    @Test
    fun muteVisibleToServer() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            compose.waitUntil(DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            val mic = LiveKitAdmin.micTrack(waitForServerParticipant(identity))

            compose.onNode(hasContentDescription("Mute")).performClick()
            // The control says "Muted" as its state and offers "Unmute" once core holds the mute.
            compose.waitUntilAtLeastOneExists(mutedControl, DeviceSignIn.timeoutMs)
            compose.waitUntil(DeviceSignIn.timeoutMs) { core.voice().muted }
            compose.onNode(hasContentDescription("Unmute")).assertExists()

            if (mic != null) {
                // The publication is muted at the server, not only in the app's state.
                val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
                var muted = false
                while (System.currentTimeMillis() < deadline && !muted) {
                    muted = LiveKitAdmin.micTrack(waitForServerParticipant(identity))?.optBoolean("muted", false) == true
                    if (!muted) Thread.sleep(250)
                }
                assertTrue("LiveKit sees our microphone muted", muted)
            } else {
                // No capture device: there is no publication to mute. The state the server would
                // have been told is still core's, and the engine's failure was reported, not fatal.
                assertTrue("the room lets us publish", core.voice().local.maySpeak)
                assertTrue("the engine reported the mic failure cleanly", engineErrors().contains("mic") || engineErrors().contains("audio"))
            }
        } finally {
            leaveAndClose(scenario)
        }
    }

    /** Signs in, opens Couch Co-op, joins Squad Up's call and waits for the call screen. */
    private fun joinSquadUp(server: String): ActivityScenario<MainActivity> {
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        compose.waitUntilAtLeastOneExists(hasText(LoungeText.VOICE), DeviceSignIn.timeoutMs)
        compose.waitUntilAtLeastOneExists(hasText("Squad Up"), DeviceSignIn.timeoutMs)
        // The first voice room's Join button (Squad Up is above AFK).
        compose.onAllNodes(hasText("Join") and hasClickAction())[0].performClick()
        compose.waitUntilAtLeastOneExists(hasText("Join voice"), DeviceSignIn.timeoutMs)
        compose.onAllNodes(hasText("Join voice") and hasClickAction())[0].performClick()
        compose.waitUntilAtLeastOneExists(hasText("Connected"), DeviceSignIn.timeoutMs)
        return scenario
    }

    /** Leaves through the call screen, checks the service stopped, then closes the activity. */
    private fun leaveAndClose(scenario: ActivityScenario<MainActivity>) {
        compose.onNode(hasContentDescription("Leave call")).performClick()
        compose.waitUntil(DeviceSignIn.timeoutMs) { !CallService.running }
        val core = SemaphoreHost.current()?.host?.core()
        if (core != null) {
            compose.waitUntil(DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
        }
        closeAndAwaitDetach(scenario)
    }

    private fun waitForServerParticipant(who: String): JSONObject? {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        while (System.currentTimeMillis() < deadline) {
            val found = liveKit.participants(room).firstOrNull { it.optString("identity") == who }
            if (found != null) return found
            Thread.sleep(250)
        }
        return null
    }

    /** The engine's own error lines (the tag `SemaphoreVoice`), as the device logged them. */
    private fun engineErrors(): String {
        val pfd: ParcelFileDescriptor =
            InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand("logcat -d -s SemaphoreVoice:E")
        return ParcelFileDescriptor.AutoCloseInputStream(pfd).bufferedReader().use { it.readText() }
    }

    /** The mic control after a mute: its state description is "Muted". */
    private val mutedControl = SemanticsMatcher("muted microphone") {
        it.config.getOrNull(SemanticsProperties.StateDescription) == "Muted"
    }

    private fun requireArgument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    /**
     * Closes the activity and returns only once its window has detached, as DeviceFlowTest does:
     * the next compose query must not reach the old layout.
     */
    private fun closeAndAwaitDetach(scenario: ActivityScenario<MainActivity>) {
        val detached = java.util.concurrent.CountDownLatch(1)
        scenario.onActivity { activity ->
            activity.window.decorView.addOnAttachStateChangeListener(object : android.view.View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: android.view.View) = Unit
                override fun onViewDetachedFromWindow(v: android.view.View) = detached.countDown()
            })
        }
        scenario.close()
        check(detached.await(30, java.util.concurrent.TimeUnit.SECONDS)) { "the closed activity's window was never detached" }
    }
}

/**
 * LiveKit's own view of a room, through the Twirp API on the server's HTTP port: who is in it and
 * whether their microphone is muted. An admin token is signed with the stack's key (HS256), as
 * `lk room participants list` does.
 */
private class LiveKitAdmin(private val url: String, private val key: String, private val secret: String) {
    private val http = url.replaceFirst("ws://", "http://").replaceFirst("wss://", "https://").trimEnd('/')

    fun participants(room: String): List<JSONObject> {
        val body = JSONObject().put("room", room).toString()
        val connection = (URL("$http/twirp/livekit.RoomService/ListParticipants").openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 10_000
            readTimeout = 10_000
            setRequestProperty("Content-Type", "application/json")
            setRequestProperty("Authorization", "Bearer ${adminToken(room)}")
        }
        try {
            connection.outputStream.use { it.write(body.toByteArray()) }
            val text = connection.inputStream.bufferedReader().use { it.readText() }
            val array = JSONObject(text).optJSONArray("participants") ?: JSONArray()
            return (0 until array.length()).map { array.getJSONObject(it) }
        } finally {
            connection.disconnect()
        }
    }

    private fun adminToken(room: String): String {
        val now = System.currentTimeMillis() / 1000
        val header = base64("""{"alg":"HS256","typ":"JWT"}""")
        val claims = base64(
            """{"iss":"$key","sub":"device-voice-test","nbf":${now - 10},"exp":${now + 300},"video":{"room":"$room","roomAdmin":true}}""",
        )
        val mac = Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(secret.toByteArray(), "HmacSHA256")) }
        val signature = Base64.getUrlEncoder().withoutPadding().encodeToString(mac.doFinal("$header.$claims".toByteArray()))
        return "$header.$claims.$signature"
    }

    private fun base64(text: String): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(text.toByteArray())

    companion object {
        /** The participant's microphone publication, or null when they have not published one. */
        fun micTrack(participant: JSONObject?): JSONObject? {
            val tracks = participant?.optJSONArray("tracks") ?: return null
            return (0 until tracks.length()).map { tracks.getJSONObject(it) }
                .firstOrNull { it.optString("source") == "MICROPHONE" }
        }
    }
}

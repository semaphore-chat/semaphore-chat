// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.shareTileAction
import app.semaphorechat.android.voice.LiveKitConnection
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.AudioOptions
import io.livekit.android.audio.NoAudioHandler
import io.livekit.android.room.Room
import io.livekit.android.room.participant.VideoTrackPublishOptions
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoCaptureParameter
import kotlin.concurrent.thread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import livekit.org.webrtc.CapturerObserver
import livekit.org.webrtc.JavaI420Buffer
import livekit.org.webrtc.SurfaceTextureHelper
import livekit.org.webrtc.VideoCapturer
import livekit.org.webrtc.VideoFrame
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CameraManager
import android.os.ParcelFileDescriptor
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.screens.CallDetailsText
import app.semaphorechat.android.screens.CallSoundboardText
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.MUTE_FOR_ME
import app.semaphorechat.android.screens.REMOVE_FROM_CALL
import app.semaphorechat.android.screens.USER_VOLUME
import app.semaphorechat.android.screens.VIEW_PROFILE
import app.semaphorechat.android.screens.serverMuteLabel
import app.semaphorechat.android.kit.voice.TILE_OPTIONS_ACTION
import app.semaphorechat.android.kit.voice.WatchText
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.UUID
import java.util.Base64
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import org.json.JSONArray
import android.util.Log
import android.view.Surface
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import uniffi.semaphore.LocalShare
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
 * The demo participant publishes the CLI's demo video as its camera too: nothing subscribes it
 * until Watch is pressed on its tile, then the engine must (a mandatory assertion). Turning our camera on must publish a
 * CAMERA track the server lists.
 *
 * A mic or camera that does not reach the server fails the test (#1303). The only skips are for a
 * device that itself says it has no such capture device: PackageManager's FEATURE_MICROPHONE for
 * the mic, CameraManager listing none for the camera. `android-device-test.sh` counts a skip as a
 * failed run, so a run that proved nothing about publishing does not look green.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceVoiceTest {
    @get:Rule
    val compose = deviceComposeRule()

    // `RECORD_AUDIO` and `BLUETOOTH_CONNECT` are granted by native/scripts/android-device-test.sh
    // (`adb shell pm grant`) before Gradle installs over its APK, so the join takes the
    // no-permission-dialog branch the app has when the user has already allowed them.

    private companion object {
        /** How long our microphone track may take to reach the server once the call is up. */
        const val MIC_WAIT_MS = 20_000L

        /** How long our camera may take to reach the server once the button is pressed. */
        const val CAMERA_WAIT_MS = 20_000L

        /** How long the demo's subscription must hold. */
        const val SUBSCRIBED_STABLE_MS = 2_000L

        /** How long the camera must stay published after a rotation. */
        const val CAMERA_HELD_MS = 5_000L

        const val TAG = "DeviceVoiceTest"

        /** How long a soundboard sound may take to be heard, and then to stop being heard. */
        const val SOUND_WAIT_MS = 8_000L

        /** Past a 1 s sound and the server's word on who speaks during it. */
        const val SPEAKER_UPDATE_MS = 4_000L

        /** A Visualizer's silence, in millibels. */
        const val SILENT_MB = -9_600

        /** The output mix with nothing playing stays below this (-96 dB is silence). */
        const val QUIET_MB = -8_000

        /** A sound playing reads above this: 20 dB over the quiet line, whatever its level. */
        const val HEARD_MB = -6_000

    }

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
        // The engine's own errors are read from logcat below: only this test's.
        shell("logcat -c")
        // The prompt would cover the screens this drives: it counts as asked already.
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        // A core of this class's own, with no session left by another test: the sign-in goes
        // through the screens, and the Lounge opens on the first community (Squad Up's).
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach {
            File(context.noBackupFilesDir, it).deleteRecursively()
        }
        // Settings > Voice & video is a device preference that outlives sessions: every test
        // starts from the defaults.
        context.getSharedPreferences(PrefsVoiceSettingsStorage.FILE, Context.MODE_PRIVATE).edit().clear().commit()
    }

    /**
     * Settings > Voice & video reaches the published mic while the call runs: turning noise
     * suppression and auto gain off changes the features LiveKit lists for our MICROPHONE track,
     * without leaving the call. Whether that happened on the same track (the SDK's live
     * `applyOptions`) or a republished one (the fallback) is logged under [TAG].
     */
    @Test
    fun processingSwitchesReachTheMicLive() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            val before = awaitPublishedMic()
            val features = audioFeatures(before)
            Log.i(TAG, "mic before: sid=${before.optString("sid")} features=$features")
            assertTrue("the default mic has noise suppression on: $features", "TF_NOISE_SUPPRESSION" in features)
            assertTrue("and auto gain on: $features", "TF_AUTO_GAIN_CONTROL" in features)

            val settings = checkNotNull(session.model.voiceSettings)
            settings.setNoiseSuppression(false)
            settings.setAutoGain(false)

            val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            var after: JSONObject? = null
            while (System.currentTimeMillis() < deadline) {
                val track = LiveKitAdmin.micTrack(waitForServerParticipant(identity))
                if (track != null && audioFeatures(track).let { "TF_NOISE_SUPPRESSION" !in it && "TF_AUTO_GAIN_CONTROL" !in it }) {
                    after = track
                    break
                }
                Thread.sleep(250)
            }
            assertNotNull(
                "LiveKit lists our mic without noise suppression and auto gain. Room: ${liveKit.describe(room)}; " +
                    "features now: ${LiveKitAdmin.micTrack(waitForServerParticipant(identity))?.let(::audioFeatures)}; " +
                    "engine errors: ${engineErrors()}",
                after,
            )
            val live = after!!.optString("sid") == before.optString("sid")
            Log.i(TAG, "mic after: sid=${after.optString("sid")} features=${audioFeatures(after)} live=$live")
            assertTrue("echo cancellation stays on", "TF_ECHO_CANCELLATION" in audioFeatures(after))
            assertEquals("still in the call", VoiceStatus.CONNECTED, core.voice().status)
        } finally {
            SemaphoreHost.current()?.model?.voiceSettings?.let {
                it.setNoiseSuppression(true)
                it.setAutoGain(true)
            }
            leaveAndClose(scenario)
        }
    }

    /** The audio features LiveKit lists for a track (proto or JSON names). */
    private fun audioFeatures(track: JSONObject): Set<String> {
        val array = track.optJSONArray("audioFeatures") ?: track.optJSONArray("audio_features") ?: return emptySet()
        return (0 until array.length()).map { array.get(it).toString() }.toSet()
    }

    @Test
    fun joinsRealRoomPublishesAndSubscribes() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)

            // The second participant is in the room, and the app sees them (the engine subscribed
            // the room's participants: the demo publishes a microphone track).
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                core.voice().participants.any { it.identity == demo }
            }
            assertNotNull("LiveKit has our participant", waitForServerParticipant(identity))
            awaitDemoMic()

            // The subscribe side: the engine holds the demo participant's audio track, subscribed.
            val session = checkNotNull(SemaphoreHost.current())
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.subscribedAudioTracks(demo) >= 1 }
            assertTrue("a subscribed remote audio track for $demo", session.subscribedAudioTracks(demo) >= 1)

            // Streams are opt-in (#1125): the demo's camera tile is on screen, yet nothing of it
            // downloads before Watch.
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                core.voice().participants.firstOrNull { it.identity == demo }?.camera != null
            }
            val unwatched = System.currentTimeMillis() + SUBSCRIBED_STABLE_MS
            while (System.currentTimeMillis() < unwatched) {
                assertEquals("an unwatched camera is not subscribed", 0, session.subscribedVideoTracks(demo))
                Thread.sleep(250)
            }

            // Watch: it gets subscribed, then stays subscribed while its tile is on screen. The
            // subscribe waits for the watch, the tile's demand, then the server's next offer.
            val demoName = watchDemoCamera()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.subscribedVideoTracks(demo) >= 1 }
            val stable = System.currentTimeMillis() + SUBSCRIBED_STABLE_MS
            while (System.currentTimeMillis() < stable) {
                assertTrue(
                    "the demo's camera stays subscribed while its tile is on screen",
                    session.subscribedVideoTracks(demo) >= 1,
                )
                Thread.sleep(250)
            }

            // Stop watching, from the demo's options: the camera is unsubscribed again. The sheet
            // is closed after, or it would cover the Leave button the teardown presses.
            compose.onAllNodes(demoTile(demoName))[0].whenStill(compose).performTouchInput { longClick() }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(WatchText.STOP_WATCHING_CAMERA), DeviceSignIn.timeoutMs)
            compose.onNode(hasText(WatchText.STOP_WATCHING_CAMERA)).whenStill(compose).performClick()
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(WatchText.WATCH_CAMERA), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Close")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(hasText(WatchText.WATCH_CAMERA)).fetchSemanticsNodes().isEmpty() }
            // The engine asks the server to stop sending it (the SDK keeps the track object until the
            // server renegotiates, so the subscribed count can lag).
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.desiredVideoTracks(demo) == 0 }

            // The publish side: our microphone, unmuted, as the server sees it.
            val mic = awaitPublishedMic()
            assertFalse("joining unmuted publishes the microphone unmuted", mic.optBoolean("muted", true))
        } finally {
            leaveAndClose(scenario)
        }
    }

    /**
     * Someone's options in a real call (#1181): a long press of the LiveKit demo's tile opens
     * them; a volume set there reaches core and is kept on the phone, so a fresh core (a new run)
     * plays them at it again; and, as a moderator, Server mute and Remove from call (after its
     * confirm) reach the server. The fake server only records the removal: the demo stays.
     */
    @Test
    fun participantSheetKeepsAVolumeAndSendsModeratorActions() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())
        val volumes = context.getSharedPreferences(PrefsParticipantVolumes.FILE, Context.MODE_PRIVATE)
        volumes.edit().clear().commit()
        // A moderator in Squad Up's community for this test only (put back below).
        val couch = entityUuid("c-couch")
        control(server, "act_as", """{"communityId":"$couch","roleIds":["role-moderator-c-couch"]}""")
        try {
            val scenario = joinSquadUp(server)
            try {
                val core = checkNotNull(SemaphoreHost.current()).host.core()
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().participants.any { it.identity == demo } }
                val them = core.voice().participants.first { it.identity == demo }
                // As VoiceStore names them: the LiveKit demo has no name, so its identity.
                val name = (them.user.displayName?.takeIf { it.isNotBlank() } ?: them.user.username).ifBlank { demo }
                val tile = hasContentDescription(name, substring = true) and hasClickAction()

                DeviceUi.waitUntilAtLeastOneExists(compose, tile, DeviceSignIn.timeoutMs)
                compose.onAllNodes(tile)[0].whenStill(compose).performTouchInput { longClick() }
                DeviceUi.waitUntilAtLeastOneExists(compose, hasText(MUTE_FOR_ME), DeviceSignIn.timeoutMs)
                // What a drag that ends at 150% does: heard at once, kept when it ends.
                compose.onNode(hasContentDescription(USER_VOLUME)).performSemanticsAction(SemanticsActions.SetProgress) { it(150f) }
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    core.voice().participants.firstOrNull { it.identity == demo }?.volumePercent == 150u
                }
                // Kept for this account: the server and our user id.
                val me = (core.session() as uniffi.semaphore.SessionState.SignedIn).me.id
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    volumes.all.any { (key, value) -> key.startsWith("user|") && key.endsWith("|$me|$demo") && value == 150 }
                }

                // The moderator's actions, once core has read our rights in the channel.
                DeviceUi.waitUntilAtLeastOneExists(compose, hasText(serverMuteLabel(false)), DeviceSignIn.timeoutMs)
                compose.onNode(hasText(serverMuteLabel(false))).whenStill(compose).performClick()
                awaitRequested(server, "LivekitController_muteParticipant", 201)
                compose.onAllNodes(tile)[0].whenStill(compose).performTouchInput { longClick() }
                DeviceUi.waitUntilAtLeastOneExists(compose, hasText(REMOVE_FROM_CALL), DeviceSignIn.timeoutMs)
                compose.onNode(hasText(REMOVE_FROM_CALL)).whenStill(compose).performClick()
                DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Remove") and hasClickAction(), DeviceSignIn.timeoutMs)
                compose.onNode(hasText("Remove") and hasClickAction()).whenStill(compose).performClick()
                awaitRequested(server, "LivekitController_removeParticipant", 200)
                // Done: the sheet closed.
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    compose.onAllNodes(hasText(MUTE_FOR_ME)).fetchSemanticsNodes().isEmpty()
                }
            } finally {
                // A sheet still open (a failure above) would take the Leave press on its scrim.
                if (compose.onAllNodes(hasText(VIEW_PROFILE)).fetchSemanticsNodes().isNotEmpty()) shell("input keyevent 4")
                leaveAndClose(scenario)
            }
        } finally {
            control(server, "act_as", """{"communityId":"$couch","roleIds":["role-member-c-couch"]}""")
        }

        // A new core, as after a restart: the kept volume comes from the phone, before the join.
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val again = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().participants.any { it.identity == demo } }
            assertEquals(150u, core.voice().participants.first { it.identity == demo }.volumePercent)
        } finally {
            leaveAndClose(again)
            volumes.edit().clear().commit()
        }
    }

    /**
     * Call details in a real call (#1185): the call view's overflow opens Call options, then the
     * sheet; the engine's WebRTC stats reach core (candidate types and a round trip, read from the
     * room's peer connections), and Copy report puts core's report on the clipboard without a
     * token in it.
     */
    @Test
    fun callDetailsShowTheEnginesNumbersAndCopyTheReport() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())
        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            // The call header (and its overflow) can come a frame or two after core says Connected.
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription(CallDetailsText.MORE), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription(CallDetailsText.MORE)).whenStill(compose).performClick()
            val item = hasText(CallDetailsText.TITLE) and hasClickAction()
            DeviceUi.waitUntilAtLeastOneExists(compose, item, DeviceSignIn.timeoutMs)
            compose.onNode(item).whenStill(compose).performClick()
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(CallDetailsText.COPY), DeviceSignIn.timeoutMs)

            // The sheet refreshes every second: the engine's numbers come from the room's stats.
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                val media = core.voiceDiagnostics().media
                media != null && media.candidateTypes.isNotEmpty() && media.rttMs != null
            }
            val media = checkNotNull(core.voiceDiagnostics().media)
            Log.i(TAG, "call details: $media")
            assertTrue(
                "only candidate types, never an address: ${media.candidateTypes}",
                media.candidateTypes.all { it in setOf("host", "srflx", "prflx", "relay") },
            )
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Round trip"), DeviceSignIn.timeoutMs)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(media.candidateTypes.first(), substring = true), DeviceSignIn.timeoutMs)

            compose.onNode(hasText(CallDetailsText.COPY) and hasClickAction()).whenStill(compose).performClick()
            var copied = ""
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                InstrumentationRegistry.getInstrumentation().runOnMainSync {
                    val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
                    copied = clipboard?.primaryClip?.getItemAt(0)?.text?.toString().orEmpty()
                }
                copied.startsWith("Semaphore voice diagnostics")
            }
            Log.i(TAG, "copied report:\n$copied")
            assertTrue(copied, copied.contains("Status: Connected"))
            assertTrue(copied, copied.contains("Candidates: "))
            assertTrue(copied, copied.contains("RTT: "))
            for (secret in listOf("eyJ", "access_token", "Bearer", "token=")) {
                assertFalse("$secret in the report: $copied", copied.contains(secret))
            }
            // Back closes the sheet, not the call.
            shell("input keyevent 4")
            DeviceUi.waitUntilDoesNotExist(compose, hasText(CallDetailsText.COPY), DeviceSignIn.timeoutMs)
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)
        } finally {
            if (DeviceUi.exists(compose, hasText(CallDetailsText.COPY))) shell("input keyevent 4")
            leaveAndClose(scenario)
        }
    }

    /** The fake server's id for a scenario entity (`entity_uuid`: a UUIDv5 in its namespace). */
    private fun entityUuid(name: String): String {
        val namespace = UUID.fromString("5e3a9b0e-0000-4000-8000-656e74697479")
        val bytes = java.nio.ByteBuffer.allocate(16)
            .putLong(namespace.mostSignificantBits)
            .putLong(namespace.leastSignificantBits)
            .array()
        val hash = MessageDigest.getInstance("SHA-1").digest(bytes + name.toByteArray(Charsets.UTF_8))
        hash[6] = ((hash[6].toInt() and 0x0f) or 0x50).toByte()
        hash[8] = ((hash[8].toInt() and 0x3f) or 0x80).toByte()
        val buffer = java.nio.ByteBuffer.wrap(hash, 0, 16)
        return UUID(buffer.long, buffer.long).toString()
    }

    /** Waits, bounded, for the fake server to have answered [operation] with [status] (`requests`). */
    private fun awaitRequested(server: String, operation: String, status: Int) {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        var seen = ""
        while (System.currentTimeMillis() < deadline) {
            seen = control(server, "requests", "{}")
            // One record per object; its keys come in any order.
            val answered = Regex("""\{[^{}]*\}""").findAll(seen).any {
                it.value.contains(""""operation":"$operation"""") && it.value.contains(""""status":$status""")
            }
            if (answered) return
            Thread.sleep(250)
        }
        val livekit = Regex("""\{[^{}]*livekit[^{}]*\}""").findAll(seen).map { it.value }.toList().takeLast(8)
        fail("the fake server never answered $operation with $status; its livekit requests: $livekit; engine errors: ${engineErrors()}")
    }

    /** The fake server's control API ([fakeControl]). */
    private fun control(server: String, name: String, json: String): String =
        fakeControl(server, name, json)

    @Test
    fun cameraPublishesWhenTurnedOn() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        // The test's only skip: a device with no camera at all. The CI emulator has one, so a
        // camera that does not reach LiveKit below is a failure, never a skip (#1303).
        val cameras = context.getSystemService(CameraManager::class.java)?.cameraIdList.orEmpty()
        assumeTrue("this device has no camera (CameraManager lists none)", cameras.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                core.voice().participants.any { it.identity == demo }
            }

            // The subscribe side, mandatory: the demo publishes video, and Watch on its tile makes
            // the engine subscribe it. No camera device is needed for this.
            awaitDemoCameraOnServer()
            val session = checkNotNull(SemaphoreHost.current())
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                core.voice().participants.firstOrNull { it.identity == demo }?.camera != null
            }
            watchDemoCamera()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                session.subscribedVideoTracks(demo) >= 1
            }
            assertTrue(
                "the demo's camera is subscribed while its tile is on screen",
                session.subscribedVideoTracks(demo) >= 1,
            )

            // The publish side: our camera, as the server sees it. Missing, the message says what
            // the sending connection was doing: one left in have-local-offer never got the answer
            // to an earlier offer, and the camera's offer waits behind it (#1303).
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn on camera"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Turn on camera")).whenStill(compose).performClick()
            val camera = awaitPublishedCamera()
            assertNotNull(
                "no CAMERA track from $identity reached LiveKit in ${CAMERA_WAIT_MS / 1000}s. " +
                    "Peer connections: ${PeerConnectionLog.describe(PeerConnectionLog.read())}. " +
                    "LiveKit lists: ${liveKit.describe(room)}. Engine errors: ${engineErrors()}",
                camera,
            )
            assertFalse("turning the camera on publishes it unmuted", camera!!.optBoolean("muted", true))

            // Off: the SDK mutes the publication, it does not unpublish it. The server must say so
            // (or have no camera track), or other people would see our last frame.
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn off camera"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Turn off camera")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().local.camera != LocalShare.On }
            val offDeadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            var off = false
            while (System.currentTimeMillis() < offDeadline && !off) {
                val track = LiveKitAdmin.cameraTrack(waitForServerParticipant(identity))
                off = track == null || track.optBoolean("muted", false)
                if (!off) Thread.sleep(250)
            }
            assertTrue("LiveKit sees our camera muted or gone after turning it off", off)
            // Core's own report drops it too: the server's muted flag was true even before the fix,
            // so only this catches a last frame kept on our own tile.
            val reportDeadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            while (System.currentTimeMillis() < reportDeadline &&
                core.voice().participants.first { it.isSelf }.camera != null
            ) {
                Thread.sleep(250)
            }
            assertNull(
                "core's report has no camera for us after it is turned off",
                core.voice().participants.first { it.isSelf }.camera,
            )
        } finally {
            leaveAndClose(scenario)
        }
    }

    /**
     * Our camera through a rotation, against real LiveKit: it stays published for a while after
     * the turn (a capture or a publish that breaks on the resize stops then), and the button
     * still turns it off.
     */
    @Test
    fun cameraStaysPublishedThroughARotation() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())
        InstrumentationRegistry.getInstrumentation().uiAutomation.grantRuntimePermission(context.packageName, android.Manifest.permission.CAMERA)
        val scenario = joinSquadUp(server)
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn on camera"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Turn on camera")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().local.camera == LocalShare.On }
            assertNotNull("LiveKit lists our CAMERA track. Room: ${liveKit.describe(room)}", awaitPublishedCamera())

            shell("settings put system accelerometer_rotation 0")
            shell("settings put system user_rotation 1")
            try {
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { rotation(scenario) == Surface.ROTATION_90 }
                val until = System.currentTimeMillis() + CAMERA_HELD_MS
                while (System.currentTimeMillis() < until) {
                    assertEquals("the camera stays on. Engine errors: ${engineErrors()}", LocalShare.On, core.voice().local.camera)
                    assertNotNull("and published", LiveKitAdmin.cameraTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == identity }))
                    Thread.sleep(250)
                }
            } finally {
                shell("settings put system user_rotation 0")
                shell("settings put system accelerometer_rotation 1")
            }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { rotation(scenario) == Surface.ROTATION_0 }

            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn off camera"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Turn off camera")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().local.camera == LocalShare.Off }
        } finally {
            leaveAndClose(scenario)
        }
    }

    /**
     * Watching someone else's share, against real LiveKit. The phone can't publish one, so a
     * second room in this test does (screen-share source, plain grey frames): the call says who
     * is live, nothing of it downloads before it is asked for, the Live mark on their tile opens
     * it large and subscribed, and its end takes the large view and the line away.
     */
    @Test
    fun watchingAnotherParticipantsShareOpensItLarge() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())
        val scenario = joinSquadUp(server)
        var sharer: ScreenSharer? = null
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            val session = checkNotNull(SemaphoreHost.current())
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            sharer = ScreenSharer.start(context, liveKit, room)
            assertNotNull(
                "LiveKit lists the sharer's SCREEN_SHARE track. Room: ${liveKit.describe(room)}",
                awaitSharedScreen(),
            )

            DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Live: ${ScreenSharer.NAME}", substring = true), DeviceSignIn.timeoutMs)
            assertEquals("not downloaded before it is asked for", 0, session.subscribedVideoTracks(ScreenSharer.IDENTITY))

            // Their own tile's Live mark, as TalkBack reaches it.
            val live = SemanticsMatcher("the sharer's Live mark") { node ->
                node.config.getOrNull(SemanticsActions.CustomActions).orEmpty()
                    .any { it.label == WatchText.watchScreen(ScreenSharer.NAME) }
            }
            DeviceUi.waitUntilAtLeastOneExists(compose, live, DeviceSignIn.timeoutMs)
            val action = compose.onNode(live).fetchSemanticsNode().config[SemanticsActions.CustomActions]
                .first { it.label == WatchText.watchScreen(ScreenSharer.NAME) }
            compose.runOnUiThread { action.action() }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.subscribedVideoTracks(ScreenSharer.IDENTITY) >= 1 }
            DeviceUi.waitUntilAtLeastOneExists(
                compose,
                hasContentDescription("${ScreenSharer.NAME}'s screen") and SemanticsMatcher("shown large") {
                    it.config.getOrNull(SemanticsActions.OnClick)?.label == shareTileAction(focused = true)
                },
                DeviceSignIn.timeoutMs,
            )

            sharer.stop()
            sharer = null
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                compose.onAllNodes(hasContentDescription("${ScreenSharer.NAME}'s screen")).fetchSemanticsNodes().isEmpty()
            }
        } finally {
            sharer?.stop()
            leaveAndClose(scenario)
        }
    }

    private fun awaitSharedScreen(): JSONObject? {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        var track: JSONObject? = null
        while (track == null && System.currentTimeMillis() < deadline) {
            track = LiveKitAdmin.screenTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == ScreenSharer.IDENTITY })
            if (track == null) Thread.sleep(250)
        }
        return track
    }

    /** The activity's display rotation now. */
    @Suppress("DEPRECATION")
    private fun rotation(scenario: ActivityScenario<MainActivity>): Int {
        var rotation = -1
        scenario.onActivity { rotation = it.windowManager.defaultDisplay.rotation }
        return rotation
    }

    /**
     * A full reconnect, as when the server's node dies and it no longer knows us, on the real server
     * (#1426): an unmute pressed while it runs must end with our mic published, unmuted and heard.
     * A mock server cannot show how it queues a second AddTrack for the same track.
     */
    @Test
    fun anUnmuteDuringAFullReconnectIsHeard() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        var failure: Throwable? = null
        try {
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            awaitPublishedMic()
            compose.onNode(hasContentDescription("Mute")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().muted }

            session.forceFullReconnectForTest()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status != VoiceStatus.CONNECTED }
            compose.onNode(hasContentDescription("Unmute")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                core.voice().status == VoiceStatus.CONNECTED && !core.voice().muted
            }

            val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            var live = false
            while (System.currentTimeMillis() < deadline && !live) {
                val mic = LiveKitAdmin.micTrack(waitForServerParticipant(identity))
                live = mic != null && !mic.optBoolean("muted", false)
                if (!live) Thread.sleep(250)
            }
            assertTrue("LiveKit lists our mic unmuted. Room: ${liveKit.describe(room)}; ${engineErrors()}", live)
            // Heard, not only listed: the emulator's mic is silent, so a soundboard sound is sent
            // the old way (the server answers `track`, as with an old client in the call), mixed
            // into the published track, and LiveKit must report us speaking.
            control(server, "sound_carrier", """{"carrier":"track"}""")
            compose.onNode(hasContentDescription(CallSoundboardText.OPEN)).whenStill(compose).performClick()
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Play Airhorn"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Play Airhorn")).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, SOUND_WAIT_MS) {
                core.voice().participants.firstOrNull { it.isSelf }?.speaking == true
            }
        } catch (thrown: Throwable) {
            failure = thrown
            throw thrown
        } finally {
            control(server, "sound_carrier", """{"carrier":"event"}""")
            closeSoundboardAndLeave(scenario, failure)
        }
    }

    /**
     * A full reconnect with the camera on, on the real server (#1426): the camera comes back
     * published, the button never says it is off, and one press turns it off.
     */
    @Test
    fun aCameraOnThroughAFullReconnectStaysOnAndTurnsOffWithOnePress() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())
        val cameras = context.getSystemService(CameraManager::class.java)?.cameraIdList.orEmpty()
        assumeTrue("this device has no camera (CameraManager lists none)", cameras.isNotEmpty())

        val scenario = joinSquadUp(server)
        try {
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn on camera"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Turn on camera")).whenStill(compose).performClick()
            val before = checkNotNull(awaitPublishedCamera()) { "no camera reached LiveKit: ${engineErrors()}" }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().local.camera == LocalShare.On }

            session.forceFullReconnectForTest()
            // The camera's new publication, on the new connection.
            var after: JSONObject? = null
            val shown = mutableSetOf<LocalShare>()
            val deadline = System.currentTimeMillis() + CAMERA_WAIT_MS
            while (System.currentTimeMillis() < deadline && after == null) {
                shown += core.voice().local.camera
                after = LiveKitAdmin.cameraTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == identity })
                    ?.takeIf { it.optString("sid") != before.optString("sid") }
                if (after == null) Thread.sleep(100)
            }
            assertNotNull("the camera came back. LiveKit lists: ${liveKit.describe(room)}. ${engineErrors()}", after)
            assertFalse("and it is live", after!!.optBoolean("muted", false))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                shown += core.voice().local.camera
                core.voice().status == VoiceStatus.CONNECTED && core.voice().participants.any { it.isSelf && it.camera != null }
            }
            assertEquals("the camera never showed as off", setOf<LocalShare>(LocalShare.On), shown)
            compose.onNode(hasContentDescription("Turn off camera")).whenStill(compose).performClick()

            val offDeadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            var off = false
            while (System.currentTimeMillis() < offDeadline && !off) {
                val track = LiveKitAdmin.cameraTrack(waitForServerParticipant(identity))
                off = track == null || track.optBoolean("muted", false)
                if (!off) Thread.sleep(250)
            }
            assertTrue("one press turns it off. LiveKit lists: ${liveKit.describe(room)}", off)
            assertEquals(LocalShare.Off, core.voice().local.camera)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Turn on camera"), DeviceSignIn.timeoutMs)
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
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            awaitPublishedMic()

            compose.onNode(hasContentDescription("Mute")).whenStill(compose).performClick()
            // The control says "Muted" as its state and offers "Unmute" once core holds the mute.
            DeviceUi.waitUntilAtLeastOneExists(compose, mutedControl, DeviceSignIn.timeoutMs)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().muted }
            compose.onNode(hasContentDescription("Unmute")).assertExists()

            // The publication is muted at the server, not only in the app's state.
            val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
            var muted = false
            while (System.currentTimeMillis() < deadline && !muted) {
                muted = LiveKitAdmin.micTrack(waitForServerParticipant(identity))?.optBoolean("muted", false) == true
                if (!muted) Thread.sleep(250)
            }
            assertTrue("LiveKit sees our microphone muted", muted)
        } finally {
            leaveAndClose(scenario)
        }
    }

    /**
     * The soundboard in a real call (#1182, #1309): the header's button opens the community's
     * sounds, and a press of Airhorn (1 s of a 440 Hz tone) plays it on this phone, as a
     * Visualizer on the output mix measures with the demo turned down to 0. The server sends
     * sound events, so nothing goes into our mic: LiveKit never reports us speaking, with the
     * emulator's microphone silent. With the demo in the call the playout carries it; a muted mic
     * changes nothing.
     */
    @Test
    fun soundboardPlaysHereAndNotIntoTheMic() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server)
        var failure: Throwable? = null
        try {
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            awaitPublishedMic()
            awaitDemoMic()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.subscribedAudioTracks(demo) >= 1 }
            // Only our own sound on the playout: the demo's voice is turned down to nothing.
            core.setParticipantVolume(demo, 0u)
            withOutputMix { mix ->
                openSoundboard()
                assertAirhornIsHeardHereOnly(mix, "unmuted", ownTracks = 0)

                closeSoundboard()
                compose.onNode(hasContentDescription("Mute")).whenStill(compose).performClick()
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().muted }
                openSoundboard()
                assertAirhornIsHeardHereOnly(mix, "muted", ownTracks = 0)
            }
        } catch (thrown: Throwable) {
            failure = thrown
            throw thrown
        } finally {
            closeSoundboardAndLeave(scenario, failure)
        }
    }

    /**
     * Alone in a call (AFK, where nothing publishes) WebRTC plays nothing, so the sound goes on a
     * track of its own; the log line says which path it took.
     */
    @Test
    fun soundboardPlaysHereWhenAloneInTheCall() {
        val server = requireArgument("server")
        assumeTrue("native/scripts/android-device-test.sh passes the LiveKit stack", room.isNotEmpty() && identity.isNotEmpty())

        val scenario = joinSquadUp(server, voiceRoom = 1)
        var failure: Throwable? = null
        try {
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            // Presence lists someone in AFK; what counts is that no one is in LiveKit's room to hear.
            val channel = (core.voice().room as uniffi.semaphore.VoiceRoom.Channel).channelId
            waitForServerParticipant(identity, channel)
            assertEquals("no one else is in the room", listOf(identity), liveKit.participants(channel).map { it.optString("identity") })
            withOutputMix { mix ->
                openSoundboard()
                assertAirhornIsHeardHereOnly(mix, "alone", ownTracks = 1)
            }
        } catch (thrown: Throwable) {
            failure = thrown
            throw thrown
        } finally {
            closeSoundboardAndLeave(scenario, failure)
        }
    }

    private fun openSoundboard() {
        compose.onNode(hasContentDescription(CallSoundboardText.OPEN)).whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription("Play Airhorn"), DeviceSignIn.timeoutMs)
    }

    private fun closeSoundboard() {
        compose.onNode(hasContentDescription("Close")).whenStill(compose).performClick()
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(hasContentDescription("Play Airhorn")).fetchSemanticsNodes().isEmpty()
        }
    }

    private fun withOutputMix(body: (android.media.audiofx.Visualizer) -> Unit) {
        val visualizer = android.media.audiofx.Visualizer(0).apply {
            enabled = false
            measurementMode = android.media.audiofx.Visualizer.MEASUREMENT_MODE_PEAK_RMS
            enabled = true
        }
        try {
            body(visualizer)
        } finally {
            visualizer.release()
        }
    }

    /**
     * Presses Airhorn on the open sheet: the output mix, quiet before, carries it, on [ownTracks]
     * tracks of its own (0: the call's playout took it), and LiveKit never hears us speak.
     */
    private fun assertAirhornIsHeardHereOnly(mix: android.media.audiofx.Visualizer, case: String, ownTracks: Int) {
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        fun speaking() = core.voice().participants.firstOrNull { it.isSelf }?.speaking == true
        fun played() = shell("logcat -d -s SemaphoreVoice:I").lines().count { "plays on its own track" in it }
        val measured = android.media.audiofx.Visualizer.MeasurementPeakRms()
        var spoke = false
        fun peakOver(ms: Long): Int {
            var peak = SILENT_MB
            val end = System.currentTimeMillis() + ms
            while (System.currentTimeMillis() < end) {
                mix.getMeasurementPeakRms(measured)
                peak = maxOf(peak, measured.mPeak)
                spoke = spoke || speaking()
                Thread.sleep(50)
            }
            return peak
        }
        // Chimes, the last sound and the demo's voice (until its volume of 0 lands) still play
        // out: wait, bounded, for a quiet half second before the sound.
        val quietBy = System.currentTimeMillis() + SOUND_WAIT_MS
        var quiet = peakOver(500)
        while (quiet > QUIET_MB && System.currentTimeMillis() < quietBy) quiet = peakOver(500)
        assertTrue("$case: before the sound the output is silent: $quiet mB", quiet <= QUIET_MB)
        val before = played()
        spoke = false

        compose.onNode(hasContentDescription("Play Airhorn")).whenStill(compose).performClick()

        // The whole sound and a while after, for LiveKit's speaker updates to have come.
        val peak = peakOver(SPEAKER_UPDATE_MS)
        val tracks = played() - before
        Log.i(TAG, "soundboard $case: peak $peak mB, $tracks track(s) of its own")
        assertTrue("$case: we hear it: $peak mB. Engine errors: ${engineErrors()}", peak > HEARD_MB)
        assertEquals("$case: the path it played on", ownTracks, tracks)
        assertFalse("$case: nothing went into our mic", spoke)
    }

    /**
     * The soundboard's sheet covers the call controls: closes it if it is open, then leaves. A
     * failure while leaving must not hide [failure], the one that ended the test.
     */
    private fun closeSoundboardAndLeave(scenario: ActivityScenario<MainActivity>, failure: Throwable?) {
        try {
            if (compose.onAllNodes(hasContentDescription("Close")).fetchSemanticsNodes().isNotEmpty()) {
                compose.onNode(hasContentDescription("Close")).whenStill(compose).performClick()
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    compose.onAllNodes(hasContentDescription("Play Airhorn")).fetchSemanticsNodes().isEmpty()
                }
            }
            leaveAndClose(scenario)
        } catch (cleanup: Throwable) {
            failure?.addSuppressed(cleanup) ?: throw cleanup
        }
    }

    /** Signs in, opens Couch Co-op, joins Squad Up's call (or AFK's) and waits for the call screen. */
    private fun joinSquadUp(server: String, voiceRoom: Int = 0): ActivityScenario<MainActivity> {
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(LoungeText.VOICE), DeviceSignIn.timeoutMs)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Squad Up"), DeviceSignIn.timeoutMs)
        // The first voice room's Join button is Squad Up's (the default); AFK is below it.
        compose.onAllNodes(hasText("Join") and hasClickAction())[voiceRoom].whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Join voice"), DeviceSignIn.timeoutMs)
        compose.onAllNodes(hasText("Join voice") and hasClickAction())[0].whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Connected"), DeviceSignIn.timeoutMs)
        return scenario
    }

    /** Leaves through the call screen, checks the service stopped, then closes the activity. */
    /** The demo's tile while it offers Watch on its camera (TalkBack's action on the tile). */
    private fun demoWatchable(): SemanticsMatcher = SemanticsMatcher("offers Watch on a camera") { node ->
        node.config.getOrNull(SemanticsActions.CustomActions).orEmpty().any { it.label.endsWith("'s camera") && it.label.startsWith("Watch ") }
    }

    /**
     * The demo's person tile, by the name its tile says first. A long press opens its options; a tap
     * does too only until its camera has a picture, which a tap makes large.
     */
    private fun demoTile(name: String): SemanticsMatcher = SemanticsMatcher("the demo's tile") { node ->
        node.config.getOrNull(SemanticsActions.OnLongClick)?.label == TILE_OPTIONS_ACTION &&
            node.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().any { it == name || it.startsWith("$name, ") }
    }

    /**
     * Presses Watch on the demo's camera tile, through the tile's accessibility action, and
     * returns the name the tile shows.
     */
    private fun watchDemoCamera(): String {
        DeviceUi.waitUntilAtLeastOneExists(compose, demoWatchable(), DeviceSignIn.timeoutMs)
        val action = compose.onNode(demoWatchable()).fetchSemanticsNode().config[SemanticsActions.CustomActions]
            .first { it.label.startsWith("Watch ") }
        compose.runOnUiThread { action.action() }
        compose.waitForIdle()
        return action.label.removePrefix("Watch ").removeSuffix("'s camera")
    }

    private fun leaveAndClose(scenario: ActivityScenario<MainActivity>) {
        compose.onNode(hasContentDescription("Leave call")).whenStill(compose).performClick()
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { !CallService.running }
        val core = SemaphoreHost.current()?.host?.core()
        if (core != null) {
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
        }
        closeAndAwaitDetach(scenario)
    }

    private fun waitForServerParticipant(who: String, inRoom: String = room): JSONObject? {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        while (System.currentTimeMillis() < deadline) {
            val found = liveKit.participants(inRoom).firstOrNull { it.optString("identity") == who }
            if (found != null) return found
            Thread.sleep(250)
        }
        return null
    }

    /**
     * Waits, bounded, for the demo participant's MICROPHONE track on the server. The failure says
     * what LiveKit listed (every participant and its tracks), so a CI failure is diagnosable.
     */
    private fun awaitDemoMic() {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        while (System.currentTimeMillis() < deadline) {
            val demoParticipant = liveKit.participants(room).firstOrNull { it.optString("identity") == demo }
            if (LiveKitAdmin.micTrack(demoParticipant) != null) return
            Thread.sleep(250)
        }
        fail(
            "the demo participant publishes audio: no MICROPHONE track for '$demo' within ${DeviceSignIn.timeoutMs / 1000}s. " +
                "LiveKit lists in room $room: ${liveKit.describe(room)}",
        )
    }

    /** Waits, bounded, for the demo's CAMERA track on the server; a missing one is a rig failure. */
    private fun awaitDemoCameraOnServer() {
        val deadline = System.currentTimeMillis() + DeviceSignIn.timeoutMs
        while (System.currentTimeMillis() < deadline) {
            val demoParticipant = liveKit.participants(room).firstOrNull { it.optString("identity") == demo }
            if (LiveKitAdmin.cameraTrack(demoParticipant) != null) return
            Thread.sleep(250)
        }
        fail(
            "the demo participant publishes video: no CAMERA track for '$demo' within " +
                "${DeviceSignIn.timeoutMs / 1000}s. LiveKit lists in room $room: ${liveKit.describe(room)}",
        )
    }

    /** Waits, bounded, for our CAMERA track, or null when the camera could not publish. */
    private fun awaitPublishedCamera(): JSONObject? {
        val deadline = System.currentTimeMillis() + CAMERA_WAIT_MS
        while (System.currentTimeMillis() < deadline) {
            LiveKitAdmin.cameraTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == identity })
                ?.let { return it }
            Thread.sleep(250)
        }
        return null
    }

    /**
     * Waits, bounded, for our MICROPHONE track to be on the server and returns it. A missing one
     * fails the test with what the peer connections, LiveKit and the engine say; it is skipped
     * only on a device that itself says it has no microphone (#1303).
     */
    private fun awaitPublishedMic(): JSONObject {
        val deadline = System.currentTimeMillis() + MIC_WAIT_MS
        while (System.currentTimeMillis() < deadline) {
            LiveKitAdmin.micTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == identity })
                ?.let { return it }
            Thread.sleep(250)
        }
        assumeTrue(
            "this device has no microphone (PackageManager.FEATURE_MICROPHONE)",
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_MICROPHONE),
        )
        throw AssertionError(
            "no MICROPHONE track from $identity reached LiveKit in ${MIC_WAIT_MS / 1000}s. " +
                "Peer connections: ${PeerConnectionLog.describe(PeerConnectionLog.read())}. " +
                "LiveKit lists: ${liveKit.describe(room)}. Engine errors: ${engineErrors()}",
        )
    }

    /** The engine's own error lines (the tag `SemaphoreVoice`), as the device logged them. */
    private fun engineErrors(): String = shell("logcat -d -s SemaphoreVoice:E").trim().ifEmpty { "none logged" }

    /** Runs a device shell command and returns its output (read to the end, so it has finished). */
    private fun shell(command: String): String {
        val pfd: ParcelFileDescriptor = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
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
internal class LiveKitAdmin(val url: String, private val key: String, private val secret: String) {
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

    /** What the server lists, for a failure message: each participant, its state and its tracks. */
    fun describe(room: String): String = runCatching {
        participants(room).joinToString("; ", prefix = "[", postfix = "]") { p ->
            val tracks = p.optJSONArray("tracks") ?: JSONArray()
            val listed = (0 until tracks.length()).joinToString(",") {
                val t = tracks.getJSONObject(it)
                "${t.optString("source")}:${t.optString("type")}${if (t.optBoolean("muted", false)) "(muted)" else ""}"
            }
            "${p.optString("identity")} ${p.optString("state")} tracks=[$listed]"
        }
    }.getOrElse { "unreadable: $it" }

    private fun adminToken(room: String): String =
        token("device-voice-test", """"video":{"room":"$room","roomAdmin":true}""")

    /** A token a participant joins [room] with. */
    fun joinToken(room: String, identity: String, name: String): String =
        token(identity, """"name":"$name","video":{"room":"$room","roomJoin":true,"canPublish":true,"canSubscribe":true}""")

    private fun token(subject: String, grants: String): String {
        val now = System.currentTimeMillis() / 1000
        val header = base64("""{"alg":"HS256","typ":"JWT"}""")
        val claims = base64("""{"iss":"$key","sub":"$subject","nbf":${now - 10},"exp":${now + 300},$grants}""")
        val mac = Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(secret.toByteArray(), "HmacSHA256")) }
        val signature = Base64.getUrlEncoder().withoutPadding().encodeToString(mac.doFinal("$header.$claims".toByteArray()))
        return "$header.$claims.$signature"
    }

    private fun base64(text: String): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(text.toByteArray())

    companion object {
        /** The participant's microphone publication, or null when they have not published one. */
        fun micTrack(participant: JSONObject?): JSONObject? =
            track(participant, "MICROPHONE")

        /** The participant's camera publication, or null when their camera is off. */
        fun cameraTrack(participant: JSONObject?): JSONObject? =
            track(participant, "CAMERA")

        fun screenTrack(participant: JSONObject?): JSONObject? =
            track(participant, "SCREEN_SHARE")

        private fun track(participant: JSONObject?, source: String): JSONObject? {
            val tracks = participant?.optJSONArray("tracks") ?: return null
            return (0 until tracks.length()).map { tracks.getJSONObject(it) }
                .firstOrNull { it.optString("source") == source }
        }
    }
}

/** Another participant sharing their screen: a room of its own, publishing grey frames. */
internal class ScreenSharer(internal val room: Room, private val capturer: GreyFrames) {
    fun stop() = runBlocking {
        capturer.stopCapture()
        room.disconnect()
        check(LiveKitConnection.awaitClosed(room, 5_000)) { "the sharer's room did not close" }
        room.release()
    }

    companion object {
        const val IDENTITY = "sharer"
        const val NAME = "Sharer"

        fun start(context: Context, server: LiveKitAdmin, roomName: String, width: Int = 640, height: Int = 360): ScreenSharer = runBlocking {
            // No audio handling: the app under test owns the call's audio.
            val room = LiveKit.create(
                context.applicationContext,
                overrides = LiveKitOverrides(audioOptions = AudioOptions(audioHandler = NoAudioHandler(), disableCommunicationModeWorkaround = true)),
            )
            // As the app's own room (LiveKitRoomGateway).
            room.enableMetrics = false
            withContext(Dispatchers.Main) {
                room.connect(server.url, server.joinToken(roomName, IDENTITY, NAME))
                val capturer = GreyFrames()
                val track = room.localParticipant.createVideoTrack(
                    "screen",
                    capturer,
                    LocalVideoTrackOptions(isScreencast = true, captureParams = VideoCaptureParameter(width, height, 10)),
                )
                track.startCapture()
                check(
                    room.localParticipant.publishVideoTrack(
                        track,
                        VideoTrackPublishOptions(source = Track.Source.SCREEN_SHARE, simulcast = false),
                    ),
                ) { "the sharer could not publish" }
                ScreenSharer(room, capturer)
            }
        }
    }
}

/** Plain grey frames at a steady rate, as a capture would deliver them. */
internal class GreyFrames : VideoCapturer {
    private var observer: CapturerObserver? = null

    @Volatile
    private var running: Thread? = null

    override fun initialize(helper: SurfaceTextureHelper?, context: Context?, capturerObserver: CapturerObserver?) {
        observer = capturerObserver
    }

    override fun startCapture(width: Int, height: Int, framerate: Int) {
        observer?.onCapturerStarted(true)
        val frames = thread(start = false, name = "grey-frames") {
            while (running === Thread.currentThread()) {
                val buffer = JavaI420Buffer.allocate(width, height)
                listOf(buffer.dataY, buffer.dataU, buffer.dataV).forEach { plane ->
                    while (plane.hasRemaining()) plane.put(128.toByte())
                }
                val frame = VideoFrame(buffer, 0, System.nanoTime())
                observer?.onFrameCaptured(frame)
                frame.release()
                Thread.sleep(1000L / framerate)
            }
        }
        // Before it starts: a thread that ran first would not find itself here, and end with no frame.
        running = frames
        frames.start()
    }

    override fun stopCapture() {
        val frames = running ?: return
        running = null
        frames.join()
    }

    override fun changeCaptureFormat(width: Int, height: Int, framerate: Int) = Unit

    override fun dispose() = stopCapture()

    override fun isScreencast(): Boolean = true
}

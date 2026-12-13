// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
import org.junit.Assert.assertArrayEquals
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
import java.io.File

/**
 * The call cues' player against Android's own SoundPool and AudioManager (Robolectric's shadows):
 * the call's audio, no audio focus taken from the call, and the bundled files (#1183).
 * [NativeSharingTestRunner]: the cues name core's `SoundCue`, and a sandbox copy of the bindings
 * would take over core's callbacks and break every later JVM flow test.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallCuesRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val audio = app.getSystemService(AudioManager::class.java)

    @Test
    fun cuesPlayInTheCallsAudioAndTakeNoFocus() {
        assertEquals(AudioAttributes.USAGE_VOICE_COMMUNICATION, SoundPoolCuePlayer.CUE_ATTRIBUTES.usage)
        val player = SoundPoolCuePlayer(app)
        player.preload()
        assertNotNull("a pool once a call starts", player.poolForTest())
        val pool = player.poolForTest()!!
        SoundPoolCuePlayer.CUE_FILES.forEach { shadowOf(pool).notifyResourceLoaded(it, true) }
        player.play(R.raw.cue_user_joined)
        assertTrue(shadowOf(pool).wasResourcePlayed(R.raw.cue_user_joined))
        assertFalse(shadowOf(pool).wasResourcePlayed(R.raw.cue_user_left))
        // Mixed into the call: no focus request that could pause or duck the call's audio.
        assertNull(shadowOf(audio).lastAudioFocusRequest)
    }

    @Test
    fun aCueAskedForBeforeItsFileHasLoadedPlaysOnceItHasIfStillWantedAndRecent() {
        var clock = 1_000L
        var wanted = true
        val player = SoundPoolCuePlayer(app) { clock }
        player.play(R.raw.cue_connected) { wanted }
        val pool = player.poolForTest()!!
        assertFalse(shadowOf(pool).wasResourcePlayed(R.raw.cue_connected))
        clock += SoundPoolCuePlayer.PENDING_MS
        shadowOf(pool).notifyResourceLoaded(R.raw.cue_connected, true)
        assertTrue("loaded in time and still wanted", shadowOf(pool).wasResourcePlayed(R.raw.cue_connected))

        // Switched off (or the call over) while it loaded: asked again, and dropped.
        player.play(R.raw.cue_user_joined) { wanted }
        wanted = false
        shadowOf(pool).notifyResourceLoaded(R.raw.cue_user_joined, true)
        assertFalse(shadowOf(pool).wasResourcePlayed(R.raw.cue_user_joined))

        // Loaded too late: about something past, dropped.
        wanted = true
        player.play(R.raw.cue_user_left) { wanted }
        clock += SoundPoolCuePlayer.PENDING_MS + 1
        shadowOf(pool).notifyResourceLoaded(R.raw.cue_user_left, true)
        assertFalse(shadowOf(pool).wasResourcePlayed(R.raw.cue_user_left))
    }

    @Test
    fun theCallOverThePoolIsLetGoAndTheNextCallMakesANewOne() {
        val player = SoundPoolCuePlayer(app)
        player.preload()
        val first = player.poolForTest()!!
        player.play(R.raw.cue_mic_muted)
        player.release()
        assertNull("released", player.poolForTest())
        // A load the old pool finishes afterwards plays nothing.
        shadowOf(first).notifyResourceLoaded(R.raw.cue_mic_muted, true)
        assertFalse(shadowOf(first).wasResourcePlayed(R.raw.cue_mic_muted))
        player.release() // twice: nothing to do
        player.preload()
        val second = player.poolForTest()!!
        assertTrue("a new pool for the next call", first !== second)
        SoundPoolCuePlayer.CUE_FILES.forEach { shadowOf(second).notifyResourceLoaded(it, true) }
        player.play(R.raw.cue_mic_muted)
        assertTrue(shadowOf(second).wasResourcePlayed(R.raw.cue_mic_muted))
    }

    @Test
    fun theSettingIsKeptOnThisPhoneAndStartsAllOn() {
        val prefs = app.getSharedPreferences(PrefsCallSoundsStorage.FILE, Context.MODE_PRIVATE)
        prefs.edit().clear().commit()
        assertEquals(CallSoundsModel(), CallSoundsStore(PrefsCallSoundsStorage(prefs)).settings.value)
        val store = CallSoundsStore(PrefsCallSoundsStorage(prefs))
        store.setRow(CallSoundRow.JoinLeave, false)
        store.setRow(CallSoundRow.ShareFailed, false)
        store.setRow(CallSoundRow.ShareFailed, true)
        store.setEnabled(false)
        assertEquals(
            CallSoundsModel(enabled = false, off = setOf(CallSoundRow.JoinLeave)),
            CallSoundsStore(PrefsCallSoundsStorage(prefs)).settings.value,
        )
        // A row this build doesn't know (a newer one's) is ignored, not an error.
        prefs.edit().putStringSet(PrefsCallSoundsStorage.OFF, setOf("mic-muted", "deafened")).commit()
        assertEquals(setOf(CallSoundRow.MicMuted), PrefsCallSoundsStorage(prefs).load().off)
    }

    @Test
    fun theBundledCuesAreTheWebAndDesktopOnes() {
        val root = generateSequence(File("").absoluteFile) { it.parentFile }.firstOrNull { File(it, "frontend/public/sounds").isDirectory }
            ?: return // Not in the repository (a copied test): nothing to compare with.
        val res = File(root, "native/android/app/src/main/res/raw")
        val desktop = File(root, "native/crates/semaphore-app/assets/sounds")
        mapOf(
            "cue_connected.wav" to "asc-fifth.wav",
            "cue_user_joined.wav" to "asc-fourth.wav",
            "cue_user_left.wav" to "desc-fourth.wav",
            "cue_mic_muted.wav" to "desc-step.wav",
            "cue_mic_unmuted.wav" to "asc-step.wav",
            "cue_share_started.wav" to "asc-major-third.wav",
            "cue_share_stopped.wav" to "desc-major-third.wav",
            "cue_share_failed.wav" to "pluck-high.wav",
        ).forEach { (bundled, original) ->
            val bytes = File(res, bundled).readBytes()
            assertArrayEquals(bundled, File(root, "frontend/public/sounds/$original").readBytes(), bytes)
            assertArrayEquals(bundled, File(desktop, original).readBytes(), bytes)
        }
        assertEquals(8, SoundPoolCuePlayer.CUE_FILES.size)
    }
}

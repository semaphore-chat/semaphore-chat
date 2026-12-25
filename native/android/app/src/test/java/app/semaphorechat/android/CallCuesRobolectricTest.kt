// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationManager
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
    fun aPreviewOutOfACallIsAnInterfaceSoundAtTheChosenVolume() {
        audio.ringerMode = AudioManager.RINGER_MODE_NORMAL
        assertEquals(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION, SoundPoolCuePlayer.PREVIEW_ATTRIBUTES.usage)
        val player = SoundPoolCuePlayer(app)
        assertTrue(player.preview(R.raw.cue_error, 40))
        assertNull("not through the call's audio", player.poolForTest())
        val pool = player.outsideForTest()!!.poolForTest()!!
        SoundPoolCuePlayer.CUE_FILES.forEach { shadowOf(pool).notifyResourceLoaded(it, true) }
        assertTrue(shadowOf(pool).wasResourcePlayed(R.raw.cue_error))
        assertEquals(0.4f, shadowOf(pool).getResourcePlaybacks(R.raw.cue_error).last().leftVolume, 0.001f)
        // A call starting takes the previews with it.
        player.preload()
        assertNull(player.outsideForTest())
    }

    @Test
    fun aPreviewIsSilentOnSilentVibrateAndDoNotDisturb() {
        val notifications = app.getSystemService(NotificationManager::class.java)
        val player = SoundPoolCuePlayer(app)
        listOf(AudioManager.RINGER_MODE_SILENT, AudioManager.RINGER_MODE_VIBRATE).forEach { mode ->
            audio.ringerMode = mode
            assertFalse(player.preview(R.raw.cue_error, 100))
        }
        audio.ringerMode = AudioManager.RINGER_MODE_NORMAL
        shadowOf(notifications).setNotificationPolicyAccessGranted(true)
        listOf(
            NotificationManager.INTERRUPTION_FILTER_PRIORITY,
            NotificationManager.INTERRUPTION_FILTER_ALARMS,
            NotificationManager.INTERRUPTION_FILTER_NONE,
        ).forEach { filter ->
            notifications.setInterruptionFilter(filter)
            assertFalse(player.preview(R.raw.cue_error, 100))
        }
        assertNull("nothing was even loaded", player.outsideForTest())
        notifications.setInterruptionFilter(NotificationManager.INTERRUPTION_FILTER_ALL)
        assertTrue(player.preview(R.raw.cue_error, 100))
    }

    @Test
    fun theSettingIsKeptOnThisPhoneAndStartsAllOn() {
        val prefs = app.getSharedPreferences(PrefsCallSoundsStorage.FILE, Context.MODE_PRIVATE)
        prefs.edit().clear().commit()
        assertEquals(CallSoundsModel(), CallSoundsStore(PrefsCallSoundsStorage(prefs)).settings.value)
        val store = CallSoundsStore(PrefsCallSoundsStorage(prefs))
        store.setRow(CallSoundRow.JoinLeave, false)
        store.setRow(CallSoundRow.Connected, false)
        store.setRow(CallSoundRow.Connected, true)
        store.setEnabled(false)
        assertEquals(
            CallSoundsModel(enabled = false, off = setOf(CallSoundRow.JoinLeave)),
            CallSoundsStore(PrefsCallSoundsStorage(prefs)).settings.value,
        )
        // A row this build doesn't know (a newer one's) is ignored, not an error.
        prefs.edit().putStringSet(PrefsCallSoundsStorage.OFF, setOf("mic-muted", "deafened")).commit()
        assertEquals(setOf(CallSoundRow.MicMuted), PrefsCallSoundsStorage(prefs).load().off)
        // What an older build stored has no volume: full, with its switches kept.
        prefs.edit().remove(PrefsCallSoundsStorage.VOLUME).commit()
        assertEquals(CallSoundsModel(enabled = false, off = setOf(CallSoundRow.MicMuted), volume = 100), PrefsCallSoundsStorage(prefs).load())
        CallSoundsStore(PrefsCallSoundsStorage(prefs)).setVolume(30)
        assertEquals(30, PrefsCallSoundsStorage(prefs).load().volume)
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
            "cue_error.wav" to "pluck-high.wav",
        ).forEach { (bundled, original) ->
            val bytes = File(res, bundled).readBytes()
            assertArrayEquals(bundled, File(root, "frontend/public/sounds/$original").readBytes(), bytes)
            assertArrayEquals(bundled, File(desktop, original).readBytes(), bytes)
        }
        assertEquals(6, SoundPoolCuePlayer.CUE_FILES.size)
    }
}

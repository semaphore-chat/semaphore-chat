// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The per-person call volumes on the phone: kept across runs, clamped, 100% not stored. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ParticipantVolumesRobolectricTest {
    private val context: Context = RuntimeEnvironment.getApplication()
    private val prefs = context.getSharedPreferences(PrefsParticipantVolumes.FILE, Context.MODE_PRIVATE)

    private val A = accountKey("https://chat.example", "u-me")
    private val B = accountKey("https://chat.example", "u-other")

    @Test
    fun anotherAccountSeesNoneOfTheFirstOnesVolumes() {
        val storage = PrefsParticipantVolumes(context)
        storage.saveUser(A, "u-sam", 0)
        storage.saveStream(A, "u-sam", 40)
        assertEquals(ParticipantVolumes(), PrefsParticipantVolumes(context).load(B))
        assertEquals(ParticipantVolumes(), PrefsParticipantVolumes(context).load(accountKey("https://elsewhere.example", "u-me")))
        storage.saveUser(B, "u-sam", 150)
        assertEquals(mapOf("u-sam" to 0), PrefsParticipantVolumes(context).load(A).user)
        assertEquals(mapOf("u-sam" to 150), PrefsParticipantVolumes(context).load(B).user)
        val memory = MemoryParticipantVolumes()
        memory.saveUser(A, "u-sam", 0)
        assertEquals(ParticipantVolumes(), memory.load(B))
    }

    @Test
    fun aMutedSoundboardIsKeptPerDeviceAndUnmutingForgetsIt() {
        val storage = PrefsParticipantVolumes(context)
        storage.saveSoundboardMuted("u-sam", true)
        storage.saveSoundboardMuted("u-ann", true)
        storage.saveSoundboardMuted("u-ann", false)
        assertEquals(setOf("u-sam"), PrefsParticipantVolumes(context).soundboardMuted())
        // Not a volume: no account sees it as one.
        assertEquals(ParticipantVolumes(), PrefsParticipantVolumes(context).load(A))
        assertFalse(prefs.contains("soundboard_muted|u-ann"))
    }

    @Test
    fun nothingStoredIsNoVolumes() {
        assertEquals(ParticipantVolumes(), PrefsParticipantVolumes(context).load(A))
    }

    @Test
    fun volumesAreKeptAcrossRunsAndOneHundredIsForgotten() {
        val storage = PrefsParticipantVolumes(context)
        storage.saveUser(A, "u-sam", 150)
        storage.saveUser(A, "u-noor", 0)
        storage.saveStream(A, "u-sam", 40)
        val again = PrefsParticipantVolumes(context).load(A)
        assertEquals(mapOf("u-sam" to 150, "u-noor" to 0), again.user)
        assertEquals(mapOf("u-sam" to 40), again.stream)
        storage.saveUser(A, "u-sam", 100)
        assertFalse(prefs.contains("user|$A|u-sam"))
        assertEquals(mapOf("u-noor" to 0), PrefsParticipantVolumes(context).load(A).user)
    }

    @Test
    fun outOfRangeIsClampedAndTheWrongTypeIsSkipped() {
        prefs.edit()
            .putInt("user|$A|loud", 9000)
            .putInt("user|$A|negative", -5)
            .putString("user|$A|text", "150")
            .putInt("stream|$A|loud", 250)
            .putInt("unrelated", 50)
            .commit()
        val loaded = PrefsParticipantVolumes(context).load(A)
        assertEquals(mapOf("loud" to 200, "negative" to 0), loaded.user)
        assertEquals(mapOf("loud" to 200), loaded.stream)
        PrefsParticipantVolumes(context).saveUser(A, "x", 900)
        assertEquals(200, prefs.getInt("user|$A|x", -1))
    }

    @Test
    fun theMemoryStorageKeepsTheSameRules() {
        val memory = MemoryParticipantVolumes()
        memory.saveUser(A, "a", 300)
        memory.saveStream(A, "b", 100)
        assertEquals(ParticipantVolumes(user = mapOf("a" to 200)), memory.load(A))
    }
}

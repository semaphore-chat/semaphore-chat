// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetChoice
import java.lang.reflect.Proxy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.BuiltPreset
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.OverwritesDraft
import uniffi.semaphore.SemaphoreCoreInterface

/** The last step of a permissions save: what core itself is given. */
class CoreChannelPermissionsTest {
    @Test
    fun theRevisionReachesCore() = runTest {
        var sent: OverwritesDraft? = null
        val core = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(SemaphoreCoreInterface::class.java)) { _, method, args ->
            when (method.name) {
                "buildPreset" -> BuiltPreset(ChannelPreset.READ_ONLY, emptyList(), emptyList())
                "replaceChannelOverwrites" -> {
                    sent = args[1] as OverwritesDraft
                    Unit
                }
                else -> error("unexpected call: ${method.name}")
            }
        } as SemaphoreCoreInterface
        CoreChannelPermissions(core).save("c1", PresetChoice(PresetCard.ReadOnly), "revision-7")
        assertEquals("revision-7", sent?.expectedRevision)
    }
}

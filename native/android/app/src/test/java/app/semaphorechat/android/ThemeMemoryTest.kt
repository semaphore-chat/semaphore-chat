// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.LoadState
import uniffi.semaphore.ThemeMode

/** The last theme on the phone. Palettes are made up here, so no Rust library is needed. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class ThemeMemoryTest {
    private val prefs = ApplicationProvider.getApplicationContext<Context>()
        .getSharedPreferences("theme-memory-test", Context.MODE_PRIVATE)
    private val memory = ThemeMemory(prefs)

    private fun palette(from: UInt) = DerivedPalette(
        from, from + 1u, from + 2u, from + 3u, from + 4u, from + 5u, from + 6u, from + 7u, from + 8u, from + 9u,
        from + 10u, from + 11u, from + 12u, from + 13u, from + 14u, from + 15u, from + 16u, from + 17u, from + 18u,
    )

    private val picks = ThemePicks(ThemeMode.LIGHT, matchSystem = true, dark = palette(1u), light = palette(0xFFFFFF00u - 30u))

    @Test
    fun whatIsSavedIsReadBack() {
        assertNull(memory.load())
        memory.save(picks)
        assertEquals(picks, ThemeMemory(prefs).load())
    }

    @Test
    fun whatCantBeReadIsNothing() {
        for (bad in listOf("", "LIGHT;true", "LIGHT;maybe;1;2", "DIM;true;1;2", "LIGHT;true;1,2,3;4", "nonsense")) {
            prefs.edit().putString("last_theme", bad).commit()
            assertNull(bad, memory.load())
        }
    }

    @Test
    fun theKeptThemeIsDrawnUntilTheServerAnswers() {
        memory.save(picks)
        assertEquals(picks, themePicks(null, memory))
        assertEquals(picks, themePicks(AppearanceView(LoadState.Loading, DEFAULT_APPEARANCE), memory))
    }

    @Test
    fun followingTheSystemShowsItsMode() {
        assertEquals(ThemeMode.DARK, picks.shown(systemDark = true))
        assertEquals(ThemeMode.LIGHT, picks.shown(systemDark = false))
        assertEquals(ThemeMode.LIGHT, picks.copy(matchSystem = false).shown(systemDark = true))
    }
}

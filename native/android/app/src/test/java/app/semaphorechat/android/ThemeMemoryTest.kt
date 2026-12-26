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
        from + 10u, from + 11u, from + 12u, from + 13u, from + 14u, from + 15u, from + 16u, from + 17u, from + 18u, from + 19u,
    )

    private fun readable(from: UInt) =
        palette(from).copy(ground = 0x101418FFu, surface = 0x151A22FFu, text = 0xFFFFFFFFu)

    private val picks = ThemePicks(ThemeMode.LIGHT, matchSystem = true, dark = readable(1u), light = readable(0xFFFFFF00u - 30u))

    @Test
    fun whatIsSavedIsReadBack() {
        assertNull(memory.load())
        memory.save(picks)
        assertEquals(picks, ThemeMemory(prefs).load())
    }

    @Test
    fun aPaletteSavedBy018IsReadWithOnDangersInkForOnPositive() {
        val old = "269752575,354034431,3,4,4294967295,6,7,8,9,10,11,12,13,14,15,17,18,19,20"
        prefs.edit().putString("last_theme", "LIGHT;true;$old;$old").commit()
        val expected = DerivedPalette(
            269752575u, 354034431u, 3u, 4u, 4294967295u, 6u, 7u, 8u, 9u, 10u,
            11u, 12u, 13u, 14u, 15u, onPositive = 15u, 17u, 18u, 19u, 20u,
        )
        assertEquals(ThemePicks(ThemeMode.LIGHT, matchSystem = true, dark = expected, light = expected), memory.load())
    }

    @Test
    fun whatCantBeReadIsNothing() {
        for (bad in listOf("", "LIGHT;true", "LIGHT;maybe;1;2", "DIM;true;1;2", "LIGHT;true;1,2,3;4", "nonsense")) {
            prefs.edit().putString("last_theme", bad).commit()
            assertNull(bad, memory.load())
        }
    }

    @Test
    fun colorsThatCantBeReadAreNothing() {
        val good = palette(0x000000FFu).copy(ground = 0x101418FFu, surface = 0x151A22FFu, text = 0xFFFFFFFFu)
        fun kept(p: DerivedPalette): ThemePicks? {
            memory.save(ThemePicks(ThemeMode.DARK, false, dark = good, light = p))
            return memory.load()
        }
        assertEquals(good, kept(good)?.light)
        val zeros = DerivedPalette(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u)
        assertNull("nothing solid", kept(zeros))
        assertNull("see-through text", kept(good.copy(text = 0xFFFFFF80u)))
        assertNull("see-through ground", kept(good.copy(ground = 0x10141800u)))
        assertNull("text on itself", kept(good.copy(ground = 0xFFFFFFFFu)))
        assertNull("faint on the surface", kept(good.copy(surface = 0xDDDDDDFFu)))
        memory.save(ThemePicks(ThemeMode.DARK, false, dark = zeros, light = good))
        assertNull("the dark one too", memory.load())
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

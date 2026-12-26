// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.LoadState
import uniffi.semaphore.ThemeMode

/** What the theme does outside the drawing: the system bars, and what is kept for the next start. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class CoreThemeTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val ground = 0x101418FFu

    private fun palette(frame: UInt) = DerivedPalette(
        ground, ground, ground, ground, 0xFFFFFFFFu, 0xFFFFFFFFu, 0xFFFFFFFFu, ground, ground,
        ground, ground, ground, ground, ground, ground, ground, ground, frame, frame, ground,
    )

    private fun picks(frame: UInt) = ThemePicks(ThemeMode.DARK, false, palette(frame), palette(frame))

    @Test
    fun theSystemBarsAreClearOverAColouredFrameOnly() {
        var shown by mutableStateOf(picks(0x802020FFu))
        rule.setContent { CoreTheme(shown) {} }
        fun bars(): Pair<Int, Int> {
            rule.waitForIdle()
            @Suppress("DEPRECATION")
            return rule.activity.window.let { it.statusBarColor to it.navigationBarColor }
        }
        assertEquals(Color.TRANSPARENT to Color.TRANSPARENT, bars())
        shown = picks(ground)
        val solid = Color.rgb(0x10, 0x14, 0x18)
        assertEquals(solid to solid, bars())
    }

    @Test
    fun onlyWhatTheServerHasIsKept() {
        val memory = ThemeMemory(ApplicationProvider.getApplicationContext<Context>())
        val ready = AppearanceView(LoadState.Ready, DEFAULT_APPEARANCE)
        val light = DEFAULT_APPEARANCE.copy(mode = ThemeMode.LIGHT)
        var view by mutableStateOf(AppearanceView(LoadState.Loading, DEFAULT_APPEARANCE))
        rule.setContent { rememberThemePicks(view) }
        fun kept(): ThemeMode? {
            rule.waitForIdle()
            return memory.load()?.mode
        }
        assertNull(kept())
        view = ready
        assertEquals(ThemeMode.DARK, kept())
        view = AppearanceView(LoadState.Ready, light, saving = true)
        assertEquals(ThemeMode.DARK, kept())
        view = AppearanceView(LoadState.Ready, light, saveFailed = true)
        assertEquals(ThemeMode.DARK, kept())
        view = AppearanceView(LoadState.Ready, light)
        assertEquals(ThemeMode.LIGHT, kept())
    }
}

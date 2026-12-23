// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.LocalRoleColours
import app.semaphorechat.android.kit.RoleColours
import app.semaphorechat.android.kit.mix
import app.semaphorechat.android.kit.parseHex
import app.semaphorechat.android.kit.rgbaColour

/** The nine ready-made colours, as stored. */
const val STORY_PINK = "#ff8fb8"
const val STORY_ORANGE = "#ffa366"
const val STORY_GREEN = "#5fd49a"
const val STORY_BLUE = "#6fb1f5"
const val STORY_PURPLE = "#c792f0"

/**
 * Role colours for stories, which run without core: the stored hex on a dark theme, darkened on a
 * light one. A stand-in for `role_colour`, whose own values the app's PaletteJvmTest checks.
 */
private object StoryRoleColours : RoleColours {
    override fun colour(hex: String, dark: Boolean): Color? {
        val stored = parseHex(hex)?.let { rgbaColour((it.drop(1).toLong(16) shl 8) or 0xFF) } ?: return null
        return if (dark) stored else mix(Color.Black, stored, 0.45f)
    }

    override fun palette(dark: Boolean): KitPalette = STORY_THEMES.first { it.palette.dark == dark }.palette
}

@Composable
fun WithRoleColours(content: @Composable () -> Unit) = CompositionLocalProvider(LocalRoleColours provides StoryRoleColours, content = content)

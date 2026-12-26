// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.ThemeOption

/** The named theme [id] (of either mode) as a palette. */
fun themePalette(id: String): KitPalette {
    val dark = StoryNamedThemes.dark.firstOrNull { it.id == id }
    val theme = dark ?: StoryNamedThemes.light.first { it.id == id }
    return theme.palette(dark != null)
}

private fun StoryNamedTheme.palette(dark: Boolean): KitPalette =
    KitPalette.fromPacked(roles.split(" ").map { it.toLong(16) }, dark)

/** A mode's tiles: Custom (in the default violet) first, then the named themes. */
fun themeOptions(dark: Boolean): List<ThemeOption> {
    val own = StoryPalettes.palette("#8E75FF", if (dark) "dark" else "light", "minimal")
    val named = if (dark) StoryNamedThemes.dark else StoryNamedThemes.light
    return listOf(ThemeOption("custom", "Custom", "Your own colors.", own)) +
        named.map { ThemeOption(it.id, it.name, it.line, it.palette(dark)) }
}

/** [content] in the named theme [id], on its frame, whatever theme the story renders in. */
@Composable
fun InNamedTheme(id: String, content: @Composable () -> Unit) {
    SemaphoreTheme(palette = themePalette(id)) { KitRoot(content = content) }
}

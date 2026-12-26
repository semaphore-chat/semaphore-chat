// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.LoadState
import uniffi.semaphore.ThemeMode

/**
 * The last theme the server answered, kept on this phone as its colors, so a cold start (and the
 * signed-out screens, and a ring) draws it before any server does.
 */
class ThemeMemory(private val prefs: SharedPreferences) {
    constructor(context: Context) : this(context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    /** Null with nothing kept, or something this version can't read. */
    fun load(): ThemePicks? {
        val parts = prefs.getString(KEY, null)?.split(';') ?: return null
        if (parts.size != 4) return null
        val mode = ThemeMode.entries.firstOrNull { it.name == parts[0] } ?: return null
        val matchSystem = parts[1].toBooleanStrictOrNull() ?: return null
        return ThemePicks(mode, matchSystem, palette(parts[2]) ?: return null, palette(parts[3]) ?: return null)
    }

    fun save(picks: ThemePicks) {
        val saved = listOf(picks.mode.name, picks.matchSystem.toString(), text(picks.dark), text(picks.light))
            .joinToString(";")
        if (prefs.getString(KEY, null) != saved) prefs.edit().putString(KEY, saved).apply()
    }

    private fun text(p: DerivedPalette): String = listOf(
        p.ground, p.surface, p.fill, p.hairline, p.text, p.textSecondary, p.textDim, p.accent, p.onAccent,
        p.accentText, p.focus, p.positive, p.warning, p.danger, p.onDanger, p.scrim, p.frame, p.frameEnd, p.edge,
    ).joinToString(",")

    private fun palette(text: String): DerivedPalette? {
        val c = text.split(',').map { it.toUIntOrNull() ?: return null }
        if (c.size != ROLES) return null
        return DerivedPalette(
            c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9],
            c[10], c[11], c[12], c[13], c[14], c[15], c[16], c[17], c[18],
        )
    }

    private companion object {
        const val FILE = "appearance"
        const val KEY = "last_theme"
        const val ROLES = 19
    }
}

/**
 * The theme to draw for core's [view] of the appearance (null before there is a core): the
 * server's once it has answered, else the one [memory] keeps, else core's defaults.
 */
fun themePicks(view: AppearanceView?, memory: ThemeMemory): ThemePicks =
    view?.takeIf { it.state is LoadState.Ready }?.let { picksOf(it.appearance) }
        ?: memory.load()
        ?: picksOf(view?.appearance ?: DEFAULT_APPEARANCE)

/** [themePicks], keeping what the server answers. */
@Composable
fun rememberThemePicks(view: AppearanceView?): ThemePicks {
    val context = LocalContext.current
    val memory = remember(context) { ThemeMemory(context) }
    val picks = remember(view?.appearance, view?.state, memory) { themePicks(view, memory) }
    val answered = view?.state is LoadState.Ready
    LaunchedEffect(picks, answered) { if (answered) memory.save(picks) }
    return picks
}

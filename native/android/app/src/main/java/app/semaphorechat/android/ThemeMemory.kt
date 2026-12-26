// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.LoadState
import uniffi.semaphore.ThemeMode

/**
 * The last theme the server has, kept on this phone as its colors, so a cold start (and the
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
        val dark = palette(parts[2])?.takeIf(::readable) ?: return null
        val light = palette(parts[3])?.takeIf(::readable) ?: return null
        return ThemePicks(mode, matchSystem, dark, light)
    }

    /** Damaged colors that still parse: the ground, the surface and the text must be solid and tell apart. */
    private fun readable(p: DerivedPalette): Boolean {
        if (listOf(p.ground, p.surface, p.text).any { it and 0xFFu != 0xFFu }) return false
        val text = luminance(p.text)
        return listOf(p.ground, p.surface).map(::luminance).all { (maxOf(it, text) + 0.05f) / (minOf(it, text) + 0.05f) >= MIN_CONTRAST }
    }

    private fun luminance(rgba: UInt): Float = Color((rgba shr 8).toInt() or (0xFF shl 24)).luminance()

    fun save(picks: ThemePicks) {
        val saved = listOf(picks.mode.name, picks.matchSystem.toString(), text(picks.dark), text(picks.light))
            .joinToString(";")
        if (prefs.getString(KEY, null) != saved) prefs.edit().putString(KEY, saved).apply()
    }

    private fun text(p: DerivedPalette): String = listOf(
        p.ground, p.surface, p.fill, p.hairline, p.text, p.textSecondary, p.textDim, p.accent, p.onAccent,
        p.accentText, p.focus, p.positive, p.warning, p.danger, p.onDanger, p.onPositive, p.scrim, p.frame, p.frameEnd, p.edge,
    ).joinToString(",")

    private fun palette(text: String): DerivedPalette? {
        val saved = text.split(',').map { it.toUIntOrNull() ?: return null }
        // 0.18.0 saved no onPositive; it is the same ink as onDanger, the color before it.
        val c = if (saved.size == ROLES - 1) saved.take(15) + saved[14] + saved.drop(15) else saved
        if (c.size != ROLES) return null
        return DerivedPalette(
            c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9],
            c[10], c[11], c[12], c[13], c[14], c[15], c[16], c[17], c[18], c[19],
        )
    }

    private companion object {
        const val FILE = "appearance"
        const val KEY = "last_theme"
        const val ROLES = 20

        /** Well under what any theme gives its text (4.5), and far over what damage leaves. */
        const val MIN_CONTRAST = 3f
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

/** [themePicks], keeping what the server has: not a pick still on its way, or one it refused. */
@Composable
fun rememberThemePicks(view: AppearanceView?): ThemePicks {
    val context = LocalContext.current
    val memory = remember(context) { ThemeMemory(context) }
    val picks = remember(view?.appearance, view?.state, memory) { themePicks(view, memory) }
    val kept = view != null && view.state is LoadState.Ready && !view.saving && !view.saveFailed
    LaunchedEffect(picks, kept) { if (kept) memory.save(picks) }
    return picks
}

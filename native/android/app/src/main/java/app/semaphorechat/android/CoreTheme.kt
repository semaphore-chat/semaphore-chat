// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.LocalRoleColours
import app.semaphorechat.android.kit.SemaphoreTheme
import uniffi.semaphore.Appearance
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.lookPalette
import uniffi.semaphore.shownMode

/** The kit's palette from the core's roles (each `0xRRGGBBAA`). */
fun DerivedPalette.toKitPalette(dark: Boolean): KitPalette = KitPalette.fromPacked(
    listOf(
        ground, surface, fill, hairline, text, textSecondary, textDim, accent, onAccent,
        accentText, focus, positive, warning, danger, onDanger, onPositive, scrim, frame, frameEnd, edge,
    ).map { it.toLong() },
    dark = dark,
)

/** The mode to draw in: the system's when the appearance follows it, otherwise its own. */
fun Appearance.resolvedMode(systemDark: Boolean): ThemeMode =
    shownMode(this, if (systemDark) ThemeMode.DARK else ThemeMode.LIGHT)

/**
 * What the theme is drawn from: the colors of each mode's theme or custom look, and which of the
 * two shows. [ThemeMemory] keeps it on the phone for the next cold start.
 */
data class ThemePicks(
    val mode: ThemeMode,
    val matchSystem: Boolean,
    val dark: DerivedPalette,
    val light: DerivedPalette,
) {
    fun shown(systemDark: Boolean): ThemeMode = when {
        !matchSystem -> mode
        systemDark -> ThemeMode.DARK
        else -> ThemeMode.LIGHT
    }
}

fun picksOf(appearance: Appearance): ThemePicks = ThemePicks(
    mode = appearance.mode,
    matchSystem = appearance.matchSystem,
    dark = lookPalette(appearance, ThemeMode.DARK),
    light = lookPalette(appearance, ThemeMode.LIGHT),
)

/** [CoreTheme] for the core's [appearance]. */
@Composable
fun CoreTheme(appearance: Appearance, content: @Composable () -> Unit) {
    CoreTheme(remember(appearance) { picksOf(appearance) }, content)
}

/**
 * [SemaphoreTheme] for [picks]: the colors come from Rust (the same code as desktop and the
 * shared vectors), and the system bars follow the mode. A theme's text reads on its frame as on
 * its ground, so the mode's icons read on both; the bars are clear over a colored frame, for it
 * to show.
 */
@Composable
fun CoreTheme(picks: ThemePicks, content: @Composable () -> Unit) {
    val mode = picks.shown(isSystemInDarkTheme())
    val roles = if (mode == ThemeMode.DARK) picks.dark else picks.light
    val palette = remember(roles, mode) { roles.toKitPalette(mode == ThemeMode.DARK) }
    val activity = LocalContext.current.findActivity() as? ComponentActivity
    LaunchedEffect(activity, palette) {
        val bar = if (palette.framed) android.graphics.Color.TRANSPARENT else palette.ground.toArgb()
        val style = if (palette.dark) SystemBarStyle.dark(bar) else SystemBarStyle.light(bar, bar)
        activity?.enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
    }
    val roleColours = remember(picks.dark, picks.light) {
        CoreRoleColours(derive = { if (it == ThemeMode.DARK) picks.dark else picks.light })
    }
    SemaphoreTheme(palette = palette) {
        CompositionLocalProvider(LocalRoleColours provides roleColours, content = content)
    }
}

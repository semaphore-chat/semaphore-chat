// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.graphics.Color
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.RoleColours
import app.semaphorechat.android.kit.rgbaColour
import uniffi.semaphore.DerivedPalette
import uniffi.semaphore.Rgb
import uniffi.semaphore.ThemeIntensity
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.derivePalette
import uniffi.semaphore.roleColour

/**
 * [RoleColours] from core's `role_colour`, over the palettes of one base colour and intensity.
 * Each colour is worked out once per palette and kept: the search costs up to half a millisecond,
 * too much for every row on every recomposition. Read on the main thread only, as composition is.
 */
class CoreRoleColours(
    private val base: Rgb,
    private val intensity: ThemeIntensity,
    private val derive: (ThemeMode) -> DerivedPalette = { derivePalette(base, it, intensity) },
    private val adjust: (String, DerivedPalette, ThemeMode) -> UInt? = ::roleColour,
) : RoleColours {
    private val derived = HashMap<Boolean, DerivedPalette>()
    private val kit = HashMap<Boolean, KitPalette>()
    private val drawn = HashMap<Pair<String, Boolean>, Color?>()

    private fun mode(dark: Boolean) = if (dark) ThemeMode.DARK else ThemeMode.LIGHT

    private fun derivedFor(dark: Boolean) = derived.getOrPut(dark) { derive(mode(dark)) }

    override fun colour(hex: String, dark: Boolean): Color? {
        val key = hex to dark
        // `containsKey`, not getOrPut: a hex that gives nothing is kept too.
        if (key !in drawn) drawn[key] = adjust(hex, derivedFor(dark), mode(dark))?.let { rgbaColour(it.toLong()) }
        return drawn[key]
    }

    override fun palette(dark: Boolean): KitPalette = kit.getOrPut(dark) { derivedFor(dark).toKitPalette(dark) }
}

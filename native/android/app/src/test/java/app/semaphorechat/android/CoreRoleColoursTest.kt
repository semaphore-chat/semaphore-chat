// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Rgb
import uniffi.semaphore.ThemeIntensity
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.derivePalette
import uniffi.semaphore.roleColour

/** [CoreRoleColours] over the host build of libsemaphore_mobile.so: once per palette and colour. */
class CoreRoleColoursTest {
    private val base = Rgb(0x8Eu, 0x75u, 0xFFu)

    @Test
    fun eachColourIsWorkedOutOncePerPaletteAndFromThatPalette() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val asked = mutableListOf<Pair<String, ThemeMode>>()
        val derived = mutableListOf<ThemeMode>()
        val colours = CoreRoleColours(
            base,
            ThemeIntensity.MINIMAL,
            derive = { derived += it; derivePalette(base, it, ThemeIntensity.MINIMAL) },
            adjust = { hex, palette, mode -> asked += hex to mode; roleColour(hex, palette, mode) },
        )
        repeat(3) {
            colours.colour("#000080", dark = true)
            colours.colour("#000080", dark = false)
            // Nothing to draw is kept too.
            colours.colour("red", dark = true)
        }
        assertEquals(listOf("#000080" to ThemeMode.DARK, "#000080" to ThemeMode.LIGHT, "red" to ThemeMode.DARK), asked)
        assertEquals(listOf(ThemeMode.DARK, ThemeMode.LIGHT), derived)
        assertEquals(null, colours.colour("red", dark = true))
        val dark = derivePalette(base, ThemeMode.DARK, ThemeIntensity.MINIMAL)
        val want = app.semaphorechat.android.kit.rgbaColour(roleColour("#000080", dark, ThemeMode.DARK)!!.toLong())
        assertEquals(want, colours.colour("#000080", dark = true))
    }
}

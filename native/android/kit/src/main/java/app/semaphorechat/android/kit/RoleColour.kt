// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import app.semaphorechat.android.design.Tokens

/**
 * Role name colours as the app derives them (core's `role_colour`, design/guide/tokens-and-colour.md,
 * "Role colours"). A screen never draws the stored hex: it asks this, which the app answers for the
 * user's own theme and keeps, so a colour is worked out once per palette.
 */
interface RoleColours {
    /** The stored [hex] as it reads on the user's [dark] or light theme; null draws `text`. */
    fun colour(hex: String, dark: Boolean): Color?

    /** The user's dark or light palette, for the editor's preview. */
    fun palette(dark: Boolean): KitPalette
}

/** Provided by the app's theme. Without one no name is coloured. */
val LocalRoleColours = staticCompositionLocalOf<RoleColours?> { null }

/** The stored [hex] as a name reads on the palette in force, or null for none. */
@Composable
fun roleColour(hex: String?): Color? {
    val colours = LocalRoleColours.current
    return if (hex == null || colours == null) null else colours.colour(hex, Kit.palette.dark)
}

/** The mark of a role's colour, in an icon's place. Decorative: the name beside it carries the meaning. */
@Composable
fun ColourDot(hex: String, modifier: Modifier = Modifier) {
    val colour = roleColour(hex) ?: Kit.palette.text
    Box(modifier.size(Tokens.Icon.Md), contentAlignment = Alignment.Center) {
        Box(Modifier.size(Tokens.Space.Md).clip(CircleShape).background(colour))
    }
}

/** A name in its role colour as it will look on the dark and on the light theme, whichever is on now. */
@Composable
fun NameColourPreview(name: String, hex: String?, modifier: Modifier = Modifier) {
    val colours = LocalRoleColours.current
    Column(modifier.fillMaxWidth().semantics { contentDescription = "Name preview" }) {
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            listOf(true to "Dark theme", false to "Light theme").forEach { (dark, label) ->
                val palette = colours?.palette(dark) ?: Kit.palette
                val shape = RoundedCornerShape(Tokens.Radius.Card)
                Column(
                    Modifier
                        .weight(1f)
                        .clip(shape)
                        .background(palette.surface)
                        .border(Tokens.Border.Hairline, palette.hairline, shape)
                        .padding(Tokens.Space.Md),
                ) {
                    BasicText(label, style = kitTextStyle(TextVariant.Meta).copy(color = palette.textSecondary))
                    BasicText(
                        name,
                        style = kitTextStyle(TextVariant.Name).copy(color = hex?.let { colours?.colour(it, dark) } ?: palette.text),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}

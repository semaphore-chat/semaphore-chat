// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.graphics.Color
import app.semaphorechat.android.kit.roleColour

/**
 * The stored role colour of each coloured person in the community on screen, by user id (core's
 * `author_colours`), which names look up as they are drawn. Empty in a DM, so no name there is
 * coloured; a webhook's id is in it never.
 */
val LocalAuthorColours = compositionLocalOf { emptyMap<String, String>() }

/** [userId]'s name colour on the palette in force, or null. */
@Composable
fun authorColour(userId: String?): Color? = roleColour(userId?.let { LocalAuthorColours.current[it] })

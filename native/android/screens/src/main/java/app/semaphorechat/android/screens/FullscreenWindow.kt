// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * The window around a share shown fullscreen: landscape, the system bars hidden, the screen kept
 * on until it closes. The app module implements it over the activity; the screens module only
 * asks, so no screen touches an Activity.
 */
interface FullscreenWindow {
    /** A share went fullscreen: landscape, no bars, screen on. Safe to repeat (an activity recreation re-asks). */
    fun enter()

    /** The share came back to the call: the orientation and bars from before it, and the screen may sleep. Safe to repeat. */
    fun exit()
}

/** No window to change: stories and tests that draw a fullscreen share without checking what it asked. */
object NoFullscreenWindow : FullscreenWindow {
    override fun enter() = Unit
    override fun exit() = Unit
}

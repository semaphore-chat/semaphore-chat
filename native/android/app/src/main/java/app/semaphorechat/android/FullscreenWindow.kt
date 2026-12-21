// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.pm.ActivityInfo
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.semaphorechat.android.screens.FullscreenWindow

/** The window facts a fullscreen share changes. A fake supplies them in a JVM test. */
interface FullscreenWindowHost {
    var requestedOrientation: Int
    fun hideSystemBars()
    fun showSystemBars()
    fun keepScreenOn(on: Boolean)
}

/**
 * The activity's requested orientation before fullscreen. The app keeps one for the whole
 * process: another configuration change can recreate the activity, and the new controller must
 * still put the phone back the way it was before the first switch.
 */
class FullscreenOrientation(var value: Int? = null)

/**
 * A fullscreen share's window, as a small state machine: remember the activity's orientation,
 * turn it sensor-landscape, hide the system bars and keep the screen on; on exit put all of it
 * back. [enter] and [exit] are safe to repeat, and a second [enter] (a new activity after the
 * landscape switch) re-applies the bars and the screen flag without forgetting the prior
 * orientation.
 */
class FullscreenWindowController(
    private val host: FullscreenWindowHost,
    private val prior: FullscreenOrientation = FullscreenOrientation(),
) : FullscreenWindow {
    override fun enter() {
        if (prior.value == null) prior.value = host.requestedOrientation
        host.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        host.hideSystemBars()
        host.keepScreenOn(true)
    }

    override fun exit() {
        val orientation = prior.value ?: return
        prior.value = null
        host.requestedOrientation = orientation
        host.showSystemBars()
        host.keepScreenOn(false)
    }
}

/**
 * [FullscreenWindow] over the single activity. A dispose while the activity is being recreated
 * (a configuration change other than orientation) leaves the window alone: restoring then would
 * turn the phone back upright before the new activity draws the share. The prior orientation
 * lives in a process-wide [FullscreenOrientation], so the next composition's [enter] keeps it.
 */
class ActivityFullscreenWindow(private val activity: ComponentActivity) : FullscreenWindow {
    private val controller = FullscreenWindowController(ActivityWindowHost(activity), prior)

    override fun enter() = controller.enter()

    override fun exit() {
        if (!activity.isChangingConfigurations) controller.exit()
    }

    private companion object {
        val prior = FullscreenOrientation()
    }
}

private class ActivityWindowHost(private val activity: ComponentActivity) : FullscreenWindowHost {
    override var requestedOrientation: Int
        get() = activity.requestedOrientation
        set(value) {
            activity.requestedOrientation = value
        }

    override fun hideSystemBars() {
        WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
    }

    override fun showSystemBars() {
        WindowCompat.getInsetsController(activity.window, activity.window.decorView)
            .show(WindowInsetsCompat.Type.systemBars())
    }

    override fun keepScreenOn(on: Boolean) {
        if (on) {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** A webhook's URL on screen keeps the window out of screenshots and Recents: FLAG_SECURE, and only then. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class SecureWindowTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun secure(): Boolean {
        var on = false
        rule.runOnUiThread { on = rule.activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE != 0 }
        return on
    }

    @Test
    fun theFlagFollowsTheSecretAndGoesWithThePage() {
        val shown = mutableStateOf(false)
        val page = mutableStateOf(true)
        rule.setContent { if (page.value) SecureWindow(shown.value) }
        rule.waitForIdle()
        assertFalse(secure())
        shown.value = true
        rule.waitForIdle()
        assertTrue(secure())
        // Done: the card goes, and the flag with it.
        shown.value = false
        rule.waitForIdle()
        assertFalse(secure())
        // Leaving the page with the URL still shown clears it too.
        shown.value = true
        rule.waitForIdle()
        assertTrue(secure())
        page.value = false
        rule.waitForIdle()
        assertFalse(secure())
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.screens.FriendsTab
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** When Friends > Pending counts as seen: only while the app is resumed with that tab showing. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class FriendRequestsSeenEffectTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun seenWhenPendingShowsAndOnEachResumeWithIt() {
        var tab by mutableStateOf(FriendsTab.All)
        var seen = 0
        rule.setContent { FriendRequestsSeenEffect(tab) { seen++ } }
        rule.waitForIdle()
        assertEquals("another tab", 0, seen)
        tab = FriendsTab.Pending
        rule.waitForIdle()
        assertEquals(1, seen)
        rule.activityRule.scenario.moveToState(Lifecycle.State.STARTED)
        rule.waitForIdle()
        assertEquals("paused", 1, seen)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        rule.waitForIdle()
        assertEquals(2, seen)
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.test.core.app.ApplicationProvider
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The sign-in code's link from outside, before the core has started: who takes it, and once. */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class LinkSignInRobolectricTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val link = "$SIGN_IN_LINK?server=https%3A%2F%2Fchat.example.com&v=1&s=${"a".repeat(43)}"

    @Before
    @After
    fun forget() = SemaphoreHost.clearPendingSignInLinkForTest()

    private fun intent(data: String) = Intent(Intent.ACTION_VIEW, Uri.parse(data))
        .addCategory(Intent.CATEGORY_BROWSABLE)
        .setPackage(context.packageName)

    private fun open(intent: Intent, saved: Bundle? = null): LinkSignInActivity =
        Robolectric.buildActivity(LinkSignInActivity::class.java, intent).create(saved).get()

    @Test
    fun theLinkResolvesToItsOwnReceiverAndNoOther() {
        @Suppress("DEPRECATION")
        val found = context.packageManager.queryIntentActivities(intent(link), 0).map { it.activityInfo.name }
        assertEquals(listOf(LinkSignInActivity::class.java.name), found)
    }

    @Test
    fun itIsHeldForTheAppOnceAndTheAppIsBroughtUp() {
        val activity = open(intent(link))
        assertEquals(link, SemaphoreHost.pendingSignInLinkForTest())
        assertNull("the link isn't kept in the intent", activity.intent.data)
        assertTrue(activity.isFinishing)
        val started = shadowOf(context).nextStartedActivity
        assertEquals(MainActivity::class.java.name, started.component?.className)
        assertNull("nor handed to MainActivity", started.data)
        assertNull(started.extras)
    }

    @Test
    fun aReplayedIntentIsNotOpenedAgain() {
        open(intent(link), saved = Bundle())
        assertNull(SemaphoreHost.pendingSignInLinkForTest())
        open(intent(link).addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY))
        assertNull(SemaphoreHost.pendingSignInLinkForTest())
    }

    @Test
    fun onlyTheAppsOwnLinkIsTaken() {
        for (other in listOf("https://chat.example.com/#/link?v=1&s=x", "semaphore://link?v=1", "$BROWSER_SIGN_IN_LINK?code=1")) {
            SemaphoreHost.openSignInLink(other)
            assertNull(other, SemaphoreHost.pendingSignInLinkForTest())
        }
    }

    @Test
    fun theNewerLinkReplacesTheHeldOne() {
        SemaphoreHost.openSignInLink(link)
        SemaphoreHost.openSignInLink("$link&x=2")
        assertEquals("$link&x=2", SemaphoreHost.pendingSignInLinkForTest())
    }
}

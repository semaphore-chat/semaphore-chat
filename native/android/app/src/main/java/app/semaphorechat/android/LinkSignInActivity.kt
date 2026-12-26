// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.content.Intent
import android.os.Bundle

/** The sign-in page's link into the app: `?server=<address>&v=1&s=<secret>`. */
const val SIGN_IN_LINK = "app.semaphorechat.android://link"

/**
 * A sign-in code opened from outside: the server's page (`/#/link`), scanned with the phone's own
 * camera app, sends the browser to an intent for this app's package. Any app or page can send one,
 * so it only hands the link to core (SemaphoreHost), which asks "Sign in to …?" before anything
 * is sent, and then brings MainActivity up as BrowserSignInActivity does. It shows nothing and
 * stays out of the recents list. The link is never logged or saved: it holds the code's secret.
 */
class LinkSignInActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A recreated activity, or one started again from recents, has an old link again.
        val replayed = savedInstanceState != null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (!replayed && intent?.action == Intent.ACTION_VIEW) {
            intent?.dataString?.let(SemaphoreHost::openSignInLink)
        }
        intent?.data = null
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
        )
        finish()
    }
}

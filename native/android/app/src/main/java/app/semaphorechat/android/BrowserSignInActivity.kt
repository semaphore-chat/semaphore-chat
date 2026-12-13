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

/**
 * Where sign in with browser comes back (#1170): the server's page sends the browser to an intent
 * for this app's package, `app.semaphorechat.android://sign-in?code=…&state=…`, which only this
 * activity answers. It hands the link to core (SemaphoreHost), then brings MainActivity back to the
 * top of the app's task (NEW_TASK: the browser may have started this one in its own), which closes
 * the browser tab that was over it, and finishes. It shows nothing
 * and stays out of the recents list. The link is never logged or kept: it holds the sign-in code
 * and `state`, and core takes it only for the attempt it waits on.
 */
class BrowserSignInActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A recreated activity has the link again: it was handed over already.
        if (savedInstanceState == null && intent?.action == Intent.ACTION_VIEW) {
            intent?.dataString?.let(SemaphoreHost::finishBrowserSignIn)
        }
        intent?.data = null
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
        )
        finish()
    }
}

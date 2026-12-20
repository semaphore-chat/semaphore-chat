// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

package app.semaphorechat.android

import app.semaphorechat.android.screens.UserPageModel
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The window is FLAG_SECURE only while someone's new password is readable on screen. */
class ResetPasswordSecureTest {
    @Test
    fun onlyAShownNonEmptyPasswordSecuresTheWindow() {
        assertFalse(resetPasswordOnScreen(UserPageModel()))
        assertFalse(resetPasswordOnScreen(UserPageModel(passwordVisible = true)))
        assertFalse(resetPasswordOnScreen(UserPageModel(password = "hunter2hunter2")))
        assertTrue(resetPasswordOnScreen(UserPageModel(password = "hunter2hunter2", passwordVisible = true)))
    }
}

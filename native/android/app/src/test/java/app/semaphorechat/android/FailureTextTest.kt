// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.SERVER_ERROR_FALLBACK
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView

class FailureTextTest {
    @Test
    fun aRefusalShowsTheServersWordsAlone() {
        val words = "An emoji named \":x:\" already exists in this community"
        assertEquals(words, failureText(CoreException.Refused("CONFLICT", words), "fallback"))
    }

    @Test
    fun aFailureShowsItsMessage() {
        assertEquals("boom", failureText(CoreException.Failed("boom"), "fallback"))
    }

    @Test
    fun aBlankMessageReadsAsTheFallback() {
        assertEquals("fallback", failureText(CoreException.Refused("CONFLICT", "  "), "fallback"))
        assertEquals("fallback", failureText(CoreException.Failed(""), "fallback"))
    }

    @Test
    fun otherErrorsReadAsTheFallback() {
        assertEquals("fallback", failureText(CoreException.Cancelled("x"), "fallback"))
    }

    @Test
    fun aServerErrorsRawTextIsNotShown() {
        val raw = "INTERNAL_SERVER_ERROR (500): Internal server error"
        assertEquals("fallback", failureText(CoreException.Failed(raw), "fallback"))
        val refused = "FORBIDDEN (403): Missing permission"
        assertEquals("Missing permission", failureText(CoreException.Failed(refused), "fallback"))
    }

    @Test
    fun aFailedReadsViewShowsNoCodeOrStatus() {
        fun view(message: String) = ErrorView("FAILED", message, true, null)
        assertEquals("Missing permission", viewErrorText(view("FORBIDDEN (403): Missing permission")))
        assertEquals(SERVER_ERROR_FALLBACK, viewErrorText(view("INTERNAL_SERVER_ERROR (500): Internal server error")))
        assertEquals(
            "Can't reach the server. Check your connection and try again.",
            viewErrorText(view("CLIENT_UNREACHABLE (0): error sending request")),
        )
    }
}

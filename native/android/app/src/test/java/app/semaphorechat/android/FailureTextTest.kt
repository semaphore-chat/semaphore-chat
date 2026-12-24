// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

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

    private fun server(code: String, status: Int, message: String) =
        CoreException.Server(code, status.toUShort(), message, false, null)

    @Test
    fun aServersRefusalShowsItsSentenceAndNothingElseOfAServerDoes() {
        assertEquals("Missing permission", failureText(server("FORBIDDEN", 403, "Missing permission"), "fallback"))
        for (hidden in listOf(
            server("INTERNAL_SERVER_ERROR", 500, "Internal server error"),
            server("UNAUTHORIZED", 401, "Unauthorized"),
            server("RATE_LIMITED", 429, "slow down"),
            server("CLIENT_UNREACHABLE", 0, "error sending request"),
            server("NOT_FOUND", 404, ""),
        )) {
            assertEquals("fallback", failureText(hidden, "fallback"))
        }
    }

    @Test
    fun onlyWordsMeantForTheUserAreACallersErrorText() {
        assertEquals("Missing permission", coreErrorText(server("FORBIDDEN", 403, "Missing permission")))
        assertEquals("boom", coreErrorText(CoreException.Failed("boom")))
        assertEquals(null, coreErrorText(server("UNKNOWN", 403, "<html></html>")))
        assertEquals(null, coreErrorText(RuntimeException("socket closed")))
    }

    @Test
    fun aFailedReadsViewReadsByItsCode() {
        fun view(code: String, message: String) = ErrorView(code, message, true, null)
        assertEquals("Missing permission", viewErrorText(view("FORBIDDEN", "Missing permission")))
        assertEquals(SERVER_ERROR_FALLBACK, viewErrorText(view("INTERNAL_SERVER_ERROR", "")))
        assertEquals(
            "Couldn't reach the server. Check your connection and try again.",
            viewErrorText(view("CLIENT_UNREACHABLE", "")),
        )
    }
}

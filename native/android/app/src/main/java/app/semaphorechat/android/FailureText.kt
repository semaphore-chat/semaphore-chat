// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.errorText
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.explainedError
import uniffi.semaphore.shownFailure

/**
 * A failed call's line: core's words, else [fallback]. A server refusal (`Refused`) shows the
 * server's sentence; a failure (`Failed`) only what core's `shown_failure` lets through, never a
 * raw "INTERNAL_SERVER_ERROR (500): ..."; anything else reads as the caller's own friendly line.
 */
internal fun failureText(failure: CoreException, fallback: String): String {
    val message = when (failure) {
        is CoreException.Refused -> failure.refusalMessage
        is CoreException.Failed -> shownFailure(failure.failureMessage)
        is CoreException.RoleChanged -> failure.changedMessage
        else -> null
    }
    return message?.takeIf { it.isNotBlank() } ?: fallback
}

/**
 * A failed read's line: [errorText] on the server's code and words, which core's view carries
 * together in one message ("FORBIDDEN (403): ...").
 */
internal fun viewErrorText(error: ErrorView): String =
    explainedError(error).let { errorText(it.code, it.message) }

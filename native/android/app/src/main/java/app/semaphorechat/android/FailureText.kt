// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.CoreException

/**
 * A failed call's line: core's words, else [fallback]. A server refusal (`Refused`, the server's
 * sentence as it is) and a failure with a message (`Failed`) both show their message; anything
 * else, or a blank message, reads as the caller's own friendly line.
 */
internal fun failureText(failure: CoreException, fallback: String): String {
    val message = when (failure) {
        is CoreException.Refused -> failure.refusalMessage
        is CoreException.Failed -> failure.failureMessage
        is CoreException.RoleChanged -> failure.changedMessage
        else -> null
    }
    return message?.takeIf { it.isNotBlank() } ?: fallback
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.errorLine
import uniffi.semaphore.serverErrorText
import uniffi.semaphore.shownError

/** For a failure with nothing to show and no line of its own (core's `wording::SERVER_ERROR`). */
internal val SERVER_ERROR_FALLBACK: String by lazy { serverErrorText() }

/** A failed call's line: what core lets the user see of it (`CoreError::shown`), else [fallback]. */
internal fun failureText(failure: CoreException, fallback: String): String = shownError(failure) ?: fallback

/** A failed read's line, as desktop words it (core's `ErrorView::line`). */
internal fun viewErrorText(error: ErrorView): String = errorLine(error)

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
import uniffi.semaphore.shownError

/** A failed call's line: what core lets the user see of it (`CoreError::shown`), else [fallback]. */
internal fun failureText(failure: CoreException, fallback: String): String = shownError(failure) ?: fallback

/** A failed read's line: [errorText] on the view's code and words. */
internal fun viewErrorText(error: ErrorView): String = errorText(error.code, error.message)

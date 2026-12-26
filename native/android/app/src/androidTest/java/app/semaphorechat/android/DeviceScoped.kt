// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.test.platform.app.InstrumentationRegistry

/** The signed-in server's id on this phone, which its notifications name. */
internal fun deviceServerId(): String =
    checkNotNull(Servers.byId(InstrumentationRegistry.getInstrumentation().targetContext, null)) { "no server listed" }.id

/** [tag] as the signed-in server's notification is posted. */
internal fun scoped(tag: String): String = Servers.tag(deviceServerId(), tag)

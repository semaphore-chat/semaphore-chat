// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** Services in the foreground at once would replace each other's notification under one id. */
class NotificationIdsTest {
    @Test
    fun everyForegroundServiceHasItsOwnNotificationId() {
        val ids = listOf(
            ConnectionService.NOTIFICATION_ID,
            CallService.NOTIFICATION_ID,
            CallNotification.SHARE_NOTIFICATION_ID,
            RingService.NOTIFICATION_ID,
            NotificationActionService.NOTIFICATION_ID,
        )
        assertEquals(ids.size, ids.toSet().size)
    }
}

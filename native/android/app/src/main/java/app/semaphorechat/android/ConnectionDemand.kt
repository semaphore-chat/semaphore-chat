// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context

/**
 * Which servers need [ConnectionService] (no push for them), by push instance. There is one
 * service: it runs while any does, so one server's push being accepted or its sign-out can't take
 * the connection from another.
 */
object ConnectionDemand {
    private val wanted = LinkedHashMap<String, String>()

    @Synchronized
    fun need(context: Context, instance: String, server: String) {
        wanted[instance] = server
        ConnectionService.start(context, server, wanted.size)
    }

    @Synchronized
    fun release(context: Context, instance: String) {
        wanted.remove(instance)
        val left = wanted.values.firstOrNull()
        when {
            left == null -> ConnectionService.stop(context)
            // The title only: a service the user disconnected stays stopped.
            ConnectionService.running -> ConnectionService.start(context, left, wanted.size)
        }
    }

    @Synchronized
    fun needed(instance: String): Boolean = instance in wanted

    @Synchronized
    fun resetForTest() = wanted.clear()
}

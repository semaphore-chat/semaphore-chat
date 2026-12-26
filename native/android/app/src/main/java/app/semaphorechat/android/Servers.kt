// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import uniffi.semaphore_mobile.ServerRef
import uniffi.semaphore_mobile.knownServer
import uniffi.semaphore_mobile.knownServers
import uniffi.semaphore_mobile.serverTag
import uniffi.semaphore_mobile.splitServerTag
import java.io.File

/**
 * Which server a notification, a push, a ring or a tap is about. The list and the scoped tags are
 * core's (`semaphore_core::servers`); this reads it from the phone's one data directory, with no
 * core running, so a process a push started needs nothing else.
 *
 * A null server id is what an older build posted, and means the list's legacy server.
 */
object Servers {
    /** The data directory of the server this install has always had; the list is in it. */
    fun dataDir(context: Context): File = File(context.noBackupFilesDir, "core")

    fun all(context: Context): List<ServerRef> = knownServers(dataDir(context).path)

    /** The server [id] names, the legacy one for null. Null: not one this phone knows. */
    fun byId(context: Context, id: String?): ServerRef? =
        all(context).firstOrNull { if (id == null) it.legacy else it.id == id }

    /** The server of a UnifiedPush registration ([instance]). */
    fun byInstance(context: Context, instance: String): ServerRef? =
        byId(context, instance.takeUnless { it == INSTANCE_DEFAULT })

    /** The listed server at [url]; reads only. */
    fun find(context: Context, url: String): ServerRef? =
        all(context).sortedBy { !it.legacy }.firstOrNull { it.url.trimEnd('/').equals(url.trimEnd('/'), ignoreCase = true) }

    /** The server at [url] that a session is signed in to: listed now, if it wasn't yet. */
    fun signedInAt(context: Context, url: String): ServerRef? = knownServer(dataDir(context).path, url)

    /** [tag] naming [server]; unchanged for null, and for one that names a server already. */
    fun tag(server: String?, tag: String): String = server?.let { serverTag(it, tag) } ?: tag

    /** The server a tag names, or null. */
    fun serverOf(tag: String): String? = splitServerTag(tag)?.server

    /** [tag] without its server. */
    fun untagged(tag: String): String = splitServerTag(tag)?.tag ?: tag

    /** Whether [server] owns what names no server. */
    fun isLegacy(context: Context, server: String?): Boolean =
        server == null || byId(context, server)?.legacy == true

    /** A [ServerRef.id]'s shape, for extras another app could have written. */
    val ID = Regex("^[0-9a-f]{16}$")
}

/**
 * This server's UnifiedPush registration: the legacy server keeps the one it has had all along, so
 * nothing registers again.
 */
val ServerRef.instance: String get() = if (legacy) INSTANCE_DEFAULT else id

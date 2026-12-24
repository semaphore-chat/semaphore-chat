// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import java.io.File
import java.time.Instant
import java.time.ZoneId
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.semaphore.MessageRow
import uniffi.semaphore.ReplyToView
import uniffi.semaphore.SendState
import uniffi.semaphore.UserView
import uniffi.semaphore.WebhookView

/**
 * Core's grouping cases (native/fixtures/rows/grouping.json, also run by core and the web),
 * through [rowStamp] and the bindings, so a row and its zone reach core as the app sends them.
 */
@RunWith(RobolectricTestRunner::class)
// A plain Application: the app's own loads the library the way a phone does.
@Config(sdk = [34], application = Application::class)
class RowFactsJvmTest {
    private fun row(v: JSONObject): MessageRow {
        val author = if (v.isNull("authorId")) "" else v.getString("authorId")
        val webhook = v.optJSONObject("webhook")?.let { WebhookView(it.getString("id"), it.getString("name"), null) }
        val user = UserView(author, author, null, null)
        return MessageRow(
            seq = 0, id = null, clientNonce = null, author = user, sentAtMs = Instant.parse(v.getString("sentAt")).toEpochMilli(),
            edited = false, mine = false, editPending = false, removed = v.optBoolean("removed"), removedBy = null, removedReason = null,
            display = "", segs = emptyList(), attachments = emptyList(), reactions = emptyList(),
            replyCount = v.optInt("replyCount").toUInt(), lastReplyAtMs = null,
            replyTo = if (v.optBoolean("reply")) ReplyToView("q", user, "", "", "", false) else null,
            linkPreviews = emptyList(), gif = null, pinned = false, pinnedBy = null, pinnedAtMs = null, webhook = webhook,
            sendState = SendState.Sent, pendingAttachments = 0u, uploads = emptyList(), revision = 0u,
            authorName = author, mentionsMe = false,
        )
    }

    @Test
    fun coreGroupsTheSharedCases() {
        assumeTrue("android.sh passes the host library", System.getProperty("semaphore.hostLibDir") != null)
        val vectors = JSONArray(File(System.getProperty("semaphore.rowVectors")!!).readText())
        check(vectors.length() > 0) { "no vectors" }
        for (index in 0 until vectors.length()) {
            val v = vectors.getJSONObject(index)
            val zone = ZoneId.of(v.getString("zone"))
            val stamps = listOf(row(v.getJSONObject("previous")), row(v.getJSONObject("row"))).map { rowStamp(it, zone) }
            assertEquals(v.getString("name"), listOf(false, v.getBoolean("continues")), ChatRules.Native.continuations(stamps))
        }
    }
}

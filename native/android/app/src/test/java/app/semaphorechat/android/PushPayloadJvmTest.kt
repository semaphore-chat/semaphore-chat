// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.fromPushPayload

/**
 * The real `from_push_payload` through the FFI (`libsemaphore_mobile.so` on the host): each
 * notification type, a thread, a DM, the tag that lets a push and a socket notification replace
 * each other, and input this build must refuse. The Android side only wraps this function.
 */
class PushPayloadJvmTest {
    private val channel = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d01"
    private val group = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d02"
    private val notificationId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d03"
    private val messageId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d04"
    private val parentId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d05"

    private fun payload(
        type: String,
        channelId: String? = channel,
        groupId: String? = null,
        parent: String? = null,
        title: String = "Priya",
        body: String = "are you around?",
    ) = """
        {"title":"$title","body":"$body","tag":"ignored",
         "data":{"notificationId":"$notificationId",
                 "channelId":${channelId?.let { "\"$it\"" } ?: "null"},
                 "communityId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d06",
                 "directMessageGroupId":${groupId?.let { "\"$it\"" } ?: "null"},
                 "type":"$type",
                 "messageId":"$messageId",
                 "parentMessageId":${parent?.let { "\"$it\"" } ?: "null"}}}
    """.trimIndent().toByteArray()

    private fun decode(bytes: ByteArray) = fromPushPayload(bytes)

    @Test
    fun eachTypeBecomesCoreSNotificationKindAndTheChannelPlan() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val cases = mapOf(
            "DIRECT_MESSAGE" to NotificationKind.DIRECT_MESSAGE,
            "USER_MENTION" to NotificationKind.MENTION,
            "SPECIAL_MENTION" to NotificationKind.MENTION_EVERYONE,
            "THREAD_REPLY" to NotificationKind.THREAD_REPLY,
            "CHANNEL_MESSAGE" to NotificationKind.CHANNEL_MESSAGE,
            // Wire contract: a type this build does not know is a channel message.
            "SOMETHING_NEW" to NotificationKind.CHANNEL_MESSAGE,
        )
        for ((type, kind) in cases) {
            val notification = checkNotNull(decode(payload(type, parent = if (type == "THREAD_REPLY") parentId else null))) { type }
            assertEquals(type, kind, notification.kind)
            assertEquals(type, notificationId, notification.id)
            assertEquals("the push title is the sender", "Priya", notification.title)
            assertEquals("are you around?", notification.body)
            assertEquals("the payload's tag is ignored for core's own", "channel:$channel", notification.tag)
            assertEquals(Conversation.Channel(channel), notification.link.conversation)
            assertEquals(messageId, notification.link.messageId)
            assertEquals(NotificationPlan.channelOf(kind), NotificationPlan.of(notification).channel)
            if (type == "THREAD_REPLY") assertEquals(parentId, notification.parentMessageId)
        }
    }

    @Test
    fun aDirectMessageIsADmTagAndALink() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val notification = checkNotNull(decode(payload("DIRECT_MESSAGE", channelId = null, groupId = group)))
        assertEquals(NotificationKind.DIRECT_MESSAGE, notification.kind)
        assertEquals("dm:$group", notification.tag)
        assertEquals(Conversation.DirectMessage(group), notification.link.conversation)
        assertEquals(NotifyChannels.DIRECT_MESSAGES, NotificationPlan.of(notification).channel)
        // A tap can open the message and its thread.
        assertEquals(messageId, notification.link.messageId)
    }

    @Test
    fun aThreadPushPointsAtTheParent() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val notification = checkNotNull(decode(payload("THREAD_REPLY", parent = parentId)))
        assertEquals(NotificationKind.THREAD_REPLY, notification.kind)
        assertEquals("channel:$channel", notification.tag)
        assertEquals(parentId, notification.parentMessageId)
        assertEquals(NotifyChannels.MENTIONS, NotificationPlan.of(notification).channel)
        assertEquals("New reply", NotificationPlan.of(notification).publicText)
    }

    @Test
    fun malformedOrOversizedInputIsRefusedWithoutAPanic() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        assertNull("nothing", decode(ByteArray(0)))
        assertNull("not JSON", decode("not a payload".toByteArray()))
        assertNull("an array", decode("[]".toByteArray()))
        assertNull(
            "no title",
            decode("""{"body":"b","data":{"notificationId":"$notificationId","channelId":"$channel","type":"USER_MENTION"}}""".toByteArray()),
        )
        assertNull(
            "no conversation",
            decode("""{"title":"a","body":"b","data":{"notificationId":"$notificationId","type":"USER_MENTION"}}""".toByteArray()),
        )
        assertNull(
            "no notification id",
            decode("""{"title":"a","body":"b","data":{"channelId":"$channel","type":"USER_MENTION"}}""".toByteArray()),
        )
        // Over the 4 KiB cap: refused before parsing, like core's own tests.
        assertNull("oversized", decode(ByteArray(4097) { ' '.code.toByte() }))
        assertTrue("under the cap parses", decode(payload("CHANNEL_MESSAGE")) != null)
    }
}

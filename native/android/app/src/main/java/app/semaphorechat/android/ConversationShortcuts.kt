// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.Intent
import androidx.core.app.Person
import androidx.core.content.LocusIdCompat
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import uniffi.semaphore.UserView

/**
 * A sender's picture for a conversation notification and its shortcut. The Android avatar
 * pictures work supplies the real one; until then there is none and Android draws a letter.
 */
fun interface NotificationAvatars {
    /** The picture, if there is one at hand now: never waits on the network. */
    fun icon(user: UserView?): IconCompat?

    companion object {
        val None = NotificationAvatars { null }
    }
}

/**
 * The long-lived shortcut a conversation notification names, as Discord's are: Android lists
 * the conversation with its name and the sender's picture (the notification shade's conversation
 * section, the share sheet (direct share), the launcher's long-press, the people widget). Pushed on each
 * message, so the most recent conversations rank first, and all removed at sign-out.
 */
object ConversationShortcuts {
    /** Pushes the conversation's shortcut; whether there is one to name. */
    fun push(context: Context, plan: NotificationPlan, sender: Person, tap: Intent): Boolean {
        val label = plan.conversationTitle ?: plan.senderName
        val builder = ShortcutInfoCompat.Builder(context, plan.tag)
            .setShortLabel(label.take(SHORT_LABEL))
            .setLongLabel(label)
            .setLongLived(true)
            .setLocusId(LocusIdCompat(plan.tag))
            // A conversation, and a direct-share target (res/xml/shortcuts.xml): the share sheet
            // offers it, and a share to it skips the picker (#1178).
            .setCategories(setOf(CONVERSATION_CATEGORY, SHARE_TARGET_CATEGORY))
            .setIcon(sender.icon ?: IconCompat.createWithResource(context, R.mipmap.ic_launcher))
            // A shortcut's intent needs an action; MainActivity reads only the tap's extras.
            .setIntent(Intent(tap).setAction(Intent.ACTION_VIEW))
        // A one-to-one DM is that person; a channel or a group is many.
        if (!plan.isGroup) builder.setPerson(sender)
        ShortcutManagerCompat.pushDynamicShortcut(context, builder.build())
        return true
    }

    /** Removes the conversations' shortcuts whose id is [mine]: one server's. */
    fun removeAll(context: Context, mine: (String) -> Boolean = { true }) {
        val ids = ShortcutManagerCompat.getShortcuts(
            context,
            ShortcutManagerCompat.FLAG_MATCH_DYNAMIC or ShortcutManagerCompat.FLAG_MATCH_CACHED,
        ).map { it.id }.filter(mine)
        if (ids.isNotEmpty()) ShortcutManagerCompat.removeDynamicShortcuts(context, ids)
        if (ids.isNotEmpty()) ShortcutManagerCompat.removeLongLivedShortcuts(context, ids)
    }

    /** `ShortcutInfo.SHORTCUT_CATEGORY_CONVERSATION` (API 30), by value for older builds. */
    const val CONVERSATION_CATEGORY = "android.shortcut.conversation"

    /** The `<share-target>` category in res/xml/shortcuts.xml. */
    const val SHARE_TARGET_CATEGORY = "app.semaphorechat.android.SHARE_TARGET"

    private const val SHORT_LABEL = 25
}

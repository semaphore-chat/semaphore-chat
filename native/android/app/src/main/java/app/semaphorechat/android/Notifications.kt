// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationChannel
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.content.ContextCompat
import androidx.core.content.LocusIdCompat
import androidx.core.graphics.drawable.IconCompat
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.OsNotification

/**
 * Where core's notifications go. Core decides whether one is due (`notify.rs::decide`: the
 * per-channel levels, the DM switch, `desktopEnabled` as the master switch, do-not-disturb, the
 * focused conversation, and the sound); this only shows, withdraws and clears.
 */
interface Notifier {
    /** [OsNotification.kind] says what it is: the channel, the lock-screen text. */
    fun show(notification: OsNotification)

    /** The conversation was read, here or elsewhere: its notification goes. */
    fun withdraw(tag: String)

    /** The session ended: every message notification goes. */
    fun clearAll()

    object None : Notifier {
        override fun show(notification: OsNotification) = Unit
        override fun withdraw(tag: String) = Unit
        override fun clearAll() = Unit
    }
}

/**
 * Clears a session's notifications and conversation shortcuts only when a session really ends.
 * CoreStore calls `clearAll` on every signed-out stretch, which includes the signed-out read each
 * cold start makes before its restore: clearing then would cancel the notification a Reply just
 * started the process for, and removing the shortcuts makes Android delete the per-conversation
 * settings the user chose. So [forStore] doesn't clear; [sessionEnded] does, called for a
 * signed-in session that ended (AppModel's `onSignedOut`) and for a restore that came back
 * signed out (`onRestoredSignedOut`: what a session that ended while the app was gone left).
 */
class SessionNotifications(private val notifier: Notifier, private val owners: NotificationOwnerStore) {
    val forStore: Notifier = object : Notifier by notifier {
        override fun clearAll() = Unit
    }

    fun sessionEnded() {
        notifier.clearAll()
        owners.owner = null
    }

    /**
     * A session signed in on [server] as [userId]. Another account's notifications and shortcuts
     * (left by a session that never ended here: a start whose restore was unreachable, then a
     * sign-in elsewhere) go before this one's post.
     */
    fun signedIn(server: String, userId: String) {
        val owner = PushOwner(server, userId)
        val before = owners.owner
        if (before != null && before != owner) notifier.clearAll()
        owners.owner = owner
    }
}

/**
 * Whose the posted message notifications and conversation shortcuts are: the server and user
 * they were posted for. Kept across process starts; the action intents carry it too, so a Reply
 * can't act for another account ([NotificationActionHandler]).
 */
interface NotificationOwnerStore {
    var owner: PushOwner?
}

class PrefsNotificationOwner(context: Context) : NotificationOwnerStore {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override var owner: PushOwner?
        get() = synchronized(LOCK) {
            val server = prefs.getString(SERVER, null)
            val user = prefs.getString(USER, null)
            if (server != null && user != null) PushOwner(server, user) else null
        }
        set(value) {
            synchronized(LOCK) {
                val edit = prefs.edit()
                if (value == null) edit.clear() else edit.putString(SERVER, value.server).putString(USER, value.userId)
                edit.commit()
            }
        }

    private companion object {
        const val PREFS = "notification-owner"
        const val SERVER = "server"
        const val USER = "user"
        val LOCK = Any()
    }
}

/** The app's notification channels, created once ([AndroidNotifier.createChannels]). */
object NotifyChannels {
    // `_v2`: the channels with the bundled sounds (#1158), which replaced the plain ones
    // ([MessageChannels.MIGRATED_FROM]). A channel's sound is fixed once it exists.
    const val DIRECT_MESSAGES = "direct_messages_v2"
    const val MENTIONS = "mentions_replies_v2"
    const val CHANNEL_MESSAGES = "channel_messages_v2"
    const val CONNECTION = "connection"
    const val CALLS = "voice_calls"

    /** A DM call ringing: the phone's ringtone and the ring vibration, until it is answered or stops. */
    const val INCOMING_CALLS = "incoming_calls"

    /** A DM call ringing while another call is up: a short buzz, no ringtone into that call. */
    const val CALL_WAITING = "call_waiting"
}

/** Core's tag for a conversation's notification (`notify.rs`): one per conversation, `dm:<id>`. */
fun dmNotificationTag(dmId: String): String = "dm:$dmId"

/** What the lock screen may show: the app's name, the kind of a message, and the connection's state. */
object NotifyText {
    const val APP = "Semaphore"
    const val NEW_MESSAGE = "New message"
    const val NEW_MENTION = "New mention"
    const val NEW_REPLY = "New reply"
    const val CONNECTED = "Connected"
    const val STAYS_CONNECTED = "Semaphore stays connected to receive notifications"
    const val INSTALL_DISTRIBUTOR =
        "Install a UnifiedPush distributor such as ntfy to receive notifications without this connection."
}

/** A notification tap: what it opens, and the thread when the notification was a thread reply. */
data class NotificationTap(val link: MessageLink, val parentMessageId: String?)

/**
 * A notification tap's extras: the [MessageLink] (and the thread, for a reply) as plain strings,
 * so the immutable `PendingIntent` carries no parcelable of ours.
 */
object TapExtras {
    const val COMMUNITY = "semaphore.link.community"
    const val KIND = "semaphore.link.kind"
    const val ID = "semaphore.link.id"
    const val MESSAGE = "semaphore.link.message"
    const val PARENT = "semaphore.link.parent"

    private const val CHANNEL = "channel"
    private const val DM = "dm"
    private const val THREAD = "thread"

    /** The shape of every id core makes (a server's rows are UUIDs). */
    private val UUID = Regex("^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")

    fun of(link: MessageLink, parentMessageId: String?): Map<String, String> = buildMap {
        link.communityId?.let { put(COMMUNITY, it) }
        when (val conversation = link.conversation) {
            is Conversation.Channel -> { put(KIND, CHANNEL); put(ID, conversation.id) }
            is Conversation.DirectMessage -> { put(KIND, DM); put(ID, conversation.id) }
            is Conversation.Thread -> { put(KIND, THREAD); put(ID, conversation.parentMessageId) }
        }
        link.messageId?.let { put(MESSAGE, it) }
        parentMessageId?.let { put(PARENT, it) }
    }

    /**
     * The tap back out of [of]'s extras, or null when they aren't a tap's. Every id present must
     * be a UUID: the app's activity is exported, so an intent another app starts it with could
     * carry any extras, and an id goes on into a route, the last-community file and a request.
     */
    fun tapOf(get: (String) -> String?): NotificationTap? {
        val community = get(COMMUNITY)
        val message = get(MESSAGE)
        val parent = get(PARENT)
        val id = get(ID) ?: return null
        if (!listOf(community, id, message, parent).all { it == null || UUID.matches(it) }) return null
        val conversation = when (get(KIND)) {
            CHANNEL -> Conversation.Channel(id)
            DM -> Conversation.DirectMessage(id)
            THREAD -> Conversation.Thread(id)
            else -> return null
        }
        return NotificationTap(MessageLink(communityId = community, conversation = conversation, messageId = message), parent)
    }

    fun put(intent: Intent, extras: Map<String, String>): Intent = intent.apply { extras.forEach { (k, v) -> putExtra(k, v) } }

    fun tapOf(extras: Bundle?): NotificationTap? = extras?.let { bundle -> tapOf { bundle.getString(it) } }
}

/**
 * How one of core's [OsNotification]s is posted: pure, so the JVM test checks it without Android.
 * The lock screen gets [publicTitle] and [publicText] only (`VISIBILITY_PRIVATE` with a public
 * version): no name, no channel, no words.
 */
data class NotificationPlan(
    val tag: String,
    val kind: NotificationKind,
    val channel: String,
    val title: String,
    val body: String,
    /** Core chose no sound (`playSound` off, or a call's ring). */
    val silent: Boolean,
    val visibility: Int,
    val publicTitle: String,
    val publicText: String,
    val extras: Map<String, String>,
    /** The sender's user id: the conversation notification's person. Null from an older server's push. */
    val senderKey: String? = null,
    /** Who wrote it: the sender's name, or the title when the server didn't say. */
    val senderName: String = title,
    /** The message itself, without the "Name: " a push body starts with. */
    val text: String = body,
    /** The conversation's name when it isn't the sender's (a channel, a named group DM). */
    val conversationTitle: String? = null,
    val isGroup: Boolean = false,
    /** Reply goes to the conversation (or the thread). */
    val replyable: Boolean = false,
    /** Mark as read marks the notified message: a channel's or a DM's, not a thread reply's. */
    val markReadable: Boolean = false,
) {
    companion object {
        fun channelOf(kind: NotificationKind): String = when (kind) {
            NotificationKind.DIRECT_MESSAGE -> NotifyChannels.DIRECT_MESSAGES
            NotificationKind.MENTION, NotificationKind.THREAD_REPLY -> NotifyChannels.MENTIONS
            NotificationKind.CHANNEL_MESSAGE -> NotifyChannels.CHANNEL_MESSAGES
            // Never planned: `CoreStore` drops a call before it reaches the notifier.
            NotificationKind.INCOMING_CALL -> NotifyChannels.MENTIONS
        }

        fun publicTextOf(kind: NotificationKind): String = when (kind) {
            NotificationKind.MENTION -> NotifyText.NEW_MENTION
            NotificationKind.THREAD_REPLY -> NotifyText.NEW_REPLY
            NotificationKind.DIRECT_MESSAGE, NotificationKind.CHANNEL_MESSAGE, NotificationKind.INCOMING_CALL ->
                NotifyText.NEW_MESSAGE
        }

        fun senderNameOf(notification: OsNotification): String =
            notification.sender?.let { sender ->
                sender.displayName?.takeIf { it.isNotBlank() } ?: sender.username.takeIf { it.isNotBlank() }
            } ?: notification.title

        fun of(notification: OsNotification): NotificationPlan {
            val senderName = senderNameOf(notification)
            val target = TapExtras.tapOf(TapExtras.of(notification.link, notification.parentMessageId)::get)
                ?.let { ActionTarget(notification.tag, it) }
            val tagged = target != null && NotificationActions.tagOf(target.tap.link.conversation) == notification.tag
            return plan(notification, senderName, target, tagged)
        }

        private fun plan(notification: OsNotification, senderName: String, target: ActionTarget?, tagged: Boolean) = NotificationPlan(
            tag = notification.tag,
            kind = notification.kind,
            channel = channelOf(notification.kind),
            title = notification.title,
            body = notification.body,
            silent = notification.sound == null,
            visibility = NotificationCompat.VISIBILITY_PRIVATE,
            publicTitle = NotifyText.APP,
            publicText = publicTextOf(notification.kind),
            extras = TapExtras.of(notification.link, notification.parentMessageId),
            senderKey = notification.sender?.id?.takeIf { it.isNotBlank() },
            senderName = senderName,
            // A push's body names the sender first; the person already does.
            text = if (notification.sender != null) notification.body.removePrefix("$senderName: ") else notification.body,
            conversationTitle = notification.conversationTitle?.takeIf { it.isNotBlank() },
            isGroup = notification.isGroup,
            replyable = tagged && notification.kind != NotificationKind.INCOMING_CALL,
            markReadable = tagged && target?.readMark != null,
        )
    }
}

/**
 * Asks for `POST_NOTIFICATIONS` once (API 33+), the first time a session is signed in, and never
 * again in D7: "asked" is remembered in [prefs] whatever the answer. Below 33 the permission is
 * granted at install and nothing is asked.
 */
class NotificationPermission(
    private val prefs: SharedPreferences,
    private val sdkInt: Int = Build.VERSION.SDK_INT,
    private val granted: () -> Boolean,
) {
    /** Calls [request] (the activity's `RequestPermission` launcher) when it should ask; returns whether it did. */
    fun maybeAsk(request: () -> Unit): Boolean {
        if (sdkInt < 33 || granted() || prefs.getBoolean(ASKED, false)) return false
        prefs.edit().putBoolean(ASKED, true).apply()
        request()
        return true
    }

    companion object {
        const val PREFS = "notifications"
        const val ASKED = "asked_post_notifications"
        const val PERMISSION = Manifest.permission.POST_NOTIFICATIONS

        fun of(context: Context) = NotificationPermission(
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE),
            granted = { ContextCompat.checkSelfPermission(context, PERMISSION) == PackageManager.PERMISSION_GRANTED },
        )
    }
}

/**
 * [Notifier] over the system's NotificationManager. One notification per conversation (core's
 * tag, id 0), so a newer message replaces the older one and a read withdraws it, under one group
 * summary. Logs ids and kinds only: never a title, a body or a name.
 */
class AndroidNotifier(
    private val context: Context,
    private val avatars: NotificationAvatars = NotificationAvatars.None,
    /** Whose session these are, for the action intents; none (no actions) before a sign-in. */
    private val owner: () -> PushOwner? = { PrefsNotificationOwner(context).owner },
) : Notifier, ActionNotifier {
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        createChannels(context)
    }

    override fun show(notification: OsNotification): Unit = synchronized(LOCK) { post(notification) }

    private fun post(notification: OsNotification) {
        val plan = NotificationPlan.of(notification)
        if (!manager.areNotificationsEnabled()) {
            // Nothing can be shown, so there is nothing to stay connected for either.
            AppLog.i(TAG, "not posting ${notification.id} (${plan.kind}): notifications are off")
            ConnectionService.stop(context)
            return
        }
        val sender = person(plan, avatars.icon(notification.sender))
        // The conversation's shortcut first: a notification naming a shortcut that isn't there
        // is shown as a plain one.
        val shortcut = runCatching { ConversationShortcuts.push(context, plan, sender, tapIntent(plan.tag, plan.extras)) }
            .onFailure { AppLog.w(TAG, "no shortcut: ${it.javaClass.simpleName}") }
            .getOrDefault(false)
        val message = NotificationCompat.MessagingStyle.Message(plan.text, System.currentTimeMillis(), sender)
        // Which message it is, so Mark as read can keep the ones newer than the one it marked.
        plan.extras[TapExtras.MESSAGE]?.let { message.extras.putString(TapExtras.MESSAGE, it) }
        val style = (previousStyle(plan.tag) ?: NotificationCompat.MessagingStyle(me()))
            .setConversationTitle(plan.conversationTitle)
            .setGroupConversation(plan.isGroup)
            .addMessage(message)
        trim(style)
        val builder = NotificationCompat.Builder(context, plan.channel)
            .setSmallIcon(R.drawable.ic_stat_semaphore)
            .setColor(context.getColor(R.color.brand_accent))
            .setContentTitle(plan.title)
            .setContentText(plan.body)
            .setStyle(style)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setVisibility(plan.visibility)
            .setPublicVersion(publicVersion(plan.channel, plan.publicTitle, plan.publicText))
            .setSilent(plan.silent)
            .setAutoCancel(true)
            .setContentIntent(tap(plan.tag, plan.extras))
            .setGroup(GROUP)
        if (shortcut) builder.setShortcutId(plan.tag).setLocusId(LocusIdCompat(plan.tag))
        // Actions only for a known account: their intents say whose they are.
        owner()?.let { whose ->
            if (plan.replyable) builder.addAction(NotificationActions.replyAction(context, plan.tag, plan.extras, whose))
            if (plan.markReadable) builder.addAction(NotificationActions.markReadAction(context, plan.tag, plan.extras, whose))
        }
        val built = builder.build()
        try {
            manager.notify(plan.tag, 0, built)
            manager.notify(SUMMARY_TAG, 0, summary())
            AppLog.i(TAG, "posted ${notification.id} (${plan.kind})")
            AppLog.d(TAG, "notification posted channel=${plan.channel} id=${notification.id} tag=${plan.tag}")
        } catch (refused: SecurityException) {
            // The permission was revoked between the check and the post.
            AppLog.w(TAG, "not posting ${notification.id} (${plan.kind}): ${refused.javaClass.simpleName}")
        }
    }

    /** The reply joins the conversation's notification, silently, and its spinner stops. */
    override fun replied(target: ActionTarget, text: String): Unit = synchronized(LOCK) {
        val active = manager.activeNotifications.firstOrNull { it.tag == target.tag && it.id == 0 } ?: return@synchronized
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(active.notification)
            ?: NotificationCompat.MessagingStyle(me())
        style.addMessage(text, System.currentTimeMillis(), null as Person?)
        trim(style)
        repost(target.tag, NotificationCompat.Builder(context, active.notification).setStyle(style))
    }

    /** The reply didn't go: the conversation's notification says so with the text, so it isn't lost. */
    override fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure): Unit = synchronized(LOCK) {
        val line = context.getString(
            if (why == ReplyFailure.NOT_SIGNED_IN) R.string.notify_reply_sign_in else R.string.notify_reply_not_sent,
            text,
        )
        val active = manager.activeNotifications.firstOrNull { it.tag == target.tag && it.id == 0 }
        val builder = if (active != null) {
            val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(active.notification)
                ?: NotificationCompat.MessagingStyle(me())
            style.addMessage(line, System.currentTimeMillis(), null as Person?)
            trim(style)
            NotificationCompat.Builder(context, active.notification).setStyle(style)
        } else {
            val extras = TapExtras.of(target.tap.link, target.tap.parentMessageId)
            NotificationCompat.Builder(context, NotifyChannels.MENTIONS)
                .setSmallIcon(R.drawable.ic_stat_semaphore)
                .setColor(context.getColor(R.color.brand_accent))
                .setContentTitle(NotifyText.APP)
                .setContentText(line)
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setPublicVersion(publicVersion(NotifyChannels.MENTIONS, NotifyText.APP, NotifyText.NEW_MESSAGE))
                .setAutoCancel(true)
                .setContentIntent(tap(target.tag, extras))
                .setGroup(GROUP)
        }
        repost(target.tag, builder.setContentText(line))
    }

    private fun repost(tag: String, builder: NotificationCompat.Builder) {
        try {
            manager.notify(tag, 0, builder.setSilent(true).setOnlyAlertOnce(true).build())
        } catch (refused: SecurityException) {
            AppLog.w(TAG, "not updating a ${tag.substringBefore(':')} notification: ${refused.javaClass.simpleName}")
        }
    }

    private fun tapIntent(tag: String, extras: Map<String, String>): Intent = TapExtras.put(
        Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            // `Intent.filterEquals` ignores extras, so every tap's intent would otherwise be
            // the one PendingIntent (the last conversation's link, for all of them): a data
            // Uri of the conversation's own makes them distinct.
            .setData(Uri.Builder().scheme("semaphore-notify").path(tag).build()),
        extras,
    )

    private fun tap(tag: String, extras: Map<String, String>): PendingIntent = PendingIntent.getActivity(
        context,
        tag.hashCode(),
        tapIntent(tag, extras),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun publicVersion(channel: String, title: String, text: String) = NotificationCompat.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_stat_semaphore)
        .setColor(context.getColor(R.color.brand_accent))
        .setContentTitle(title)
        .setContentText(text)
        .build()

    /** This user, for the replies they send from a notification. */
    private fun me(): Person = Person.Builder().setName(context.getString(R.string.notify_you)).setKey(ME_KEY).build()

    private fun person(plan: NotificationPlan, icon: IconCompat?): Person = Person.Builder()
        .setName(plan.senderName)
        .setKey(plan.senderKey)
        .setIcon(icon)
        .build()

    /** The conversation's notification so far, so a new message joins the ones before it. */
    private fun previousStyle(tag: String): NotificationCompat.MessagingStyle? =
        manager.activeNotifications.firstOrNull { it.tag == tag && it.id == 0 }
            ?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it.notification) }

    /**
     * Read up to [messageId]: the notification goes, unless messages newer than that one joined it
     * meanwhile; then it stays, silently, with only those (still unread on the server).
     */
    override fun readUpTo(tag: String, messageId: String): Unit = synchronized(LOCK) {
        val active = manager.activeNotifications.firstOrNull { it.tag == tag && it.id == 0 }
        val style = active?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it.notification) }
        val newer = style?.let { newerThan(it.messages, messageId) }.orEmpty()
        if (active == null || style == null || newer.isEmpty()) {
            withdraw(tag)
            return@synchronized
        }
        val kept = NotificationCompat.MessagingStyle(me())
            .setConversationTitle(style.conversationTitle)
            .setGroupConversation(style.isGroupConversation)
        newer.forEach { kept.addMessage(it) }
        repost(tag, NotificationCompat.Builder(context, active.notification).setStyle(kept))
        AppLog.i(TAG, "kept ${newer.size} newer in a ${tag.substringBefore(':')} notification")
    }

    override fun withdraw(tag: String): Unit = synchronized(LOCK) {
        val active = manager.activeNotifications.firstOrNull { it.tag == tag && it.id == 0 }
        manager.cancel(tag, 0)
        // The summary goes with the last of its group.
        val left = manager.activeNotifications.count { it.tag != null && it.tag != SUMMARY_TAG && it.notification.group == GROUP && it.tag != tag }
        if (left == 0) manager.cancel(SUMMARY_TAG, 0)
        AppLog.i(TAG, "withdrew a ${tag.substringBefore(':')} notification")
        AppLog.d(TAG, "notification cancelled channel=${active?.notification?.channelId ?: "unknown"} id=${active?.id ?: 0} tag=$tag")
    }

    override fun clearAll(): Unit = synchronized(LOCK) {
        val active = manager.activeNotifications.filter { it.notification.group == GROUP || it.tag == SUMMARY_TAG }
        active.forEach {
            AppLog.d(TAG, "notification cancelled channel=${it.notification.channelId ?: "unknown"} id=${it.id} tag=${it.tag ?: "none"}")
            manager.cancel(it.tag, it.id)
        }
        // The session's conversations leave Android's shortcut and people lists with it.
        runCatching { ConversationShortcuts.removeAll(context) }
            .onFailure { AppLog.w(TAG, "shortcuts not removed: ${it.javaClass.simpleName}") }
        AppLog.i(TAG, "cleared the session's notifications")
        AppLog.d(TAG, "notifications cleared count=${active.size}")
    }

    private fun summary() = NotificationCompat.Builder(context, NotifyChannels.MENTIONS)
        .setSmallIcon(R.drawable.ic_stat_semaphore)
        .setColor(context.getColor(R.color.brand_accent))
        .setContentTitle(NotifyText.APP)
        .setContentText(NotifyText.NEW_MESSAGE)
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        .setGroup(GROUP)
        .setGroupSummary(true)
        .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        .setSilent(true)
        .setAutoCancel(true)
        .build()

    companion object {
        private const val TAG = "SemaphoreNotify"
        const val GROUP = "semaphore.messages"
        const val SUMMARY_TAG = "summary"
        const val ME_KEY = "me"

        /**
         * One for the process, across every instance (core's, the push service's, the action
         * service's): a conversation's notification is read, changed and posted again, and a
         * message posted in between would be lost.
         */
        private val LOCK = Any()

        /** A conversation's notification keeps its last few messages. */
        const val HISTORY = 6

        /**
         * The others' messages after [messageId], which was read. None when it is the newest or
         * no message carries an id (a notification from before they did); all of them when the
         * read one was trimmed off, being older than every message left.
         */
        fun newerThan(messages: List<NotificationCompat.MessagingStyle.Message>, messageId: String): List<NotificationCompat.MessagingStyle.Message> {
            fun idOf(message: NotificationCompat.MessagingStyle.Message) = message.extras.getString(TapExtras.MESSAGE)
            if (messages.none { idOf(it) != null }) return emptyList()
            val at = messages.indexOfLast { idOf(it) == messageId }
            // A reply sent from the notification has no person: it is this user's, never unread.
            return messages.drop(at + 1).filter { it.person != null && it.person?.key != ME_KEY }
        }

        fun trim(style: NotificationCompat.MessagingStyle) {
            val messages = style.messages
            while (messages.size > HISTORY) messages.removeAt(0)
        }

        /**
         * The seven channels (API 26+ always has them): the message ones by [MessageChannels], the
         * rest here. Idempotent: the system keeps the user's changes,
         * and a renamed channel (names live in strings.xml) keeps its ID, so those changes survive.
         */
        fun createChannels(context: Context) {
            val manager = context.getSystemService(NotificationManager::class.java)
            // The message channels, with their sounds and the move from the channels before them.
            MessageChannels.create(context, manager)
            manager.createNotificationChannels(
                listOf(
                    NotificationChannel(NotifyChannels.CONNECTION, context.getString(R.string.channel_connection), NotificationManager.IMPORTANCE_LOW).apply {
                        description = context.getString(R.string.channel_connection_description)
                        setShowBadge(false)
                    },
                    // A call in progress: visible, never a sound or a buzz of its own.
                    NotificationChannel(
                        NotifyChannels.CALLS,
                        context.getString(R.string.call_channel_name),
                        NotificationManager.IMPORTANCE_DEFAULT,
                    ).apply {
                        description = context.getString(R.string.call_channel_description)
                        setSound(null, null)
                        enableVibration(false)
                        setShowBadge(false)
                    },
                ).onEach { it.lockscreenVisibility = NotificationCompat.VISIBILITY_PRIVATE } + listOf(
                    // Who is calling shows on the lock screen, as Discord's ring does.
                    NotificationChannel(NotifyChannels.INCOMING_CALLS, context.getString(R.string.channel_incoming_calls), NotificationManager.IMPORTANCE_HIGH).apply {
                        description = context.getString(R.string.channel_incoming_calls_description)
                        setSound(
                            RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
                            AudioAttributes.Builder()
                                .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                                .build(),
                        )
                        enableVibration(true)
                        vibrationPattern = Ringer.RING_VIBRATION
                        setShowBadge(false)
                        lockscreenVisibility = NotificationCompat.VISIBILITY_PUBLIC
                    },
                    NotificationChannel(NotifyChannels.CALL_WAITING, context.getString(R.string.channel_call_waiting), NotificationManager.IMPORTANCE_HIGH).apply {
                        description = context.getString(R.string.channel_call_waiting_description)
                        setSound(null, null)
                        enableVibration(true)
                        vibrationPattern = Ringer.CALL_WAITING_BUZZ
                        setShowBadge(false)
                        lockscreenVisibility = NotificationCompat.VISIBILITY_PUBLIC
                    },
                ),
            )
        }
    }
}

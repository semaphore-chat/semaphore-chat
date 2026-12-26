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
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.content.ContextCompat
import androidx.core.content.LocusIdCompat
import androidx.core.graphics.drawable.IconCompat
import uniffi.semaphore.Conversation
import uniffi.semaphore.FriendRequestAlert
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

    /**
     * A read push: [tag]'s messages sent at or before [readUpToMs] go, as do those with no known
     * sent time; null [tag]: every conversation. Null [readUpToMs]: everything goes. Newer
     * messages stay, silently. Call notifications are left alone.
     */
    fun withdrawRead(tag: String?, readUpToMs: Long?)

    /**
     * A read receipt: [tag]'s messages up to [messageId] go. [readAtMs] is when it was read, for
     * when the notification doesn't hold that message. Newer messages stay, silently.
     */
    fun withdrawReceipt(tag: String, messageId: String, readAtMs: Long) = withdraw(tag)

    /** Every message notification goes, silently; the conversation shortcuts stay. */
    fun withdrawAll()

    /** The session ended: every message and friend request notification goes. */
    fun clearAll()

    /**
     * An incoming friend request (#1251), from the socket or a push: one alert per request,
     * however often it is delivered, and none once [withdraw] has had its tag.
     */
    fun friendRequest(alert: FriendRequestAlert) = Unit

    /** The requests are on screen (Friends > Pending): their alerts go. */
    fun friendRequestsSeen() = Unit

    object None : Notifier {
        override fun show(notification: OsNotification) = Unit
        override fun withdraw(tag: String) = Unit
        override fun withdrawRead(tag: String?, readUpToMs: Long?) = Unit
        override fun withdrawAll() = Unit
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
     * sign-in elsewhere) go before this one's post. Whether there was such an account.
     */
    fun signedIn(server: String, userId: String): Boolean {
        val owner = PushOwner(server, userId)
        val before = owners.owner
        val another = before != null && before != owner
        if (another) notifier.clearAll()
        owners.owner = owner
        return another
    }
}

/**
 * What a restore that came back signed out does, for a session that ended while the app wasn't
 * running: the push registration ends ([endPush]), a ring a push posted and held for that session
 * stops ([withdrawRing]) and its decline tokens go, and what the session posted is cleared.
 */
fun restoredSignedOut(
    endPush: () -> Unit,
    withdrawRing: (dmGroupId: String) -> Unit,
    notifications: SessionNotifications,
    dropCaptures: () -> Unit = {},
    /** The id of the session's server: another's held ring and tokens stay. */
    server: () -> String? = { null },
): () -> Unit = {
    dropCaptures()
    endPush()
    // Taken, so no later account is handed it.
    LastPushedRing.takeAll(server()).forEach { withdrawRing(it.dmGroupId) }
    RingTokens.clearServer(server())
    notifications.sessionEnded()
}

/**
 * Whose the posted message notifications and conversation shortcuts are: the server and user
 * they were posted for. Kept across process starts; the action intents carry it too, so a Reply
 * can't act for another account ([NotificationActionHandler]).
 */
interface NotificationOwnerStore {
    var owner: PushOwner?
}

/** A record per server: the legacy one's under the keys it has always had. */
class PrefsNotificationOwner(context: Context, private val server: () -> String? = { null }) : NotificationOwnerStore {
    private val app = context.applicationContext
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    override var owner: PushOwner?
        get() = synchronized(LOCK) {
            val server = prefs.getString(key(SERVER), null)
            val user = prefs.getString(key(USER), null)
            if (server != null && user != null) PushOwner(server, user) else null
        }
        set(value) {
            synchronized(LOCK) {
                val edit = prefs.edit()
                if (value == null) {
                    edit.remove(key(SERVER)).remove(key(USER))
                } else {
                    edit.putString(key(SERVER), value.server).putString(key(USER), value.userId)
                }
                edit.commit()
            }
        }

    private fun key(name: String): String {
        val id = server()
        return if (Servers.isLegacy(app, id)) name else "$id/$name"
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
    const val UPLOADS = "uploads"
    const val DOWNLOADS = "downloads"
    const val CALLS = "voice_calls"

    /** Incoming friend requests: never a sound; it vibrates as the ringer mode says. */
    const val FRIEND_REQUESTS = "friend_requests"

    /** A DM call ringing: the phone's ringtone and the ring vibration, until it is answered or stops. */
    const val INCOMING_CALLS = "incoming_calls"

    /** A DM call ringing while another call is up: a short buzz, no ringtone into that call. */
    const val CALL_WAITING = "call_waiting"

    /**
     * The "Answering" screen of a call answered from a headset, car or watch: high importance so
     * its full-screen intent opens over the lock screen, with no sound and no vibration (the ring
     * is over). Not [INCOMING_CALLS]: that one rings. Made only where DM calls go through Telecom
     * ([IncomingCallNotification.createAnsweringChannel]).
     */
    const val ANSWERING = "call_answering"
}

/** Core's tag for a conversation's notification (`notify.rs`): one per conversation, `dm:<id>`. */
fun dmNotificationTag(dmId: String): String = "dm:$dmId"

/** Core's tag for a friend request's notification (`commands/notify.rs::friend_request_tag`). */
fun friendRequestTag(friendshipId: String): String = "$FRIEND_REQUEST_TAG_PREFIX$friendshipId"

const val FRIEND_REQUEST_TAG_PREFIX = "friend-request:"

/**
 * The friend requests this phone has already dealt with, shown or ended, newest last. Kept
 * across process starts: the socket and a push can both deliver one, a push can arrive after the
 * request was withdrawn, and a dismissed alert must not come back.
 */
internal object FriendRequestLedger {
    private const val PREFS = "friend-request-alerts"
    private const val KEY = "handled"
    /** For each server: a busy one can't push out another's. */
    const val KEPT = 50

    fun all(context: Context): List<String> =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null)?.split('\n').orEmpty()

    fun add(context: Context, tag: String) {
        // An untagged one is the legacy server's, and may be there under both names: one request.
        val legacy = Servers.byId(context, null)?.id
        val kept = HashMap<String?, HashSet<String>>()
        val next = (all(context) - tag + tag).asReversed().filter {
            val requests = kept.getOrPut(Servers.serverOf(it) ?: legacy) { HashSet() }
            val request = Servers.untagged(it)
            request in requests || (requests.size < KEPT && requests.add(request))
        }.asReversed()
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(KEY, next.joinToString("\n")).commit()
    }
}

/** A tap on a friend request: Friends > Pending, for [userId]'s session only (null: not known). */
data class FriendsTap(val userId: String?, val server: String? = null)

/** What the lock screen may show: the app's name, the kind of a message, and the connection's state. */
object NotifyText {
    const val APP = "Semaphore"
    const val NEW_MESSAGE = "New message"
    const val NEW_MENTION = "New mention"
    const val NEW_REPLY = "New reply"
    const val NEW_FRIEND_REQUEST = "New friend request"
    const val CONNECTED = "Connected"
    const val STAYS_CONNECTED = "Semaphore stays connected to receive notifications"
    const val INSTALL_DISTRIBUTOR =
        "Install a UnifiedPush distributor such as ntfy to receive notifications without this connection."
}

/** A notification tap: what it opens, and the thread when the notification was a thread reply. */
data class NotificationTap(val link: MessageLink, val parentMessageId: String?, val server: String? = null)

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

    /** When the message was sent (epoch ms), on each MessagingStyle message beside [MESSAGE]. */
    const val SENT_AT = "semaphore.message.sentAt"

    /** A friend request's tap: the user id it was posted for, or "". */
    const val FRIENDS = "semaphore.link.friends"

    /** The id of the server it was posted for; none from an older build's. */
    const val SERVER = "semaphore.link.server"

    private const val CHANNEL = "channel"
    private const val DM = "dm"
    private const val THREAD = "thread"

    fun friendsTapOf(extras: Bundle?): FriendsTap? =
        extras?.getString(FRIENDS)?.let { user ->
            val server = extras.getString(SERVER)
            if (server != null && !Servers.ID.matches(server)) null else FriendsTap(user.ifEmpty { null }, server)
        }

    /** The shape of every id core makes (a server's rows are UUIDs). */
    internal val UUID = Regex("^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")

    fun of(link: MessageLink, parentMessageId: String?, server: String? = null): Map<String, String> = buildMap {
        server?.let { put(SERVER, it) }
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
        val server = get(SERVER)
        if (server != null && !Servers.ID.matches(server)) return null
        if (!listOf(community, id, message, parent).all { it == null || UUID.matches(it) }) return null
        val conversation = when (get(KIND)) {
            CHANNEL -> Conversation.Channel(id)
            DM -> Conversation.DirectMessage(id)
            THREAD -> Conversation.Thread(id)
            else -> return null
        }
        return NotificationTap(MessageLink(communityId = community, conversation = conversation, messageId = message), parent, server)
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
            NotificationKind.MENTION, NotificationKind.MENTION_EVERYONE, NotificationKind.THREAD_REPLY ->
                NotifyChannels.MENTIONS
            NotificationKind.CHANNEL_MESSAGE -> NotifyChannels.CHANNEL_MESSAGES
            // Never planned: `CoreStore` drops a call before it reaches the notifier.
            NotificationKind.INCOMING_CALL -> NotifyChannels.MENTIONS
        }

        fun publicTextOf(kind: NotificationKind): String = when (kind) {
            NotificationKind.MENTION, NotificationKind.MENTION_EVERYONE -> NotifyText.NEW_MENTION
            NotificationKind.THREAD_REPLY -> NotifyText.NEW_REPLY
            NotificationKind.DIRECT_MESSAGE, NotificationKind.CHANNEL_MESSAGE, NotificationKind.INCOMING_CALL ->
                NotifyText.NEW_MESSAGE
        }

        fun senderNameOf(notification: OsNotification): String =
            notification.sender?.let { sender ->
                sender.displayName?.takeIf { it.isNotBlank() } ?: sender.username.takeIf { it.isNotBlank() }
            } ?: notification.title

        /** [notification] is core's or a push's, its tag naming no server; [server] is whose it is. */
        fun of(notification: OsNotification, server: String? = null): NotificationPlan {
            val senderName = senderNameOf(notification)
            val target = TapExtras.tapOf(TapExtras.of(notification.link, notification.parentMessageId)::get)
                ?.let { ActionTarget(notification.tag, it) }
            val tagged = target != null && NotificationActions.tagOf(target.tap.link.conversation) == notification.tag
            val plan = plan(notification, senderName, target, tagged)
            return if (server == null) {
                plan
            } else {
                plan.copy(
                    tag = Servers.tag(server, plan.tag),
                    extras = TapExtras.of(notification.link, notification.parentMessageId, server),
                )
            }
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
            text = when (notification.kind) {
                NotificationKind.MENTION_EVERYONE -> mentionEveryoneText(notification, senderName)
                else -> if (notification.sender != null) notification.body.removePrefix("$senderName: ") else notification.body
            },
            conversationTitle = notification.conversationTitle?.takeIf { it.isNotBlank() },
            isGroup = notification.isGroup,
            replyable = tagged && notification.kind != NotificationKind.INCOMING_CALL,
            markReadable = tagged && target?.readMark != null,
        )

        private fun mentionEveryoneText(notification: OsNotification, senderName: String): String {
            val text = if (notification.sender != null) {
                notification.body.removePrefix("$senderName: ")
            } else {
                notification.body
            }
            return if (text.isBlank() || text == "New mention" || text == "$senderName mentioned everyone") {
                "mentioned everyone"
            } else {
                "mentioned everyone: $text"
            }
        }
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
    owner: (() -> PushOwner?)? = null,
    /** What Android lists as showing; a test makes it lag, as Android's own does. */
    private val listed: (NotificationManager) -> Array<StatusBarNotification> = { it.activeNotifications },
    /**
     * The id of the server these are for. Every tag given here gets it, except one that names a
     * server already; what is withdrawn or cleared is that server's only. The legacy server's
     * include what an older build posted, which names none.
     */
    private val server: () -> String? = { null },
) : Notifier, ActionNotifier {
    private val owner: () -> PushOwner? = owner ?: { PrefsNotificationOwner(context, server).owner }
    private val manager = context.getSystemService(NotificationManager::class.java)

    init {
        createChannels(context)
    }

    override fun show(notification: OsNotification): Unit = synchronized(LOCK) { post(notification) }

    /** Which server this call is about, read once per operation. */
    private inner class Scope {
        val id = server()
        val legacy = Servers.isLegacy(context, id)

        /** The legacy server keeps the group and summary an older build's are in. */
        val group = if (legacy) GROUP else Servers.tag(id, GROUP)
        val summaryTag = if (legacy) SUMMARY_TAG else Servers.tag(id, SUMMARY_TAG)

        fun tag(tag: String) = Servers.tag(id, tag)

        /**
         * A conversation's shortcut and locus. The legacy server's stay the bare tags they have
         * been: Android keeps the person's own settings for a conversation under this id.
         */
        fun shortcut(tag: String) = if (legacy) Servers.untagged(tag) else tag

        /** Whether the posted [tag] is this server's to clear. */
        fun mine(tag: String): Boolean =
            // The legacy server's also take those of a server the phone no longer lists.
            Servers.serverOf(tag)?.let { it == id || (legacy && Servers.byId(context, it) == null) } ?: legacy

        /** [tag] as this server's notification is posted now: an older build's has no server. */
        fun posted(tag: String): String {
            val scoped = tag(tag)
            val old = Servers.untagged(scoped)
            return if (showing(scoped) == null && legacy && old != scoped && showing(old) != null) old else scoped
        }
    }

    private fun post(notification: OsNotification) {
        val scope = Scope()
        val plan = NotificationPlan.of(notification, scope.id)
        if (!manager.areNotificationsEnabled()) {
            // Nothing can be shown, so there is nothing to stay connected for either.
            AppLog.i(TAG, "not posting ${notification.id} (${plan.kind}): notifications are off")
            ConnectionService.stop(context)
            return
        }
        // The server sends a push too while a call or the connection service keeps the socket
        // open in the background, so the same message can arrive twice. One notification per
        // conversation: don't add a message it already holds or alert for it again.
        val before = scope.posted(plan.tag)
        val previous = previousStyle(before)
        val messageId = plan.extras[TapExtras.MESSAGE]
        if (messageId != null && previous?.messages?.any { it.extras.getString(TapExtras.MESSAGE) == messageId } == true) {
            AppLog.d(TAG, "notification already shown channel=${plan.channel} id=${notification.id} tag=${plan.tag} kind=${plan.kind}")
            return
        }
        val sender = person(plan, avatars.icon(notification.sender))
        // The conversation's shortcut first: a notification naming a shortcut that isn't there
        // is shown as a plain one.
        val shortcutId = scope.shortcut(plan.tag)
        val shortcut = runCatching { ConversationShortcuts.push(context, shortcutId, plan, sender, tapIntent(plan.tag, plan.extras)) }
            .onFailure { AppLog.w(TAG, "no shortcut: ${it.javaClass.simpleName}") }
            .getOrDefault(false)
        val message = NotificationCompat.MessagingStyle.Message(plan.text, System.currentTimeMillis(), sender)
        // Which message it is and when it was sent, so Mark as read and a read push can keep newer ones.
        plan.extras[TapExtras.MESSAGE]?.let { message.extras.putString(TapExtras.MESSAGE, it) }
        notification.sentAtMs?.let { message.extras.putLong(TapExtras.SENT_AT, it) }
        val style = (previous ?: NotificationCompat.MessagingStyle(me()))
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
            .setGroup(scope.group)
        if (shortcut) builder.setShortcutId(shortcutId).setLocusId(LocusIdCompat(shortcutId))
        // Actions only for a known account: their intents say whose they are.
        owner()?.let { whose ->
            if (plan.replyable) builder.addAction(NotificationActions.replyAction(context, plan.tag, plan.extras, whose))
            if (plan.markReadable) builder.addAction(NotificationActions.markReadAction(context, plan.tag, plan.extras, whose))
        }
        val built = builder.build()
        try {
            // An older build's, joined into this one.
            if (before != plan.tag) cancel(before)
            manager.notify(plan.tag, 0, built)
            gone.remove(plan.tag)
            posted[plan.tag] = notification.sentAtMs
            manager.notify(scope.summaryTag, 0, summary(scope.group))
            AppLog.i(TAG, "posted ${notification.id} (${plan.kind})")
            AppLog.d(TAG, "notification posted channel=${plan.channel} id=${notification.id} tag=${plan.tag}")
        } catch (refused: SecurityException) {
            // The permission was revoked between the check and the post.
            AppLog.w(TAG, "not posting ${notification.id} (${plan.kind}): ${refused.javaClass.simpleName}")
        }
    }

    /**
     * Its own tag, outside the messages' group, so a read push leaves it. Silent on its own
     * channel; the lock screen says only that there is a request.
     */
    override fun friendRequest(alert: FriendRequestAlert): Unit = synchronized(LOCK) {
        if (!manager.areNotificationsEnabled()) {
            AppLog.i(TAG, "not posting a friend request: notifications are off")
            ConnectionService.stop(context)
            return@synchronized
        }
        val scope = Scope()
        val tag = scope.tag(alert.tag)
        val handled = FriendRequestLedger.all(context)
        if (tag in handled || (scope.legacy && alert.tag in handled)) return@synchronized
        val whose = owner()
        val extras = buildMap {
            put(TapExtras.FRIENDS, whose?.userId.orEmpty())
            scope.id?.let { put(TapExtras.SERVER, it) }
        }
        val builder = NotificationCompat.Builder(context, NotifyChannels.FRIEND_REQUESTS)
            .setSmallIcon(R.drawable.ic_stat_semaphore)
            .setColor(context.getColor(R.color.brand_accent))
            .setContentTitle(alert.title)
            .setContentText(alert.body)
            .setLargeIcon(avatars.icon(alert.sender)?.toIcon(context))
            .setCategory(NotificationCompat.CATEGORY_SOCIAL)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(publicVersion(NotifyChannels.FRIEND_REQUESTS, NotifyText.APP, NotifyText.NEW_FRIEND_REQUEST))
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
            .setContentIntent(tap(tag, extras))
        // Actions only for a known account: their intents say whose they are.
        if (whose != null) addFriendActions(builder, alert.friendshipId, whose, scope.id)
        try {
            manager.notify(tag, 0, builder.build())
            gone.remove(tag)
            FriendRequestLedger.add(context, tag)
            AppLog.i(TAG, "posted a friend request")
            AppLog.d(TAG, "notification posted channel=${NotifyChannels.FRIEND_REQUESTS} tag=$tag")
        } catch (refused: SecurityException) {
            AppLog.w(TAG, "not posting a friend request: ${refused.javaClass.simpleName}")
        }
    }

    /** Accept or Decline is on its way: the buttons go, silently, so only one answer is sent. */
    override fun friendRequestSending(action: FriendAction): Unit = synchronized(LOCK) {
        val tag = Scope().posted(action.tag)
        val active = showing(tag) ?: return@synchronized
        repost(tag, NotificationCompat.Builder(context, active.notification).clearActions())
    }

    /** Accept or Decline didn't go: the request's notification stays, says so and offers them again. */
    override fun friendRequestFailed(action: FriendAction, text: String): Unit = synchronized(LOCK) {
        val scope = Scope()
        val tag = scope.posted(action.tag)
        val active = showing(tag) ?: return@synchronized
        val builder = NotificationCompat.Builder(context, active.notification).setContentText(text).clearActions()
        action.owner?.let { addFriendActions(builder, action.friendshipId, it, scope.id) }
        repost(tag, builder)
    }

    private fun addFriendActions(builder: NotificationCompat.Builder, friendshipId: String, whose: PushOwner, server: String?) {
        builder.addAction(NotificationActions.friendAction(context, friendshipId, accept = true, whose, server))
        builder.addAction(NotificationActions.friendAction(context, friendshipId, accept = false, whose, server))
    }

    /** The ledger's too: one posted a moment ago may not be listed yet. */
    override fun friendRequestsSeen(): Unit = synchronized(LOCK) {
        val scope = Scope()
        val active = listed(manager).mapNotNull { it.tag }
            .filter { Servers.untagged(it).startsWith(FRIEND_REQUEST_TAG_PREFIX) }
        (FriendRequestLedger.all(context) + active).distinct().filter(scope::mine).forEach(::cancel)
    }

    /** The reply joins the conversation's notification, silently, and its spinner stops. */
    override fun replied(target: ActionTarget, text: String): Unit = synchronized(LOCK) {
        val tag = Scope().posted(target.tag)
        val active = showing(tag) ?: return@synchronized
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(active.notification)
            ?: NotificationCompat.MessagingStyle(me())
        style.addMessage(text, System.currentTimeMillis(), null as Person?)
        trim(style)
        repost(tag, NotificationCompat.Builder(context, active.notification).setStyle(style))
    }

    /** The reply didn't go: the conversation's notification says so with the text, so it isn't lost. */
    override fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure): Unit = synchronized(LOCK) {
        val line = context.getString(
            if (why == ReplyFailure.NOT_SIGNED_IN) R.string.notify_reply_sign_in else R.string.notify_reply_not_sent,
            text,
        )
        val scope = Scope()
        val tag = scope.posted(target.tag)
        val active = showing(tag)
        val builder = if (active != null) {
            val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(active.notification)
                ?: NotificationCompat.MessagingStyle(me())
            style.addMessage(line, System.currentTimeMillis(), null as Person?)
            trim(style)
            NotificationCompat.Builder(context, active.notification).setStyle(style)
        } else {
            val extras = TapExtras.of(target.tap.link, target.tap.parentMessageId, scope.id)
            NotificationCompat.Builder(context, NotifyChannels.MENTIONS)
                .setSmallIcon(R.drawable.ic_stat_semaphore)
                .setColor(context.getColor(R.color.brand_accent))
                .setContentTitle(NotifyText.APP)
                .setContentText(line)
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setPublicVersion(publicVersion(NotifyChannels.MENTIONS, NotifyText.APP, NotifyText.NEW_MESSAGE))
                .setAutoCancel(true)
                .setContentIntent(tap(tag, extras))
                .setGroup(scope.group)
        }
        repost(tag, builder.setContentText(line))
    }

    private fun repost(tag: String, builder: NotificationCompat.Builder) {
        try {
            manager.notify(tag, 0, builder.setSilent(true).setOnlyAlertOnce(true).build())
            gone.remove(tag)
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
        showing(tag)?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it.notification) }

    /** The conversation's notification, unless it was cancelled here and is only still listed. */
    private fun showing(tag: String): StatusBarNotification? =
        if (tag in gone) null else listed(manager).firstOrNull { it.tag == tag && it.id == 0 }

    /** The conversations showing, less those cancelled here that are still listed. */
    private fun conversations(scope: Scope): List<StatusBarNotification> = listed(manager).filter {
        it.tag != null && it.tag != scope.summaryTag && it.tag !in gone && it.notification.group == scope.group
    }

    private fun cancel(tag: String) {
        manager.cancel(tag, 0)
        posted.remove(tag)
        gone.add(tag)
    }

    /**
     * Read up to [messageId]: the notification goes, unless messages newer than that one joined it
     * meanwhile; then it stays, silently, with only those (still unread on the server).
     */
    override fun readUpTo(tag: String, messageId: String): Unit = synchronized(LOCK) {
        @Suppress("NAME_SHADOWING")
        val tag = Scope().posted(tag)
        val active = showing(tag) ?: return@synchronized
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(active.notification)
        val newer = style?.let { newerThan(it.messages, messageId) }.orEmpty()
        keepNewer(tag, active, style, newer)
    }

    override fun withdrawRead(tag: String?, readUpToMs: Long?): Unit = synchronized(LOCK) {
        when {
            tag == null && readUpToMs == null -> withdrawAll()
            readUpToMs == null -> withdraw(tag!!)
            else -> keepAfter(tag, readUpToMs)
        }
    }

    override fun withdrawReceipt(tag: String, messageId: String, readAtMs: Long): Unit = synchronized(LOCK) {
        val read = previousStyle(Scope().posted(tag))?.messages?.firstOrNull { it.extras.getString(TapExtras.MESSAGE) == messageId }
        // When that message was sent, if it is here: one that came before it was read is newer still.
        val sentAt = read?.extras?.takeIf { it.containsKey(TapExtras.SENT_AT) }?.getLong(TapExtras.SENT_AT)
        keepAfter(tag, sentAt ?: readAtMs)
    }

    override fun withdrawAll(): Unit = synchronized(LOCK) {
        val scope = Scope()
        val active = listed(manager).filter { it.notification.group == scope.group && it.tag != scope.summaryTag }
        val summary = listed(manager).any { it.tag == scope.summaryTag }
        posted.keys.filter(scope::mine).forEach(::cancel)
        if (active.isEmpty() && !summary) return@synchronized
        active.forEach {
            AppLog.d(TAG, "notification cancelled channel=${it.notification.channelId ?: "unknown"} id=${it.id} tag=${it.tag ?: "none"}")
            manager.cancel(it.tag, it.id)
            it.tag?.let(gone::add)
        }
        manager.cancel(scope.summaryTag, 0)
        AppLog.i(TAG, "withdrew every message notification")
        AppLog.d(TAG, "notifications cancelled count=${active.size}")
    }

    private fun keepAfter(only: String?, readUpToMs: Long) {
        val scope = Scope()
        val tag = only?.let(scope::posted)
        val active = if (tag == null) conversations(scope) else listOfNotNull(showing(tag))
        active.forEach { current ->
            val currentTag = checkNotNull(current.tag)
            val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(current.notification)
            val kept = style?.let { sentAfter(it.messages, readUpToMs) }.orEmpty()
            // A newer message was just posted and what is listed is from before it: leave it.
            val newest = posted[currentTag]
            if (newest != null && newest > readUpToMs && kept.none { it.extras.getLong(TapExtras.SENT_AT) == newest }) return@forEach
            keepNewer(currentTag, current, style, kept)
        }
        // Posted a moment ago, so not listed yet, and already read.
        val seen = active.map { it.tag }
        posted.filter { (other, sentAt) -> (if (tag == null) scope.mine(other) else other == tag) && other !in seen && (sentAt == null || sentAt <= readUpToMs) }
            .keys.forEach(::withdraw)
    }

    /** Keeps only [kept] (silently), or withdraws the notification when none are left. */
    private fun keepNewer(
        tag: String,
        active: StatusBarNotification,
        style: NotificationCompat.MessagingStyle?,
        kept: List<NotificationCompat.MessagingStyle.Message>,
    ) {
        if (style == null || kept.isEmpty()) {
            withdraw(tag)
            return
        }
        val next = NotificationCompat.MessagingStyle(me())
            .setConversationTitle(style.conversationTitle)
            .setGroupConversation(style.isGroupConversation)
        kept.forEach { next.addMessage(it) }
        repost(tag, NotificationCompat.Builder(context, active.notification).setStyle(next))
        AppLog.i(TAG, "kept ${kept.size} newer in a ${tag.substringBefore(':')} notification")
    }

    override fun withdraw(tag: String): Unit = synchronized(LOCK) {
        val scope = Scope()
        val scoped = scope.tag(tag)
        // And one an older build posted, which names no server.
        val both = if (scope.legacy) listOf(scoped, Servers.untagged(scoped)).distinct() else listOf(scoped)
        both.forEach { withdrawPosted(scope, it) }
    }

    private fun withdrawPosted(scope: Scope, tag: String) {
        // Ended: also when nothing shows, so a late push posts nothing.
        if (Servers.untagged(tag).startsWith(FRIEND_REQUEST_TAG_PREFIX)) FriendRequestLedger.add(context, tag)
        val active = showing(tag)
        val known = active != null || tag in posted
        // Also when it isn't listed: Android lists a notification a moment after it was posted.
        cancel(tag)
        if (!known) return
        // The summary goes with the last of its group.
        if (conversations(scope).isEmpty()) manager.cancel(scope.summaryTag, 0)
        if (active == null) return
        val kind = Servers.untagged(tag).substringBefore(':')
        AppLog.i(TAG, "withdrew a $kind notification")
        AppLog.d(TAG, "notification cancelled channel=${active.notification.channelId ?: "unknown"} id=${active.id} tag=$tag")
    }

    override fun clearAll(): Unit = synchronized(LOCK) {
        val scope = Scope()
        // The missed calls are the session's too, though they are outside the messages' group.
        val active = listed(manager).filter {
            val tag = it.tag
            it.notification.group == scope.group || tag == scope.summaryTag || tag != null && scope.mine(tag) &&
                Servers.untagged(tag).let { raw ->
                    raw.startsWith(IncomingCallNotification.MISSED_TAG_PREFIX) || raw.startsWith(FRIEND_REQUEST_TAG_PREFIX)
                }
        }
        posted.keys.filter(scope::mine).forEach(::cancel)
        // A failed upload's notice names the session's files.
        manager.cancel(scope.id.takeUnless { scope.legacy }, UploadNotification.ALERT_ID)
        // One posted a moment ago may not be listed yet.
        FriendRequestLedger.all(context).filter(scope::mine).forEach(::cancel)
        active.forEach {
            AppLog.d(TAG, "notification cancelled channel=${it.notification.channelId ?: "unknown"} id=${it.id} tag=${it.tag ?: "none"}")
            manager.cancel(it.tag, it.id)
            it.tag?.let(gone::add)
        }
        // The session's conversations leave Android's shortcut and people lists with it.
        runCatching { ConversationShortcuts.removeAll(context, scope::mine) }
            .onFailure { AppLog.w(TAG, "shortcuts not removed: ${it.javaClass.simpleName}") }
        AppLog.i(TAG, "cleared the session's notifications")
        AppLog.d(TAG, "notifications cleared count=${active.size}")
    }

    private fun summary(group: String) = NotificationCompat.Builder(context, NotifyChannels.MENTIONS)
        .setSmallIcon(R.drawable.ic_stat_semaphore)
        .setColor(context.getColor(R.color.brand_accent))
        .setContentTitle(NotifyText.APP)
        .setContentText(NotifyText.NEW_MESSAGE)
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        .setGroup(group)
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

        /**
         * Android posts and cancels a moment after it is asked to, so `activeNotifications` can lack
         * a new notification and still list a cancelled one. These two fill that gap, under [LOCK]:
         * when each conversation's last posted message was sent, and the ones cancelled since.
         */
        private val posted = HashMap<String, Long?>()
        private val gone = HashSet<String>()

        /** A conversation's notification keeps its last few messages. */
        const val HISTORY = 6

        /**
         * The messages sent after [readUpToMs]: a message with no known sent time goes, as does one
         * sent at [readUpToMs] itself. Null: none stay.
         */
        fun sentAfter(
            messages: List<NotificationCompat.MessagingStyle.Message>,
            readUpToMs: Long?,
        ): List<NotificationCompat.MessagingStyle.Message> {
            if (readUpToMs == null) return emptyList()
            return messages.filter {
                it.extras.containsKey(TapExtras.SENT_AT) && it.extras.getLong(TapExtras.SENT_AT) > readUpToMs
            }
        }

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
         * The ten channels (API 26+ always has them): the message ones by [MessageChannels], the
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
                    NotificationChannel(NotifyChannels.UPLOADS, context.getString(R.string.channel_uploads), NotificationManager.IMPORTANCE_LOW).apply {
                        description = context.getString(R.string.channel_uploads_description)
                        setShowBadge(false)
                    },
                    NotificationChannel(NotifyChannels.DOWNLOADS, context.getString(R.string.channel_downloads), NotificationManager.IMPORTANCE_LOW).apply {
                        description = context.getString(R.string.channel_downloads_description)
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
                    // No sound ever; vibration is the system's to drop by the ringer mode.
                    NotificationChannel(
                        NotifyChannels.FRIEND_REQUESTS,
                        context.getString(R.string.channel_friend_requests),
                        NotificationManager.IMPORTANCE_DEFAULT,
                    ).apply {
                        description = context.getString(R.string.channel_friend_requests_description)
                        setSound(null, null)
                        enableVibration(true)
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

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.text.BidiFormatter
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.SessionState
import app.semaphorechat.android.telecom.Answering
import app.semaphorechat.android.telecom.TelecomRuntime
import uniffi.semaphore_mobile.declinePushedCall

/** A [Ring] in an Intent's extras (the call notification's actions and the full-screen screen). */
object RingExtras {
    private const val DM = "ring.dm"
    private const val NAME = "ring.name"
    private const val CALLER_ID = "ring.caller_id"
    private const val CALLER_NAME = "ring.caller_name"
    private const val GROUP = "ring.group"
    private const val STARTED = "ring.started"
    private const val EXPIRES = "ring.expires"
    private const val TOKEN = "ring.token"
    private const val AVATAR = "ring.avatar"
    private const val SERVER = "ring.server"

    fun put(intent: Intent, ring: Ring): Intent = intent.apply {
        putExtra(DM, ring.dmGroupId)
        putExtra(NAME, ring.name)
        putExtra(CALLER_ID, ring.callerId)
        putExtra(CALLER_NAME, ring.callerName)
        putExtra(GROUP, ring.isGroup)
        putExtra(STARTED, ring.startedAtMs)
        putExtra(EXPIRES, ring.expiresAtMs)
        ring.declineToken?.let { putExtra(TOKEN, it) }
        ring.callerAvatarFileId?.let { putExtra(AVATAR, it) }
        ring.server?.let { putExtra(SERVER, it) }
    }

    fun of(extras: Bundle?): Ring? {
        extras ?: return null
        val dm = extras.getString(DM)?.takeIf { it.isNotEmpty() } ?: return null
        return Ring(
            dmGroupId = dm,
            name = extras.getString(NAME).orEmpty(),
            callerId = extras.getString(CALLER_ID).orEmpty(),
            callerName = extras.getString(CALLER_NAME).orEmpty(),
            isGroup = extras.getBoolean(GROUP),
            startedAtMs = extras.getLong(STARTED),
            expiresAtMs = extras.getLong(EXPIRES),
            declineToken = extras.getString(TOKEN),
            callerAvatarFileId = extras.getString(AVATAR),
            server = extras.getString(SERVER)?.takeIf(Servers.ID::matches),
        )
    }

    /** [of], with the legacy server for extras an older build wrote. */
    fun of(context: Context, extras: Bundle?): Ring? =
        of(extras)?.let { ring -> if (ring.server != null) ring else ring.copy(server = Servers.byId(context, null)?.id) }
}

/** The ring's words: "Alice is calling", with the name isolated so a right-to-left one can't reorder it. */
object RingText {
    fun title(ring: Ring): String = "${BidiFormatter.getInstance().unicodeWrap(ring.name.ifBlank { "Someone" })} is calling"

    fun body(ring: Ring): String = if (ring.isGroup) "Incoming group call" else "Incoming voice call"

    /** The missed call's line: what it was. */
    const val MISSED_BODY = "Voice call"

    fun missedTitle(callerName: String): String =
        "Missed call from ${BidiFormatter.getInstance().unicodeWrap(callerName.ifBlank { "someone" })}"
}

/**
 * The incoming call's notification: `CallStyle.forIncomingCall` with Answer and Decline, the
 * full-screen ring screen ([IncomingCallActivity]) for a locked or idle phone, and the ring itself:
 * the [NotifyChannels.INCOMING_CALLS] channel's ringtone, looping (`FLAG_INSISTENT`) until the
 * notification goes. No foreground service: a call-style notification is allowed with a
 * full-screen intent. While another call is up it goes to [NotifyChannels.CALL_WAITING] instead (a
 * short buzz, no ringtone).
 *
 * - Answer goes through [CallIntentActivity] (not exported) to [MainActivity], which asks for the
 *   microphone if it must and joins; from the lock screen the system asks to unlock first, as
 *   that activity doesn't show over it.
 * - Decline is a broadcast to [CallActionReceiver]: it works without opening the app.
 * - It times out at the ring's end, and is ongoing (Decline is the way to dismiss it).
 *
 * The lock screen shows who is calling, as Discord does.
 */
object IncomingCallNotification {
    private const val TAG = "SemaphoreRing"
    private const val EXTRA_SHOWS = "app.semaphorechat.android.ring.shows"
    private const val CALL_TEMPLATE = "android.app.Notification\$CallStyle"

    const val ACTION_ANSWER = "app.semaphorechat.android.ANSWER_CALL"
    const val ACTION_SHOW = "app.semaphorechat.android.SHOW_CALL"

    fun tag(dmGroupId: String, server: String? = null) = Servers.tag(server, "call:$dmGroupId")

    fun missedTag(dmGroupId: String, server: String? = null) = Servers.tag(server, "$MISSED_TAG_PREFIX$dmGroupId")

    const val MISSED_TAG_PREFIX = "missed-call:"

    private fun uri(kind: String, dmGroupId: String, server: String?): Uri =
        Uri.Builder().scheme("semaphore-call").authority(kind)
            .apply { server?.let(::appendPath) }
            .appendPath(dmGroupId).build()

    /** Answer: [CallIntentActivity] hands it to the app, which joins the call (the mic dialog needs an activity). */
    fun answerIntent(context: Context, ring: Ring): Intent =
        RingExtras.put(Intent(context, CallIntentActivity::class.java), ring)
            .setAction(ACTION_ANSWER)
            .setData(uri("answer", ring.dmGroupId, ring.server))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)

    /** A tap on the notification: the DM, with the ring in the app. */
    fun showIntent(context: Context, ring: Ring): Intent =
        RingExtras.put(Intent(context, CallIntentActivity::class.java), ring)
            .setAction(ACTION_SHOW)
            .setData(uri("show", ring.dmGroupId, ring.server))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)

    fun declineIntent(context: Context, ring: Ring): Intent =
        Intent(context, CallActionReceiver::class.java)
            .setAction(CallActionReceiver.ACTION_DECLINE)
            .setData(uri("decline", ring.dmGroupId, ring.server))
            .putExtra(CallActionReceiver.EXTRA_DM, ring.dmGroupId)
            .apply { ring.declineToken?.let { putExtra(CallActionReceiver.EXTRA_TOKEN, it) } }
            .apply { ring.server?.let { putExtra(CallActionReceiver.EXTRA_SERVER, it) } }

    fun build(context: Context, ring: Ring, remainingMs: Long, inCall: Boolean, callStyle: Boolean = true): Notification {
        AndroidNotifier.createChannels(context)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val code = ring.key.hashCode()
        val answer = PendingIntent.getActivity(context, code, answerIntent(context, ring), flags)
        val decline = PendingIntent.getBroadcast(context, code, declineIntent(context, ring), flags)
        val open = PendingIntent.getActivity(context, code, showIntent(context, ring), flags)
        val fullScreen = PendingIntent.getActivity(
            context,
            code,
            RingExtras.put(Intent(context, IncomingCallActivity::class.java), ring)
                .setData(uri("ring", ring.dmGroupId, ring.server))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_USER_ACTION),
            flags,
        )
        val title = RingText.title(ring)
        val caller = Person.Builder().setName(BidiFormatter.getInstance().unicodeWrap(ring.name.ifBlank { "Someone" }))
            .setImportant(true).build()
        val builder = NotificationCompat.Builder(context, if (inCall) NotifyChannels.CALL_WAITING else NotifyChannels.INCOMING_CALLS)
            .setSmallIcon(android.R.drawable.stat_sys_phone_call)
            .setContentTitle(title)
            .setContentText(RingText.body(ring))
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setAutoCancel(false)
            .setContentIntent(open)
            .setFullScreenIntent(fullScreen, true)
            .addPerson(caller)
        if (remainingMs > 0) builder.setTimeoutAfter(remainingMs)
        if (callStyle) {
            builder.setStyle(NotificationCompat.CallStyle.forIncomingCall(caller, decline, answer))
        } else {
            // The plain fallback: the same two actions, as buttons.
            builder.addAction(NotificationCompat.Action.Builder(0, "Decline", decline).build())
            builder.addAction(NotificationCompat.Action.Builder(0, "Answer", answer).build())
        }
        builder.addExtras(Bundle().apply { putString(EXTRA_SHOWS, shows(ring)) })
        return builder.build().apply {
            // The ring loops until the notification goes (answered, declined, cancelled, timed out).
            if (!inCall) this.flags = this.flags or Notification.FLAG_INSISTENT
        }
    }

    /** What a ring's notification draws, and which call it is. */
    private fun shows(ring: Ring) = "${ring.startedAtMs} ${ring.isGroup} ${ring.name}"

    /** The start of the call a push or a posted ring holds for this DM, or `null` with none. */
    fun shownStartMs(context: Context, dmGroupId: String, server: String? = null): Long? {
        val posted = context.getSystemService(NotificationManager::class.java)?.activeNotifications
            ?.firstOrNull { it.tag == tag(dmGroupId, server) && it.id == 0 }
            ?.notification?.extras?.getString(EXTRA_SHOWS)?.substringBefore(' ')?.toLongOrNull()
        val held = LastPushedRing.held(dmGroupId, server)?.startedAtMs
        return listOfNotNull(posted, held).maxOrNull()
    }

    /** The start of the ring shown or held for each [Ring.key], as this process knows it: asks no service. */
    private val shownStarts = ConcurrentHashMap<String, Long>()

    fun knownStartMs(dmGroupId: String, server: String? = null): Long? {
        val held = LastPushedRing.held(dmGroupId, server)?.startedAtMs
        return listOfNotNull(shownStarts[ringKey(server, dmGroupId)], held).maxOrNull()
    }

    /**
     * Posts the ring. A call-style notification the system refuses (it wants a foreground service
     * or a usable full-screen intent) falls back to the same notification without the style, so
     * the ring never goes missing; the log says which was posted.
     */
    @Synchronized
    fun show(context: Context, ring: Ring, remainingMs: Long, inCall: Boolean) {
        // A ring that is over never posts: the notification would loop with no timeout.
        if (remainingMs <= 0) {
            AppLog.i(TAG, "not ringing: the ring is over")
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled()) {
            AppLog.i(TAG, "not ringing: notifications are off")
            return
        }
        val fullScreen = NotificationManagerCompat.from(context).canUseFullScreenIntent()
        // Before the post: the full-screen ring can open the moment it is posted, and it closes
        // itself when its ring is not in [ActiveRings].
        ActiveRings.shown(ring.key)
        shownStarts[ring.key] = ring.startedAtMs
        val tag = tag(ring.dmGroupId, ring.server)
        val channel = if (inCall) NotifyChannels.CALL_WAITING else NotifyChannels.INCOMING_CALLS
        try {
            // Built either way: that refreshes what Answer and Decline carry.
            val notification = build(context, ring, remainingMs, inCall)
            // Posting a ring again, even unchanged, stops its sound (FLAG_ONLY_ALERT_ONCE).
            if (manager.activeNotifications.any {
                    it.tag == tag && it.id == 0 && it.notification.channelId == channel &&
                        it.notification.extras.getString(EXTRA_SHOWS) == shows(ring)
                }
            ) {
                AppLog.d(TAG, "incoming call notification already shown dm=${ring.dmGroupId} channel=$channel id=0")
                return
            }
            manager.notify(tag, 0, notification)
            AppLog.i(TAG, "ringing (call style, full-screen ${if (fullScreen) "allowed" else "denied"})")
            AppLog.d(TAG, "incoming call notification shown dm=${ring.dmGroupId} channel=$channel id=0")
        } catch (refused: IllegalArgumentException) {
            AppLog.w(TAG, "call style refused (${refused.javaClass.simpleName}); ringing as a plain notification")
            val plain = runCatching { manager.notify(tag, 0, build(context, ring, remainingMs, inCall, callStyle = false)) }
            if (plain.isFailure) ActiveRings.gone(ring.key)
            else AppLog.d(TAG, "incoming call notification shown dm=${ring.dmGroupId} channel=$channel id=0 style=plain")
        } catch (refused: SecurityException) {
            AppLog.w(TAG, "not ringing: ${refused.javaClass.simpleName}")
            ActiveRings.gone(ring.key)
        }
    }

    fun withdraw(context: Context, dmGroupId: String, server: String? = null): Unit =
        withdraw(context, dmGroupId, server) { true }

    /**
     * [withdraw] for a ring declined when [knownStartMs] was [declinedStartMs], and run later: a
     * newer ring of the same DM, shown meanwhile, stays.
     */
    fun withdrawDeclined(context: Context, dmGroupId: String, declinedStartMs: Long?, server: String? = null): Unit =
        withdraw(context, dmGroupId, server) {
            val now = knownStartMs(dmGroupId, server)
            now == null || (declinedStartMs != null && now <= declinedStartMs)
        }

    private fun withdraw(context: Context, dmGroupId: String, server: String?, wanted: () -> Boolean) {
        val manager = context.getSystemService(NotificationManager::class.java)
        // With [show], so none is posted between the check and the cancel.
        synchronized(this) {
            if (wanted()) cancelRing(context, manager, dmGroupId, server)
        }
    }

    private fun cancelRing(context: Context, manager: NotificationManager?, dmGroupId: String, server: String?) {
        val tag = tag(dmGroupId, server)
        val channel = manager?.activeNotifications?.firstOrNull { it.tag == tag && it.id == 0 }?.notification?.channelId ?: "unknown"
        manager?.cancel(tag, 0)
        // A ring an older build posted named no server.
        if (server != null && Servers.isLegacy(context, server)) manager?.cancel(tag(dmGroupId), 0)
        AppLog.d(TAG, "incoming call notification cancelled dm=$dmGroupId channel=$channel id=0")
        ActiveRings.gone(ringKey(server, dmGroupId))
        LastPushedRing.clear(dmGroupId, server)
        shownStarts.remove(ringKey(server, dmGroupId))
    }

    fun answeringTag(dmGroupId: String, server: String? = null) = Servers.tag(server, "answering:$dmGroupId")

    /** The full-screen call screen for a system answer: what it draws is [app.semaphorechat.android.telecom.Answers]. */
    fun answeringIntent(context: Context, ring: Ring): Intent =
        RingExtras.put(Intent(context, IncomingCallActivity::class.java), ring)
            .setData(uri("answering", ring.dmGroupId, ring.server))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_USER_ACTION)

    /** [NotifyChannels.ANSWERING], made only where DM calls go through Telecom. Idempotent, as the other channels. */
    fun createAnsweringChannel(context: Context) {
        context.getSystemService(NotificationManager::class.java)?.createNotificationChannel(
            NotificationChannel(NotifyChannels.ANSWERING, context.getString(R.string.channel_call_answering), NotificationManager.IMPORTANCE_HIGH).apply {
                description = context.getString(R.string.channel_call_answering_description)
                setSound(null, null)
                enableVibration(false)
                setShowBadge(false)
                lockscreenVisibility = NotificationCompat.VISIBILITY_PUBLIC
            },
        )
    }

    /**
     * Whether a system answer could open its screen: notifications on, neither the calls' nor the
     * "Answering" channel turned off, and full-screen intents allowed. `notify` itself says nothing
     * when they are not. Asked before a ring goes to Telecom, and again before the screen is posted.
     */
    fun canShowAnswering(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        return manager.areNotificationsEnabled() &&
            NotificationManagerCompat.from(context).canUseFullScreenIntent() &&
            listOf(NotifyChannels.INCOMING_CALLS, NotifyChannels.ANSWERING).none {
                manager.getNotificationChannel(it)?.importance == NotificationManager.IMPORTANCE_NONE
            }
    }

    /**
     * The "Answering" notification: its full-screen intent opens [IncomingCallActivity], which the
     * system starts over the lock screen with the screen off. On its own high-importance channel
     * ([NotifyChannels.ANSWERING], no sound, no vibration: the ring is over) and not silenced with
     * `setSilent`, which would put it in the silent group whose alert behaviour makes SystemUI
     * refuse the full-screen intent (`NO_FSI_SUPPRESSIVE_GROUP_ALERT_BEHAVIOR`, seen on the
     * emulator). On an unlocked phone in another app it is a heads-up to tap.
     */
    fun answeringNotification(context: Context, ring: Ring): Notification {
        createAnsweringChannel(context)
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val screen = PendingIntent.getActivity(context, ring.key.hashCode(), answeringIntent(context, ring), flags)
        return NotificationCompat.Builder(context, NotifyChannels.ANSWERING)
            .setSmallIcon(android.R.drawable.stat_sys_phone_call)
            .setContentTitle(RingText.title(ring))
            .setContentText("Answering")
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .setTimeoutAfter(Answering.SCREEN_WAIT_MS)
            .setContentIntent(screen)
            .setFullScreenIntent(screen, true)
            .build()
    }

    /** Posts [answeringNotification], afresh so its full-screen intent runs. False when it could not show. */
    fun showAnswering(context: Context, ring: Ring): Boolean {
        if (!canShowAnswering(context)) {
            AppLog.w(TAG, "answering screen not posted: blocked in the phone's settings")
            return false
        }
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        return try {
            manager.cancel(answeringTag(ring.dmGroupId, ring.server), 0)
            manager.notify(answeringTag(ring.dmGroupId, ring.server), 0, answeringNotification(context, ring))
            AppLog.i(TAG, "answering screen posted")
            true
        } catch (refused: SecurityException) {
            AppLog.w(TAG, "answering screen not posted: ${refused.javaClass.simpleName}")
            false
        }
    }

    fun withdrawAnswering(context: Context, dmGroupId: String, server: String? = null) {
        context.getSystemService(NotificationManager::class.java)?.cancel(answeringTag(dmGroupId, server), 0)
    }

    /** Whether the posted ring is the call-style one (the device test reads it). */
    fun isCallStyle(notification: Notification): Boolean =
        notification.extras.getString(Notification.EXTRA_TEMPLATE) == CALL_TEMPLATE

    /** "Missed call from Alice" after a call that ended without this user; a tap opens the DM. */
    fun showMissed(context: Context, dmGroupId: String, callerName: String, server: String? = null) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled()) return
        AndroidNotifier.createChannels(context)
        val link = MessageLink(null, Conversation.DirectMessage(dmGroupId), null)
        val tap = PendingIntent.getActivity(
            context,
            ringKey(server, dmGroupId).hashCode(),
            TapExtras.put(
                Intent(context, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                    .setData(uri("missed", dmGroupId, server)),
                TapExtras.of(link, null, server),
            ),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val missed = NotificationCompat.Builder(context, NotifyChannels.DIRECT_MESSAGES)
            .setSmallIcon(android.R.drawable.stat_notify_missed_call)
            .setContentTitle(RingText.missedTitle(callerName))
            .setContentText(RingText.MISSED_BODY)
            .setCategory(NotificationCompat.CATEGORY_MISSED_CALL)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setAutoCancel(true)
            .setContentIntent(tap)
            .build()
        runCatching { manager.notify(missedTag(dmGroupId, server), 0, missed) }
            .onSuccess { AppLog.d(TAG, "notification posted channel=${NotifyChannels.DIRECT_MESSAGES} id=0 dm=$dmGroupId") }
    }
}

/** How a decline reaches the server (see [RingDecline]). */
enum class DeclinePlan { Core, Token, LocalOnly }

/**
 * Picks the way a decline is told to the server: through core when a signed-in session holds this
 * very ring, else with the push's decline token when there is one and a server to send it to, else
 * not at all (the ring only stops here).
 */
fun declinePlan(coreSignedIn: Boolean, coreRingDm: String?, dm: String, token: String?, server: String?): DeclinePlan = when {
    coreSignedIn && coreRingDm == dm -> DeclinePlan.Core
    token == null || server == null -> DeclinePlan.LocalOnly
    else -> DeclinePlan.Token
}

/**
 * Declines a ring: the ring's notification goes, then the server hears of it, so a 1:1 caller's
 * call ends and this account's other devices stop ringing. Through core's decline when a session
 * is running, else with the push's decline token (no session needed: `decline_pushed_call`). A
 * socket ring in a process that has since died has neither, and only stops here. The notification
 * action, the full-screen ring, the in-app prompt and Telecom's own Decline all end here.
 */
object RingDecline {
    private const val TAG = "SemaphoreRing"

    /** Inside a broadcast's time (10 s in the foreground): the request has 8. */
    private const val DECLINE_TIMEOUT_MS = 8_000L

    /** Where a decline token of a ring from [server] goes: that server, or nowhere. */
    internal fun declineAddress(context: Context, server: String?): String? {
        val ref = Servers.byId(context, server)
        if (ref == null && server != null) return null
        return PrefsPushStore(context, ref?.instance ?: INSTANCE_DEFAULT).owner?.server
    }

    /**
     * The notification goes beside the decline: Telecom's controller declines on its own line,
     * which must not wait for the notification service ([Answering.answer]).
     */
    suspend fun decline(context: Context, dm: String, token: String?, server: String? = null): Unit = coroutineScope {
        // Read now: by the time the withdraw runs, this DM may be ringing again.
        val declined = IncomingCallNotification.knownStartMs(dm, server)
        launch(Dispatchers.IO) { IncomingCallNotification.withdrawDeclined(context, dm, declined, server) }
        val session = SemaphoreHost.server(server)
        val core = session?.host?.core()
        val address = declineAddress(context, server)
        // Core's own ring for this DM: its decline tells the server with the session. A ring core
        // doesn't hold (it came by push to a session that wasn't signed in yet) takes the token.
        val plan = declinePlan(
            coreSignedIn = core != null && core.session() is SessionState.SignedIn,
            coreRingDm = core?.incomingCall()?.dmGroupId,
            dm = dm,
            token = token,
            server = address,
        )
        when (plan) {
            DeclinePlan.Core -> {
                core!!.declineIncomingCall()
                RingTokens.put(dm, null, server)
                AppLog.i(TAG, "declined through core")
            }
            DeclinePlan.LocalOnly -> AppLog.i(TAG, "declined here only: no session and no decline token")
            DeclinePlan.Token -> {
                val result = withTimeoutOrNull(DECLINE_TIMEOUT_MS) {
                    runCatching { declinePushedCall(address!!, token!!, SemaphoreHost.userAgent(context)) }
                }
                when {
                    result == null -> AppLog.w(TAG, "the decline timed out")
                    result.isFailure -> AppLog.w(TAG, "the decline failed: ${result.exceptionOrNull()?.javaClass?.simpleName}")
                    else -> AppLog.i(TAG, "declined with the push token")
                }
                RingTokens.put(dm, null, server)
            }
        }
    }
}

/**
 * The call notification's Decline, without opening the app. The ring stops at once; then the
 * server hears of it ([RingDecline]), through Telecom's controller when it holds the call, so the
 * system's call is rejected with it.
 */
class CallActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_DECLINE) return
        val dm = intent.getStringExtra(EXTRA_DM) ?: return
        AppLog.d(TAG, "notification action invoked kind=decline dm=$dm")
        // None from a notification an older build posted: the legacy server's.
        val server = intent.getStringExtra(EXTRA_SERVER) ?: Servers.byId(context, null)?.id
        val token = intent.getStringExtra(EXTRA_TOKEN) ?: RingTokens.get(dm, server)
        IncomingCallNotification.withdraw(context, dm, server)
        // Null only where a test calls onReceive directly, with no broadcast behind it.
        val pending: PendingResult? = goAsync()
        CoroutineScope(Dispatchers.Default).launch {
            try {
                // Telecom's controller is one session's; another server's ring isn't its to decline.
                val telecom = TelecomRuntime.controller?.takeIf { TelecomRuntime.holds(server) }
                if (telecom != null) {
                    telecom.decline(dm, token).join()
                } else {
                    RingDecline.decline(context.applicationContext, dm, token, server)
                }
            } catch (failed: Exception) {
                // The ring is down already; a failure here must not take the process with it.
                AppLog.w(TAG, "the decline failed: ${failed.javaClass.simpleName}")
            } finally {
                pending?.finish()
            }
        }
    }

    companion object {
        private const val TAG = "SemaphoreRing"
        const val ACTION_DECLINE = "app.semaphorechat.android.DECLINE_CALL"
        const val EXTRA_DM = "dm"
        const val EXTRA_TOKEN = "token"
        const val EXTRA_SERVER = "server"
    }
}

// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import app.semaphorechat.android.screens.DistributorOption
import app.semaphorechat.android.screens.PushHelpText
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState

/**
 * The test push's arrival, process-wide: [SemaphorePushService] records it, the troubleshooter
 * waits for one newer than its request. The push service runs in the app's process, so memory is
 * enough.
 */
object PushTestProbe {
    private val last = MutableStateFlow(0L)

    fun arrived(atMs: Long = System.currentTimeMillis()) {
        last.value = atMs
    }

    suspend fun await(sinceMs: Long, timeoutMs: Long): Boolean =
        withTimeoutOrNull(timeoutMs) { last.first { it >= sinceMs } } != null
}

/**
 * The test notification, on the channel a mention uses (so the user's own settings for it are
 * what is tested). One at a time: a newer test replaces it.
 */
object TestNotification {
    const val TAG = "push-test"

    /** Posts it; whether the system will show it (notifications and the channel allowed). */
    fun post(context: Context, title: String = PushHelpText.TEST_NOTIFICATION_TITLE, body: String = PushHelpText.TEST_NOTIFICATION_BODY): Boolean {
        AndroidNotifier.createChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        if (!manager.areNotificationsEnabled()) return false
        val channel = manager.getNotificationChannel(NotifyChannels.MENTIONS)
        if (channel != null && channel.importance == NotificationManager.IMPORTANCE_NONE) return false
        val tap = PendingIntent.getActivity(
            context,
            TAG.hashCode(),
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val built = NotificationCompat.Builder(context, NotifyChannels.MENTIONS)
            .setSmallIcon(android.R.drawable.stat_notify_chat)
            .setContentTitle(title)
            .setContentText(body)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setAutoCancel(true)
            .setContentIntent(tap)
            .build()
        return try {
            manager.notify(TAG, 0, built)
            true
        } catch (refused: SecurityException) {
            Log.w("SemaphorePush", "not posting the test: ${refused.javaClass.simpleName}")
            false
        }
    }
}

/** The message channels the troubleshooter checks, by id and the name the system shows. */
private val MESSAGE_CHANNELS = listOf(
    NotifyChannels.DIRECT_MESSAGES to "Direct messages",
    NotifyChannels.MENTIONS to "Mentions and replies",
    NotifyChannels.CHANNEL_MESSAGES to "Channel messages",
)

/** Reads [PushFacts] from the device, the push store and the server. */
object AndroidPushFacts {
    suspend fun read(context: Context, activity: Activity?): PushFacts = withContext(Dispatchers.IO) {
        val app = context.applicationContext
        AndroidNotifier.createChannels(app)
        val manager = app.getSystemService(NotificationManager::class.java)
        val allowed = manager?.areNotificationsEnabled() == true
        val session = SemaphoreHost.current()
        val core = session?.host?.core()
        val signedIn = core?.session() is SessionState.SignedIn
        val server = session?.model?.server
        val distributor = UnifiedPushDistributor(app)
        val installed = runCatching { distributor.installed() }.getOrDefault(emptyList())
            .map { DistributorOption(it, appLabel(app, it)) }
        val saved = runCatching { distributor.saved() }.getOrNull()?.takeIf { pkg -> installed.any { it.packageName == pkg } }
        val pushEnabled = if (core == null || !signedIn) {
            null
        } else {
            try {
                core.pushVapidKey() != null
            } catch (failed: Exception) {
                // A 404 or an empty key is "no push"; no answer at all is "couldn't ask".
                if (httpStatus(failed) != null) false else null
            }
        }
        PushFacts(
            signedIn = signedIn,
            notificationsAllowed = allowed,
            canAskPermission = canAskPermission(app, activity),
            channels = MESSAGE_CHANNELS.map { (id, name) ->
                val channel = manager?.getNotificationChannel(id)
                ChannelState(id, name, channel == null || channel.importance != NotificationManager.IMPORTANCE_NONE)
            },
            ignoringBatteryOptimizations = app.getSystemService(PowerManager::class.java)
                ?.isIgnoringBatteryOptimizations(app.packageName) != false,
            installed = installed,
            saved = saved,
            pushEnabled = pushEnabled,
            accepted = server != null && PrefsPushStore(app).acceptedFor(server),
        )
    }

    /** A distributor's app name ("ntfy"), or its package when it has none we can see. */
    fun appLabel(context: Context, packageName: String): String = runCatching {
        val pm = context.packageManager
        pm.getApplicationLabel(pm.getApplicationInfo(packageName, 0)).toString()
    }.getOrNull()?.takeIf { it.isNotBlank() } ?: packageName

    /**
     * Whether the system prompt can still be shown: API 33+, not granted, and either never asked
     * or refused once (the rationale case). After a second refusal only the settings can fix it.
     */
    private fun canAskPermission(context: Context, activity: Activity?): Boolean {
        if (Build.VERSION.SDK_INT < 33) return false
        if (context.checkSelfPermission(NotificationPermission.PERMISSION) == PackageManager.PERMISSION_GRANTED) return false
        val asked = context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .getBoolean(NotificationPermission.ASKED, false)
        return !asked || activity?.shouldShowRequestPermissionRationale(NotificationPermission.PERMISSION) == true
    }
}

/** [PushTester] over core and the device. */
class AndroidPushTester(private val context: Context, private val core: SemaphoreCore) : PushTester {
    override suspend fun sendTest(): Int = core.pushTest().sent.toInt()

    override suspend fun awaitArrival(sinceMs: Long, timeoutMs: Long): Boolean = PushTestProbe.await(sinceMs, timeoutMs)

    override fun postLocal(): Boolean = TestNotification.post(context)

    override fun nowMs(): Long = System.currentTimeMillis()
}

/** The system screens the fixes open. Each falls back to the app's details page. */
object PushIntents {
    fun appNotificationSettings(context: Context): Intent =
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)

    fun channelSettings(context: Context, channelId: String): Intent =
        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            .putExtra(Settings.EXTRA_CHANNEL_ID, channelId)

    /**
     * The system dialog that exempts this app from battery optimisation
     * (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`: the app ships outside the stores, so no store
     * policy limits it). [openBattery] falls back to the list when a phone has no such dialog.
     */
    fun batteryDialog(context: Context): Intent =
        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", context.packageName, null))

    fun batteryList(): Intent = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)

    fun openBattery(context: Context) {
        try {
            context.startActivity(batteryDialog(context))
        } catch (missing: ActivityNotFoundException) {
            open(context, batteryList())
        }
    }

    fun appDetails(context: Context): Intent =
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))

    /** "Get ntfy": F-Droid if installed, any store, or F-Droid's web page. */
    fun store(context: Context): Intent {
        val pm = context.packageManager
        val installed = { pkg: String -> runCatching { pm.getPackageInfo(pkg, 0) }.isSuccess }
        val market = Intent(Intent.ACTION_VIEW, Uri.parse(NTFY_MARKET_URI))
        val anyStore = pm.queryIntentActivities(market, 0).isNotEmpty()
        return when (val target = storeTarget(installed, anyStore)) {
            is StoreTarget.App -> Intent(Intent.ACTION_VIEW, Uri.parse(target.uri)).setPackage(target.packageName)
            is StoreTarget.AnyStore -> Intent(Intent.ACTION_VIEW, Uri.parse(target.uri))
            is StoreTarget.Web -> Intent(Intent.ACTION_VIEW, Uri.parse(target.url))
        }
    }

    /** Starts [intent], or the app's details page when nothing handles it. */
    fun open(context: Context, intent: Intent) {
        val flagged = if (context is Activity) intent else intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(flagged)
        } catch (missing: ActivityNotFoundException) {
            Log.i("SemaphorePush", "no screen for ${intent.action}: the app's details instead")
            runCatching { context.startActivity(appDetails(context).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
        }
    }

    /** The store, then the web page if the store went away between the query and the start. */
    fun openStore(context: Context) {
        try {
            context.startActivity(store(context))
        } catch (missing: ActivityNotFoundException) {
            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(NTFY_FDROID_URL))) }
        }
    }
}

/** Chooses [packageName] as the distributor: the old registration goes, then registration runs. */
internal fun chooseDistributor(context: Context, packageName: String) {
    val app = context.applicationContext
    val previous = runCatching { UnifiedPush.getSavedDistributor(app) }.getOrNull()
    if (previous == packageName) {
        PushController.refresh(context)
        return
    }
    if (previous != null) runCatching { UnifiedPush.unregister(app, INSTANCE_DEFAULT) }
    UnifiedPush.saveDistributor(app, packageName)
    PushController.registerAgain(context)
}

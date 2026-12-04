// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.BackgroundReason
import app.semaphorechat.android.screens.CheckFix
import app.semaphorechat.android.screens.CheckStatus
import app.semaphorechat.android.screens.DeliveryStatus
import app.semaphorechat.android.screens.DistributorOption
import app.semaphorechat.android.screens.PushCheck
import app.semaphorechat.android.screens.PushCheckId
import app.semaphorechat.android.screens.PushHelpText
import app.semaphorechat.android.screens.SetupStage
import uniffi.semaphore.CoreException

/** A message channel of the app's and whether the system lets it show anything. */
data class ChannelState(val id: String, val name: String, val enabled: Boolean)

/**
 * Everything the notification status, the setup guide and the troubleshooter read, at one moment.
 * Pure data, so every screen's answer is a JVM test, and the status is [PushMode.decide]'s own.
 */
data class PushFacts(
    val signedIn: Boolean = true,
    /** `NotificationManager.areNotificationsEnabled()`: the permission and the app's switch. */
    val notificationsAllowed: Boolean = true,
    /** The system's permission prompt may still be shown (API 33+, not refused for good). */
    val canAskPermission: Boolean = false,
    /** The message channels (DMs, mentions, channel messages). */
    val channels: List<ChannelState> = emptyList(),
    /** `PowerManager.isIgnoringBatteryOptimizations` for this app. */
    val ignoringBatteryOptimizations: Boolean = true,
    val installed: List<DistributorOption> = emptyList(),
    /** The saved distributor's package, if it is still installed. */
    val saved: String? = null,
    /** The server has a VAPID key; null when the server could not be asked. */
    val pushEnabled: Boolean? = true,
    /** The server accepted this phone's subscription. */
    val accepted: Boolean = false,
) {
    val mode: PushMode
        get() = PushMode.decide(
            signedIn = signedIn,
            notificationsAllowed = notificationsAllowed,
            savedDistributorInstalled = saved != null,
            anyDistributorInstalled = installed.isNotEmpty(),
            registrationAccepted = accepted,
            pushEnabled = pushEnabled == true,
        )

    /** The saved distributor's name, or its package when it has no label. */
    val savedLabel: String?
        get() = saved?.let { pkg -> installed.firstOrNull { it.packageName == pkg }?.label ?: pkg }
}

/** What the test notification did. */
sealed interface TestOutcome {
    /** Sent, waiting up to [PUSH_TEST_WAIT_MS] for it. */
    data object Waiting : TestOutcome

    /** It came back through the distributor. */
    data object Received : TestOutcome

    /** The server sent it, and nothing came within the wait. */
    data object NotArrived : TestOutcome

    /** `sent == 0`: the server has no subscription for this user. */
    data object NoSubscription : TestOutcome

    /** 429: the server allows 3 a minute. */
    data object Throttled : TestOutcome

    /** 404: push is not configured on the server. */
    data object NotConfigured : TestOutcome

    data class Failed(val reason: String) : TestOutcome

    /** Background connection: a local notification was posted on the same channel. */
    data object LocalShown : TestOutcome

    /** Background connection: the local notification could not be posted. */
    data object LocalBlocked : TestOutcome
}

/** The most the troubleshooter waits for the test push to arrive. */
const val PUSH_TEST_WAIT_MS = 30_000L

/** The status at the top of Settings > Notifications, from the same decision that applies it. */
fun deliveryStatus(facts: PushFacts): DeliveryStatus = when (facts.mode) {
    PushMode.Off -> DeliveryStatus.Off
    PushMode.Push -> DeliveryStatus.Push(facts.savedLabel ?: "")
    PushMode.Socket -> DeliveryStatus.Background(
        when {
            facts.pushEnabled == false -> BackgroundReason.NoServerPush
            facts.installed.isEmpty() -> BackgroundReason.NoDistributor
            facts.saved == null && facts.installed.size > 1 -> BackgroundReason.ChooseDistributor
            else -> BackgroundReason.NotFinished
        },
    )
}

/** Where the setup guide is, from the same facts. */
fun setupStage(facts: PushFacts): SetupStage = when {
    facts.pushEnabled == false -> SetupStage.NoServerPush
    facts.installed.isEmpty() -> SetupStage.Install
    facts.mode == PushMode.Push -> SetupStage.Done(facts.savedLabel ?: "")
    facts.installed.size > 1 && facts.saved == null -> SetupStage.Choose(facts.installed, null)
    facts.installed.size > 1 && !facts.accepted -> SetupStage.Choose(facts.installed, facts.saved)
    else -> SetupStage.Connecting(facts.savedLabel ?: facts.installed.first().label)
}

/**
 * The troubleshooter's checks, in order, from [facts] and the test's [test] outcome (null: not
 * run yet). A check whose inputs failed earlier is "Not run", with what it needs.
 */
fun pushChecks(facts: PushFacts, test: TestOutcome?): List<PushCheck> {
    val allowed = facts.notificationsAllowed
    val mode = facts.mode
    val permission = if (allowed) {
        PushCheck(PushCheckId.Permission, CheckStatus.Passed, PushHelpText.PERMISSION_OK)
    } else if (facts.canAskPermission) {
        PushCheck(PushCheckId.Permission, CheckStatus.Failed, PushHelpText.PERMISSION_ASK, CheckFix.RequestPermission)
    } else {
        PushCheck(PushCheckId.Permission, CheckStatus.Failed, PushHelpText.PERMISSION_SETTINGS, CheckFix.OpenAppSettings)
    }

    val off = facts.channels.filterNot { it.enabled }
    val channels = when {
        !allowed -> PushCheck(PushCheckId.Channels, CheckStatus.NotRun, PushHelpText.NEEDS_PERMISSION)
        facts.channels.isNotEmpty() && off.size == facts.channels.size ->
            PushCheck(PushCheckId.Channels, CheckStatus.Failed, PushHelpText.CHANNELS_ALL_OFF, CheckFix.OpenChannelSettings)
        off.isNotEmpty() ->
            PushCheck(PushCheckId.Channels, CheckStatus.Warning, PushHelpText.channelsSomeOff(off.map { it.name }), CheckFix.OpenChannelSettings)
        else -> PushCheck(PushCheckId.Channels, CheckStatus.Passed, PushHelpText.CHANNELS_OK)
    }

    // Only the background connection is at the mercy of the app's own battery optimisation; a
    // warning, never a failure: many phones keep a foreground service running regardless.
    val battery = when {
        mode != PushMode.Socket -> PushCheck(PushCheckId.Battery, CheckStatus.Passed, PushHelpText.BATTERY_NOT_NEEDED)
        facts.ignoringBatteryOptimizations -> PushCheck(PushCheckId.Battery, CheckStatus.Passed, PushHelpText.BATTERY_OK)
        else -> PushCheck(PushCheckId.Battery, CheckStatus.Warning, PushHelpText.BATTERY_ON, CheckFix.OpenBatterySettings)
    }

    val installed = if (facts.installed.isNotEmpty()) {
        PushCheck(PushCheckId.DistributorInstalled, CheckStatus.Passed, PushHelpText.installed(facts.installed.map { it.label }))
    } else {
        PushCheck(PushCheckId.DistributorInstalled, CheckStatus.Failed, PushHelpText.NONE_INSTALLED, CheckFix.OpenSetup)
    }

    val chosen = when {
        facts.installed.isEmpty() -> PushCheck(PushCheckId.DistributorChosen, CheckStatus.NotRun, PushHelpText.NEEDS_APP)
        facts.saved != null -> PushCheck(PushCheckId.DistributorChosen, CheckStatus.Passed, PushHelpText.chosen(facts.savedLabel ?: ""))
        else -> PushCheck(PushCheckId.DistributorChosen, CheckStatus.Failed, PushHelpText.NONE_CHOSEN, CheckFix.ChooseDistributor)
    }

    val server = when (facts.pushEnabled) {
        true -> PushCheck(PushCheckId.ServerPush, CheckStatus.Passed, PushHelpText.SERVER_PUSH_OK)
        false -> PushCheck(PushCheckId.ServerPush, CheckStatus.Failed, PushHelpText.SERVER_NO_PUSH)
        null -> PushCheck(PushCheckId.ServerPush, CheckStatus.Failed, PushHelpText.SERVER_UNREACHABLE)
    }

    val registered = when {
        facts.saved == null || facts.pushEnabled != true ->
            PushCheck(PushCheckId.Registered, CheckStatus.NotRun, PushHelpText.NEEDS_PUSH_SETUP)
        facts.accepted -> PushCheck(PushCheckId.Registered, CheckStatus.Passed, PushHelpText.REGISTERED)
        else -> PushCheck(PushCheckId.Registered, CheckStatus.Failed, PushHelpText.NOT_REGISTERED, CheckFix.RegisterAgain)
    }

    val testCheck = when {
        !allowed -> PushCheck(PushCheckId.Test, CheckStatus.NotRun, PushHelpText.NEEDS_PERMISSION)
        else -> testRow(test, facts)
    }
    return listOf(permission, channels, battery, installed, chosen, server, registered, testCheck)
}

private fun testRow(test: TestOutcome?, facts: PushFacts): PushCheck {
    val id = PushCheckId.Test
    return when (test) {
        null -> PushCheck(id, CheckStatus.NotRun, PushHelpText.TEST_IDLE, CheckFix.SendTest)
        TestOutcome.Waiting -> PushCheck(id, CheckStatus.Running, PushHelpText.TEST_WAITING)
        TestOutcome.Received -> PushCheck(id, CheckStatus.Passed, PushHelpText.testReceived(facts.savedLabel ?: "push"), CheckFix.SendTest)
        TestOutcome.LocalShown -> PushCheck(id, CheckStatus.Passed, PushHelpText.TEST_LOCAL, CheckFix.SendTest)
        TestOutcome.NotArrived -> PushCheck(id, CheckStatus.Failed, PushHelpText.TEST_NOT_ARRIVED, CheckFix.RegisterAgain)
        TestOutcome.NoSubscription -> PushCheck(id, CheckStatus.Failed, PushHelpText.TEST_NO_SUBSCRIPTION, CheckFix.RegisterAgain)
        TestOutcome.Throttled -> PushCheck(id, CheckStatus.Warning, PushHelpText.TEST_THROTTLED, CheckFix.SendTest)
        TestOutcome.NotConfigured -> PushCheck(id, CheckStatus.Failed, PushHelpText.SERVER_NO_PUSH)
        TestOutcome.LocalBlocked -> PushCheck(id, CheckStatus.Failed, PushHelpText.TEST_LOCAL_BLOCKED, CheckFix.SendTest)
        is TestOutcome.Failed -> PushCheck(id, CheckStatus.Failed, PushHelpText.testFailed(test.reason), CheckFix.SendTest)
    }
}

/** The calls the test notification makes, behind an interface so its flow is a JVM test. */
interface PushTester {
    /** `POST /api/push/test`: how many subscriptions the server sent it to. Throws on failure. */
    suspend fun sendTest(): Int

    /** Waits up to [timeoutMs] for a test push that arrived after [sinceMs]; whether one did. */
    suspend fun awaitArrival(sinceMs: Long, timeoutMs: Long): Boolean

    /** Posts the local test notification on the push's channel; whether the system shows it. */
    fun postLocal(): Boolean

    fun nowMs(): Long
}

/**
 * Runs the test for [mode]. Push: the server's test push, and the wait for it to come back through
 * the distributor. Background connection: `/push/test` cannot reach this phone (and would only
 * notify the user's other devices), so a local notification on the same channel checks the rest.
 */
suspend fun runPushTest(mode: PushMode, tester: PushTester): TestOutcome {
    if (mode != PushMode.Push) return if (tester.postLocal()) TestOutcome.LocalShown else TestOutcome.LocalBlocked
    val since = tester.nowMs()
    val sent = try {
        tester.sendTest()
    } catch (failed: Exception) {
        return when (httpStatus(failed)) {
            429 -> TestOutcome.Throttled
            404 -> TestOutcome.NotConfigured
            else -> {
                val message = (failed as? CoreException.Failed)?.failureMessage ?: failed.message
                TestOutcome.Failed(message?.substringAfter("): ")?.takeIf { it.isNotBlank() } ?: "network error")
            }
        }
    }
    if (sent == 0) return TestOutcome.NoSubscription
    return if (tester.awaitArrival(since, PUSH_TEST_WAIT_MS)) TestOutcome.Received else TestOutcome.NotArrived
}

/** Where "Get ntfy" goes: an installed F-Droid client, any app store, or the web page. */
sealed interface StoreTarget {
    data class App(val packageName: String, val uri: String) : StoreTarget
    data class AnyStore(val uri: String) : StoreTarget
    data class Web(val url: String) : StoreTarget
}

const val NTFY_PACKAGE = "io.heckel.ntfy"
const val NTFY_MARKET_URI = "market://details?id=$NTFY_PACKAGE"
const val NTFY_FDROID_URL = "https://f-droid.org/packages/$NTFY_PACKAGE/"

/** F-Droid's clients, in the order they are tried. */
val FDROID_PACKAGES = listOf("org.fdroid.fdroid", "org.fdroid.basic")

fun storeTarget(installed: (String) -> Boolean, anyMarketHandler: Boolean): StoreTarget =
    FDROID_PACKAGES.firstOrNull(installed)?.let { StoreTarget.App(it, NTFY_MARKET_URI) }
        ?: if (anyMarketHandler) StoreTarget.AnyStore(NTFY_MARKET_URI) else StoreTarget.Web(NTFY_FDROID_URL)

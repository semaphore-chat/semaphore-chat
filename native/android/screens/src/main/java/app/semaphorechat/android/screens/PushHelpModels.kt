// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * What delivers notifications now, as the top of Settings > Notifications says it (Element X's
 * "Troubleshoot notifications" shape): push through a distributor, the background connection and
 * why, or nothing at all.
 */
sealed interface DeliveryStatus {
    /** Push through [distributor], the distributor app's name ("ntfy"). */
    data class Push(val distributor: String) : DeliveryStatus

    /** The background connection (ConnectionService) delivers, for [reason]. */
    data class Background(val reason: BackgroundReason) : DeliveryStatus

    /** Notifications are off for this app in the system's settings. */
    data object Off : DeliveryStatus

    /** "Notifications on this phone" is off: no push and no background connection. */
    data object PhoneOff : DeliveryStatus
}

enum class BackgroundReason {
    /** No UnifiedPush distributor is installed. */
    NoDistributor,

    /** The server has no VAPID key: push is not configured there. */
    NoServerPush,

    /** Several distributors, and none chosen yet. */
    ChooseDistributor,

    /** A distributor is chosen but the server has not accepted this phone's subscription (yet). */
    NotFinished,
}

/** What the status card's button does. */
enum class DeliveryAction { SetUp, Choose, Troubleshoot, SystemSettings }

/** The status card: a title, one plain line, and at most one button. */
data class DeliveryCard(val title: String, val line: String, val positive: Boolean, val action: DeliveryAction?)

fun deliveryCard(status: DeliveryStatus): DeliveryCard = when (status) {
    is DeliveryStatus.Push -> DeliveryCard(PushHelpText.pushOn(status.distributor), PushHelpText.PUSH_ON_LINE, positive = true, action = null)
    DeliveryStatus.Off -> DeliveryCard(PushHelpText.OFF_TITLE, PushHelpText.OFF_LINE, positive = false, action = DeliveryAction.SystemSettings)
    DeliveryStatus.PhoneOff ->
        DeliveryCard(PushHelpText.PHONE_OFF_TITLE, PushHelpText.PHONE_OFF_LINE, positive = false, action = null)
    is DeliveryStatus.Background -> when (status.reason) {
        BackgroundReason.NoDistributor ->
            DeliveryCard(PushHelpText.BACKGROUND_TITLE, PushHelpText.NO_DISTRIBUTOR_LINE, positive = false, action = DeliveryAction.SetUp)
        BackgroundReason.NoServerPush ->
            DeliveryCard(PushHelpText.BACKGROUND_TITLE, PushHelpText.NO_SERVER_PUSH_LINE, positive = false, action = null)
        BackgroundReason.ChooseDistributor ->
            DeliveryCard(PushHelpText.BACKGROUND_TITLE, PushHelpText.CHOOSE_LINE, positive = false, action = DeliveryAction.Choose)
        BackgroundReason.NotFinished ->
            DeliveryCard(PushHelpText.BACKGROUND_TITLE, PushHelpText.NOT_FINISHED_LINE, positive = false, action = DeliveryAction.Troubleshoot)
    }
}

fun DeliveryAction.label(): String = when (this) {
    DeliveryAction.SetUp -> PushHelpText.SET_UP_PUSH_BUTTON
    DeliveryAction.Choose -> PushHelpText.CHOOSE_BUTTON
    DeliveryAction.Troubleshoot -> PushHelpText.TROUBLESHOOT_BUTTON
    DeliveryAction.SystemSettings -> PushHelpText.OPEN_SYSTEM_SETTINGS
}

/** The Notifications section's delivery part: the card (null while it is read) and its actions. */
class DeliveryActions(
    val onAction: (DeliveryAction) -> Unit = {},
    val onOpenSetup: () -> Unit = {},
    val onOpenTroubleshoot: () -> Unit = {},
)

// ----- the setup guide -----------------------------------------------------------------------------

/** An installed UnifiedPush distributor: its package and the name its app shows. */
data class DistributorOption(val packageName: String, val label: String)

/** Where the setup guide is. It re-reads on every resume and moves on by itself. */
sealed interface SetupStage {
    /** No distributor installed: the three steps and "Get ntfy". */
    data object Install : SetupStage

    /** Several installed: pick one. [chosen] is the saved one, if any. */
    data class Choose(val options: List<DistributorOption>, val chosen: String?) : SetupStage

    /** One chosen; the server has not accepted the subscription yet. */
    data class Connecting(val distributor: String) : SetupStage

    /** Push delivers. */
    data class Done(val distributor: String) : SetupStage

    /** The server has no push key: nothing on the phone can fix that. */
    data object NoServerPush : SetupStage

    /** The account's notification switch is off: there is nothing to set up until it is on. */
    data object PhoneOff : SetupStage
}

class SetupActions(
    val onGetApp: () -> Unit = {},
    val onChoose: (String) -> Unit = {},
    val onTroubleshoot: () -> Unit = {},
    val onDone: () -> Unit = {},
    /** Read again after the guide stopped following a registration that didn't finish. */
    val onCheckAgain: () -> Unit = {},
)

// ----- the troubleshooter --------------------------------------------------------------------------

/** The checks, in the order they run. */
enum class PushCheckId(val title: String) {
    Permission("Notifications allowed"),
    Channels("Message notifications on"),
    Battery("Battery optimization"),
    DistributorInstalled("Push app installed"),
    DistributorChosen("Push app chosen"),
    ServerPush("Server supports push"),
    Registered("Phone registered with the server"),
    Test("Test notification"),
}

enum class CheckStatus(val label: String) {
    NotRun("Not run"),
    Running("Checking"),
    Passed("Passed"),
    Warning("Warning"),
    Failed("Failed"),
}

/** What a check's button does. [SendTest] is the test row's own action, not a fix. */
enum class CheckFix(val label: String) {
    RequestPermission("Allow"),
    OpenAppSettings("Open settings"),
    OpenChannelSettings("Open settings"),
    OpenBatterySettings("Turn off"),
    OpenSetup("Set up"),
    ChooseDistributor("Choose"),
    RegisterAgain("Register again"),
    SendTest("Send test"),
}

data class PushCheck(val id: PushCheckId, val status: CheckStatus, val detail: String, val fix: CheckFix? = null)

data class TroubleshootModel(
    val checks: List<PushCheck> = PushCheckId.entries.map { PushCheck(it, CheckStatus.NotRun, "") },
    /** Running the checks (not the test, whose row says so itself). */
    val running: Boolean = false,
)

class TroubleshootActions(
    val onRunAgain: () -> Unit = {},
    val onFix: (CheckFix) -> Unit = {},
)

object PushHelpText {
    // The status card.
    const val DELIVERY = "Delivery"
    fun pushOn(distributor: String) = "Push notifications are on (via $distributor)"
    const val PUSH_ON_LINE = "Notifications arrive even when the app is closed."
    const val BACKGROUND_TITLE = "Using a background connection"
    const val NO_DISTRIBUTOR_LINE = "No push app is installed, so the app keeps a connection open. This uses more battery."
    const val NO_SERVER_PUSH_LINE = "Your server doesn't support push notifications, so the app keeps a connection open."
    const val CHOOSE_LINE = "Several push apps are installed. Choose which one to use."
    const val NOT_FINISHED_LINE = "Push setup isn't finished yet, so the app keeps a connection open."
    const val OFF_TITLE = "Notifications are off for this app"
    const val OFF_LINE = "You won't get any notifications until you turn them on."
    const val PHONE_OFF_TITLE = "Notifications are off on this phone"
    const val PHONE_OFF_LINE = "Nothing reaches this phone while the app is closed. Calls ring only while it is open."
    const val CHECKING = "Checking how notifications arrive"
    const val SET_UP_PUSH_BUTTON = "Set up push"
    const val CHOOSE_BUTTON = "Choose"
    const val TROUBLESHOOT_BUTTON = "Troubleshoot"
    const val OPEN_SYSTEM_SETTINGS = "Open system settings"
    const val SET_UP_ROW = "Set up push notifications"
    const val TROUBLESHOOT_ROW = "Troubleshoot notifications"

    // The setup guide.
    const val SETUP_TITLE = "Set up push"
    const val SETUP_INTRO = "Get notifications without keeping a connection open."
    const val STEP_1 = "Push needs a free app called a distributor. We recommend ntfy."
    const val STEP_2 = "Install ntfy."
    const val STEP_3 = "Open ntfy once, then come back here."
    const val GET_APP = "Get ntfy"
    const val CHOOSE_TITLE = "Choose a push app"
    const val CHOOSE_HINT = "Notifications come through the app you pick."
    fun connecting(distributor: String) = "Connecting to $distributor…"
    const val STALLED = "Still not connected. Open your push app and check it's running, then check again."
    const val CHECK_AGAIN = "Check again"
    const val CONNECTING_HINT = "This takes a few seconds. If it doesn't finish, run the troubleshooter."
    fun done(distributor: String) = "Done: push notifications are on (via $distributor)."
    const val DONE_BUTTON = "Back to settings"
    const val NO_SERVER_PUSH_SETUP = "Your server doesn't support push notifications. Ask its admin to set up push (VAPID keys). Until then the app keeps a connection open."

    // The troubleshooter.
    const val TROUBLESHOOT_TITLE = "Troubleshoot notifications"
    const val RUN_AGAIN = "Run checks again"
    const val OTHER_DEVICES = "A test is also sent to your other devices with push on."

    const val PERMISSION_OK = "This app may show notifications."
    const val PERMISSION_ASK = "This app isn't allowed to show notifications."
    const val PERMISSION_SETTINGS = "Notifications are turned off for this app. Turn them on in system settings."
    const val NEEDS_PERMISSION = "Needs notifications allowed first."
    const val CHANNELS_OK = "Direct messages, mentions and channel messages are on."
    const val CHANNELS_ALL_OFF = "All message notifications are turned off in system settings."
    fun channelsSomeOff(names: List<String>) = "Turned off in system settings: ${names.joinToString(", ")}."
    const val BATTERY_NOT_NEEDED = "Not needed: push delivers without the background connection."
    const val BATTERY_OK = "The background connection isn't limited by battery optimization."
    const val BATTERY_ON = "Battery optimization may stop the background connection. Turn it off for this app."
    fun installed(labels: List<String>) = "Installed: ${labels.joinToString(", ")}."
    const val NONE_INSTALLED = "No push app is installed. Notifications use the background connection."
    const val NEEDS_APP = "Needs a push app first."
    fun chosen(label: String) = "Using $label."
    const val NONE_CHOSEN = "Several push apps are installed and none is chosen."
    const val SERVER_PUSH_OK = "Your server can send push notifications."
    const val SERVER_NO_PUSH = "Your server doesn't support push. Ask its admin to set up push (VAPID keys)."
    const val SERVER_UNREACHABLE = "Couldn't reach your server. Check your connection and run the checks again."
    const val REGISTERED = "The server sends this phone's notifications through push."
    const val REGISTRATION_UNKNOWN = "Couldn't check: your server didn't answer."
    const val NOT_REGISTERED = "The server hasn't accepted this phone's push registration."
    const val NEEDS_SWITCH = "Turn notifications on first."
    const val NEEDS_PUSH_SETUP = "Needs a push app and a server with push first."
    const val TEST_IDLE = "Sends a notification to this phone and waits for it."
    const val TEST_WAITING = "Waiting for it to arrive (up to 30 seconds)…"
    fun testReceived(distributor: String) = "Received through $distributor."
    const val TEST_LOCAL = "Shown. This phone uses the background connection, which the server can't send a test over, so this checks the app can show notifications."
    const val TEST_NOT_ARRIVED = "Didn't arrive within 30 seconds. Open your push app and check it's connected, turn off battery optimization for it, then register again."
    const val TEST_NO_SUBSCRIPTION = "The server has no push registration for this phone, so nothing was sent."
    const val TEST_PUSH_SERVICE_DOWN = "The server found this phone but couldn't reach your push app's server. Open your push app and check it's connected, then send another test."
    const val TEST_THROTTLED = "Too many tests. Wait a minute and try again."
    const val TEST_LOCAL_BLOCKED = "The notification couldn't be shown. Check the checks above."
    fun testFailed(reason: String) = "Couldn't send the test: $reason"

    // The test notification itself.
    const val TEST_NOTIFICATION_TITLE = "Test notification"
    const val TEST_NOTIFICATION_BODY = "Notifications are working."
}

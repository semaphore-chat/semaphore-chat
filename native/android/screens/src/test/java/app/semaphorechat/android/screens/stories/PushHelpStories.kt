// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.BackgroundReason
import app.semaphorechat.android.screens.CheckFix
import app.semaphorechat.android.screens.CheckStatus
import app.semaphorechat.android.screens.DeliveryActions
import app.semaphorechat.android.screens.DeliveryStatus
import app.semaphorechat.android.screens.DistributorOption
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.NotificationsActions
import app.semaphorechat.android.screens.NotificationsForm
import app.semaphorechat.android.screens.NotificationsScreen
import app.semaphorechat.android.screens.PushCheck
import app.semaphorechat.android.screens.PushCheckId
import app.semaphorechat.android.screens.PushHelpText
import app.semaphorechat.android.screens.PushSetupScreen
import app.semaphorechat.android.screens.PushTroubleshootScreen
import app.semaphorechat.android.screens.SetupActions
import app.semaphorechat.android.screens.SetupStage
import app.semaphorechat.android.screens.TroubleshootActions
import app.semaphorechat.android.screens.TroubleshootModel
import app.semaphorechat.android.screens.deliveryCard

private val back: () -> Unit = {}

private fun notificationsWith(status: DeliveryStatus?) = @androidx.compose.runtime.Composable {
    NotificationsScreen(
        Load.Ready(NotificationsForm()),
        NotificationsActions(),
        back,
        delivery = status?.let { Load.Ready(deliveryCard(it)) } ?: Load.Loading,
        deliveryActions = DeliveryActions(),
        phoneNotifications = status != DeliveryStatus.PhoneOff,
    )
}

private val NTFY = DistributorOption("io.heckel.ntfy", "ntfy")
private val SUNUP = DistributorOption("org.unifiedpush.distributor.sunup", "Sunup")

private fun check(id: PushCheckId, status: CheckStatus, detail: String, fix: CheckFix? = null) = PushCheck(id, status, detail, fix)

/** Everything passing on push, before the test. */
private val PUSH_OK = listOf(
    check(PushCheckId.Permission, CheckStatus.Passed, PushHelpText.PERMISSION_OK),
    check(PushCheckId.Channels, CheckStatus.Passed, PushHelpText.CHANNELS_OK),
    check(PushCheckId.Battery, CheckStatus.Passed, PushHelpText.BATTERY_NOT_NEEDED),
    check(PushCheckId.DistributorInstalled, CheckStatus.Passed, PushHelpText.installed(listOf("ntfy"))),
    check(PushCheckId.DistributorChosen, CheckStatus.Passed, PushHelpText.chosen("ntfy")),
    check(PushCheckId.ServerPush, CheckStatus.Passed, PushHelpText.SERVER_PUSH_OK),
    check(PushCheckId.Registered, CheckStatus.Passed, PushHelpText.REGISTERED),
    check(PushCheckId.Test, CheckStatus.NotRun, PushHelpText.TEST_IDLE, CheckFix.SendTest),
)

private fun withTest(base: List<PushCheck>, test: PushCheck) = base.dropLast(1) + test

/** No distributor, battery optimised, background connection: the usual first visit. */
private val BACKGROUND = listOf(
    check(PushCheckId.Permission, CheckStatus.Passed, PushHelpText.PERMISSION_OK),
    check(PushCheckId.Channels, CheckStatus.Warning, PushHelpText.channelsSomeOff(listOf("Channel messages")), CheckFix.OpenChannelSettings),
    check(PushCheckId.Battery, CheckStatus.Warning, PushHelpText.BATTERY_ON, CheckFix.OpenBatterySettings),
    check(PushCheckId.DistributorInstalled, CheckStatus.Failed, PushHelpText.NONE_INSTALLED, CheckFix.OpenSetup),
    check(PushCheckId.DistributorChosen, CheckStatus.NotRun, PushHelpText.NEEDS_APP),
    check(PushCheckId.ServerPush, CheckStatus.Passed, PushHelpText.SERVER_PUSH_OK),
    check(PushCheckId.Registered, CheckStatus.NotRun, PushHelpText.NEEDS_PUSH_SETUP),
    check(PushCheckId.Test, CheckStatus.Passed, PushHelpText.TEST_LOCAL, CheckFix.SendTest),
)

/** Notifications off for the app: everything after the permission waits for it. */
private val OFF = listOf(
    check(PushCheckId.Permission, CheckStatus.Failed, PushHelpText.PERMISSION_SETTINGS, CheckFix.OpenAppSettings),
    check(PushCheckId.Channels, CheckStatus.NotRun, PushHelpText.NEEDS_PERMISSION),
    check(PushCheckId.Battery, CheckStatus.Passed, PushHelpText.BATTERY_NOT_NEEDED),
    check(PushCheckId.DistributorInstalled, CheckStatus.Passed, PushHelpText.installed(listOf("ntfy", "Sunup"))),
    check(PushCheckId.DistributorChosen, CheckStatus.Failed, PushHelpText.NONE_CHOSEN, CheckFix.ChooseDistributor),
    check(PushCheckId.ServerPush, CheckStatus.Failed, PushHelpText.SERVER_NO_PUSH),
    check(PushCheckId.Registered, CheckStatus.NotRun, PushHelpText.NEEDS_PUSH_SETUP),
    check(PushCheckId.Test, CheckStatus.NotRun, PushHelpText.NEEDS_PERMISSION),
)

private fun troubleshoot(checks: List<PushCheck>, running: Boolean = false) = @androidx.compose.runtime.Composable {
    PushTroubleshootScreen(TroubleshootModel(checks, running), TroubleshootActions(), back)
}

private fun setup(stage: Load<SetupStage>, stalled: Boolean = false) = @androidx.compose.runtime.Composable {
    PushSetupScreen(stage, SetupActions(), back, stalled = stalled)
}

val PUSH_HELP_STORIES: List<Story> = listOf(
    Story("settings-notifications-push-on", content = notificationsWith(DeliveryStatus.Push("ntfy"))),
    Story("settings-notifications-push-checking", content = notificationsWith(null)),
    Story("settings-notifications-background-no-app", content = notificationsWith(DeliveryStatus.Background(BackgroundReason.NoDistributor))),
    Story("settings-notifications-background-no-server-push", content = notificationsWith(DeliveryStatus.Background(BackgroundReason.NoServerPush))),
    Story("settings-notifications-background-choose", content = notificationsWith(DeliveryStatus.Background(BackgroundReason.ChooseDistributor))),
    Story("settings-notifications-background-not-finished", content = notificationsWith(DeliveryStatus.Background(BackgroundReason.NotFinished))),
    Story("settings-notifications-off", content = notificationsWith(DeliveryStatus.Off)),
    Story("settings-notifications-phone-off", content = notificationsWith(DeliveryStatus.PhoneOff)),
    Story("push-setup-install", content = setup(Load.Ready(SetupStage.Install))),
    Story("push-setup-choose", content = setup(Load.Ready(SetupStage.Choose(listOf(NTFY, SUNUP), null)))),
    Story("push-setup-choose-chosen", content = setup(Load.Ready(SetupStage.Choose(listOf(NTFY, SUNUP), NTFY.packageName)))),
    Story("push-setup-connecting", content = setup(Load.Ready(SetupStage.Connecting("ntfy")))),
    Story("push-setup-connecting-stalled", content = setup(Load.Ready(SetupStage.Connecting("ntfy")), stalled = true)),
    Story("push-setup-done", content = setup(Load.Ready(SetupStage.Done("ntfy")))),
    Story("push-setup-no-server-push", content = setup(Load.Ready(SetupStage.NoServerPush))),
    Story("push-setup-phone-off", content = setup(Load.Ready(SetupStage.PhoneOff))),
    Story("push-setup-loading", content = setup(Load.Loading)),
    Story(
        "push-troubleshoot-running",
        content = troubleshoot(PushCheckId.entries.map { PushCheck(it, CheckStatus.Running, "") }, running = true),
    ),
    Story("push-troubleshoot-push-ready", content = troubleshoot(PUSH_OK)),
    Story(
        "push-troubleshoot-test-waiting",
        content = troubleshoot(withTest(PUSH_OK, check(PushCheckId.Test, CheckStatus.Running, PushHelpText.TEST_WAITING))),
    ),
    Story(
        "push-troubleshoot-test-received",
        content = troubleshoot(withTest(PUSH_OK, check(PushCheckId.Test, CheckStatus.Passed, PushHelpText.testReceived("ntfy"), CheckFix.SendTest))),
    ),
    Story(
        "push-troubleshoot-test-not-arrived",
        content = troubleshoot(withTest(PUSH_OK, check(PushCheckId.Test, CheckStatus.Failed, PushHelpText.TEST_NOT_ARRIVED, CheckFix.RegisterAgain))),
    ),
    Story(
        "push-troubleshoot-test-push-service-down",
        content = troubleshoot(withTest(PUSH_OK, check(PushCheckId.Test, CheckStatus.Failed, PushHelpText.TEST_PUSH_SERVICE_DOWN, CheckFix.SendTest))),
    ),
    Story(
        "push-troubleshoot-test-throttled",
        content = troubleshoot(withTest(PUSH_OK, check(PushCheckId.Test, CheckStatus.Warning, PushHelpText.TEST_THROTTLED, CheckFix.SendTest))),
    ),
    Story(
        "push-troubleshoot-not-registered",
        content = troubleshoot(
            PUSH_OK.map {
                if (it.id == PushCheckId.Registered) check(PushCheckId.Registered, CheckStatus.Failed, PushHelpText.NOT_REGISTERED, CheckFix.RegisterAgain) else it
            },
        ),
    ),
    Story("push-troubleshoot-background", content = troubleshoot(BACKGROUND)),
    Story("push-troubleshoot-off", content = troubleshoot(OFF)),
)

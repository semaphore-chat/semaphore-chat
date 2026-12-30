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
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException

/**
 * The notification status, the setup guide's stage and the troubleshooter's checks, from
 * [PushFacts]; and the test notification's flow over a fake [PushTester].
 */
class PushDiagnosticsTest {
    private val ntfy = DistributorOption("io.heckel.ntfy", "ntfy")
    private val sunup = DistributorOption("org.unifiedpush.distributor.sunup", "Sunup")
    private val channels = listOf(
        ChannelState(NotifyChannels.DIRECT_MESSAGES, "Direct messages", true),
        ChannelState(NotifyChannels.MENTIONS, "Mentions and replies", true),
        ChannelState(NotifyChannels.CHANNEL_MESSAGES, "Channel messages", true),
    )

    /** Push on through ntfy: everything holds. */
    private val pushOn = PushFacts(channels = channels, installed = listOf(ntfy), saved = ntfy.packageName, accepted = true)

    private fun List<PushCheck>.of(id: PushCheckId) = single { it.id == id }

    // ----- the status -------------------------------------------------------------------------

    @Test
    fun theStatusNamesTheDistributorWhenPushDelivers() {
        assertEquals(DeliveryStatus.Push("ntfy"), deliveryStatus(pushOn))
    }

    @Test
    fun theBackgroundConnectionSaysWhy() {
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.NoDistributor),
            deliveryStatus(pushOn.copy(installed = emptyList(), saved = null, accepted = false)),
        )
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.NoServerPush),
            deliveryStatus(pushOn.copy(pushEnabled = false)),
        )
        // No server key wins over no distributor: installing one would not help.
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.NoServerPush),
            deliveryStatus(pushOn.copy(pushEnabled = false, installed = emptyList(), saved = null)),
        )
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.ChooseDistributor),
            deliveryStatus(pushOn.copy(installed = listOf(ntfy, sunup), saved = null, accepted = false)),
        )
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.NotFinished),
            deliveryStatus(pushOn.copy(accepted = false)),
        )
        // The server could not be asked: not "no push", only not finished.
        assertEquals(
            DeliveryStatus.Background(BackgroundReason.NotFinished),
            deliveryStatus(pushOn.copy(pushEnabled = null, accepted = false)),
        )
    }

    @Test
    fun aServerThatCannotBeAskedLeavesAcceptedPushOn() {
        val unknown = pushOn.copy(pushEnabled = null)
        assertEquals(PushMode.Push, unknown.mode)
        assertEquals(deliveryStatus(pushOn), deliveryStatus(unknown))
        // Push that can't work any more is still not push.
        assertEquals(PushMode.Socket, unknown.copy(saved = null).mode)
        assertEquals(PushMode.Socket, pushOn.copy(pushEnabled = false).mode)
    }

    @Test
    fun notificationsOffIsOffWhateverElseHolds() {
        assertEquals(DeliveryStatus.Off, deliveryStatus(pushOn.copy(notificationsAllowed = false)))
    }

    /** [PushFactSources] with every fact settable; the key read can fail like the server. */
    private class FakeSources(
        var signedIn: Boolean = true,
        var allowed: Boolean = true,
        var installed: List<DistributorOption> = emptyList(),
        var saved: String? = null,
        var key: () -> String? = { "BKey" },
        var accepted: Boolean = false,
    ) : PushFactSources {
        var keyReads = 0
        override fun signedIn() = signedIn
        override fun notificationsAllowed() = allowed
        override fun canAskPermission() = false
        override fun channels() = emptyList<ChannelState>()
        override fun ignoringBatteryOptimizations() = true
        override fun installed() = installed
        override fun saved() = saved
        override suspend fun vapidKey(): String? {
            keyReads++
            return key()
        }
        override fun accepted() = accepted
    }

    @Test
    fun theGathererIsWhatTheDecisionAndTheCardBothRead() = runBlocking {
        val sources = FakeSources(installed = listOf(ntfy), saved = ntfy.packageName, accepted = true)
        val facts = gatherPushFacts(sources)
        assertEquals(PushMode.Push, facts.mode)
        assertEquals(DeliveryStatus.Push("ntfy"), deliveryStatus(facts))

        // A saved distributor that was uninstalled: the decision and the card both see none.
        sources.installed = listOf(sunup)
        val uninstalled = gatherPushFacts(sources)
        assertNull(uninstalled.saved)
        assertEquals(PushMode.Socket, uninstalled.mode)
        assertEquals(DeliveryStatus.Background(BackgroundReason.NotFinished), deliveryStatus(uninstalled))

        // Signed out: the server is not asked, and nothing is delivered.
        val reads = sources.keyReads
        sources.signedIn = false
        val signedOut = gatherPushFacts(sources)
        assertEquals(reads, sources.keyReads)
        assertEquals(PushMode.Off, signedOut.mode)
        assertEquals(DeliveryStatus.Off, deliveryStatus(signedOut))
    }

    @Test
    fun aKeyReadThatFailedIsCouldNotCheckNotNoPush() = runBlocking {
        val sources = FakeSources(installed = listOf(ntfy), saved = ntfy.packageName, accepted = true)
        sources.key = { throw CoreException.Server("BAD_GATEWAY", 502u, "proxy", false, null) }
        val gateway = gatherPushFacts(sources)
        assertNull(gateway.pushEnabled)
        // Push the server accepted before goes on; without that, the app's own connection.
        assertEquals(PushMode.Push, gateway.mode)
        assertEquals(PushHelpText.REGISTRATION_UNKNOWN, pushChecks(gateway, null).of(PushCheckId.Registered).detail)
        val notAccepted = gateway.copy(accepted = false)
        assertEquals(PushMode.Socket, notAccepted.mode)
        assertEquals(DeliveryStatus.Background(BackgroundReason.NotFinished), deliveryStatus(notAccepted))
        assertTrue(pushChecks(gateway, null).of(PushCheckId.ServerPush).detail.startsWith("Couldn't reach"))

        sources.key = { throw CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null) }
        assertNull(gatherPushFacts(sources).pushEnabled)

        sources.key = { throw CoreException.Server("NOT_FOUND", 404u, "no push", false, null) }
        val notFound = gatherPushFacts(sources)
        assertEquals(false, notFound.pushEnabled)
        assertEquals(DeliveryStatus.Background(BackgroundReason.NoServerPush), deliveryStatus(notFound))

        sources.key = { null }
        assertEquals(false, gatherPushFacts(sources).pushEnabled)
        sources.key = { "" }
        assertEquals(false, gatherPushFacts(sources).pushEnabled)
    }

    // ----- the setup guide --------------------------------------------------------------------

    @Test
    fun theSetupGuideMovesFromInstallToDone() {
        val none = pushOn.copy(installed = emptyList(), saved = null, accepted = false)
        assertEquals(SetupStage.Install, setupStage(none))
        // ntfy installed: the registrar saves the only one and registers.
        assertEquals(SetupStage.Connecting("ntfy"), setupStage(none.copy(installed = listOf(ntfy))))
        assertEquals(SetupStage.Connecting("ntfy"), setupStage(none.copy(installed = listOf(ntfy), saved = ntfy.packageName)))
        assertEquals(SetupStage.Done("ntfy"), setupStage(pushOn))
        assertEquals(SetupStage.NoServerPush, setupStage(pushOn.copy(pushEnabled = false)))
    }

    @Test
    fun severalDistributorsArePickedFrom() {
        val two = pushOn.copy(installed = listOf(ntfy, sunup), saved = null, accepted = false)
        assertEquals(SetupStage.Choose(listOf(ntfy, sunup), null), setupStage(two))
        assertEquals(SetupStage.Choose(listOf(ntfy, sunup), sunup.packageName), setupStage(two.copy(saved = sunup.packageName)))
        assertEquals(SetupStage.Done("Sunup"), setupStage(two.copy(saved = sunup.packageName, accepted = true)))
    }

    // ----- the checks -------------------------------------------------------------------------

    @Test
    fun everyCheckPassesWhenPushIsOnAndTheTestWaitsToBeRun() {
        val checks = pushChecks(pushOn, test = null)
        assertEquals(PushCheckId.entries, checks.map { it.id })
        checks.dropLast(1).forEach { assertEquals(it.toString(), CheckStatus.Passed, it.status) }
        assertEquals(CheckStatus.NotRun, checks.of(PushCheckId.Test).status)
        assertEquals(CheckFix.SendTest, checks.of(PushCheckId.Test).fix)
    }

    @Test
    fun thePermissionFixAsksWhileItMayAndOpensTheSettingsAfter() {
        val ask = pushChecks(pushOn.copy(notificationsAllowed = false, canAskPermission = true), null).of(PushCheckId.Permission)
        assertEquals(CheckStatus.Failed, ask.status)
        assertEquals(CheckFix.RequestPermission, ask.fix)
        val settings = pushChecks(pushOn.copy(notificationsAllowed = false), null)
        assertEquals(CheckFix.OpenAppSettings, settings.of(PushCheckId.Permission).fix)
        // Nothing can be shown: the channels and the test wait for it.
        assertEquals(CheckStatus.NotRun, settings.of(PushCheckId.Channels).status)
        assertEquals(CheckStatus.NotRun, settings.of(PushCheckId.Test).status)
        assertNull(settings.of(PushCheckId.Test).fix)
    }

    @Test
    fun channelsFailWhenAllAreOffAndWarnWhenSomeAre() {
        val someOff = channels.map { if (it.id == NotifyChannels.CHANNEL_MESSAGES) it.copy(enabled = false) else it }
        val some = pushChecks(pushOn.copy(channels = someOff), null).of(PushCheckId.Channels)
        assertEquals(CheckStatus.Warning, some.status)
        assertTrue(some.detail, some.detail.contains("Channel messages"))
        assertEquals(CheckFix.OpenChannelSettings, some.fix)
        val all = pushChecks(pushOn.copy(channels = channels.map { it.copy(enabled = false) }), null).of(PushCheckId.Channels)
        assertEquals(CheckStatus.Failed, all.status)
    }

    @Test
    fun batteryOptimisationIsAWarningOnlyForTheBackgroundConnection() {
        assertEquals(CheckStatus.Passed, pushChecks(pushOn.copy(ignoringBatteryOptimizations = false), null).of(PushCheckId.Battery).status)
        val socket = pushOn.copy(installed = emptyList(), saved = null, accepted = false)
        val warned = pushChecks(socket.copy(ignoringBatteryOptimizations = false), null).of(PushCheckId.Battery)
        assertEquals(CheckStatus.Warning, warned.status)
        assertEquals(CheckFix.OpenBatterySettings, warned.fix)
        assertEquals(CheckStatus.Passed, pushChecks(socket, null).of(PushCheckId.Battery).status)
    }

    @Test
    fun noDistributorSendsToTheSetupGuideAndSkipsWhatNeedsOne() {
        val checks = pushChecks(pushOn.copy(installed = emptyList(), saved = null, accepted = false), null)
        assertEquals(CheckFix.OpenSetup, checks.of(PushCheckId.DistributorInstalled).fix)
        assertEquals(CheckStatus.Failed, checks.of(PushCheckId.DistributorInstalled).status)
        assertEquals(CheckStatus.NotRun, checks.of(PushCheckId.DistributorChosen).status)
        assertEquals(CheckStatus.NotRun, checks.of(PushCheckId.Registered).status)
    }

    @Test
    fun severalAndNoneChosenAsksToChoose() {
        val chosen = pushChecks(pushOn.copy(installed = listOf(ntfy, sunup), saved = null, accepted = false), null)
            .of(PushCheckId.DistributorChosen)
        assertEquals(CheckStatus.Failed, chosen.status)
        assertEquals(CheckFix.ChooseDistributor, chosen.fix)
    }

    @Test
    fun theServerCheckTellsNoPushFromNoAnswer() {
        val none = pushChecks(pushOn.copy(pushEnabled = false), null)
        assertEquals(CheckStatus.Failed, none.of(PushCheckId.ServerPush).status)
        assertNull(none.of(PushCheckId.ServerPush).fix)
        assertEquals(CheckStatus.NotRun, none.of(PushCheckId.Registered).status)
        val unknown = pushChecks(pushOn.copy(pushEnabled = null), null).of(PushCheckId.ServerPush)
        assertTrue(unknown.detail, unknown.detail.startsWith("Couldn't reach"))
    }

    @Test
    fun anUnacceptedRegistrationOffersRegisterAgain() {
        val registered = pushChecks(pushOn.copy(accepted = false), null).of(PushCheckId.Registered)
        assertEquals(CheckStatus.Failed, registered.status)
        assertEquals(CheckFix.RegisterAgain, registered.fix)
    }

    @Test
    fun theTestRowFollowsTheOutcome() {
        fun row(outcome: TestOutcome) = pushChecks(pushOn, outcome).of(PushCheckId.Test)
        assertEquals(CheckStatus.Running, row(TestOutcome.Waiting).status)
        assertNull(row(TestOutcome.Waiting).fix)
        assertEquals(CheckStatus.Passed, row(TestOutcome.Received).status)
        assertTrue(row(TestOutcome.Received).detail.contains("ntfy"))
        assertEquals(CheckStatus.Passed, row(TestOutcome.LocalShown).status)
        assertEquals(CheckStatus.Failed, row(TestOutcome.NotArrived).status)
        assertEquals(CheckFix.RegisterAgain, row(TestOutcome.NotArrived).fix)
        assertEquals(CheckFix.RegisterAgain, row(TestOutcome.NoSubscription).fix)
        assertEquals(CheckStatus.Warning, row(TestOutcome.Throttled).status)
        assertEquals(CheckStatus.Failed, row(TestOutcome.NotConfigured).status)
        assertEquals(CheckStatus.Failed, row(TestOutcome.LocalBlocked).status)
        assertTrue(row(TestOutcome.Failed("timeout")).detail.endsWith("timeout"))
    }

    // ----- the test notification --------------------------------------------------------------

    private class FakeTester(
        val sent: Int = 1,
        val failed: Int = 0,
        val failure: Exception? = null,
        val arrives: Boolean = true,
        val local: Boolean = true,
    ) : PushTester {
        var sends = 0
        var waitedFor: Pair<Long, Long>? = null
        var posts = 0

        override suspend fun sendTest(): TestSend {
            sends++
            failure?.let { throw it }
            return TestSend(sent, failed)
        }

        override suspend fun awaitArrival(sinceMs: Long, timeoutMs: Long): Boolean {
            waitedFor = sinceMs to timeoutMs
            return arrives
        }

        override fun postLocal(): Boolean {
            posts++
            return local
        }

        override fun nowMs(): Long = 1_000
    }

    @Test
    fun onPushTheTestIsSentAndWaitedForFromBeforeTheRequest() = runBlocking {
        val tester = FakeTester()
        assertEquals(TestOutcome.Received, runPushTest(PushMode.Push, tester))
        assertEquals(1, tester.sends)
        assertEquals(1_000L to PUSH_TEST_WAIT_MS, tester.waitedFor)
        assertEquals(0, tester.posts)
        assertEquals(TestOutcome.NotArrived, runPushTest(PushMode.Push, FakeTester(arrives = false)))
    }

    @Test
    fun nothingSentMeansNoSubscriptionWithoutWaiting() = runBlocking {
        val tester = FakeTester(sent = 0)
        assertEquals(TestOutcome.NoSubscription, runPushTest(PushMode.Push, tester))
        assertNull(tester.waitedFor)
    }

    @Test
    fun aPushServiceTheServerCouldNotReachIsNotAMissingRegistration() = runBlocking {
        val tester = FakeTester(sent = 0, failed = 1)
        assertEquals(TestOutcome.PushServiceUnreachable, runPushTest(PushMode.Push, tester))
        assertNull("nothing was sent, so nothing to wait for", tester.waitedFor)
        val row = pushChecks(pushOn, TestOutcome.PushServiceUnreachable).of(PushCheckId.Test)
        assertEquals(CheckStatus.Failed, row.status)
        assertTrue(row.detail, row.detail.startsWith("The server found this phone but couldn't reach your push app's server"))
        assertEquals(CheckFix.SendTest, row.fix)
        // Some sent, some failed: this phone may well be among the sent; wait for it.
        assertEquals(TestOutcome.Received, runPushTest(PushMode.Push, FakeTester(sent = 1, failed = 2)))
    }

    @Test
    fun theServersRefusalsAreToldApart() = runBlocking {
        fun failure(status: Int, message: String) =
            CoreException.Server("HTTP", status.toUShort(), message, false, null)
        assertEquals(TestOutcome.Throttled, runPushTest(PushMode.Push, FakeTester(failure = failure(429, "Too Many Requests"))))
        assertEquals(TestOutcome.NotConfigured, runPushTest(PushMode.Push, FakeTester(failure = failure(404, "not configured"))))
        assertEquals(
            TestOutcome.Failed("Internal error"),
            runPushTest(PushMode.Push, FakeTester(failure = failure(500, "Internal error"))),
        )
        assertEquals(TestOutcome.Failed("network error"), runPushTest(PushMode.Push, FakeTester(failure = RuntimeException())))
    }

    @Test
    fun theBackgroundConnectionPostsLocallyAndNeverCallsTheServer() = runBlocking {
        val tester = FakeTester()
        assertEquals(TestOutcome.LocalShown, runPushTest(PushMode.Socket, tester))
        assertEquals(0, tester.sends)
        assertEquals(1, tester.posts)
        assertEquals(TestOutcome.LocalBlocked, runPushTest(PushMode.Socket, FakeTester(local = false)))
    }

    // ----- "Get ntfy" -------------------------------------------------------------------------

    @Test
    fun getNtfyPrefersFDroidThenAnyStoreThenTheWeb() {
        assertEquals(
            StoreTarget.App("org.fdroid.fdroid", NTFY_MARKET_URI),
            storeTarget({ it == "org.fdroid.fdroid" || it == "org.fdroid.basic" }, anyMarketHandler = true),
        )
        assertEquals(StoreTarget.App("org.fdroid.basic", NTFY_MARKET_URI), storeTarget({ it == "org.fdroid.basic" }, true))
        assertEquals(StoreTarget.AnyStore(NTFY_MARKET_URI), storeTarget({ false }, anyMarketHandler = true))
        assertEquals(StoreTarget.Web("https://f-droid.org/packages/io.heckel.ntfy/"), storeTarget({ false }, anyMarketHandler = false))
        assertFalse(NTFY_MARKET_URI.isBlank())
    }
}

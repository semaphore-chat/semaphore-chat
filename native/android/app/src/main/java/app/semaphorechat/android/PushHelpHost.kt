// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.compose.runtime.DisposableEffect
import android.content.SharedPreferences
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.screens.CheckFix
import app.semaphorechat.android.screens.CheckStatus
import app.semaphorechat.android.screens.DeliveryAction
import app.semaphorechat.android.screens.DeliveryActions
import app.semaphorechat.android.screens.DeliveryCard
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PushCheck
import app.semaphorechat.android.screens.PushCheckId
import app.semaphorechat.android.screens.PushSetupScreen
import app.semaphorechat.android.screens.PushTroubleshootScreen
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SetupActions
import app.semaphorechat.android.screens.SetupStage
import app.semaphorechat.android.screens.TroubleshootActions
import app.semaphorechat.android.screens.TroubleshootModel
import app.semaphorechat.android.screens.deliveryCard
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** The waits between reads while registration runs: 2 s, doubling, at most 30 s. */
internal fun pollDelays(): Sequence<Long> = generateSequence(2_000L) { (it * 2).coerceAtMost(30_000L) }

/** How long a screen follows a registration before it stops and offers "Check again". */
internal const val POLL_FOR_MS = 120_000L

/** How long the checks wait for the server to accept a registration they just started. */
private const val ACCEPT_WAIT_MS = 6_000L

/**
 * [PushFacts], read when the screen resumes (back from the system settings, a store or ntfy)
 * and, while [poll] says so, again with a backing-off wait ([pollDelays]) for at most
 * [POLL_FOR_MS]; then [stalled] until the next resume or [reload]. Nothing is read while the
 * screen is not resumed.
 */
private class FactsState(val facts: PushFacts?, val stalled: Boolean, val reload: () -> Unit)

@Composable
private fun rememberPushFacts(
    poll: (PushFacts) -> Boolean = { false },
    read: suspend (Context) -> PushFacts = { AndroidPushFacts.read(it, it.findActivity()) },
): FactsState {
    val context = LocalContext.current
    // Switching it changes what the facts say, on a page that stays resumed.
    val phoneOn = rememberPhoneNotifications(context)
    var facts by remember { mutableStateOf<PushFacts?>(null) }
    var stalled by remember { mutableStateOf(false) }
    var generation by remember { mutableIntStateOf(0) }
    var resumed by remember { mutableStateOf(false) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        resumed = true
        generation++
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { resumed = false }
    UiEffect(generation, resumed, phoneOn) {
        if (!resumed) return@UiEffect
        stalled = false
        var current = read(context)
        facts = current
        var waited = 0L
        val delays = pollDelays().iterator()
        while (isActive && poll(current)) {
            if (waited >= POLL_FOR_MS) {
                stalled = true
                return@UiEffect
            }
            val wait = delays.next()
            delay(wait)
            waited += wait
            current = read(context)
            facts = current
        }
    }
    return FactsState(facts, stalled) { generation++ }
}

/** "Notifications on this phone" as it is now: whoever changes it (the switch, a sign-out). */
@Composable
internal fun rememberPhoneNotifications(context: Context): Boolean {
    val app = context.applicationContext
    var on by remember { mutableStateOf(!PrefsPushStore(app).phoneOff) }
    DisposableEffect(app) {
        val prefs = app.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE)
        // Held here: the preferences keep only a weak reference to it.
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == null || key == PrefsPushStore.PHONE_OFF) on = !PrefsPushStore(app).phoneOff
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        on = !PrefsPushStore(app).phoneOff
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    return on
}

/** The status card's state and actions for Settings > Notifications. */
@Composable
internal fun rememberDelivery(model: AppModel): Pair<Load<DeliveryCard>, DeliveryActions> {
    val card = rememberDeliveryCard()
    val context = LocalContext.current
    val actions = remember(model) {
        DeliveryActions(
            onAction = { action ->
                when (action) {
                    DeliveryAction.SetUp, DeliveryAction.Choose -> model.navigator.push(Route.PushSetup)
                    DeliveryAction.Troubleshoot -> model.navigator.push(Route.PushTroubleshoot)
                    DeliveryAction.SystemSettings -> PushIntents.open(context, PushIntents.appNotificationSettings(context))
                }
            },
            onOpenSetup = { model.navigator.push(Route.PushSetup) },
            onOpenTroubleshoot = { model.navigator.push(Route.PushTroubleshoot) },
        )
    }
    return card to actions
}

/** The status card, read again when the phone's switch changes. */
@Composable
internal fun rememberDeliveryCard(
    read: suspend (Context) -> PushFacts = { AndroidPushFacts.read(it, it.findActivity()) },
): Load<DeliveryCard> {
    // Registration finishes a moment after the screen opens: follow it until push is on or
    // nothing is left to wait for.
    val state = rememberPushFacts(
        poll = { it.mode == PushMode.Socket && it.saved != null && it.pushEnabled == true },
        read = read,
    )
    val facts = state.facts
    return if (facts == null) Load.Loading else Load.Ready(deliveryCard(deliveryStatus(facts)))
}

/** "Set up push": re-reads on every resume and moves to done by itself. */
@Composable
fun PushSetupHost(model: AppModel) {
    val context = LocalContext.current
    // Only while a registration is under way: nothing is pending in Choose until a pick.
    val state = rememberPushFacts(poll = { setupStage(it) is SetupStage.Connecting })
    // Back from installing or opening a distributor: run the decision so it registers now.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { PushController.refresh(context) }
    val stage = state.facts?.let { Load.Ready(setupStage(it)) } ?: Load.Loading
    val actions = remember(model) {
        SetupActions(
            onGetApp = { PushIntents.openStore(context) },
            onChoose = { pkg ->
                chooseDistributor(context, pkg)
                state.reload()
            },
            onTroubleshoot = { model.navigator.push(Route.PushTroubleshoot) },
            onDone = { model.back() },
            onCheckAgain = { state.reload() },
        )
    }
    PushSetupScreen(stage, actions, onBack = { model.back() }, stalled = state.stalled)
}

/** "Troubleshoot notifications": runs the checks on open, on resume and on "Run checks again". */
@Composable
fun PushTroubleshootHost(model: AppModel) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var facts by remember { mutableStateOf<PushFacts?>(null) }
    var running by remember { mutableStateOf(false) }
    var test by remember { mutableStateOf<TestOutcome?>(null) }
    var generation by remember { mutableIntStateOf(0) }
    // The test in flight: one at a time, and a result only counts for the run that started it.
    var testJob by remember { mutableStateOf<Job?>(null) }
    var testRun by remember { mutableIntStateOf(0) }
    fun dropTest() {
        testJob?.cancel()
        testJob = null
        testRun++
        test = null
    }

    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { generation++ }
    UiEffect(generation) {
        if (generation == 0) return@UiEffect
        running = true
        facts = runChecks(context)
        running = false
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).apply()
        if (granted) PushController.refresh(context)
        generation++
    }

    val current = facts
    val checks = if (current == null) {
        PushCheckId.entries.map { PushCheck(it, CheckStatus.Running, "") }
    } else {
        pushChecks(current, test)
    }
    val actions = TroubleshootActions(
        onRunAgain = {
            dropTest()
            generation++
        },
        onFix = { fix ->
            when (fix) {
                CheckFix.RequestPermission -> ask.launch(NotificationPermission.PERMISSION)
                CheckFix.OpenAppSettings -> PushIntents.open(context, PushIntents.appNotificationSettings(context))
                CheckFix.OpenChannelSettings -> {
                    val off = current?.channels?.firstOrNull { !it.enabled }
                    PushIntents.open(
                        context,
                        off?.let { PushIntents.channelSettings(context, it.id) } ?: PushIntents.appNotificationSettings(context),
                    )
                }
                CheckFix.OpenBatterySettings -> PushIntents.openBattery(context)
                CheckFix.OpenSetup, CheckFix.ChooseDistributor -> model.navigator.push(Route.PushSetup)
                CheckFix.RegisterAgain -> {
                    dropTest()
                    PushController.registerAgain(context)
                    generation++
                }
                CheckFix.SendTest -> {
                    val now = current ?: return@TroubleshootActions
                    val session = SemaphoreHost.current() ?: return@TroubleshootActions
                    val core = session.host.core()
                    if (test == TestOutcome.Waiting) return@TroubleshootActions
                    dropTest()
                    val run = testRun
                    test = TestOutcome.Waiting
                    testJob = scope.launch(UiDispatcher) {
                        val outcome = runPushTest(now.mode, AndroidPushTester(context, core, session.serverId))
                        if (run == testRun) test = outcome
                    }
                }
            }
        },
    )
    PushTroubleshootScreen(TroubleshootModel(checks, running = running), actions, onBack = { model.back() })
}

/**
 * The checks' facts: runs the push decision first (which registers, idempotently, and posts the
 * accepted endpoint again), then, when a registration is under way, waits a few seconds for the
 * server to accept it, so "registered" reflects this moment and not the last foreground.
 */
private suspend fun runChecks(context: Context): PushFacts {
    PushController.refresh(context)
    var facts = AndroidPushFacts.read(context, context.findActivity())
    var waited = 0L
    var wait = 1_000L
    while (!facts.accepted && facts.saved != null && facts.pushEnabled == true && waited < ACCEPT_WAIT_MS) {
        delay(wait)
        waited += wait
        wait += 1_000L
        facts = AndroidPushFacts.read(context, context.findActivity())
    }
    return facts
}

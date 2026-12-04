// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** How often a screen waiting for push to finish setting up reads the facts again. */
private const val POLL_MS = 2_000L

/** How long the checks wait for the server to accept a registration they just started. */
private const val ACCEPT_WAIT_MS = 6_000L

/**
 * [PushFacts], read when the screen resumes (back from the system settings, a store or ntfy) and,
 * while [poll] says so, every [POLL_MS]. [reload] reads them again now.
 */
private class FactsState(val facts: PushFacts?, val reload: () -> Unit)

@Composable
private fun rememberPushFacts(poll: (PushFacts?) -> Boolean = { false }): FactsState {
    val context = LocalContext.current
    var facts by remember { mutableStateOf<PushFacts?>(null) }
    var generation by remember { mutableIntStateOf(0) }
    var resumed by remember { mutableStateOf(false) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        resumed = true
        generation++
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { resumed = false }
    LaunchedEffect(generation, resumed) {
        if (!resumed) return@LaunchedEffect
        facts = AndroidPushFacts.read(context, context.findActivity())
        while (isActive && poll(facts)) {
            delay(POLL_MS)
            facts = AndroidPushFacts.read(context, context.findActivity())
        }
    }
    return FactsState(facts) { generation++ }
}

/** The status card's state and actions for Settings > Notifications. */
@Composable
internal fun rememberDelivery(model: AppModel): Pair<Load<DeliveryCard>, DeliveryActions> {
    val context = LocalContext.current
    // Registration finishes a moment after the screen opens: follow it until push is on or
    // nothing is left to wait for.
    val state = rememberPushFacts { facts ->
        facts != null && facts.mode == PushMode.Socket && facts.saved != null && facts.pushEnabled == true
    }
    val facts = state.facts
    val card = if (facts == null) Load.Loading else Load.Ready(deliveryCard(deliveryStatus(facts)))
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

/** "Set up push": re-reads on every resume and moves to done by itself. */
@Composable
fun PushSetupHost(model: AppModel) {
    val context = LocalContext.current
    val state = rememberPushFacts { facts -> facts == null || setupStage(facts) is SetupStage.Connecting || setupStage(facts) is SetupStage.Choose }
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
        )
    }
    PushSetupScreen(stage, actions, onBack = { model.back() })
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

    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { generation++ }
    LaunchedEffect(generation) {
        if (generation == 0) return@LaunchedEffect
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
            test = null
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
                    test = null
                    PushController.registerAgain(context)
                    generation++
                }
                CheckFix.SendTest -> {
                    val now = current ?: return@TroubleshootActions
                    val core = SemaphoreHost.current()?.host?.core() ?: return@TroubleshootActions
                    test = TestOutcome.Waiting
                    scope.launch(UiDispatcher) { test = runPushTest(now.mode, AndroidPushTester(context, core)) }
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
    while (!facts.accepted && facts.saved != null && facts.pushEnabled == true && waited < ACCEPT_WAIT_MS) {
        delay(500)
        waited += 500
        facts = AndroidPushFacts.read(context, context.findActivity())
    }
    return facts
}

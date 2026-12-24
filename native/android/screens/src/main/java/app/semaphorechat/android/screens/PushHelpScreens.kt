// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

object PushHelpTags {
    const val CARD = "push-delivery-card"
    const val CARD_ACTION = "push-delivery-action"
    const val SET_UP_ROW = "push-setup-row"
    const val TROUBLESHOOT_ROW = "push-troubleshoot-row"
    const val GET_APP = "push-get-app"
    const val SETUP_DONE = "push-setup-done"
    const val RUN_AGAIN = "push-run-again"
    const val CHECK_AGAIN = "push-check-again"
    const val TEST_RESULT = "push-test-result"
    fun check(id: PushCheckId) = "push-check-${id.name}"
    fun fix(id: PushCheckId) = "push-fix-${id.name}"
}

// ----- the status card at the top of Settings > Notifications --------------------------------------

/** How notifications arrive now, then the setup and troubleshoot rows. */
@Composable
internal fun DeliveryGroup(delivery: Load<DeliveryCard>, actions: DeliveryActions) {
    SettingsGroup(PushHelpText.DELIVERY) {
        when (delivery) {
            is Load.Ready -> DeliveryStatusCard(delivery.value, actions)
            else -> Box(Modifier.semantics { contentDescription = PushHelpText.CHECKING }) {
                Skeleton(SkeletonShape.TextLines(2))
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            ListRow(
                PushHelpText.SET_UP_ROW,
                leading = { Icon(Icons.Download, size = IconSize.Md) },
                chevron = true,
                onClick = actions.onOpenSetup,
                modifier = Modifier.testTag(PushHelpTags.SET_UP_ROW),
            )
            ListRow(
                PushHelpText.TROUBLESHOOT_ROW,
                leading = { Icon(Icons.Bug, size = IconSize.Md) },
                chevron = true,
                onClick = actions.onOpenTroubleshoot,
                modifier = Modifier.testTag(PushHelpTags.TROUBLESHOOT_ROW),
            )
        }
    }
}

@Composable
private fun DeliveryStatusCard(card: DeliveryCard, actions: DeliveryActions) {
    val palette = Kit.palette
    Card(modifier = Modifier.testTag(PushHelpTags.CARD)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.Top) {
            Icon(
                if (card.positive) Icons.BellRing else if (card.action == DeliveryAction.SystemSettings) Icons.BellOff else Icons.Info,
                size = IconSize.Md,
                colour = if (card.positive) palette.positive else if (card.action == DeliveryAction.SystemSettings) palette.danger else palette.warning,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(card.title, variant = TextVariant.Name)
                Text(card.line, variant = TextVariant.Meta, tone = TextTone.Secondary)
                card.action?.let { action ->
                    Button(
                        action.label(),
                        onClick = { actions.onAction(action) },
                        size = ButtonSize.Sm,
                        modifier = Modifier.testTag(PushHelpTags.CARD_ACTION),
                    )
                }
            }
        }
    }
}

// ----- the setup guide -----------------------------------------------------------------------------

/** "Set up push": install a distributor, pick one when there are several, then done. */
@Composable
fun PushSetupScreen(stage: Load<SetupStage>, actions: SetupActions, onBack: () -> Unit, stalled: Boolean = false) {
    SettingsFrame(PushHelpText.SETUP_TITLE, onBack) {
        when (stage) {
            is Load.Ready -> when (val value = stage.value) {
                SetupStage.Install -> InstallSteps(actions)
                is SetupStage.Choose -> ChooseDistributor(value, actions)
                is SetupStage.Connecting -> Card {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                        if (stalled) {
                            Icon(Icons.TriangleAlert, size = IconSize.Md, colour = Kit.palette.warning)
                        } else {
                            Spinner()
                        }
                        Text(PushHelpText.connecting(value.distributor), variant = TextVariant.Name)
                    }
                    Text(
                        if (stalled) PushHelpText.STALLED else PushHelpText.CONNECTING_HINT,
                        variant = TextVariant.Meta,
                        tone = TextTone.Secondary,
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                        if (stalled) {
                            Button(
                                PushHelpText.CHECK_AGAIN,
                                onClick = actions.onCheckAgain,
                                variant = ButtonVariant.Primary,
                                size = ButtonSize.Sm,
                                modifier = Modifier.testTag(PushHelpTags.CHECK_AGAIN),
                            )
                        }
                        Button(PushHelpText.TROUBLESHOOT_BUTTON, onClick = actions.onTroubleshoot, size = ButtonSize.Sm)
                    }
                }
                is SetupStage.Done -> Card(modifier = Modifier.testTag(PushHelpTags.SETUP_DONE)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.CircleCheck, size = IconSize.Md, colour = Kit.palette.positive)
                        Text(PushHelpText.done(value.distributor), variant = TextVariant.Name, modifier = Modifier.weight(1f))
                    }
                    Button(PushHelpText.DONE_BUTTON, onClick = actions.onDone, variant = ButtonVariant.Primary, size = ButtonSize.Sm)
                }
                SetupStage.AccountOff -> Card {
                    Text(PushHelpText.NEEDS_SWITCH, variant = TextVariant.Body, tone = TextTone.Secondary)
                }
                SetupStage.NoServerPush -> Card {
                    Text(PushHelpText.NO_SERVER_PUSH_SETUP, variant = TextVariant.Body, tone = TextTone.Secondary)
                }
            }
            else -> Skeleton(SkeletonShape.TextLines(3))
        }
    }
}

@Composable
private fun InstallSteps(actions: SetupActions) {
    Text(PushHelpText.SETUP_INTRO, tone = TextTone.Secondary)
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        Step(1, PushHelpText.STEP_1)
        Step(2, PushHelpText.STEP_2) {
            Button(
                PushHelpText.GET_APP,
                onClick = actions.onGetApp,
                variant = ButtonVariant.Primary,
                size = ButtonSize.Sm,
                startIcon = Icons.ExternalLink,
                modifier = Modifier.testTag(PushHelpTags.GET_APP),
            )
        }
        Step(3, PushHelpText.STEP_3)
    }
}

@Composable
private fun Step(number: Int, text: String, extra: (@Composable () -> Unit)? = null) {
    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.Top) {
        Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
            Text("$number.", variant = TextVariant.Name, tone = TextTone.Accent)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Text(text)
            extra?.invoke()
        }
    }
}

@Composable
private fun ChooseDistributor(stage: SetupStage.Choose, actions: SetupActions) {
    RadioGroup(
        label = PushHelpText.CHOOSE_TITLE,
        value = stage.chosen.orEmpty(),
        onValueChange = actions.onChoose,
        options = stage.options.map { RadioOption(it.packageName, it.label) },
    )
    Text(PushHelpText.CHOOSE_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
}

// ----- the troubleshooter --------------------------------------------------------------------------

/** "Troubleshoot notifications": the checks in order, each with its result and a fix. */
@Composable
fun PushTroubleshootScreen(model: TroubleshootModel, actions: TroubleshootActions, onBack: () -> Unit) {
    SettingsFrame(PushHelpText.TROUBLESHOOT_TITLE, onBack) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            model.checks.forEach { check -> CheckRow(check, actions) }
        }
        Text(PushHelpText.OTHER_DEVICES, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Button(
            PushHelpText.RUN_AGAIN,
            onClick = actions.onRunAgain,
            startIcon = Icons.RefreshCw,
            loading = model.running,
            fullWidth = true,
            modifier = Modifier.fillMaxWidth().testTag(PushHelpTags.RUN_AGAIN),
        )
    }
}

@Composable
private fun CheckRow(check: PushCheck, actions: TroubleshootActions) {
    val palette = Kit.palette
    Card(modifier = Modifier.testTag(PushHelpTags.check(check.id))) {
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.Top) {
            Box(Modifier.size(IconSize.Md.side), contentAlignment = Alignment.Center) {
                when (check.status) {
                    CheckStatus.Running -> Spinner(label = check.status.label)
                    CheckStatus.Passed -> Icon(Icons.CircleCheck, size = IconSize.Md, label = check.status.label, colour = palette.positive)
                    CheckStatus.Warning -> Icon(Icons.TriangleAlert, size = IconSize.Md, label = check.status.label, colour = palette.warning)
                    CheckStatus.Failed -> Icon(Icons.CircleX, size = IconSize.Md, label = check.status.label, colour = palette.danger)
                    CheckStatus.NotRun -> Icon(Icons.CircleAlert, size = IconSize.Md, label = check.status.label, colour = palette.textDim)
                }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(check.id.title, variant = TextVariant.Name)
                if (check.detail.isNotEmpty()) {
                    // The test's result replaces "Waiting" up to 30 s later: TalkBack says it.
                    val live = if (check.id == PushCheckId.Test) {
                        Modifier.testTag(PushHelpTags.TEST_RESULT).semantics { liveRegion = LiveRegionMode.Polite }
                    } else {
                        Modifier
                    }
                    Text(check.detail, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = live)
                }
                check.fix?.let { fix ->
                    Button(
                        fix.label,
                        onClick = { actions.onFix(fix) },
                        size = ButtonSize.Sm,
                        variant = if (fix == CheckFix.SendTest) ButtonVariant.Primary else ButtonVariant.Soft,
                        enabled = check.status != CheckStatus.Running,
                        modifier = Modifier.testTag(PushHelpTags.fix(check.id)),
                    )
                }
            }
        }
    }
}

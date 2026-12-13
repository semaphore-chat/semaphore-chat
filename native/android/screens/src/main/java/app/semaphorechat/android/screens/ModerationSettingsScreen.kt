// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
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
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour
import java.time.ZoneId

/**
 * Settings > Moderation (#1190): Bans, Timeouts and Log as tabs (a tab shows only to someone with
 * its right; one tab alone draws no tab row). Each list has its loading, failed and empty states;
 * a row the user may lift has Unban or Remove, which [actions] turns into the confirm with a
 * reason. The log has a filter, its count, and Load more while more entries match.
 */
@Composable
fun ModerationSettingsScreen(
    model: ModerationPageModel,
    actions: ModerationPageActions,
    onBack: () -> Unit,
    nowMs: Long = System.currentTimeMillis(),
    zone: ZoneId = ZoneId.systemDefault(),
) {
    SettingsFrame(ModerationSettingsText.TITLE, onBack) {
        Text(ModerationSettingsText.DESCRIPTION, tone = TextTone.Secondary)
        val tabs = model.tabs
        if (tabs == null) {
            Loading(ModerationSettingsText.LOADING_BANS, 3)
            return@SettingsFrame
        }
        if (tabs.size > 1) {
            Tabs(
                tabs = tabs.map { TabItem(it.name, it.label) },
                value = model.tab.name,
                onChange = { id -> ModerationTab.entries.firstOrNull { it.name == id }?.let(actions.onTab) },
                label = ModerationSettingsText.TABS,
                variant = TabsVariant.Segmented,
                fullWidth = true,
            )
        }
        when (model.tab) {
            ModerationTab.Bans -> Bans(model.bans, actions, nowMs, zone)
            ModerationTab.Timeouts -> Timeouts(model.timeouts, actions, nowMs, zone)
            ModerationTab.Log -> Log(model.log, actions, zone)
        }
    }
}

@Composable
private fun Loading(label: String, rows: Int) {
    Column(
        modifier = Modifier.semantics { contentDescription = label },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
    ) { repeat(rows) { Skeleton(SkeletonShape.TextLines(2)) } }
}

@Composable
private fun Failed(title: String, message: String, onRetry: () -> Unit) =
    Alert(AlertSeverity.Danger, message, title = title, action = AlertAction(ModerationSettingsText.TRY_AGAIN, onRetry))

@Composable
private fun Empty(text: String) {
    Card(Modifier.fillMaxWidth()) { Text(text, tone = TextTone.Secondary) }
}

@Composable
private fun Bans(bans: Load<List<BanItem>>, actions: ModerationPageActions, nowMs: Long, zone: ZoneId) {
    when (bans) {
        Load.Loading -> Loading(ModerationSettingsText.LOADING_BANS, 3)
        is Load.Failed -> Failed(ModerationSettingsText.BANS_FAILED, bans.message, actions.onRetry)
        is Load.Ready -> SettingsGroup(ModerationSettingsText.bannedUsers(bans.value.size)) {
            if (bans.value.isEmpty()) {
                Empty(ModerationSettingsText.NO_BANS)
                return@SettingsGroup
            }
            Column(Modifier.testTag(ModerationSettingsText.BANS_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                bans.value.forEach { ban ->
                    val (status, tone) = banStatus(ban.expiresAtMs, nowMs, zone)
                    ListedPerson(
                        person = ban.user,
                        status = status,
                        tone = tone,
                        lines = listOfNotNull(bannedLine(ban, zone), reasonLine(ban.reason)),
                        tag = ModerationSettingsText.banTag(ban.user.id),
                        lift = if (ban.canLift) {
                            Lift(ModerationSettingsText.UNBAN, ModerationSettingsText.unbanTag(ban.user.id)) { actions.onUnban(ban) }
                        } else {
                            null
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun Timeouts(timeouts: Load<List<TimeoutItem>>, actions: ModerationPageActions, nowMs: Long, zone: ZoneId) {
    when (timeouts) {
        Load.Loading -> Loading(ModerationSettingsText.LOADING_TIMEOUTS, 3)
        is Load.Failed -> Failed(ModerationSettingsText.TIMEOUTS_FAILED, timeouts.message, actions.onRetry)
        is Load.Ready -> SettingsGroup(ModerationSettingsText.activeTimeouts(timeouts.value.size)) {
            if (timeouts.value.isEmpty()) {
                Empty(ModerationSettingsText.NO_TIMEOUTS)
                return@SettingsGroup
            }
            Column(Modifier.testTag(ModerationSettingsText.TIMEOUTS_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                timeouts.value.forEach { timeout ->
                    val (status, tone) = timeoutStatus(timeout.expiresAtMs, nowMs, zone)
                    ListedPerson(
                        person = timeout.user,
                        status = status,
                        tone = tone,
                        lines = listOfNotNull(timedOutLine(timeout, zone), reasonLine(timeout.reason)),
                        tag = ModerationSettingsText.timeoutTag(timeout.user.id),
                        lift = if (timeout.canLift) {
                            Lift(ModerationSettingsText.REMOVE, ModerationSettingsText.liftTag(timeout.user.id)) { actions.onRemoveTimeout(timeout) }
                        } else {
                            null
                        },
                    )
                }
            }
        }
    }
}

/** A row's lift button: its label, test tag and action. */
private class Lift(val label: String, val tag: String, val onClick: () -> Unit)

/** A banned or timed-out member: face, name and chip, who and when, the reason, and Lift where allowed. */
@Composable
private fun ListedPerson(person: ModPerson, status: String, tone: PillTone, lines: List<String>, tag: String, lift: Lift?) {
    Card(Modifier.fillMaxWidth().testTag(tag)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Avatar(person.name, colour = personColour(person.id), size = AvatarSize.Sm, decorative = true, picture = person.avatarFileId)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
                Text(person.name, variant = TextVariant.Name, truncate = true)
                Pill(status, tone = tone, small = true)
            }
            lift?.let { Button(it.label, onClick = it.onClick, size = ButtonSize.Sm, modifier = Modifier.testTag(it.tag)) }
        }
        lines.forEachIndexed { index, line ->
            Text(line, variant = TextVariant.Meta, tone = if (index == 0) TextTone.Secondary else TextTone.Default)
        }
    }
}

private fun LogKind.icon(): ImageVector = when (this) {
    LogKind.Ban -> Icons.Ban
    LogKind.Unban -> Icons.LockOpen
    LogKind.Kick -> Icons.UserMinus
    LogKind.Timeout -> Icons.Timer
    LogKind.RemoveTimeout -> Icons.TimerOff
    LogKind.DeleteMessage -> Icons.Trash2
    LogKind.PinMessage -> Icons.Pin
    LogKind.UnpinMessage -> Icons.PinOff
    LogKind.Unknown -> Icons.History
}

@Composable
private fun Log(log: ModerationLogModel, actions: ModerationPageActions, zone: ZoneId) {
    val options = listOf(SelectOption("", ModerationSettingsText.ALL)) + LogKind.FILTERS.map { SelectOption(it.name, it.label) }
    SelectField(
        value = log.filter?.name.orEmpty(),
        onValueChange = { value -> actions.onFilter(LogKind.FILTERS.firstOrNull { it.name == value }) },
        options = options,
        label = ModerationSettingsText.FILTER,
        modifier = Modifier.fillMaxWidth(),
    )
    when (val rows = log.rows) {
        Load.Loading -> Loading(ModerationSettingsText.LOADING_LOG, 4)
        is Load.Failed -> Failed(ModerationSettingsText.LOG_FAILED, rows.message, actions.onRetry)
        is Load.Ready -> {
            if (rows.value.isEmpty()) {
                Empty(ModerationSettingsText.NO_LOG)
                return
            }
            Text(logCount(rows.value.size, log.total), variant = TextVariant.Meta, tone = TextTone.Secondary)
            Column(Modifier.testTag(ModerationSettingsText.LOG_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                rows.value.forEach { entry -> LogEntry(entry, zone) }
            }
            log.moreError?.let { Failed(ModerationSettingsText.MORE_FAILED, it, actions.onMore) }
            if (log.hasMore) {
                Button(
                    ModerationSettingsText.MORE,
                    onClick = { if (!log.loadingMore) actions.onMore() },
                    loading = log.loadingMore,
                    fullWidth = true,
                    modifier = Modifier.testTag(ModerationSettingsText.MORE_TAG),
                )
            } else {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    Text(ModerationSettingsText.END, variant = TextVariant.Meta, tone = TextTone.Dim)
                }
            }
        }
    }
}

@Composable
private fun LogEntry(entry: LogItem, zone: ZoneId) {
    Card(Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Icon(entry.kind.icon(), size = IconSize.Md)
            Pill(entry.kind.label, tone = entry.kind.tone, small = true)
            Box(Modifier.weight(1f)) {
                Text(moderationBy(entry.moderator), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
            }
        }
        Text(logDetail(entry))
        Text(moderationDateTime(entry.createdAtMs, zone), variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

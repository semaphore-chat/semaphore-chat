// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.BanItem
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LogItem
import app.semaphorechat.android.screens.LogKind
import app.semaphorechat.android.screens.ModPerson
import app.semaphorechat.android.screens.ModerationLogModel
import app.semaphorechat.android.screens.ModerationPageActions
import app.semaphorechat.android.screens.ModerationPageModel
import app.semaphorechat.android.screens.ModerationSettingsScreen
import app.semaphorechat.android.screens.ModerationTab
import app.semaphorechat.android.screens.TimeoutItem
import java.time.ZoneOffset

/** Settings > Moderation (#1190, part 2): each tab in each of its states. */

private const val NOW = 1_780_000_000_000L
private const val HOUR = 3_600_000L
private const val DAY = 24 * HOUR

private val ADA = ModPerson("u-ada", "Ada Lovelace")
private val BO = ModPerson("u-bo", "Bo")
private val KAI = ModPerson("u-kai", "Kai Okafor")
private val ZARA = ModPerson("u-zara", "zara")
private val LONG = ModPerson("u-long", "Maximiliana Wolfeschlegelsteinhausenbergerdorff the Third")
private val ALL_TABS = ModerationTab.entries.toList()

private val BANS = listOf(
    BanItem(KAI, ADA, "Raid from another server", NOW - 2 * HOUR, null, canLift = true),
    BanItem(ZARA, BO, null, NOW - 3 * DAY, NOW + 4 * DAY, canLift = true),
    BanItem(BO, ADA, "Spam", NOW - 40 * DAY, NOW - DAY, canLift = false),
)

private val TIMEOUTS = listOf(
    TimeoutItem(KAI, ADA, "Cool off for a bit", NOW - 5 * 60_000, NOW + 5 * 60_000, canLift = true),
    TimeoutItem(ZARA, BO, null, NOW - HOUR, NOW + DAY, canLift = false),
)

private val LOG = listOf(
    LogItem("l1", LogKind.Ban, ADA, KAI, "Raid from another server", NOW - 2 * HOUR),
    LogItem("l2", LogKind.Timeout, ADA, KAI, "Cool off for a bit", NOW - 5 * 60_000, durationSeconds = 600),
    LogItem("l3", LogKind.DeleteMessage, BO, ZARA, "Off topic", NOW - 3 * HOUR, targetMessageId = "9f1c2d3e4b5a"),
    LogItem("l4", LogKind.Unban, null, BO, null, NOW - DAY),
    LogItem("l5", LogKind.PinMessage, ADA, null, null, NOW - 2 * DAY, targetMessageId = "77aa88bb99cc"),
    LogItem("l6", LogKind.Unknown, ADA, null, null, NOW - 3 * DAY),
)

@Composable
private fun Page(model: ModerationPageModel) =
    ModerationSettingsScreen(model, ModerationPageActions(), onBack = {}, nowMs = NOW, zone = ZoneOffset.UTC)

private fun bans(value: Load<List<BanItem>>) = ModerationPageModel(ALL_TABS, ModerationTab.Bans, bans = value)
private fun timeouts(value: Load<List<TimeoutItem>>) = ModerationPageModel(ALL_TABS, ModerationTab.Timeouts, timeouts = value)
private fun log(value: ModerationLogModel) = ModerationPageModel(ALL_TABS, ModerationTab.Log, log = value)

val MODERATION_SETTINGS_STORIES: List<Story> = listOf(
    Story("moderation-settings-loading") { Page(ModerationPageModel()) },
    // Bans.
    Story("moderation-settings-bans") { Page(bans(Load.Ready(BANS))) },
    Story("moderation-settings-bans-loading") { Page(bans(Load.Loading)) },
    Story("moderation-settings-bans-failed") { Page(bans(Load.Failed("You need the View ban list permission."))) },
    Story("moderation-settings-bans-empty") { Page(bans(Load.Ready(emptyList()))) },
    Story("moderation-settings-bans-long") {
        Page(bans(Load.Ready(listOf(BanItem(LONG, LONG, "A very long reason. ".repeat(20), NOW - HOUR, NOW + 30 * DAY, canLift = true)))))
    },
    // Only the lists (VIEW_BAN_LIST, no log): two tabs.
    Story("moderation-settings-lists-only") {
        Page(ModerationPageModel(listOf(ModerationTab.Bans, ModerationTab.Timeouts), ModerationTab.Bans, bans = Load.Ready(BANS)))
    },
    // Timeouts.
    Story("moderation-settings-timeouts") { Page(timeouts(Load.Ready(TIMEOUTS))) },
    Story("moderation-tab-timeouts-only") {
        Page(ModerationPageModel(listOf(ModerationTab.Timeouts), ModerationTab.Timeouts, timeouts = Load.Ready(TIMEOUTS)))
    },
    Story("moderation-settings-timeouts-empty") { Page(timeouts(Load.Ready(emptyList()))) },
    Story("moderation-settings-timeouts-failed") { Page(timeouts(Load.Failed("The server answered with an error. Try again in a moment."))) },
    // The log.
    Story("moderation-settings-log") { Page(log(ModerationLogModel(Load.Ready(LOG), total = 40))) },
    Story("moderation-settings-log-end") { Page(log(ModerationLogModel(Load.Ready(LOG), total = LOG.size))) },
    Story("moderation-settings-log-filtered") {
        Page(log(ModerationLogModel(Load.Ready(LOG.filter { it.kind == LogKind.Ban }), filter = LogKind.Ban, total = 1)))
    },
    Story("moderation-settings-log-loading-more") { Page(log(ModerationLogModel(Load.Ready(LOG), total = 40, loadingMore = true))) },
    Story("moderation-settings-log-more-failed") {
        Page(log(ModerationLogModel(Load.Ready(LOG), total = 40, moreError = "The server answered with an error. Try again in a moment.")))
    },
    Story("moderation-settings-log-empty") { Page(log(ModerationLogModel(Load.Ready(emptyList())))) },
    Story("moderation-settings-log-loading") { Page(log(ModerationLogModel())) },
    // Only the log (VIEW_MODERATION_LOGS, no ban list): no tab row.
    Story("moderation-settings-log-only") {
        Page(ModerationPageModel(listOf(ModerationTab.Log), ModerationTab.Log, log = ModerationLogModel(Load.Ready(LOG), total = 6)))
    },
)

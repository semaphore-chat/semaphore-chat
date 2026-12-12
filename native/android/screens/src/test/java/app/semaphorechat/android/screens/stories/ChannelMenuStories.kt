// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.ChannelLevelModel
import app.semaphorechat.android.screens.ChannelMenuActions
import app.semaphorechat.android.screens.ChannelMenuModel
import app.semaphorechat.android.screens.ChannelMenuSheet
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen

/** Friday 18 September 2026, 20:30 UTC. */
private val FORMAT = ChatFormat.fixed(1_789_763_400_000L)

private val DEFAULT = ChannelLevelModel(own = null, defaultLevel = ChannelLevel.Mentions)
private val MUTED = ChannelLevelModel(own = ChannelLevel.Nothing, defaultLevel = ChannelLevel.Mentions)

private val READY = ChannelMenuModel("general", unread = true, level = DEFAULT)

/** The future rows (#1171 search, #1161 pins), so their place can be reviewed now. */
private val WITH_SLOTS = ChannelMenuActions(onSearch = {}, onPins = {}, onCopyLink = {})

/** As the app opens it signed in: "Copy link" is always there (#1177). */
private val APP = ChannelMenuActions(onCopyLink = {})

/** As the app opens it: with search (#1171) and pins (#1161). */
private val APP_PINS = ChannelMenuActions(onSearch = {}, onPins = {}, onCopyLink = {})

@Composable
private fun Under(name: String = "general") = ChatScreen(
    ChatHeaderModel(name, community = "Lumen Studio", members = true, menu = true),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

@Composable
private fun Menu(model: ChannelMenuModel, levels: Boolean = false, actions: ChannelMenuActions = APP) {
    Under(model.name)
    ChannelMenuSheet(open = true, model = model, levelsOpen = levels, onLevelsOpenChange = {}, actions = actions, onClose = {})
}

val CHANNEL_MENU_STORIES: List<Story> = listOf(
    Story("screen-channel-menu-header") { Under() },
    Story("screen-channel-menu") { Menu(READY) },
    Story("screen-channel-menu-read") { Menu(READY.copy(unread = false)) },
    Story("screen-channel-menu-loading") { Menu(READY.copy(level = null)) },
    Story("screen-channel-menu-muted") { Menu(READY.copy(level = MUTED)) },
    Story("screen-channel-menu-marking") { Menu(READY.copy(markingRead = true)) },
    Story("screen-channel-menu-mark-failed") { Menu(READY.copy(markFailed = true)) },
    Story("screen-channel-menu-slots") { Menu(READY.copy(pinnedCount = 3), actions = WITH_SLOTS) },
    Story("screen-channel-menu-pins") { Menu(READY.copy(pinnedCount = 4), actions = APP_PINS) },
    Story("screen-channel-menu-long-name") {
        Menu(READY.copy(name = "a-channel-name-that-goes-on-and-on-past-the-edge-of-any-phone"))
    },
    Story("screen-channel-menu-levels") { Menu(READY, levels = true) },
    Story("screen-channel-menu-levels-own") { Menu(READY.copy(level = MUTED), levels = true) },
    Story("screen-channel-menu-load-failed") { Menu(READY.copy(level = null, levelLoadFailed = true)) },
    Story("screen-channel-menu-levels-load-failed") { Menu(READY.copy(level = null, levelLoadFailed = true), levels = true) },
    Story("screen-channel-menu-levels-failed") { Menu(READY.copy(levelFailed = true), levels = true) },
)

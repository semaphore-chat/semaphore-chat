// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.InNamedTheme
import app.semaphorechat.android.kit.stories.STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WIDE_STORY_SIZES
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.kit.voice.IncomingCallScreen
import app.semaphorechat.android.screens.SignOutDialog
import app.semaphorechat.android.screens.SignOutPhase
import app.semaphorechat.android.screens.StartScreen
import app.semaphorechat.android.screens.StartState

/** A phone, a foldable unfolded and a tablet in landscape. */
private val SIZES = STORY_SIZES.take(1) + WIDE_STORY_SIZES.filter { it.name == "foldable" || it.name == "tablet-landscape" }

private val none: () -> Unit = {}

/** The call bar's place under the list, beside another room's chat. */
private fun lounge(id: String, theme: String) = Story(id, SIZES) {
    InNamedTheme(theme) {
        WideLounge(
            selectedChannelId = WIDE_CHANNEL,
            callSlot = {
                CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            },
        ) { WideChat() }
    }
}

private fun call(id: String, theme: String) = Story(id, SIZES) {
    InNamedTheme(theme) { WideLounge(phonePane = PhonePane.Centre) { WideCall() } }
}

/** The app in named themes: colored and gradient frames around the islands, and high contrast. */
internal val THEME_STORIES: List<Story> = listOf(
    lounge("screen-theme-northern-lights-lounge", "northern-lights"),
    lounge("screen-theme-fire-truck-lounge", "fire-truck"),
    lounge("screen-theme-sherbet-lounge", "sherbet"),
    lounge("screen-theme-chalkboard-lounge", "chalkboard"),
    call("screen-theme-northern-lights-call", "northern-lights"),
    call("screen-theme-fire-truck-call", "fire-truck"),
    call("screen-theme-sherbet-call", "sherbet"),
    Story("screen-theme-sherbet-dialog") {
        InNamedTheme("sherbet") { SignOutDialog(SignOutPhase.Confirming, none, none) }
    },
    Story("screen-theme-northern-lights-sheet", SIZES) {
        InNamedTheme("northern-lights") {
            WideLounge()
            Sheet(open = true, onClose = none, title = "Invite people") { Text("A sheet over a gradient frame.") }
        }
    },
    Story("screen-theme-fire-truck-ring") {
        InNamedTheme("fire-truck") { IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none) }
    },
    Story("screen-theme-cherry-cola-ring") {
        InNamedTheme("cherry-cola") { IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none) }
    },
    Story("screen-theme-pine-ring") {
        InNamedTheme("pine") { IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none) }
    },
    Story("screen-theme-fire-truck-ring-banner") {
        InNamedTheme("fire-truck") { IncomingCallBanner("Priya Raman", isGroup = false, onJoin = none, onDecline = none) }
    },
    Story("screen-theme-fire-truck-start") {
        InNamedTheme("fire-truck") { StartScreen(StartState.Starting, onRetry = none, onOtherServer = none) }
    },
)

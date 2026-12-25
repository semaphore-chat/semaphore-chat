// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.screens.LocalAuthorColours
import app.semaphorechat.android.kit.stories.WithRoleColours
import app.semaphorechat.android.kit.stories.STORY_BLUE
import app.semaphorechat.android.kit.stories.STORY_PINK
import app.semaphorechat.android.kit.stories.STORY_GREEN
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.screens.PinsText
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PinItem
import app.semaphorechat.android.screens.PinsActions
import app.semaphorechat.android.screens.PinsModel
import app.semaphorechat.android.screens.PinsSheet

/** Friday 18 September 2026, 20:30 UTC. */
private val FORMAT = ChatFormat.fixed(1_789_763_400_000L)
private const val HOUR = 3_600_000L
private const val DAY = 24 * HOUR

private val PINS = listOf(
    PinItem("m1", null, "u-ana", "Ana Lima", sentAtMs = 1_789_763_400_000L - HOUR, text = "Launch checklist is in the doc, read it before Friday."),
    PinItem("m2", "p1", "u-kofi", "Kofi", sentAtMs = 1_789_763_400_000L - DAY, text = "Staging is back up. Use the new URL from now on."),
    PinItem("m3", null, "u-mei", "Mei", sentAtMs = 1_789_763_400_000L - 40 * DAY, text = "", files = 3),
    PinItem("m4", null, "u-ana", "Ana Lima", sentAtMs = 1_789_763_400_000L - 400 * DAY, text = "House rules", files = 1),
)

private val LONG = PinItem(
    "long",
    null,
    "u-long",
    "Someone with a display name that will not fit on any phone screen at all",
    sentAtMs = 1_789_763_400_000L - 2 * HOUR,
    text = "A long pinned message that goes on and on about the release plan, the freeze, who signs off, " +
        "and what to do when the build breaks at midnight, well past the width of the row.",
)

@Composable
private fun Under() = ChatScreen(
    ChatHeaderModel("general", community = "Lumen Studio", members = true, menu = true),
    ChatModel(face = ChatFace.Ready, atStart = true),
    FORMAT,
    ChatActions(),
)

@Composable
private fun Pins(model: PinsModel) {
    Under()
    PinsSheet(open = true, model = model, format = FORMAT, actions = PinsActions(), onClose = {})
}

val PINS_STORIES: List<Story> = listOf(
    Story("screen-pins-role-colours") {
        WithRoleColours {
            CompositionLocalProvider(LocalAuthorColours provides mapOf("u-ana" to STORY_PINK, "u-kofi" to STORY_GREEN, "u-long" to STORY_BLUE)) {
                Pins(PinsModel(Load.Ready(listOf(LONG) + PINS), canUnpin = true))
            }
        }
    },
    Story("screen-pins") { Pins(PinsModel(Load.Ready(PINS))) },
    Story("screen-pins-can-unpin") { Pins(PinsModel(Load.Ready(PINS), canUnpin = true)) },
    Story("screen-pins-previews") {
        fun picture(id: String, look: AttachmentLook) = AttachmentModel(id, "$id.png", "image/png", 1000, look, thumbnail = true)
        WithImages {
            Pins(
                PinsModel(
                    Load.Ready(
                        listOf(
                            PINS[2].copy(preview = picture("img-wide", AttachmentLook.Image)),
                            PINS[1].copy(files = 1, preview = picture("img-tall", AttachmentLook.Video)),
                            PINS[3].copy(preview = picture("broken", AttachmentLook.Image)),
                            LONG.copy(files = 2, preview = picture("img-long", AttachmentLook.Image)),
                        ),
                    ),
                    canUnpin = true,
                ),
            )
        }
    },
    Story("screen-pins-loading") { Pins(PinsModel(Load.Loading)) },
    Story("screen-pins-empty") { Pins(PinsModel(Load.Ready(emptyList()))) },
    Story("screen-pins-failed") { Pins(PinsModel(Load.Failed("The server answered with an error. Try again in a moment."))) },
    Story("screen-pins-unpin-failed") { Pins(PinsModel(Load.Ready(PINS), canUnpin = true, unpinFailed = true)) },
    Story("screen-pins-long") { Pins(PinsModel(Load.Ready(listOf(LONG) + PINS), canUnpin = true)) },
    Story("screen-pins-many") {
        Pins(PinsModel(Load.Ready((1..20).map { PINS[it % PINS.size].copy(messageId = "m-$it") }), canUnpin = true))
    },
)

/** The pins beside the chat at Wide, and the sheet below. */
internal val PANEL_PINS_STORIES: List<Story> = listOf(
    Story("screen-panel-pins", ALL_STORY_SIZES) { PanelPins(PinsModel(Load.Ready(listOf(LONG) + PINS), canUnpin = true)) },
    Story("screen-panel-pins-empty", ALL_STORY_SIZES) { PanelPins(PinsModel(Load.Ready(emptyList()))) },
)

@Composable
private fun PanelPins(model: PinsModel) = WithSidePanel(PinsText.TITLE, wideChat = { WideChat(listShown = false) }) { inPanel ->
    PinsSheet(open = true, model = model, format = FORMAT, actions = PinsActions(), onClose = {}, inPanel = inPanel)
}

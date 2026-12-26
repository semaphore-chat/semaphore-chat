// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import app.semaphorechat.android.kit.stories.LargeText
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.ThemeGrid
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.PasswordField
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Slider
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.TriState
import app.semaphorechat.android.kit.TriStateValue

private val none: (Boolean) -> Unit = {}
private val noneFloat: (Float) -> Unit = {}
private val noneTri: (TriStateValue) -> Unit = {}
private const val TRI_LACK = "You need Send messages to change this."

@Composable
private fun Page(content: @Composable () -> Unit) {
    Column(Modifier.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) { content() }
}

private val LEVELS = listOf(
    RadioOption("all", "All messages", "Get notified for every message in channels."),
    RadioOption("mentions", "Only @mentions", "Only get notified when someone mentions you."),
    RadioOption("none", "Nothing", "No channel notifications. You can still choose per channel."),
)

private val MODES = listOf(RadioOption("light", "Light"), RadioOption("dark", "Dark"))

private val noneString: (String) -> Unit = {}

private fun percent(value: Float) = "${value.toInt()}%"

val CONTROL_KIT_STORIES: List<Story> = listOf(
    Story("kit-tri-state-states") {
        Page {
            TriState("Send messages", TriStateValue.Deny, noneTri, description = "Send messages and thread replies", hint = "Inherit: allowed")
            TriState("Attach files", TriStateValue.Inherit, noneTri, hint = "Inherit: allowed")
            TriState("Add reactions", TriStateValue.Allow, noneTri)
            TriState("Speak", TriStateValue.Inherit, noneTri, blocked = setOf(TriStateValue.Deny, TriStateValue.Allow), reason = TRI_LACK)
            TriState("Video", TriStateValue.Allow, noneTri, enabled = false, reason = "Only someone above this role can change it.")
            Card { TriState("Share screen", TriStateValue.Inherit, noneTri) }
        }
    },
    Story("kit-tri-state-long-label") {
        Page {
            TriState(
                "Delete anyone's message, and read the text of messages a moderator removed",
                TriStateValue.Inherit,
                noneTri,
                description = "Applies to messages from people ranked below you, in this channel and in its threads",
                hint = "Uses each person's roles.",
            )
            TriState("Averyveryverylongunbrokenpermissionnamewithoutanyspaces", TriStateValue.Allow, noneTri)
        }
    },
    Story("kit-password-field") {
        Page {
            PasswordField("hunter2 hunter2", noneString, "Password", helper = "At least 12 characters")
            PasswordField("hunter2 hunter2", noneString, "Password", visible = true)
            PasswordField("short", noneString, "New password", error = "Use at least 12 characters", visible = false)
            PasswordField("hunter2", noneString, "Password", enabled = false)
            Card {
                PasswordField("hunter2 hunter2", noneString, "On a card", visible = true)
            }
        }
    },
    Story("kit-switch-states") {
        Page {
            Switch(true, none, "Notifications", description = "Show notifications for new messages and mentions.")
            Switch(false, none, "Direct messages", description = "Get notified for every direct message.")
            Switch(true, none, "Notification sounds")
            Switch(false, none, "Do Not Disturb")
            Switch(true, none, "Match system", description = "Follow your device's light or dark setting.", enabled = false)
            Switch(false, none, "Background notifications", description = "Not available on this device.", enabled = false)
        }
    },
    Story("kit-switch-long-label") {
        Page {
            Switch(
                true,
                none,
                "Show notifications for every new message and mention in every channel of every community I am in",
                description = "A long description that has to wrap onto a second line and then a third on a narrow phone screen without moving the switch.",
            )
            Switch(false, none, "Short")
        }
    },
    Story("kit-switch-on-card") {
        Page {
            Card {
                Switch(true, none, "Notification sounds", description = "Play a sound when a notification arrives.")
                Switch(false, none, "Do Not Disturb", enabled = false)
            }
        }
    },
    Story("kit-switch-hidden-label") {
        Page {
            Switch(true, none, "Mute", labelHidden = true)
            Switch(false, none, "Mute", labelHidden = true, enabled = false)
        }
    },
    Story("kit-radio-group-states") {
        Page {
            RadioGroup("Default for channels", "mentions", noneString, LEVELS)
            RadioGroup("Disabled", "all", noneString, LEVELS, enabled = false)
        }
    },
    Story("kit-radio-group-horizontal") {
        Page {
            RadioGroup("Mode", "dark", noneString, MODES, horizontal = true)
            RadioGroup("Mode", "light", noneString, MODES, horizontal = true, enabled = false)
            RadioGroup("Mode", "dark", noneString, MODES, labelHidden = true, horizontal = true)
        }
    },
    Story("kit-radio-group-option-disabled-long") {
        Page {
            RadioGroup(
                "Sound",
                "default",
                noneString,
                listOf(
                    RadioOption("default", "Default"),
                    RadioOption("mention", "Mention", enabled = false),
                    RadioOption(
                        "dm",
                        "A direct message sound with a name long enough that it wraps on a narrow phone screen",
                        "And a description that goes on and on to show how the circle keeps its place beside the first line.",
                    ),
                ),
            )
        }
    },
    Story("kit-select-states") {
        Page {
            SelectField(
                "https",
                noneString,
                listOf(SelectOption("https", "https://"), SelectOption("http", "http://")),
                "Protocol",
            )
            SelectField(
                "https",
                noneString,
                listOf(SelectOption("https", "https://"), SelectOption("http", "http://")),
                "Protocol",
                enabled = false,
            )
        }
    },
    Story("kit-slider-states") {
        Page {
            Slider("Volume", 0f, noneFloat, formatValue = ::percent)
            Slider("Volume", 40f, noneFloat, formatValue = ::percent)
            Slider("Volume", 100f, noneFloat, formatValue = ::percent)
            Slider("Volume", 60f, noneFloat, formatValue = ::percent, enabled = false)
        }
    },
    Story("kit-slider-long-label") {
        Page {
            Slider(
                "Microphone input volume for the headset connected to this phone over Bluetooth",
                70f,
                noneFloat,
                formatValue = ::percent,
            )
            Slider("Hidden label", 25f, noneFloat, labelHidden = true)
        }
    },
    Story("kit-slider-on-card") {
        Page {
            Card {
                Slider("Output volume", 80f, noneFloat, formatValue = ::percent)
                Slider("Output volume", 80f, noneFloat, formatValue = ::percent, enabled = false)
            }
        }
    },
    // Three in a row on a phone, more where there is room; the chosen one has a ring and a check.
    Story("kit-theme-grid-dark", ALL_STORY_SIZES) {
        Page { ThemeGrid("Dark themes", "northern-lights", noneString, themeOptions(dark = true)) }
    },
    Story("kit-theme-grid-light") { Page { ThemeGrid("Light themes", "custom", noneString, themeOptions(dark = false)) } },
    Story("kit-theme-grid-none-chosen") { Page { ThemeGrid("Dark themes", null, noneString, themeOptions(dark = true).take(5)) } },
    Story("kit-theme-grid-large-text") {
        LargeText { Page { ThemeGrid("Light themes", "permanent-marker", noneString, themeOptions(dark = false).takeLast(5)) } }
    },
    Story("kit-theme-grid-on-card") { Page { Card { ThemeGrid("Dark themes", "midnight", noneString, themeOptions(dark = true).take(4)) } } },
)

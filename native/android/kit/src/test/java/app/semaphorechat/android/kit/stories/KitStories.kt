// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.roleColour
import app.semaphorechat.android.kit.NameColourPreview
import app.semaphorechat.android.kit.ColourSwatch
import app.semaphorechat.android.kit.ColourField
import app.semaphorechat.android.kit.ColourDot
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

private val none: () -> Unit = {}

/** Every `kit-*` story that isn't in an area list of its own name (chat, voice and so on). */
val KIT_STORIES: List<Story> get() = BASIC_KIT_STORIES + FEEDBACK_KIT_STORIES + FRAME_KIT_STORIES

/** A labelled group of states inside an island. */
@Composable
internal fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text(title, variant = TextVariant.Meta, tone = TextTone.Dim)
        content()
    }
}

/**
 * A page where the one control given the interaction source has keyboard focus, so the focus
 * ring is rendered. Only one control can hold focus, so a focused story has one.
 */
@Composable
private fun FocusedPage(content: @Composable ColumnScope.(MutableInteractionSource) -> Unit) {
    // A real focus needs a window with focus, which the render has not; the control sees the same
    // interaction a keyboard focus emits.
    val source = remember { MutableInteractionSource() }
    LaunchedEffect(Unit) {
        // Frames, not a delay: the control must be collecting before the interaction is emitted.
        androidx.compose.runtime.withFrameNanos { }
        androidx.compose.runtime.withFrameNanos { }
        source.emit(FocusInteraction.Focus())
    }
    StoryPage { content(source) }
}

@Composable
internal fun StoryPage(gap: androidx.compose.ui.unit.Dp = Tokens.Space.Lg, content: @Composable ColumnScope.() -> Unit) {
    Island(
        modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
        padding = SurfacePadding.Lg,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(gap), content = content)
    }
}

/** Text, buttons, fields, rows and colours; the other areas are their own files. */
private val BASIC_KIT_STORIES: List<Story> = listOf(
    Story("kit-text") {
        StoryPage {
            TextVariant.entries.forEach { Text("${it.name}: The quick brown fox", variant = it) }
            Section("Tones") {
                TextTone.entries.forEach { Text("${it.name} tone", tone = it) }
            }
            Section("Truncate") {
                Text(
                    "A very long line of text that does not fit on one line of a phone and is cut",
                    truncate = true,
                )
                Text("A very long line of text that wraps onto a second line when it is not truncated")
            }
        }
    },
    Story("kit-button") {
        StoryPage {
            Section("Variants") {
                ButtonVariant.entries.forEach { Button(it.name, none, variant = it) }
            }
            Section("Sizes, icon, loading, disabled") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    Button("Small", none, variant = ButtonVariant.Primary, size = ButtonSize.Sm)
                    Button("Medium", none, variant = ButtonVariant.Primary)
                    Button("Large", none, variant = ButtonVariant.Primary, size = ButtonSize.Lg)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Button("Send", none, variant = ButtonVariant.Primary, startIcon = Icons.Send)
                    Button("Saving", none, variant = ButtonVariant.Primary, loading = true)
                    Button("Off", none, variant = ButtonVariant.Primary, enabled = false)
                }
                Button("Sign in", none, variant = ButtonVariant.Primary, fullWidth = true)
            }
        }
    },
    Story("kit-icon-button") {
        StoryPage {
            Section("Variants") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    IconButtonVariant.entries.forEach { IconButton(Icons.Mic, it.name, none, variant = it) }
                }
            }
            Section("Sizes") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    ButtonSize.entries.forEach { IconButton(Icons.Settings, it.name, none, size = it, variant = IconButtonVariant.Soft) }
                }
            }
            Section("Selected, badge, loading, disabled") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    IconButton(Icons.MicOff, "Mute", none, selected = true)
                    IconButton(Icons.Mic, "Mute", none, selected = false)
                    IconButton(Icons.Bell, "Notifications", none, badge = 3)
                    IconButton(Icons.Inbox, "Inbox", none, badge = 120)
                    IconButton(Icons.Send, "Send", none, loading = true, variant = IconButtonVariant.Primary)
                    IconButton(Icons.Plus, "Add", none, enabled = false)
                }
            }
        }
    },
    Story("kit-focus-button") {
        FocusedPage { focus ->
            Section("Primary, focused") { Button("Sign in", none, interactionSource = focus, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true) }
            Section("Soft, not focused") { Button("Cancel", none) }
        }
    },
    Story("kit-focus-icon-button") {
        FocusedPage { focus ->
            Section("Ghost, focused") { IconButton(Icons.Settings, "Settings", none, interactionSource = focus) }
            Section("Primary, not focused") { IconButton(Icons.Send, "Send", none, variant = IconButtonVariant.Primary) }
        }
    },
    Story("kit-focus-list-row") {
        FocusedPage { focus ->
            Section("Selected, focused") {
                ListRow("design", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, selected = true, interactionSource = focus, onClick = none)
            }
            Section("Plain, not focused") {
                ListRow("general", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, onClick = none)
            }
        }
    },
    Story("kit-focus-list-row-plain") {
        FocusedPage { focus ->
            Section("Plain, focused") {
                ListRow("general", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, interactionSource = focus, onClick = none)
            }
            Section("Card, not focused") { Card(onClick = none) { Text("A card", variant = TextVariant.Name) } }
        }
    },
    Story("kit-focus-card") {
        FocusedPage { focus ->
            Card(interactionSource = focus, onClick = none) { Text("Focused card", variant = TextVariant.Name) }
        }
    },
    Story("kit-text-field") {
        StoryPage {
            TextField("", {}, label = "Server", placeholder = "https://chat.example.com", type = TextFieldType.Url, required = true)
            TextField("priya", {}, label = "Username", helper = "The name you sign in with")
            TextField("hunter2", {}, label = "Password", type = TextFieldType.Password, error = "That password is wrong")
            TextField("", {}, label = "Search", labelHidden = true, placeholder = "Search", shape = TextFieldShape.Round, startIcon = Icons.Search)
            TextField("Read only", {}, label = "Disabled", enabled = false)
        }
    },
    Story("kit-list-row") {
        // A list's rows touch: the gaps are the rows' own height.
        StoryPage(gap = Tokens.Space.None) {
            ListRow("general", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, onClick = none)
            ListRow("announcements", leading = { app.semaphorechat.android.kit.Icon(Icons.Megaphone) }, unread = true, onClick = none)
            ListRow("design", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, selected = true, onClick = none)
            ListRow(
                "design",
                leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) },
                selected = true,
                trailing = {
                    IconButton(Icons.Settings, "Settings", none, size = ButtonSize.Sm)
                    IconButton(Icons.Bell, "Notifications", none, size = ButtonSize.Sm, variant = IconButtonVariant.Soft, badge = 3)
                },
                onClick = none,
            )
            ListRow("archive", leading = { app.semaphorechat.android.kit.Icon(Icons.Hash) }, muted = true, onClick = none)
            ListRow(
                "Priya Raman",
                secondary = "Typing a very long status message that will not fit",
                size = ListRowSize.Lg,
                leading = { Avatar("Priya Raman", colour = personColour("u-priya"), presence = Presence.Online) },
                trailingLabel = "12:04",
                onClick = none,
            )
            ListRow("Settings", leading = { app.semaphorechat.android.kit.Icon(Icons.Settings) }, chevron = true, onClick = none)
            ListRow("Joining voice", leading = { app.semaphorechat.android.kit.Icon(Icons.Headphones) }, busy = true)
            ListRow("Unavailable", leading = { app.semaphorechat.android.kit.Icon(Icons.Lock) }, enabled = false, onClick = none)
        }
    },
    // The compact row: a long list of people that only takes a press's height each.
    Story("kit-list-row-sm") {
        StoryPage(gap = Tokens.Space.None) {
            listOf("Priya Raman", "Sam", "A name far too long to ever fit on one row of a phone screen").forEach { name ->
                ListRow(name, size = ListRowSize.Sm, leading = { Avatar(name, colour = personColour(name), size = AvatarSize.Sm) }, onClick = none)
            }
            ListRow("Selected", size = ListRowSize.Sm, leading = { Avatar("Selected", size = AvatarSize.Sm) }, selected = true, onClick = none)
        }
    },
    Story("kit-colour-field") { WithRoleColours { ColourFieldStory(STORY_PINK) } },
    Story("kit-colour-field-none") { WithRoleColours { ColourFieldStory(null) } },
    Story("kit-colour-field-custom") { WithRoleColours { ColourFieldStory("#123abc") } },
    Story("kit-colour-field-invalid") { WithRoleColours { ColourFieldStory("#12zz") } },
    Story("kit-colour-field-disabled") { WithRoleColours { ColourFieldStory(STORY_BLUE, enabled = false) } },
    // A role's colour: the pill's dot, a row's name with what follows it, and the dot in a list.
    Story("kit-role-colour") {
        WithRoleColours {
            Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Pill("Moderator", dotColour = roleColour(STORY_GREEN))
                ListRow("Priya Raman", primaryColour = roleColour(STORY_PINK), secondary = "In a coloured role", primarySuffix = "· 8:19 PM")
                ListRow(
                    "Someone With A Display Name Long Enough To Never Fit On One Phone Row",
                    primaryColour = roleColour(STORY_ORANGE),
                    primarySuffix = "· Yesterday",
                )
                ListRow("Moderator", leading = { ColourDot(STORY_BLUE) })
            }
        }
    },
)

@Composable
private fun ColourFieldStory(value: String?, enabled: Boolean = true) {
    Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        ColourField(
            "Name colour",
            value,
            onChange = {},
            swatches = listOf(
                ColourSwatch(STORY_PINK, "Pink"),
                ColourSwatch(STORY_ORANGE, "Orange"),
                ColourSwatch(STORY_GREEN, "Green"),
                ColourSwatch(STORY_BLUE, "Blue"),
                ColourSwatch(STORY_PURPLE, "Purple"),
            ),
            noneLabel = "No colour",
            helper = "Adjusted where needed so it stays readable on each theme.",
            enabled = enabled,
        )
        NameColourPreview("Photo walk crew", value)
    }
}

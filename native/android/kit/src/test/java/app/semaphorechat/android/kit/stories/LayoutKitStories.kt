// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarShape
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Dock
import app.semaphorechat.android.kit.DockDivider
import app.semaphorechat.android.kit.DockItem
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.kit.layout.ThreeIslands
import app.semaphorechat.android.kit.personColour

private val none: () -> Unit = {}

@Composable
private fun LayoutDock() {
    Dock(
        label = "Communities",
        start = {
            IconButton(
                Icons.Inbox,
                label = "Inbox",
                onClick = none,
                variant = IconButtonVariant.Primary,
                badge = 9,
                current = true,
            )
            DockDivider()
        },
        end = {
            DockDivider()
            IconButton(Icons.LayoutGrid, label = "All communities", onClick = none, variant = IconButtonVariant.Soft)
        },
    ) {
        DockItem("Couch Co-op", "c-couch", none, current = true)
        DockItem("Lumen Studio", "c-lumen", none, newMessages = true)
        DockItem("Friday LAN", "c-lan", none, mentions = 2)
    }
}

@Composable
private fun ChannelRow(name: String, selected: Boolean = false, unread: Boolean = false) {
    ListRow(
        name,
        leading = { Icon(Icons.Hash) },
        selected = selected,
        unread = unread,
        onClick = none,
    )
}

@Composable
private fun Channels(rows: Int) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        item(key = "header") {
            Card(modifier = Modifier.padding(bottom = Tokens.Space.Sm)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
                ) {
                    Avatar(
                        "Couch Co-op",
                        colour = personColour("c-couch"),
                        shape = AvatarShape.Rounded,
                        size = AvatarSize.Lg,
                        decorative = true,
                    )
                    Column(Modifier.weight(1f)) {
                        Text("Couch Co-op", variant = TextVariant.Name, truncate = true)
                        Text("moss.social", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                    }
                    IconButton(Icons.Settings, label = "Community settings", onClick = none)
                }
            }
        }
        val names = listOf("general", "clips", "lfg", "memes")
        items(rows) { index ->
            val name = if (index < names.size) names[index] else "channel-${index + 1}"
            ChannelRow(name, selected = index == 0, unread = index == 1)
        }
        item(key = "voice") {
            Column(
                modifier = Modifier.padding(top = Tokens.Space.Md),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            ) {
                Text("Voice rooms", variant = TextVariant.Section, tone = TextTone.Secondary, heading = true)
                Card(modifier = Modifier.padding(vertical = Tokens.Space.Xs)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                    ) {
                        Text("Squad Up", variant = TextVariant.BodyStrong, modifier = Modifier.weight(1f), truncate = true)
                        Pill("You're here", tone = PillTone.Accent)
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                    ) {
                        Avatar("dropbear", colour = personColour("u-dropbear"), presence = Presence.Online, size = AvatarSize.Sm)
                        Avatar("pri", colour = personColour("u-pri"), presence = Presence.Online, size = AvatarSize.Sm)
                        Text("2 people here", variant = TextVariant.Meta, tone = TextTone.Secondary)
                    }
                }
            }
        }
    }
}

@Composable
private fun Conversation() {
    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Tokens.Space.Xl, vertical = Tokens.Space.Md),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Text("general", variant = TextVariant.Title, heading = true, modifier = Modifier.weight(1f), truncate = true)
            IconButton(Icons.Search, label = "Search", onClick = none, variant = IconButtonVariant.Soft)
            IconButton(Icons.Users, label = "Members", onClick = none, variant = IconButtonVariant.Soft)
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Tokens.Space.Xl, vertical = Tokens.Space.Md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            listOf(
                Triple("dropbear", "8:41", "found the clip from last night, it is somehow even better in slow motion"),
                Triple("pri", "8:43", "send it over, the couch demands it"),
                Triple("aiko", "8:47", "also lfg for tonight? we are one short for the co-op run"),
                Triple("kwam3", "8:52", "in, but give me ten minutes to find a headset that works"),
                Triple("alexk", "8:53", "ten minutes it is. Squad Up at nine?"),
            ).forEach { (who, at, line) ->
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    Avatar(who, colour = personColour("u-$who"), decorative = true)
                    Column(Modifier.weight(1f)) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                        ) {
                            Text(who, variant = TextVariant.Name)
                            Text(at, variant = TextVariant.Meta, tone = TextTone.Secondary)
                        }
                        Text(line, variant = TextVariant.Body)
                    }
                }
            }
        }
        Box(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = Tokens.Space.Lg, vertical = Tokens.Space.Lg),
        ) {
            TextField(
                "",
                {},
                label = "Message general",
                labelHidden = true,
                placeholder = "Message #general",
                shape = TextFieldShape.Round,
            )
        }
    }
}

@Composable
private fun CallBarSample() {
    Card {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            Column(Modifier.weight(1f)) {
                Text("Squad Up", variant = TextVariant.BodyStrong, truncate = true)
                Text("Connected, 42:10", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
            }
            IconButton(Icons.MicOff, label = "Unmute", onClick = none)
            Button("Leave", onClick = none, variant = ButtonVariant.Danger, size = ButtonSize.Sm)
        }
    }
}

@Composable
private fun ChatStory(
    phonePane: PhonePane = PhonePane.Centre,
    dock: Boolean = true,
    call: Boolean = false,
    rows: Int = 4,
    right: Boolean = false,
) {
    ThreeIslands(
        right = if (right) ({ Text("Members", variant = TextVariant.Title, heading = true, modifier = Modifier.padding(Tokens.Space.Sm)) }) else null,
        rightLabel = "Members",
        left = { Channels(rows) },
        leftLabel = "Channels",
        centre = { Conversation() },
        centreLabel = "general in Couch Co-op",
        dock = if (dock) ({ LayoutDock() }) else null,
        callSlot = if (call) ({ CallBarSample() }) else null,
        phonePane = phonePane,
    )
}

@Composable
private fun SettingsNav() {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(
            "Community settings",
            variant = TextVariant.Title,
            heading = true,
            truncate = true,
            modifier = Modifier.padding(bottom = Tokens.Space.Sm),
        )
        listOf("General", "Roles", "Channels", "Members", "Invites", "Moderation", "Emoji", "Danger zone").forEach {
            ListRow(it, selected = it == "Roles", onClick = none)
        }
    }
}

@Composable
private fun SettingsSection() {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.Space.Xl),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
    ) {
        Text("Roles", variant = TextVariant.Title, heading = true)
        Text(
            "Choose what each role can do in this community.",
            variant = TextVariant.Body,
            tone = TextTone.Secondary,
        )
        Switch(true, {}, "Manage messages", description = "Delete and pin messages in every channel.")
        Switch(false, {}, "Manage members", description = "Kick and time out members.")
        Switch(true, {}, "Mention everyone", description = "Notify the whole community.")
    }
}

@Composable
private fun SettingsStory(
    phonePane: PhonePane,
    call: Boolean = false,
) {
    SettingsLayout(
        nav = { SettingsNav() },
        navLabel = "Community settings sections",
        content = { SettingsSection() },
        contentLabel = "Roles",
        callSlot = if (call) ({ CallBarSample() }) else null,
        phonePane = phonePane,
    )
}

val LAYOUT_KIT_STORIES: List<Story> = listOf(
    Story("kit-three-islands-chat", sizes = ALL_STORY_SIZES) { ChatStory() },
    Story("kit-three-islands-phone-left", sizes = ALL_STORY_SIZES) { ChatStory(phonePane = PhonePane.Left) },
    Story("kit-three-islands-in-call", sizes = ALL_STORY_SIZES) { ChatStory(call = true) },
    Story("kit-three-islands-no-dock", sizes = ALL_STORY_SIZES) { ChatStory(dock = false) },
    Story("kit-three-islands-right-open", sizes = ALL_STORY_SIZES) { ChatStory(right = true) },
    Story("kit-three-islands-long-left", sizes = ALL_STORY_SIZES) { ChatStory(rows = 40) },
    Story("kit-settings-layout-section", sizes = ALL_STORY_SIZES) {
        SettingsStory(phonePane = PhonePane.Centre)
    },
    Story("kit-settings-layout-phone-nav", sizes = ALL_STORY_SIZES) {
        SettingsStory(phonePane = PhonePane.Left)
    },
    Story("kit-settings-layout-in-call", sizes = ALL_STORY_SIZES) {
        SettingsStory(phonePane = PhonePane.Centre, call = true)
    },
)

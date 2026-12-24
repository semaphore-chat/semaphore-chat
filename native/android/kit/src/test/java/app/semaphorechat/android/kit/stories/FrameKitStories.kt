// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Dock
import app.semaphorechat.android.kit.DockDivider
import app.semaphorechat.android.kit.DockItem
import app.semaphorechat.android.kit.ProfileCover
import app.semaphorechat.android.kit.ProfileCoverSkeleton
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

private val none: () -> Unit = {}

/** Surfaces, pages, the dock, tabs, sheets and the profile cover. */
internal val FRAME_KIT_STORIES: List<Story> = listOf(
    Story("kit-surfaces") {
        Column(
            modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Text("On the ground", tone = TextTone.Secondary)
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Button("Soft on ground", none)
                Button("Ghost", none, variant = ButtonVariant.Ghost)
            }
            Island {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    Text("Island", variant = TextVariant.Section)
                    Button("Soft on island", none)
                    Card {
                        Text("Card", variant = TextVariant.Name)
                        Text("A grouped block in the fill colour.", tone = TextTone.Secondary)
                        Button("Soft on card", none)
                    }
                    Card(selected = true, onClick = none) {
                        Text("Selected card", variant = TextVariant.Name)
                    }
                    Card(padding = SurfacePadding.Lg) {
                        Card { Text("A card on a card takes the surface colour") }
                    }
                }
            }
        }
    },
    Story("kit-sign-in") {
        Column(modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md)) {
            Island(padding = SurfacePadding.Lg) {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
                    Text("Sign in", variant = TextVariant.Title, heading = true)
                    Text("Use the account you have on your community's server.", tone = TextTone.Secondary)
                    TextField("https://chat.example.com", {}, label = "Server", type = TextFieldType.Url)
                    TextField("priya", {}, label = "Username")
                    TextField("", {}, label = "Password", type = TextFieldType.Password, placeholder = "Password")
                    Alert(AlertSeverity.Danger, "That username and password do not match.", announce = false)
                    Button("Sign in", none, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
                    Button("Forgot password", none, variant = ButtonVariant.Text, fullWidth = true)
                }
            }
        }
    },
    Story("kit-dock") {
        Column(
            modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            Dock("Communities", end = {
                DockDivider()
                IconButton(Icons.LayoutGrid, label = "All communities", onClick = none, variant = IconButtonVariant.Soft)
            }) {
                DockItem("Couch Co-op", "c-couch", none, newMessages = true)
                DockItem("Lumen Studio", "c-lumen", none, current = true, mentions = 1)
                DockItem("Trailheads", "c-trail", none, mentions = 120)
                DockItem("Synth Club", "c-synth", none)
            }
            Dock("Communities", end = {
                DockDivider()
                IconButton(Icons.LayoutGrid, label = "All communities", onClick = none, variant = IconButtonVariant.Soft)
            }) {
                (1..12).forEach { DockItem("Community $it", "c$it", none, current = it == 2, newMessages = it % 3 == 0) }
            }
            Dock("Communities", end = {
                IconButton(Icons.LayoutGrid, label = "All communities", onClick = none, variant = IconButtonVariant.Soft)
            }) {}
            // The Inbox first, as the place shown, with its count (the web's ShellDock).
            Dock("Communities", start = {
                IconButton(Icons.Inbox, label = "Inbox", onClick = none, variant = IconButtonVariant.Primary, badge = 7, current = true)
                DockDivider()
            }, end = {
                DockDivider()
                IconButton(Icons.LayoutGrid, label = "All communities", onClick = none, variant = IconButtonVariant.Soft)
            }) {
                DockItem("Couch Co-op", "c-couch", none, newMessages = true)
                DockItem("Lumen Studio", "c-lumen", none, mentions = 1)
            }
        }
    },
    Story("kit-tabs") {
        val inbox = listOf(TabItem("all", "All", 7), TabItem("messages", "Messages", 5), TabItem("mentions", "Mentions", 2))
        Column(
            modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            Section("Segmented, full width (the phone inbox)") {
                Tabs(inbox, "all", {}, "Inbox", variant = TabsVariant.Segmented, fullWidth = true)
                Tabs(inbox, "mentions", {}, "Inbox", variant = TabsVariant.Segmented, fullWidth = true)
            }
            Section("Segmented, natural widths, no counts") {
                Tabs(inbox.map { it.copy(count = null) }, "messages", {}, "Inbox", variant = TabsVariant.Segmented)
            }
            Section("Underline") {
                Tabs(inbox, "all", {}, "Inbox")
                Tabs(
                    listOf(TabItem("a", "Overview"), TabItem("b", "Members", 1200), TabItem("c", "Disabled", enabled = false)),
                    "b",
                    {},
                    "Settings",
                )
            }
            Section("On a card") {
                Card { Tabs(inbox, "messages", {}, "Inbox", variant = TabsVariant.Segmented, fullWidth = true) }
            }
        }
    },
    Story("kit-sheet-second-page") {
        Column(Modifier.fillMaxWidth().padding(Tokens.Space.Md)) {
            Text("The screen under the sheet")
        }
        Sheet(open = true, onClose = none, title = "Notifications", onBack = none) {
            ListRow("All messages")
            ListRow("Only @mentions")
        }
    },
    Story("kit-sheet") {
        Column(Modifier.fillMaxWidth().padding(Tokens.Space.Md)) {
            Text("The screen under the sheet")
        }
        Sheet(open = true, onClose = none, title = "All communities") {
            ListRow("Lumen Studio", secondary = "1 mention", selected = true)
            ListRow("Trailheads", secondary = "New messages", unread = true)
            ListRow("Synth Club", secondary = "Quiet")
        }
    },
    Story("kit-profile-cover") {
        StoryPage {
            Section("Banner and avatar pictures, online") {
                WithImages {
                    ProfileCover("Priya Raman", colour = personColour("u-priya"), avatarFileId = "avatar-warm-priya", bannerFileId = "img-banner", presence = Presence.Online)
                }
            }
            Section("No banner: their colour; offline") {
                ProfileCover("Sam Lee", colour = personColour("u-sam"), presence = Presence.Offline)
            }
            Section("No colour: the neutral fill; banner loading, picture broken") {
                WithImages {
                    ProfileCover("Noor", avatarFileId = "broken-noor", bannerFileId = "slow-banner")
                }
            }
            Section("Loading") { ProfileCoverSkeleton() }
        }
    },
)

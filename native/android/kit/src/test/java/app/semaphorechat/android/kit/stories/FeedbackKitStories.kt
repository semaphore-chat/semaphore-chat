// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import app.semaphorechat.android.design.Icons
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarStack
import app.semaphorechat.android.kit.Badge
import app.semaphorechat.android.kit.BadgeTone
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.StackPerson
import app.semaphorechat.android.kit.AvatarShape
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.personColour

private val none: () -> Unit = {}

/** Avatars, spinners, alerts, badges, pills and skeletons. */
internal val FEEDBACK_KIT_STORIES: List<Story> = listOf(
    Story("kit-avatar") {
        StoryPage {
            Section("Sizes") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    AvatarSize.entries.forEach { Avatar("Priya Raman", colour = personColour("u-priya"), size = it) }
                }
            }
            Section("People's colours") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    listOf("a", "A", "foobar", "u-sam", "u-lee", "u-ana", "u-kim").forEach {
                        Avatar(it, colour = personColour(it))
                    }
                }
            }
            Section("Pictures: a person, a community, speaking, with presence, loading, failed") {
                WithImages {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.CenterVertically) {
                        Avatar("Priya Raman", colour = personColour("u-priya"), size = AvatarSize.Lg, picture = "avatar-warm-priya")
                        Avatar("Club", colour = personColour("c-club"), shape = AvatarShape.Rounded, size = AvatarSize.Lg, picture = "avatar-club")
                        Avatar("Sam Lee", colour = personColour("u-sam"), presence = Presence.Speaking, picture = "avatar-sam")
                        Avatar("Sam Lee", colour = personColour("u-sam"), presence = Presence.Online, picture = "avatar-sam")
                        Avatar("Noor", colour = personColour("u-noor"), picture = "slow-noor")
                        Avatar("Ivan", colour = personColour("u-ivan"), picture = "broken-ivan")
                    }
                }
            }
            Section("Presence: online, away, offline, speaking") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.CenterVertically) {
                    Presence.entries.forEach { Avatar("Sam Lee", colour = personColour("u-sam"), presence = it) }
                }
            }
            Section("Speaking, rounded speaking, on a card") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Lg), verticalAlignment = Alignment.CenterVertically) {
                    Avatar("Sam Lee", colour = personColour("u-sam"), presence = Presence.Speaking)
                    Avatar("Sam Lee", colour = personColour("u-sam"), size = AvatarSize.Lg, presence = Presence.Speaking)
                    Avatar("Club", colour = personColour("c-club"), shape = AvatarShape.Rounded, size = AvatarSize.Lg, presence = Presence.Speaking)
                }
                Card {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
                        Avatar("Noor Haddad", colour = personColour("u-noor"), presence = Presence.Speaking)
                        Avatar("Noor Haddad", colour = personColour("u-noor"), presence = Presence.Online)
                    }
                }
            }
            Section("Readable ink on every people colour") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    Tokens.People.Colours.forEachIndexed { index, colour -> Avatar("P $index", colour = colour, size = AvatarSize.Sm) }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    listOf(0xFFFFFF, 0x000000, 0x777777, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x808080).forEach {
                        Avatar("Mid Grey", colour = androidx.compose.ui.graphics.Color(0xFF000000 or it.toLong()), size = AvatarSize.Sm)
                    }
                }
            }
            Section("No colour, communities") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.CenterVertically) {
                    Avatar("No Colour")
                    Avatar("Semaphore Club", shape = AvatarShape.Rounded, size = AvatarSize.Lg)
                    Avatar("Semaphore Club", shape = AvatarShape.Rounded, size = AvatarSize.Xl, colour = personColour("c-club"))
                }
            }
        }
    },
    Story("kit-spinner") {
        StoryPage {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Lg), verticalAlignment = Alignment.CenterVertically) {
                SpinnerSize.entries.forEach { Spinner(size = it) }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Spinner(label = "Loading messages")
                Text("Loading messages", tone = TextTone.Secondary)
            }
        }
    },
    Story("kit-alert-compact") {
        Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Alert(AlertSeverity.Info, "Replay includes voices: Mike", action = AlertAction("Settings", Icons.Settings, none), onClose = none, compact = true)
            Alert(
                AlertSeverity.Info,
                "Replay includes voices: A person with a very long display name, Priya Raman, Sam Okafor, Noor Haddad",
                action = AlertAction("Settings", Icons.Settings, none),
                onClose = none,
                compact = true,
            )
        }
    },
    Story("kit-alert") {
        Column(
            modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Alert(AlertSeverity.Info, "A new version is ready.", title = "Update", action = AlertAction("Restart", none), onClose = none)
            Alert(AlertSeverity.Success, "Your profile was saved.")
            Alert(AlertSeverity.Info, "dropbear is calling you.", action = AlertAction("Join", positive = true, onClick = none))
            Alert(
                AlertSeverity.Warning,
                "You are offline. Messages you send now go out when the connection is back, which can take a while.",
                title = "Offline",
                action = AlertAction("Retry", none),
                secondaryAction = AlertAction("Details", none),
            )
            Alert(AlertSeverity.Danger, "Could not reach the server at chat.example.com", title = "Sign-in failed", oneLine = true, onClose = none)
            Island(padding = SurfacePadding.Md) {
                Alert(AlertSeverity.Info, "On an island the alert stands out in the fill colour.")
            }
        }
    },
    Story("kit-badge") {
        StoryPage {
            Section("Counts, accent and danger") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    listOf(1, 9, 42, 99, 100, 12345).forEach { Badge("$it mentions", count = it) }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    listOf(1, 9, 42, 99, 100).forEach { Badge("$it mentions", count = it, tone = BadgeTone.Danger) }
                    Badge("new messages", dot = true)
                    Badge("new messages", dot = true, tone = BadgeTone.Danger)
                }
            }
            Section("On a card") {
                Card { Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) { Badge("3", count = 3); Badge("3", count = 3, tone = BadgeTone.Danger) } }
            }
        }
    },
    Story("kit-pill") {
        StoryPage {
            PillTone.entries.forEach { tone ->
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    Pill("You're here", tone = tone)
                    Pill("Live", tone = tone, dot = true)
                    Pill("Small", tone = tone, small = true)
                }
            }
            Pill("A pill with a label much too long to fit on the width of a phone screen at all")
        }
    },
    Story("kit-skeleton") {
        StoryPage {
            Section("Text, one and three lines") {
                Skeleton(SkeletonShape.TextLines())
                Skeleton(SkeletonShape.TextLines(3))
            }
            Section("Circles and a block") {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    AvatarSize.entries.forEach { Skeleton(SkeletonShape.Circle(it)) }
                }
                Skeleton(SkeletonShape.Rect(Tokens.Density.Touch.Control.Md))
            }
            Card { Skeleton(SkeletonShape.TextLines(2)) }
        }
    },
    Story("kit-avatar-stack") {
        val people = listOf("Priya Raman", "Sam Lee", "Noor Haddad", "Ivan Petrov", "Mae Chen").mapIndexed { i, n -> StackPerson("u-$i", n) }
        StoryPage {
            Section("One, three, five (+2)") {
                AvatarStack(people.take(1))
                AvatarStack(people.take(3))
                AvatarStack(people)
            }
            Section("Speaking: first, middle, last") {
                AvatarStack(people.take(3).mapIndexed { i, p -> p.copy(speaking = i == 0) })
                AvatarStack(people.take(3).mapIndexed { i, p -> p.copy(speaking = i == 1) })
                AvatarStack(people.take(3).mapIndexed { i, p -> p.copy(speaking = i == 2) })
                AvatarStack(people.map { it.copy(speaking = true) }, max = 4, size = AvatarSize.Md)
            }
            Section("On a card") { Card { AvatarStack(people, size = AvatarSize.Xs) } }
        }
    },
)

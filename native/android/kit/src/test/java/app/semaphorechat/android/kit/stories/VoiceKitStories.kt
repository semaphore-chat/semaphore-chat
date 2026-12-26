// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.kit.voice.AudioOutputSheet
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.CallControlButton
import app.semaphorechat.android.kit.voice.CallControlStyle
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.CallWindowTile
import app.semaphorechat.android.kit.voice.FocusedStream
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.kit.voice.IncomingCallScreen
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.QualityBars
import app.semaphorechat.android.kit.voice.label
import app.semaphorechat.android.kit.voice.ScreenShareTile
import app.semaphorechat.android.kit.voice.SoundTile
import app.semaphorechat.android.kit.voice.SoundTileState
import app.semaphorechat.android.kit.voice.SpeakingAvatar
import app.semaphorechat.android.kit.voice.VideoTile
import androidx.compose.ui.Alignment
import app.semaphorechat.android.kit.voice.Viewfinder
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.gridBucket
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density

private val none: () -> Unit = {}
private val hold: (Boolean) -> Unit = {}

private val VideoParticipant = VoiceParticipant("u-1", "Priya Raman", speaking = true)

/** The call's small window, wide and tall, at about the sizes Android gives it. */
@Composable
private fun Window(tile: CallTile?, fallback: VoiceParticipant? = null, line: String? = null, micOff: Boolean = false, name: String? = null) {
    Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        CallWindowTile(tile, fallback, line, micOff, Modifier.size(240.dp, 135.dp), name)
        CallWindowTile(tile, fallback, line, micOff, Modifier.size(108.dp, 240.dp), name)
    }
}

@Composable
private fun SmallestWindows(line: String) {
    Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        CallWindowTile(null, VideoParticipant, line, micOff = true, Modifier.size(108.dp, 192.dp))
        CallWindowTile(null, VideoParticipant, line, micOff = true, Modifier.size(192.dp, 108.dp))
        CallWindowTile(null, VideoParticipant, line, micOff = true, Modifier.size(258.dp, 108.dp))
    }
}

@Composable
private fun Labelled(label: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(label, variant = app.semaphorechat.android.kit.TextVariant.Meta, tone = app.semaphorechat.android.kit.TextTone.Secondary)
        content()
    }
}

@Composable
private fun Grid(count: Int, people: List<VoiceParticipant> = voiceRoom(count)) {
    Card(Modifier.fillMaxSize().padding(Tokens.Space.Sm)) {
        Box(Modifier.fillMaxSize()) { ParticipantGrid(people) }
    }
}

/** Android's largest font size. */
@Composable
private fun LargestFont(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
}

@Composable
private fun ReplayGrid() {
    Grid(
        4,
        voiceRoom(4).mapIndexed { i, p ->
            when (i) {
                1 -> p.copy(replay = "${p.name}'s replay includes voices", muted = true)
                2 -> p.copy(name = "A person with a very long display name", replay = "A person with a very long display name's replay includes voices")
                else -> p
            }
        },
    )
}

private val OUTPUTS = listOf(
    AudioOutputOption("speaker", AudioOutputKind.Speaker),
    AudioOutputOption("earpiece", AudioOutputKind.Earpiece),
    AudioOutputOption("bt", AudioOutputKind.Bluetooth, "Galaxy Buds Pro"),
    AudioOutputOption("wired", AudioOutputKind.Wired),
)

val VOICE_KIT_STORIES: List<Story> = listOf(
    Story("kit-speaking-avatar") {
        Column(Modifier.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
            for (size in listOf(AvatarSize.Md, AvatarSize.Xl)) {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xl)) {
                    SpeakingAvatar("Priya Raman", colourId = "u-1", size = size)
                    SpeakingAvatar("Sam Okafor", colourId = "u-2", size = size, speaking = true)
                    SpeakingAvatar("Noor Haddad", colourId = "u-3", size = size, muted = true)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xl)) {
                    SpeakingAvatar("Ivan Petrov", colourId = "u-4", size = size, deafened = true)
                    SpeakingAvatar("Mae Lindqvist", colourId = "u-5", size = size, serverMuted = true)
                    SpeakingAvatar("Tomas Weber", colourId = "u-6", size = size, speaking = true, deafened = true, serverMuted = true)
                }
            }
        }
    },
    Story("kit-call-control-button") {
        Column(Modifier.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                CallControlButton(Icons.Mic, "Mute", caption = "Mute", onClick = none)
                CallControlButton(Icons.MicOff, "Unmute", caption = "Muted", onClick = none, style = CallControlStyle.Active, stateDescription = "Muted")
                CallControlButton(Icons.PhoneOff, "Leave call", caption = "Leave", onClick = none, style = CallControlStyle.Danger)
                CallControlButton(Icons.Volume2, "Audio output", caption = "Output", onClick = none, enabled = false)
            }
        }
    },
    Story("kit-sound-tile") {
        Column(Modifier.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Box(Modifier.weight(1f)) { SoundTile("Airhorn", "\uD83D\uDCEF", onClick = none) }
                Box(Modifier.weight(1f)) { SoundTile("Crickets", null, onClick = none) }
                Box(Modifier.weight(1f)) { SoundTile("Rimshot", "\uD83E\uDD41", onClick = none, state = SoundTileState.Starting) }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Box(Modifier.weight(1f)) { SoundTile("Sad trombone", "\uD83C\uDFBA", onClick = none, state = SoundTileState.Playing) }
                Box(Modifier.weight(1f)) { SoundTile("Applause", "\uD83D\uDC4F", onClick = none, enabled = false) }
                Box(Modifier.weight(1f)) { SoundTile("A sound with a name far too long", "\uD83D\uDD14", onClick = none) }
            }
        }
    },
    Story("kit-incoming-call-banner") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("A 1:1 call") { IncomingCallBanner("Priya Raman", isGroup = false, onJoin = none, onDecline = none) }
            Labelled("A group call") { IncomingCallBanner("Launch crew 🚀", isGroup = true, onJoin = none, onDecline = none) }
            Labelled("While in another call") {
                IncomingCallBanner("Priya Raman", isGroup = false, onJoin = none, onDecline = none, elsewhere = "Lounge")
            }
            Labelled("A long name") {
                IncomingCallBanner(
                    "Maximilian Alexander Featherstonehaugh-Montgomery the Third",
                    isGroup = false,
                    onJoin = none,
                    onDecline = none,
                    elsewhere = "Late-night co-working and lo-fi beats lounge",
                )
            }
        }
    },
    Story("kit-incoming-call-screen") { IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none) },
    Story("kit-incoming-call-pictures") {
        WithImages {
            Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Labelled("A 1:1 call, the caller's picture") {
                    IncomingCallBanner("Priya Raman", isGroup = false, onJoin = none, onDecline = none, picture = "avatar-warm-priya")
                }
                Labelled("Still loading: initials") {
                    IncomingCallBanner("Sam", isGroup = false, onJoin = none, onDecline = none, picture = "slow-sam")
                }
            }
        }
    },
    Story("kit-incoming-call-screen-picture") {
        WithImages { IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none, picture = "avatar-warm-priya") }
    },
    Story("kit-incoming-call-screen-answering") {
        IncomingCallScreen("Priya Raman", isGroup = false, onAnswer = none, onDecline = none, answering = true)
    },
    Story("kit-incoming-call-screen-group-long") {
        IncomingCallScreen("Launch crew 🚀 and the late-night design review group", isGroup = true, onAnswer = none, onDecline = none)
    },
    Story("kit-call-bar") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("Connected") {
                CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            }
            Labelled("Muted") {
                CallBar("Lounge", "Connected", muted = true, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            }
            Labelled("Deafened") {
                CallBar("Standup", "Connected", muted = true, deafened = true, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            }
            Labelled("Connecting") {
                CallBar("Lounge", "Connecting…", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, busy = true, onOpen = none, onResume = none)
            }
            Labelled("Reconnecting") {
                CallBar("Lounge", "Reconnecting voice (3)…", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, busy = true, onOpen = none, onResume = none)
            }
            Labelled("Long name") {
                CallBar(
                    "A voice room with a name too long to fit on a phone",
                    "Reconnecting voice (12)…",
                    muted = true, deafened = true, onMute = none, onDeafen = none, onLeave = none, busy = true, onOpen = none,
                    onResume = none,
                )
            }
        }
    },
    Story("kit-call-bar-on-hold") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("On hold: Resume where the mic button is") {
                CallBar(
                    "Priya Raman", "Connected", muted = true, deafened = true,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onHold = true, onResume = none,
                )
            }
            Labelled("Long name") {
                CallBar(
                    "A group call with a name too long to fit on a phone",
                    "Connected",
                    muted = true, deafened = true, onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onHold = true, onResume = none,
                )
            }
            Labelled("Push to talk, on hold") {
                CallBar(
                    "Priya Raman", "Connected", muted = true, deafened = true,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onPushToTalk = hold, onHold = true, onResume = none,
                )
            }
        }
    },
    Story("kit-call-bar-push-to-talk") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("Idle: the mic is closed") {
                CallBar(
                    "Lounge", "Connected · 5 here", muted = false, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onPushToTalk = hold, pushToTalkHeld = false,
                    onResume = none,
                )
            }
            Labelled("Held: the mic is open") {
                CallBar(
                    "Lounge", "Connected · 5 here", muted = false, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onPushToTalk = hold, pushToTalkHeld = true,
                    onResume = none,
                )
            }
            Labelled("Muted: a tap unmutes") {
                CallBar(
                    "Lounge", "Connected · 5 here", muted = true, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    onResume = none,
                )
            }
            Labelled("No mic permission: a tap asks for it") {
                CallBar(
                    "Lounge", "Connected · 5 here", muted = true, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    micLabel = "Allow the microphone to speak",
                    onResume = none,
                )
            }
        }
    },
    Story("kit-call-bar-mic-refused") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            listOf("You can't speak in this channel", "Timed out: you can listen until 14:30").forEach { why ->
                CallBar(
                    "Lounge", "Connected · 5 here", muted = true, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    micLabel = why, micEnabled = false, onResume = none,
                )
            }
        }
    },
    Story("kit-call-bar-camera-flip") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("Your camera is on") {
                CallBar(
                    "Lounge", "Connected · 5 here", muted = false, deafened = false,
                    onMute = none, onDeafen = none, onLeave = none, onOpen = none,
                    cameraOn = true, onFlipCamera = none,
                    onResume = none,
                )
            }
        }
    },
    Story("kit-quality-bars") {
        Column(Modifier.padding(Tokens.Space.Lg), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            CallQuality.entries.forEach { quality ->
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    QualityBars(quality)
                    Text(quality.name + " · " + quality.label())
                }
            }
        }
    },
    Story("kit-call-bar-poor-connection") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("Poor") {
                CallBar("Lounge", "Connected · 5 here", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none, quality = CallQuality.Poor)
            }
            Labelled("Lost, long name") {
                CallBar(
                    "A voice room with a name too long to fit on a phone",
                    "Connected · 12 here",
                    muted = true, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, quality = CallQuality.Lost,
                    onResume = none,
                )
            }
        }
    },
    Story("kit-participant-grid-quality") {
        Grid(4, voiceRoom(4).mapIndexed { i, p -> p.copy(quality = if (i == 1) CallQuality.Poor else if (i == 3) CallQuality.Lost else p.quality) })
    },
    Story("kit-participant-grid-quality-12") {
        Grid(12, voiceRoom(12).mapIndexed { i, p -> p.copy(quality = if (i % 4 == 1) CallQuality.Poor else if (i % 4 == 3) CallQuality.Lost else p.quality) })
    },
    Story("kit-participant-grid-replay") { ReplayGrid() },
    // Camera tiles carry the mark in their name strip.
    Story("kit-participant-grid-replay-video") {
        val names = listOf("Priya Raman", "A person with a very long display name")
        Column(Modifier.fillMaxSize().padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            names.forEach { name ->
                val person = VideoParticipant.copy(name = name, video = FakeVideoSurface, replay = "$name's replay includes voices")
                VideoTile(person, gridBucket(3), person.video, Modifier.weight(1f).fillMaxWidth())
            }
        }
    },
    Story("kit-participant-grid-replay-large-font") { LargestFont { ReplayGrid() } },
    Story("kit-participant-grid-sound") {
        Grid(
            4,
            voiceRoom(4).mapIndexed { i, p ->
                when (i) {
                    1 -> p.copy(sound = TileSound("\uD83D\uDCEF", "Airhorn"))
                    2 -> p.copy(sound = TileSound(null, "A soundboard sound with a very long name"))
                    else -> p
                }
            },
        )
    },
    Story("kit-participant-grid-sound-12") {
        Grid(12, voiceRoom(12).map { it.copy(sound = TileSound(null, "Rimshot"), quality = CallQuality.Poor) })
    },
    // The chip beside a poor connection, over a camera that has the mute marks in the other corner.
    Story("kit-video-tile-sound-quality") {
        val person = VideoParticipant.copy(
            video = FakeVideoSurface,
            cameraTrack = "cam",
            cameraWatched = true,
            muted = true,
            deafened = true,
            serverMuted = true,
            quality = CallQuality.Poor,
            sound = TileSound("\uD83D\uDCEF", "A soundboard sound with a very long name"),
        )
        Grid(4, voiceRoom(4).mapIndexed { i, p -> if (i < 2) person.copy(id = p.id, name = p.name, self = p.self) else p })
    },
    Story("kit-participant-grid-1") { Grid(1) },
    Story("kit-participant-grid-2") { Grid(2) },
    Story("kit-participant-grid-4") { Grid(4) },
    Story("kit-participant-grid-7") { Grid(7) },
    Story("kit-participant-grid-12") { Grid(12) },
    Story("kit-participant-grid-13") { Grid(13) },
    Story("kit-participant-grid-long-names") {
        val long = "An extraordinarily long display name that will not fit in any tile"
        Grid(4, voiceRoom(4).mapIndexed { i, p -> if (i % 2 == 0) p.copy(name = long) else p.copy(name = "Wolfeschlegelsteinhausenbergerdorff") })
    },
    Story("kit-participant-grid-long-names-12") {
        val long = "An extraordinarily long display name"
        Grid(12, voiceRoom(12).map { it.copy(name = long) })
    },
    Story("kit-call-window-picture") {
        val person = VideoParticipant.copy(screenTrack = "screen-1", screenVideo = FakeVideoSurface, screenWatched = true)
        Window(CallTile.Screen(person))
    },
    Story("kit-call-window-avatar") { Window(null, fallback = VideoParticipant) },
    Story("kit-call-window-nobody") { Window(null, name = "Lounge") },
    Story("kit-call-window-reconnecting") { Window(null, fallback = VideoParticipant, line = "Reconnecting\u2026") },
    // The smallest windows Android makes (108 dp on the short side), at the usual and the largest text.
    Story("kit-call-window-reconnecting-smallest") { SmallestWindows("Reconnecting\u2026") },
    Story("kit-call-window-reconnecting-large-text") { LargeText { SmallestWindows("Reconnecting\u2026") } },
    Story("kit-call-window-on-hold") { Window(null, fallback = VideoParticipant, line = "On hold", micOff = true) },
    Story("kit-call-window-mic-off") {
        Window(CallTile.Person(VideoParticipant.copy(video = FakeVideoSurface)), micOff = true)
    },
    Story("kit-call-window-long-name") {
        val person = VideoParticipant.copy(name = "Bartholomew Maximilian Featherstonehaugh")
        Window(null, fallback = person, micOff = true)
    },
    Story("kit-video-tile-on") {
        val person = VideoParticipant.copy(video = FakeVideoSurface)
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            VideoTile(person, gridBucket(1), person.video, Modifier.fillMaxSize())
        }
    },
    Story("kit-viewfinder") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { Viewfinder(FakeVideoSurface, Modifier.align(Alignment.Center)) }
    },
    Story("kit-viewfinder-waiting") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { Viewfinder(null, Modifier.align(Alignment.Center)) }
    },
    Story("kit-video-tile-badges") {
        // Every mark over a video tile, across the buckets that size the chips.
        Column(Modifier.fillMaxSize().padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            listOf(
                VideoParticipant.copy(muted = true, speaking = false),
                VideoParticipant.copy(muted = true, deafened = true),
                VideoParticipant.copy(serverMuted = true, name = "Moderated"),
            ).forEach { p ->
                val person = p.copy(video = FakeVideoSurface)
                VideoTile(person, gridBucket(3), person.video, Modifier.weight(1f).fillMaxWidth())
            }
        }
    },
    Story("kit-video-tile-badges-crowd") {
        val people = voiceRoom(12).mapIndexed { i, p ->
            p.copy(
                video = FakeVideoSurface,
                muted = i % 3 == 0,
                deafened = i % 4 == 1,
                serverMuted = i == 5,
                speaking = i == 2,
            )
        }
        Grid(12, people)
    },
    Story("kit-video-tile-paused") {
        val person = VideoParticipant.copy(video = FakeVideoSurface)
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            VideoTile(person, gridBucket(1), person.video, Modifier.fillMaxSize(), paused = true)
        }
    },
    Story("kit-video-tile-local") {
        val person = VideoParticipant.copy(self = true, video = FakeVideoSurface)
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            VideoTile(person, gridBucket(1), person.video, Modifier.fillMaxSize(), mirror = true)
        }
    },
    Story("kit-video-tile-none") {
        val person = VideoParticipant.copy(video = null)
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            VideoTile(person, gridBucket(1), null, Modifier.fillMaxSize())
        }
    },
    Story("kit-screen-share-tile") {
        val person = VideoParticipant.copy(screenTrack = "screen-1", screenVideo = FakeVideoSurface, screenWatched = true)
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            ScreenShareTile(person, Modifier.fillMaxSize(), onClick = none)
        }
    },
    Story("kit-screen-share-tile-states") {
        Column(Modifier.fillMaxSize().padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Labelled("Not watched yet") {
                ScreenShareTile(VideoParticipant.copy(screenTrack = "screen-1"), Modifier.fillMaxWidth().height(120.dp), onClick = none)
            }
            Labelled("Watched, waiting for the first frame") {
                ScreenShareTile(VideoParticipant.copy(screenTrack = "screen-1", screenWatched = true), Modifier.fillMaxWidth().height(120.dp), onClick = none)
            }
            Labelled("Focused") {
                ScreenShareTile(
                    VideoParticipant.copy(screenTrack = "screen-3", screenVideo = FakeVideoSurface, screenWatched = true),
                    Modifier.fillMaxWidth().height(120.dp),
                    focused = true,
                    onClick = none,
                )
            }
            Labelled("Compact, long name, not watched") {
                ScreenShareTile(
                    VideoParticipant.copy(name = "Wolfeschlegelsteinhausenbergerdorff the Elder", screenTrack = "screen-4"),
                    Modifier.fillMaxWidth().height(96.dp),
                    compact = true,
                    onClick = none,
                )
            }
        }
    },
    Story("kit-participant-grid-share") {
        val people = voiceRoom(4).mapIndexed { i, p ->
            if (i == 1) p.copy(screenTrack = "screen-$i", screenVideo = FakeVideoSurface, screenWatched = true) else p
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { ParticipantGrid(people, onOpenShare = {}) }
    },
    Story("kit-focused-share") {
        val people = voiceRoom(6).mapIndexed { i, p ->
            if (i == 1) p.copy(screenTrack = "screen-$i", screenVideo = FakeVideoSurface, screenWatched = true) else p
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            FocusedStream(CallTile.Screen(people[1]), people, onBack = none, onFullscreen = none, onStopWatching = none)
        }
    },
    // The Live mark over a picture: sharers whose camera is watched, one on a poor connection too.
    Story("kit-participant-grid-live-camera") {
        val people = voiceRoom(4).mapIndexed { i, p ->
            if (i == 1 || i == 2) {
                p.copy(
                    cameraTrack = "cam-$i",
                    video = FakeVideoSurface,
                    cameraWatched = true,
                    screenTrack = "screen-$i",
                    muted = i == 2,
                    quality = if (i == 2) CallQuality.Poor else p.quality,
                )
            } else {
                p
            }
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { ParticipantGrid(people, onOpenShare = {}) }
    },
    // Watch (#1125): cameras and shares nobody watched yet.
    Story("kit-participant-grid-watch") {
        val people = voiceRoom(4).mapIndexed { i, p ->
            when (i) {
                1 -> p.copy(cameraTrack = "cam-$i")
                2 -> p.copy(cameraTrack = "cam-$i", screenTrack = "screen-$i")
                else -> p
            }
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { ParticipantGrid(people, onOpenShare = {}, onWatch = { _, _ -> }) }
    },
    Story("kit-participant-grid-watch-12") {
        val people = voiceRoom(12).mapIndexed { i, p ->
            when {
                i == 0 -> p
                i == 6 -> p.copy(screenTrack = "screen-$i")
                i % 2 == 1 -> p.copy(cameraTrack = "cam-$i")
                else -> p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true)
            }
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { ParticipantGrid(people, onOpenShare = {}, onWatch = { _, _ -> }) }
    },
    Story("kit-focused-share-back-only") {
        val people = voiceRoom(6).mapIndexed { i, p ->
            if (i == 1) p.copy(screenTrack = "screen-$i", screenVideo = FakeVideoSurface, screenWatched = true) else p
        }
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { FocusedStream(CallTile.Screen(people[1]), people, onBack = none) }
    },
    Story("kit-audio-output-sheet") {
        Column(Modifier.fillMaxWidth().padding(Tokens.Space.Md)) { Text("The call under the sheet") }
        AudioOutputSheet(open = true, options = OUTPUTS, selectedId = "bt", onSelect = {}, onClose = none)
    },
    Story("kit-audio-output-sheet-basic") {
        Column(Modifier.fillMaxWidth().padding(Tokens.Space.Md).height(60.dp)) { Text("The call under the sheet") }
        AudioOutputSheet(open = true, options = OUTPUTS.take(2), selectedId = "speaker", onSelect = {}, onClose = none)
    },
)

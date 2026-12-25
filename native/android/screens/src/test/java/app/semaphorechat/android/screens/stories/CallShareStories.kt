// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.FakeVideoSurface
import app.semaphorechat.android.kit.stories.LargeText
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.voiceRoom
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.FullscreenShare
import app.semaphorechat.android.screens.VoiceCallScreen
import app.semaphorechat.android.screens.drawn

private val none: () -> Unit = {}

/** [people] with watched cameras, their pictures in, at [on]. */
private fun cameras(people: List<VoiceParticipant>, on: Set<Int>): List<VoiceParticipant> =
    people.mapIndexed { i, p ->
        if (i in on) p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true) else p
    }

/** The sharers' audio, played here at [percent]. */
private fun withSound(people: List<VoiceParticipant>, percent: Int): List<VoiceParticipant> =
    people.map { if (it.screenTrack != null) it.copy(shareAudio = true, streamVolumePercent = percent) else it }

val CALL_SHARE_STORIES: List<Story> = listOf(
    Story("screen-voice-share-remote") {
        Call(call(people = sharing(CLEAN(3), 1)))
    },
    Story("screen-voice-share-remote-with-cameras") {
        val people = sharing(CLEAN(4), 2).mapIndexed { i, p ->
            if (i == 1) p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true) else p
        }
        Call(call(people = people))
    },
    Story("screen-voice-share-remote-crowd") {
        Call(call(people = sharing(sharing(voiceRoom(9), 3), 6)))
    },
    // "Only show people sharing": the avatars go, from the grid and from the large view's strip.
    Story("screen-voice-only-sharing") {
        Call(call(people = sharing(cameras(CLEAN(8), setOf(2)), 4)).copy(onlySharing = true))
    },
    Story("screen-voice-only-sharing-large-camera") {
        val people = sharing(cameras(CLEAN(8), setOf(2)), 4)
        Call(call(people = people).copy(onlySharing = true), camera = people[2].id)
    },
    // A share with sound has a speaker button, crossed out once muted here.
    Story("screen-voice-share-focused-sound") {
        Call(call(people = withSound(sharing(CLEAN(3), 1), 100)), focused = "u-1")
    },
    Story("screen-voice-share-focused-muted") {
        Call(call(people = withSound(sharing(CLEAN(3), 1), 0)), focused = "u-1")
    },
    Story("screen-voice-share-fullscreen-muted") {
        val people = withSound(sharing(CLEAN(3), 1), 0)
        FullscreenShare(
            call(people = people),
            people[1],
            onExit = none,
            onMute = none,
            onDeafen = none,
            onLeave = none,
            onResume = none,
            onStopWatching = none,
            onMuteStream = {},
        )
    },
    // Every mark at once, in a crowd: a camera and avatars, each muted for you.
    Story("screen-voice-every-mark-crowd") {
        val people = cameras(voiceRoom(12), setOf(1)).mapIndexed { i, p ->
            if (i in 1..4) p.copy(serverMuted = i % 2 == 1, deafened = i <= 2, muted = true, volumePercent = 0) else p
        }
        Call(call(people = people))
    },
    // The same with a share too: the camera's owner is muted by a moderator, deafened and muted for
    // you, so the Live mark goes under the three marks.
    Story("screen-voice-every-mark-share-crowd") {
        val people = cameras(voiceRoom(12), setOf(1)).mapIndexed { i, p ->
            if (i == 1) p.copy(serverMuted = true, deafened = true, muted = true, volumePercent = 0) else p
        }
        Call(call(people = sharing(people, 1)))
    },
    Story("screen-voice-every-mark-share-crowd-large-text") {
        val people = cameras(voiceRoom(12), setOf(1)).mapIndexed { i, p ->
            if (i == 1) p.copy(serverMuted = true, deafened = true, muted = true, volumePercent = 0) else p
        }
        LargeText { Box(Modifier.requiredWidth(320.dp)) { Call(call(people = sharing(people, 1))) } }
    },
    Story("screen-voice-share-focused") {
        Call(call(people = sharing(CLEAN(3), 1)), focused = "u-1")
    },
    Story("screen-voice-share-focused-crowd") {
        val people = sharing(voiceRoom(8), 4).mapIndexed { i, p ->
            if (i == 2) p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true) else p
        }
        Call(call(people = people), focused = "u-4")
    },
    Story("screen-voice-share-focused-long-name") {
        val people = sharing(CLEAN(2), 1).mapIndexed { i, p ->
            if (i == 1) p.copy(name = "Wolfeschlegelsteinhausenbergerdorff the Elder") else p
        }
        Call(call(people = people), focused = "u-1")
    },
    // Several shares: the others lead the strip under the large one (beside it where the space is
    // much wider than tall).
    Story("screen-voice-share-focused-several", ALL_STORY_SIZES) {
        val people = sharing(sharing(sharing(CLEAN(4), 1), 2), 3).map {
            if (it.id == "u-3") it.copy(screenVideo = null, screenWatched = false) else it
        }
        Call(call(people = people), focused = "u-1")
    },
    // A camera shown large: yours alone (no strip), one of twelve, one of twelve with a long name,
    // one whose picture isn't in yet, and in the Lounge frame.
    Story("screen-voice-camera-focused-one", ALL_STORY_SIZES) {
        val people = cameras(CLEAN(1), setOf(0))
        Call(call(people = people).copy(cameraOn = true), camera = people[0].id)
    },
    Story("screen-voice-camera-focused-twelve", ALL_STORY_SIZES) {
        val people = sharing(cameras(voiceRoom(12), setOf(1, 3, 5)), 2)
        Call(call(people = people), camera = people[1].id)
    },
    Story("screen-voice-camera-focused-long-name") {
        val people = cameras(CLEAN(4), setOf(1)).map {
            if (it.self) it else it.copy(name = "Wolfeschlegelsteinhausenbergerdorff the Elder", muted = true, deafened = true)
        }
        Call(call(people = people), camera = people[1].id)
    },
    // A sound with the longest name the server takes, beside the mute marks.
    Story("screen-voice-camera-focused-sound") {
        val people = cameras(CLEAN(3), setOf(1)).map {
            if (it.self) it else it.copy(muted = true, deafened = true, sound = TileSound("\uD83D\uDCEF", "Airhorn from the back of the room, very loud indeed"))
        }
        Call(call(people = people), camera = people[1].id)
    },
    Story("screen-voice-camera-focused-loading") {
        val people = cameras(CLEAN(3), setOf(1)).map { it.copy(video = null) }
        Call(call(people = people), camera = people[1].id)
    },
    Story("screen-voice-camera-focused-wide", ALL_STORY_SIZES) {
        val people = cameras(CLEAN(5), setOf(1, 3))
        WideLounge(phonePane = PhonePane.Centre) {
            VoiceCallScreen(call(people = people), none, none, none, none, none, onResume = none, focusedCamera = people[1].id)
        }
    },
    Story("screen-voice-share-several-long-names") {
        val people = sharing(sharing(CLEAN(3), 1), 2).map {
            if (it.self) it else it.copy(name = "Wolfeschlegelsteinhausenbergerdorff the Elder")
        }
        Call(call(people = people, name = "A voice room with a name too long to fit on a phone"))
    },
    Story("screen-voice-share-wide", ALL_STORY_SIZES) {
        WideLounge(phonePane = PhonePane.Centre) {
            VoiceCallScreen(call(people = sharing(sharing(CLEAN(5), 1), 3)), none, none, none, none, none, onResume = none)
        }
    },
    // A share alone on the screen (#994), with its call controls up and hidden. The story sizes are
    // phones held upright (the harness has no landscape size), so the letterboxing shows sideways.
    Story("screen-voice-share-fullscreen") {
        val people = sharing(CLEAN(3), 1)
        FullscreenShare(
            call(people = people),
            people[1],
            onExit = none,
            onMute = none,
            onDeafen = none,
            onLeave = none,
            onStopWatching = none,
            onResume = none,
        )
    },
    Story("screen-voice-share-fullscreen-push-to-talk") {
        val people = sharing(CLEAN(3), 1)
        FullscreenShare(
            call(people = people).copy(pushToTalk = true).drawn(),
            people[1],
            onExit = none,
            onMute = none,
            onDeafen = none,
            onLeave = none,
            onStopWatching = none,
            onResume = none,
        )
    },
    // At tablet sizes the share covers the whole window, dock and list included, as on a phone.
    Story("screen-voice-share-fullscreen-wide", ALL_STORY_SIZES) {
        val people = sharing(CLEAN(3), 1)
        WideLounge(phonePane = PhonePane.Centre) {
            VoiceCallScreen(call(people = people), none, none, none, none, none, onResume = none, focusedShare = people[1].id, fullscreenOpen = true)
        }
    },
    Story("screen-voice-share-fullscreen-no-controls") {
        val people = sharing(CLEAN(3), 1)
        FullscreenShare(
            call(people = people),
            people[1],
            onExit = none,
            onMute = none,
            onDeafen = none,
            onLeave = none,
            controlsVisible = false,
            onResume = none,
        )
    },
    // Watch / Stop watching (#1125): streams are opt-in, so someone else's camera or share shows
    // Watch until pressed, and downloads nothing before.
    Story("screen-voice-watch-unwatched") {
        Call(call(people = unwatched(CLEAN(4), cameras = setOf(1, 3), share = 2)))
    },
    Story("screen-voice-watch-mixed") {
        val people = unwatched(CLEAN(4), cameras = setOf(1, 2), share = 3).mapIndexed { i, p ->
            if (i == 1) p.copy(video = FakeVideoSurface, cameraWatched = true) else p
        }
        Call(call(people = people))
    },
    Story("screen-voice-watch-crowd") {
        Call(call(people = unwatched(voiceRoom(11), cameras = setOf(1, 2, 4, 7, 9), share = 5)))
    },
    Story("screen-voice-watch-long-names") {
        val people = unwatched(CLEAN(4), cameras = setOf(1, 3), share = 2).map {
            if (it.self) it else it.copy(name = "Wolfeschlegelsteinhausenbergerdorff the Elder")
        }
        Call(call(people = people))
    },
    Story("screen-voice-share-focused-unwatched-cameras") {
        val people = unwatched(sharing(CLEAN(5), 1), cameras = setOf(2, 3), share = null)
        Call(call(people = people), focused = "u-1")
    },
)

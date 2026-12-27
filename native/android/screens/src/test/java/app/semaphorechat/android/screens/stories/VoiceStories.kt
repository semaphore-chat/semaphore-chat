// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.FakeVideoSurface
import app.semaphorechat.android.kit.stories.LargeText
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.voiceRoom
import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.refused
import app.semaphorechat.android.screens.drawn
import app.semaphorechat.android.screens.MicAsk
import app.semaphorechat.android.screens.ControlState
import app.semaphorechat.android.screens.ControlModel
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.CallControlsModel
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.FullscreenShare
import app.semaphorechat.android.screens.MicSettingsSheet
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.callBarStatus
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.CommunityLeft
import app.semaphorechat.android.screens.CommunityHomeModel
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.screens.VoiceCallScreen
import app.semaphorechat.android.screens.VoiceRoomItem
import app.semaphorechat.android.screens.CallDetailsEvent
import app.semaphorechat.android.screens.CallDetailsModel
import app.semaphorechat.android.screens.CallDetailsSheet
import app.semaphorechat.android.screens.CallMediaDetails
import app.semaphorechat.android.screens.CallMenuSheet
import app.semaphorechat.android.screens.TEST_DEVICE_WORDS
import app.semaphorechat.android.screens.TEST_ENTRANCE_WORDS
import app.semaphorechat.android.screens.FailedJoinDetails
import app.semaphorechat.android.screens.CallSound
import app.semaphorechat.android.screens.CallSoundboardModel
import app.semaphorechat.android.screens.CallSoundboardSheet
import app.semaphorechat.android.screens.CallSoundboardText
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.Alignment
import app.semaphorechat.android.screens.Load
import java.time.ZoneId

private val none: () -> Unit = {}

@Composable
internal fun Call(model: VoiceCallModel, focused: String? = null, soundboard: (() -> Unit)? = null, camera: String? = null) =
    VoiceCallScreen(model.drawn(), none, none, none, none, none, onResume = none, focusedShare = focused, onSoundboard = soundboard, focusedCamera = camera)

private val SOUNDS = listOf(
    CallSound("s1", "Airhorn", "\uD83D\uDCEF"),
    CallSound("s2", "Rimshot", "\uD83E\uDD41"),
    CallSound("s3", "Sad trombone", "\uD83C\uDFBA"),
    CallSound("s4", "Crickets"),
    CallSound("s5", "Applause", "\uD83D\uDC4F"),
    CallSound("s6", "Bruh", "\uD83D\uDE10"),
)

/** Many sounds, some with names too long for a tile. */
private val MANY_SOUNDS = (1..30).map { i ->
    if (i % 7 == 0) CallSound("m$i", "A sound with a name far too long for its tile $i", "\uD83D\uDD14") else CallSound("m$i", "Sound $i", listOf("\uD83C\uDF89", "\uD83D\uDC38", null)[i % 3])
}

/** The call with its soundboard sheet open over it, in a frame of [width] by [height] when given. */
@Composable
private fun Soundboard(model: CallSoundboardModel, width: Int? = null, height: Int? = null) {
    var frame: Modifier = Modifier
    if (width != null) frame = frame.requiredWidth(width.dp)
    if (height != null) frame = frame.requiredHeight(height.dp)
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopStart) {
        Box(frame.then(if (width == null && height == null) Modifier.fillMaxSize() else Modifier)) {
            Call(call(people = CLEAN(4)), soundboard = none)
            CallSoundboardSheet(open = true, model = model.copy(entrance = TEST_ENTRANCE_WORDS.title), onPlay = {}, onStop = none, onRetry = none, onClose = none)
        }
    }
}

/** [people] with person [index] sharing their screen (frames drawn by the story's fake surface). */
internal fun sharing(people: List<VoiceParticipant>, index: Int): List<VoiceParticipant> =
    people.mapIndexed { i, p ->
        if (i == index) p.copy(screenTrack = "screen-$i", screenVideo = FakeVideoSurface, screenWatched = true) else p
    }

/** [people] with cameras on at [cameras] and a share at [share], none of them watched yet. */
internal fun unwatched(people: List<VoiceParticipant>, cameras: Set<Int>, share: Int?): List<VoiceParticipant> =
    people.mapIndexed { i, p ->
        var q = p
        if (i in cameras) q = q.copy(cameraTrack = "cam-$i")
        if (i == share) q = q.copy(screenTrack = "screen-$i")
        q
    }

@Composable
private fun LiveCard(live: List<PersonItem>) {
    val room = VoiceRoomItem("vc-lounge", "Lounge", live + PersonItem("u-noor", "Noor"), live = live)
    val home = CommunityHomeModel(CommunitySummary("c-1", "Lumen Studio"), Load.Ready(CommunityChannels(emptyList(), listOf(room, VoiceRoomItem("vc-standup", "Standup")))))
    CommunityLeft(
        Load.Ready(listOf(home.community)), home,
        onOpenChannel = {}, onRetry = none, onJoinVoice = { _, _ -> }, onOpenMembers = none, onAddCommunity = null,
        canCreateCommunity = false, onChannelOptions = null, selectedChannelId = null, onOpenMenu = null,
        menuOpen = false, onWatchLive = {},
    )
}

internal fun call(
    people: List<VoiceParticipant> = voiceRoom(4),
    status: CallStatus = CallStatus.Connected,
    name: String = "Lounge",
    attempt: Int? = null,
    error: String? = null,
) = VoiceCallModel(name, status, people, reconnectAttempt = attempt, error = error, output = AudioOutputKind.Speaker)

internal fun CLEAN(n: Int): List<VoiceParticipant> =
    voiceRoom(n).map { it.copy(muted = false, deafened = false, serverMuted = false, speaking = false) }

/** A fixed moment, shown in UTC, so the shots don't depend on the clock or the zone. */
private const val AT = 1_765_532_096_000L

private val DETAILS = CallDetailsModel(
    call = call(people = CLEAN(4).map { if (it.self) it.copy(quality = CallQuality.Good) else it }),
    status = CallStatus.Connected,
    serverHost = "livekit.example.org",
    media = CallMediaDetails(listOf("host", "srflx"), 38, 0.4f, 6, Triple(1280, 720, 30), "opus", 142, 96),
    events = listOf(
        CallDetailsEvent(AT, "joining channel"),
        CallDetailsEvent(AT + 812, "connected"),
        CallDetailsEvent(AT + 61_000, "join failed (ServerUnreachable): wss://lk/rtc refused"),
        CallDetailsEvent(AT + 64_000, "connected"),
    ),
)

/** The call under the details sheet, as it opens over it. */
@Composable
private fun Details(model: CallDetailsModel) {
    Box(Modifier.fillMaxSize()) {
        model.call?.let { Call(it) } ?: Column(Modifier.padding(Tokens.Space.Lg)) { Text("The community under the sheet") }
        CallDetailsSheet(open = true, model = model, onCopy = none, onClose = none, zone = ZoneId.of("UTC"))
    }
}

val VOICE_STORIES: List<Story> = listOf(
    Story("screen-voice-connecting") { Call(call(people = emptyList(), status = CallStatus.Connecting)) },
    Story("screen-voice-connecting-people") { Call(call(people = CLEAN(3), status = CallStatus.Connecting)) },
    Story("screen-voice-connected-1") { Call(call(people = CLEAN(1))) },
    // A DM call you started, before the other person answers, then answered.
    Story("screen-dm-call-calling") { Call(call(people = CLEAN(1), name = "Priya Raman").copy(waitingFor = "Priya Raman")) },
    Story("screen-dm-call-on-hold") {
        Call(call(people = CLEAN(2), name = "Priya Raman").copy(muted = true, deafened = true, onHold = true))
    },
    Story("screen-dm-call-answered") { Call(call(people = CLEAN(2), name = "Priya Raman").copy(waitingFor = "Priya Raman")) },
    Story("screen-voice-connected-4") { Call(call(people = CLEAN(4))) },
    Story("screen-voice-connected-12") { Call(call(people = CLEAN(12))) },
    Story("screen-voice-connected-12-states") { Call(call(people = voiceRoom(12))) },
    Story("screen-voice-cameras") {
        val people = CLEAN(4).mapIndexed { i, p ->
            if (i == 0 || i == 2) {
                p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true)
            } else {
                p
            }
        }
        Call(call(people = people).copy(cameraOn = true))
    },
    Story("screen-voice-cameras-1") {
        val people = CLEAN(1).map { it.copy(cameraTrack = "cam-0", video = FakeVideoSurface, cameraWatched = true) }
        Call(call(people = people).copy(cameraOn = true))
    },
    Story("screen-voice-cameras-12") {
        val people = CLEAN(12).mapIndexed { i, p -> p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true) }
        Call(call(people = people).copy(cameraOn = true))
    },
    Story("screen-voice-cameras-4-states") {
        // Muted, deafened, server-muted and speaking over video; one camera is off (the avatar).
        val people = voiceRoom(4).mapIndexed { i, p ->
            if (i == 1) p else p.copy(cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true)
        }.mapIndexed { i, p -> if (i == 3) p.copy(serverMuted = true) else p }
        Call(call(people = people).copy(cameraOn = true))
    },
    Story("screen-voice-camera-flip") {
        val people = CLEAN(4).map { it.copy(cameraTrack = "cam-${it.id}", video = FakeVideoSurface) }
        Call(call(people = people).copy(cameraOn = true))
    },
    Story("screen-voice-push-to-talk") {
        Call(call(people = CLEAN(4)).copy(pushToTalk = true))
    },
    Story("screen-voice-push-to-talk-held") {
        Call(call(people = CLEAN(4)).copy(pushToTalk = true, pushToTalkHeld = true))
    },
    Story("screen-voice-push-to-talk-muted") {
        // Muted under push to talk: the talk button is a tap that unmutes.
        Call(call(people = CLEAN(4)).copy(muted = true, pushToTalk = true))
    },
    Story("screen-voice-push-to-talk-no-permission") {
        // No mic permission: the talk button is a tap that asks for it.
        Call(call(people = CLEAN(4)).copy(muted = true, pushToTalk = true, controls = CallControlsModel(mic = MicAsk)))
    },
    Story("screen-voice-push-to-talk-server-muted") {
        // A moderator's mute cannot be lifted here: the talk button stays disabled.
        Call(call(people = CLEAN(4)).copy(serverMuted = true, pushToTalk = true))
    },
    Story("screen-voice-speaking") { Call(call(people = CLEAN(4).mapIndexed { i, p -> p.copy(speaking = i == 1 || i == 3) })) },
    Story("screen-voice-muted-deafened") {
        Call(
            call(people = voiceRoom(6)).copy(muted = true, deafened = true)
                .let { it.copy(participants = it.participants.map { p -> if (p.self) p.copy(muted = true, deafened = true) else p }) },
        )
    },
    Story("screen-voice-server-muted") {
        Call(
            call(people = voiceRoom(6)).copy(serverMuted = true)
                .let { it.copy(participants = it.participants.map { p -> if (p.self) p.copy(serverMuted = true, muted = true) else p }) },
        )
    },
    Story("screen-voice-deafened-mic-live") {
        Call(
            call(people = CLEAN(4)).copy(deafened = true)
                .let { it.copy(participants = it.participants.map { p -> if (p.self) p.copy(deafened = true) else p }) },
        )
    },
    Story("screen-voice-quality-poor") {
        Call(call(people = CLEAN(4).mapIndexed { i, p -> p.copy(quality = if (i == 0) CallQuality.Poor else if (i == 2) CallQuality.Lost else p.quality) }))
    },
    Story("screen-voice-quality-measuring") { Call(call(people = CLEAN(3).map { it.copy(quality = CallQuality.Unknown) })) },
    Story("screen-voice-quality-excellent-cameras") {
        Call(call(people = CLEAN(4).mapIndexed { i, p -> p.copy(quality = CallQuality.Excellent, cameraTrack = "cam-$i", video = FakeVideoSurface, cameraWatched = true).let { if (i == 1) it.copy(quality = CallQuality.Poor) else it } }))
    },
    Story("screen-voice-reconnecting") { Call(call(people = voiceRoom(5), status = CallStatus.Reconnecting, attempt = 3)) },
    Story("screen-voice-error") {
        Call(call(people = CLEAN(4), error = "Couldn't switch to the Bluetooth headset. Playing on the speaker."))
    },
    Story("screen-voice-listen-only") {
        Call(call(people = CLEAN(4)).copy(muted = true, serverMuted = false).let { it.copy(participants = it.participants.map { p -> if (p.self) p.copy(muted = true) else p }) })
    },
    Story("screen-voice-long-names") {
        val long = "An extraordinarily long display name that will not fit"
        Call(
            call(
                people = CLEAN(5).mapIndexed { i, p -> p.copy(name = if (i % 2 == 0) long else "Wolfeschlegelsteinhausenbergerdorff", speaking = i == 1) },
                name = "A voice room with a name too long to fit on a phone",
                status = CallStatus.Reconnecting,
                attempt = 12,
            ),
        )
    },
    // The community home's card of the room you are in: who is live, a press opens their share.
    Story("screen-lounge-live-one") { LiveCard(listOf(PersonItem("u-sam", "Sam"))) },
    Story("screen-lounge-live-several-long-names", ALL_STORY_SIZES) {
        LiveCard(listOf(PersonItem("u-priya", "Priya", speaking = true), PersonItem("u-long", "Wolfeschlegelsteinhausenbergerdorff the Elder")))
    },
    // Another screen while someone shares: the call bar says so.
    Story("screen-call-bar-live") {
        Column(Modifier.padding(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            listOf(sharing(CLEAN(3), 1), sharing(sharing(CLEAN(3), 1), 2), sharing(CLEAN(2), 1).map { it.copy(name = "Wolfeschlegelsteinhausenbergerdorff") }).forEach { people ->
                CallBar("Lounge", callBarStatus(call(people = people)), muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onOpen = none, onResume = none)
            }
        }
    },
    // A DM call the phone put on hold, its share fullscreen: "On hold" under the name, Resume where Mute is.
    Story("screen-dm-call-fullscreen-on-hold") {
        val people = sharing(CLEAN(2), 1)
        FullscreenShare(
            call(people = people, name = "Priya Raman").copy(muted = true, deafened = true, onHold = true),
            people[1],
            onExit = none,
            onMute = none,
            onDeafen = none,
            onLeave = none,
            onResume = none,
            onStopWatching = none,
        )
    },
    Story("screen-voice-mic-settings-sheet") {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.padding(Tokens.Space.Lg)) { Text("The call under the sheet") }
            MicSettingsSheet(open = true, onOpenSettings = none, onClose = none)
        }
    },
    Story("screen-voice-controls-cant-speak") {
        // A channel that only lets us listen.
        val text = "You can't speak in this channel"
        Call(call(people = CLEAN(4)).copy(muted = true, controls = CallControlsModel(mic = refused(text))))
    },
    Story("screen-voice-controls-timed-out") {
        val text = "Timed out: you can listen until 14:30"
        Call(call(people = CLEAN(4)).copy(muted = true, controls = CallControlsModel(mic = refused(text), camera = refused(text))))
    },
    Story("screen-voice-controls-moderator-camera-failed") {
        // A moderator's mute, and the camera that failed: the line says the camera's.
        val failed = ControlModel(ControlState.Failed, ControlAction.TurnOn, "Retry camera", "Camera failed: it couldn't be started")
        Call(
            call(people = CLEAN(4)).copy(
                muted = true,
                serverMuted = true,
                controls = CallControlsModel(mic = refused("Muted by a moderator"), camera = failed, failure = failed.reason),
            ),
        )
    },
    Story("screen-voice-controls-no-video") {
        val text = "You can't use video in this channel"
        Call(call(people = CLEAN(4)).copy(controls = CallControlsModel(camera = refused(text))))
    },
    Story("screen-voice-controls-long-reason") {
        // The longest line a button has, at the narrowest phone.
        val text = "The microphone isn't available, so you're listening only."
        val mic = ControlModel(ControlState.Failed, ControlAction.TurnOff, "Mute", text)
        Box(Modifier.requiredWidth(320.dp)) { Call(call(people = CLEAN(4)).copy(controls = CallControlsModel(mic = mic))) }
    },
    Story("screen-voice-controls-long-reason-large-text") {
        val text = "The microphone isn't available, so you're listening only."
        val mic = ControlModel(ControlState.Failed, ControlAction.TurnOff, "Mute", text)
        LargeText { Box(Modifier.requiredWidth(320.dp)) { Call(call(people = CLEAN(4)).copy(controls = CallControlsModel(mic = mic))) } }
    },
    // 200% text on a narrow phone: the captions and the header's status.
    Story("screen-voice-large-text") { LargeText { Call(call(people = CLEAN(4))) } },
    Story("screen-voice-large-text-deafened") {
        LargeText { Call(call(people = CLEAN(4)).copy(muted = true, deafened = true, cameraOn = true)) }
    },
    Story("screen-voice-large-text-connecting") {
        LargeText { Call(call(people = CLEAN(3), status = CallStatus.Connecting)) }
    },
    Story("screen-voice-large-text-reconnecting") {
        LargeText { Call(call(people = voiceRoom(5), name = "Friday night board games and chat", status = CallStatus.Reconnecting, attempt = 3)) }
    },
    Story("screen-voice-large-text-on-hold") {
        LargeText { Call(call(people = CLEAN(2), name = "Priya Raman").copy(muted = true, deafened = true, onHold = true)) }
    },
    Story("screen-voice-call-listen-only-allow-mic") {
        Call(call(people = CLEAN(4)).copy(muted = true, controls = CallControlsModel(mic = MicAsk)))
    },
    // Call details (#1185): the overflow, the sheet in its states, and the failed-join alert.
    Story("screen-voice-overflow") {
        VoiceCallScreen(call(people = CLEAN(4)), none, none, none, none, none, onResume = none, onMore = none)
    },
    Story("screen-voice-call-menu") {
        Box(Modifier.fillMaxSize()) {
            VoiceCallScreen(call(people = CLEAN(4)), none, none, none, none, none, onResume = none, onMore = none)
            CallMenuSheet(true, none, none, onlySharing = false, onOnlySharing = {}, onVoiceSettings = none, words = TEST_DEVICE_WORDS)
        }
    },
    Story("screen-voice-call-menu-only-sharing") {
        Box(Modifier.fillMaxSize()) {
            VoiceCallScreen(call(people = CLEAN(4)).copy(onlySharing = true), none, none, none, none, none, onResume = none, onMore = none)
            CallMenuSheet(true, none, none, onlySharing = true, onOnlySharing = {}, onVoiceSettings = none, words = TEST_DEVICE_WORDS)
        }
    },
    Story("screen-voice-details") { Details(DETAILS) },
    Story("screen-voice-details-measuring") {
        Details(DETAILS.copy(media = null, events = DETAILS.events.take(2), call = DETAILS.call?.copy(status = CallStatus.Connecting), status = CallStatus.Connecting))
    },
    Story("screen-voice-details-trouble") {
        val trouble = call(people = CLEAN(3).map { if (it.self) it.copy(quality = CallQuality.Poor) else it }, status = CallStatus.Reconnecting, attempt = 3)
            .copy(muted = true, deafened = true, serverMuted = true, error = "The connection dropped; rejoining.")
        Details(
            DETAILS.copy(
                call = trouble,
                status = CallStatus.Reconnecting,
                media = CallMediaDetails(listOf("relay"), 412, 12.4f, 48, null, "opus", 18, 4),
                lastFailure = FailedJoinDetails("Media server unreachable", 15_200, AT),
            ),
        )
    },
    Story("screen-voice-details-no-call") {
        Details(
            CallDetailsModel(
                serverHost = "livekit.example.org",
                lastFailure = FailedJoinDetails("Media server unreachable", 10_412, AT + 9_000),
                events = listOf(
                    CallDetailsEvent(AT, "joining channel"),
                    CallDetailsEvent(AT + 9_000, "join failed (MediaUnreachable): could not reach wss://10.0.0.7:7880"),
                ),
            ),
        )
    },
    Story("screen-voice-details-long-log") {
        Details(DETAILS.copy(events = (0 until 40).map { CallDetailsEvent(AT + it * 61_000L, if (it % 2 == 0) "connected" else "joining channel") }))
    },
    // The call's soundboard (#1182): the header's button, then its sheet in every state. A user
    // without READ_SOUNDBOARD_SOUND, or a DM call, has no button: the stories above.
    Story("screen-voice-soundboard-button") { Call(call(people = CLEAN(4)), soundboard = none) },
    Story("screen-voice-soundboard-loading") { Soundboard(CallSoundboardModel()) },
    Story("screen-voice-soundboard-empty") { Soundboard(CallSoundboardModel(Load.Ready(emptyList()))) },
    Story("screen-voice-soundboard-empty-can-add") { Soundboard(CallSoundboardModel(Load.Ready(emptyList()), canAdd = true)) },
    Story("screen-voice-soundboard-error") {
        Soundboard(CallSoundboardModel(Load.Failed("Can't reach the server. Check your connection and try again.")))
    },
    Story("screen-voice-soundboard-ready") { Soundboard(CallSoundboardModel(Load.Ready(SOUNDS))) },
    Story("screen-voice-soundboard-many") { Soundboard(CallSoundboardModel(Load.Ready(MANY_SOUNDS))) },
    Story("screen-voice-soundboard-starting") { Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), starting = "s2")) },
    Story("screen-voice-soundboard-playing") { Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), playing = "s3")) },
    Story("screen-voice-soundboard-play-failed") {
        Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), error = "The call refused the soundboard."))
    },
    Story("screen-voice-soundboard-deafened") {
        Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), blocked = CallSoundboardText.DEAFENED))
    },
    Story("screen-voice-soundboard-cooldown") { Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), cooling = true)) },
    Story("screen-voice-soundboard-playing-deleted") {
        Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), playing = "gone"))
    },
    // A server mute ends the sound playing: what's left is the reason, nothing playing.
    Story("screen-voice-soundboard-server-muted") {
        Soundboard(CallSoundboardModel(Load.Ready(SOUNDS), blocked = CallSoundboardText.SERVER_MUTED))
    },
    Story("screen-voice-soundboard-narrow") { Soundboard(CallSoundboardModel(Load.Ready(MANY_SOUNDS)), width = 320) },
    Story("screen-voice-soundboard-landscape") { Soundboard(CallSoundboardModel(Load.Ready(MANY_SOUNDS), playing = "m2"), height = 360) },
) + CALL_SHARE_STORIES + CALL_SHEET_STORIES + CALL_NOTICE_STORIES

/** A call of four as the Lounge's centre (the stage). */
@Composable
internal fun WideCall() = Call(call(people = CLEAN(4)))

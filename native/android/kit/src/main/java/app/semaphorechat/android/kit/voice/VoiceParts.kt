// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.AvatarSize

/**
 * One person in a voice room, as the tiles draw them (core's `ParticipantView`, reduced to what a
 * tile shows). [self] is the signed-in user: their tile says "You".
 */
data class VoiceParticipant(
    val id: String,
    val name: String,
    val self: Boolean = false,
    val speaking: Boolean = false,
    val muted: Boolean = false,
    val deafened: Boolean = false,
    val serverMuted: Boolean = false,
    /** False once voice presence says a moderator here isn't above them; unknown counts as true. */
    val mayModerate: Boolean = true,
    /** The sid of their camera publication, if they have one: a tile on screen demands it. */
    val cameraTrack: String? = null,
    /** Their camera's frames, once subscribed: null until then, and for a camera that is off. */
    val video: VideoSurface? = null,
    /** The sid of their screen share, while they share: it gets a tile of its own. */
    val screenTrack: String? = null,
    /** Their screen's frames, once subscribed. */
    val screenVideo: VideoSurface? = null,
    /** Their avatar file id: the tile draws it in place of the initials once it has loaded. */
    val picture: String? = null,
    /** How loud they play here, 0 to 200 percent; 0 is "Mute for me". */
    val volumePercent: Int = 100,
    /** How loud their screen share's audio plays here, 0 to 200 percent. */
    val streamVolumePercent: Int = 100,
    /** Their screen share carries audio: the options offer a volume for it. */
    val shareAudio: Boolean = false,
    /** Their connection to the call: a tile shows it only when it is poor or lost. */
    val quality: CallQuality = CallQuality.Unknown,
    /**
     * We watch their camera (Watch): only then is it downloaded and drawn. Streams are opt-in, as
     * on Discord: a camera you have not watched shows the avatar and a Watch button.
     */
    val cameraWatched: Boolean = false,
    /** We watch their screen share (and so hear its audio). An unwatched share shows Watch stream. */
    val screenWatched: Boolean = false,
    /** The soundboard sound they are playing now, until it ends: a chip on their tile. */
    val sound: TileSound? = null,
    /** "Mute soundboard" is on for them on this device. */
    val soundboardMuted: Boolean = false,
)

/** A soundboard sound on someone's tile: its emoji (a speaker without one) and name. */
data class TileSound(val emoji: String?, val name: String) {
    val symbol: String get() = emoji?.takeIf { it.isNotBlank() } ?: "\uD83D\uDD0A"
    val label: String get() = "$symbol $name"

    /**
     * What a chip with [room] shows, [width] measuring a text: the whole [label] (cut by the chip)
     * where at least the first [READABLE] characters of the name fit, else the symbol alone.
     */
    fun chipText(room: Int, width: (String) -> Int): String {
        if (width(label) <= room) return label
        val start = name.substring(0, name.offsetByCodePoints(0, minOf(READABLE, name.codePointCount(0, name.length))))
        return if (width("$symbol $start\u2026") <= room) label else symbol
    }

    private companion object {
        const val READABLE = 4
    }
}

/** Which of someone's streams a Watch is for (core's `WatchKind`). */
enum class StreamKind { Camera, Screen }

/** Someone else's camera is on and we don't watch it: their tile offers Watch. */
fun VoiceParticipant.offersCameraWatch(): Boolean = !self && cameraTrack != null && !cameraWatched

/** Someone else's share is up and we don't watch it: its tile offers Watch stream. */
fun VoiceParticipant.offersScreenWatch(): Boolean = !self && screenTrack != null && !screenWatched

/** The words of Watch and Stop watching, shared with the tests. */
object WatchText {
    const val WATCH = "Watch"
    const val WATCH_STREAM = "Watch stream"
    const val WATCH_CAMERA = "Watch camera"
    const val STOP_WATCHING_CAMERA = "Stop watching camera"
    const val STOP_WATCHING_STREAM = "Stop watching stream"

    /** TalkBack's name for a camera tile's Watch. */
    fun watchCamera(name: String): String = "Watch $name's camera"

    /** TalkBack's name for a share tile's Watch. */
    fun watchScreen(name: String): String = "Watch $name's screen"
}

/** TalkBack's name for opening someone's options from their tile (a tap, or a long press). */
const val TILE_OPTIONS_ACTION = "Show options"

/** The push-to-talk button's name: it opens the mic only while it is held down. */
const val PUSH_TO_TALK_BUTTON = "Hold to talk"

/** The push-to-talk button's name while the user muted themselves: a tap turns the mic back on. */
const val UNMUTE_BUTTON = "Unmute"

/** The push-to-talk button's name while the device has not given the app the mic permission. */
const val MIC_PERMISSION_BUTTON = "Allow the microphone to speak"

/** The push-to-talk button's name under a moderator's mute, which the user cannot lift. */
const val MUTED_BY_MODERATOR = "Muted by a moderator"

/** The large and fullscreen share's speaker button, while the share has sound. */
const val MUTE_STREAM = "Mute stream"
const val UNMUTE_STREAM = "Unmute stream"

/** The flip button's name, shown while your camera is on. */
const val SWITCH_CAMERA = "Switch camera"

/** The name a share tile shows: "Sam's screen". */
fun VoiceParticipant.screenName(): String = "$name's screen"


/** One video tile on screen, as core's `VideoDemand` needs it (the app maps the fields). */
data class VideoTileRequest(
    val trackSid: String,
    val widthPx: Int,
    val heightPx: Int,
    val focused: Boolean = false,
)

/** A mark on a person's avatar. */
enum class VoiceBadge { ServerMuted, Deafened, Muted, MutedForYou }

/**
 * The marks a person wears, most important first: a moderator's mute always shows; deafened
 * replaces muted (the headphones say more). Your own "Mute for me" of them comes last.
 */
fun voiceBadges(
    serverMuted: Boolean,
    deafened: Boolean,
    muted: Boolean,
    mutedForYou: Boolean = false,
): List<VoiceBadge> = buildList {
    if (serverMuted) add(VoiceBadge.ServerMuted)
    if (deafened) add(VoiceBadge.Deafened) else if (muted && !serverMuted) add(VoiceBadge.Muted)
    if (mutedForYou) add(VoiceBadge.MutedForYou)
}

/** You play them at 0% ("Mute for me"). */
val VoiceParticipant.mutedForYou: Boolean get() = !self && volumePercent == 0

fun VoiceParticipant.badges(): List<VoiceBadge> = voiceBadges(serverMuted, deafened, muted, mutedForYou)

/** Sharing their screen: the Live mark. Never yourself, as the phone does not share. */
val VoiceParticipant.live: Boolean get() = screenTrack != null && !self

/**
 * "Live: Sam", or "Live: 2 people", for a call's status line; null while nobody shares. The word
 * comes first, so a long name cut short still says it.
 */
fun liveLine(people: List<VoiceParticipant>): String? {
    val sharing = people.filter { it.live }
    return when (sharing.size) {
        0 -> null
        1 -> LIVE_PREFIX + sharing.single().name
        else -> "$LIVE_PREFIX${sharing.size} people"
    }
}

/** How [liveLine] starts: the call bar keeps such a line to one row. */
internal const val LIVE_PREFIX = "Live: "

/** The mark's word, shared with the tests. */
const val LIVE_MARK = "Live"

/** The name a tile shows: "You" for the signed-in user. */
fun VoiceParticipant.shownName(): String = if (self) "You" else name

/** What accessibility hears for a person: the name, then what is true of them. */
fun voiceDescription(name: String, speaking: Boolean, badges: List<VoiceBadge>): String =
    (
        listOf(name) +
            (if (speaking) listOf("speaking") else emptyList()) +
            badges.map {
                when (it) {
                    VoiceBadge.ServerMuted -> "muted by a moderator"
                    VoiceBadge.Deafened -> "deafened"
                    VoiceBadge.Muted -> "muted"
                    VoiceBadge.MutedForYou -> "muted for you"
                }
            }
        ).joinToString(", ")

fun VoiceParticipant.description(): String =
    voiceDescription(shownName(), speaking, badges()) +
        (if (live) ", live" else "") +
        (if (quality.isTrouble()) ", " + quality.label().lowercase() else "") +
        (sound?.let { ", playing " + it.name } ?: "")

/**
 * How the participant grid lays out a room of this size at phone width: the columns, the avatar
 * and the tile heights (the grid fits the tiles to the height, between the two).
 */
enum class GridBucket(val columns: Int, val avatar: AvatarSize, val minTile: Dp, val maxTile: Dp) {
    /** One person: a single big tile. */
    Solo(1, AvatarSize.Xl, 160.dp, 300.dp),

    /** Two people: stacked, each still big. */
    Duo(1, AvatarSize.Xl, 140.dp, 220.dp),

    /** Three or four: two columns. */
    Few(2, AvatarSize.Xl, 128.dp, 200.dp),

    /** Five to eight: two columns, smaller tiles. */
    Many(2, AvatarSize.Lg, 104.dp, 150.dp),

    /** Nine or more: three columns that scroll when they don't fit. */
    Crowd(3, AvatarSize.Md, 96.dp, 120.dp),
}

fun gridBucket(count: Int): GridBucket = when {
    count <= 1 -> GridBucket.Solo
    count == 2 -> GridBucket.Duo
    count <= 4 -> GridBucket.Few
    count <= 8 -> GridBucket.Many
    else -> GridBucket.Crowd
}

/** Where call audio can play. */
enum class AudioOutputKind { Speaker, Earpiece, Wired, Bluetooth }

/** One output the phone offers right now; [name] is the device's own name, if it has one. */
data class AudioOutputOption(val id: String, val kind: AudioOutputKind, val name: String? = null)

fun AudioOutputOption.label(): String = name?.takeIf { it.isNotBlank() } ?: when (kind) {
    AudioOutputKind.Speaker -> "Speaker"
    AudioOutputKind.Earpiece -> "Earpiece"
    AudioOutputKind.Wired -> "Wired headset"
    AudioOutputKind.Bluetooth -> "Bluetooth"
}

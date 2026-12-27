// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.SoundTile
import app.semaphorechat.android.kit.voice.SoundTileState

/** One of the community's soundboard sounds, as the call's sheet shows it. */
data class CallSound(val id: String, val name: String, val emoji: String? = null)

/**
 * The call's soundboard sheet (#1182; the web's `SoundboardButton` popover, desktop's
 * `voice::soundboard`): the call's community's sounds, a press plays one to everyone in the call.
 */
data class CallSoundboardModel(
    val sounds: Load<List<CallSound>> = Load.Loading,
    /** The sound playing now (core's `SoundboardView.playing`): its tile stops it. */
    val playing: String? = null,
    /** The sound pressed and not yet answered: the grid waits. */
    val starting: String? = null,
    /** Why the last press didn't play, in the words core (or the server) gave. */
    val error: String? = null,
    /** Why nothing can be played now (deafened, not allowed to speak), or null. */
    val blocked: String? = null,
    /** The server said to wait: the tiles are off for a moment, with no words, as on desktop. */
    val cooling: Boolean = false,
    /** CREATE_SOUNDBOARD_SOUND: the empty soundboard says where sounds are added. */
    val canAdd: Boolean = false,
    /** The foot button's words ("Entrance sound"); null hides it (no membership to keep a choice with). */
    val entrance: String? = null,
)

object CallSoundboardText {
    const val TITLE = "Soundboard"
    const val OPEN = "Soundboard"
    const val EMPTY = "No sounds yet."
    const val EMPTY_ADD = "Add them in Community settings > Soundboard."
    const val STOP = "Stop sound"
    const val RETRY = "Try again"
    const val FAILED = "That sound didn't play."
    const val NOT_IN_CALL = "Join the call to play sounds."
    const val MUTED = "Unmute to play sounds."
    const val DEAFENED = "Undeafen to play sounds."
    const val SERVER_MUTED = "A moderator muted you, so you can't play sounds."
    const val CANT_SPEAK = "You can't speak in this call, so you can't play sounds."
    const val UNREADABLE = "This sound can't be played on this phone."
    const val TOO_LONG = "This sound is too long to play."
    const val GRID_TAG = "call-soundboard-grid"
}

/** The tile state of [sound] in [model]. */
fun soundTileState(model: CallSoundboardModel, sound: CallSound): SoundTileState = when (sound.id) {
    model.starting -> SoundTileState.Starting
    model.playing -> SoundTileState.Playing
    else -> SoundTileState.Idle
}

/**
 * The soundboard in the kit's [Sheet]: the reason nothing can play, the last failure, then the
 * sounds in a dense grid (three or more columns, scrolling when there are many). A press of a
 * playing tile stops it; the grid waits while a press is on its way.
 */
@Composable
fun CallSoundboardSheet(
    open: Boolean,
    model: CallSoundboardModel,
    onPlay: (String) -> Unit,
    onStop: () -> Unit,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    onEntranceSound: () -> Unit = {},
) {
    Sheet(open = open, onClose = onClose, title = CallSoundboardText.TITLE) {
        CallSoundboardContent(model, onPlay, onStop, onRetry)
        // Offered whatever the board's state: picking needs no right to play right now.
        model.entrance?.let {
            Button(
                it,
                onClick = onEntranceSound,
                modifier = Modifier.testTag(EntranceSoundTags.FOOT),
                variant = ButtonVariant.Text,
                size = ButtonSize.Sm,
                fullWidth = true,
            )
        }
    }
}

@Composable
fun ColumnScope.CallSoundboardContent(
    model: CallSoundboardModel,
    onPlay: (String) -> Unit,
    onStop: () -> Unit,
    onRetry: () -> Unit,
) {
    model.blocked?.let { Alert(AlertSeverity.Info, message = it) }
    model.error?.takeIf { model.blocked == null }?.let { Alert(AlertSeverity.Danger, message = it) }
    when (val sounds = model.sounds) {
        Load.Loading -> Box(Modifier.fillMaxWidth().padding(vertical = Tokens.Space.Lg), contentAlignment = Alignment.Center) {
            Spinner()
        }
        is Load.Failed -> Alert(
            AlertSeverity.Danger,
            message = sounds.message,
            action = AlertAction(CallSoundboardText.RETRY, onRetry),
        )
        is Load.Ready -> if (sounds.value.isEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(CallSoundboardText.EMPTY, tone = TextTone.Secondary)
                if (model.canAdd) Text(CallSoundboardText.EMPTY_ADD, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        } else {
            val busy = model.starting != null || model.cooling
            LazyVerticalGrid(
                columns = GridCells.Adaptive(TILE_MIN),
                modifier = Modifier.fillMaxWidth().heightIn(max = GRID_MAX).testTag(CallSoundboardText.GRID_TAG),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                items(sounds.value, key = { it.id }) { sound ->
                    val state = soundTileState(model, sound)
                    SoundTile(
                        name = sound.name,
                        emoji = sound.emoji,
                        state = state,
                        // A playing sound can always be stopped; nothing starts while one is on its way.
                        enabled = state == SoundTileState.Playing || (!busy && model.blocked == null),
                        onClick = { if (state == SoundTileState.Playing) onStop() else onPlay(sound.id) },
                    )
                }
            }
        }
    }
    // Its tile is gone (the sound was deleted while it played): it can still be stopped.
    val sounds = model.sounds
    if (model.playing != null && sounds is Load.Ready && sounds.value.none { it.id == model.playing }) {
        Button(CallSoundboardText.STOP, onClick = onStop, variant = ButtonVariant.Soft, fullWidth = true)
    }
}

/** Three tiles across a narrow phone, more on wider screens. */
private val TILE_MIN = 96.dp

/** About five rows, then the grid scrolls inside the sheet. */
private val GRID_MAX = 360.dp

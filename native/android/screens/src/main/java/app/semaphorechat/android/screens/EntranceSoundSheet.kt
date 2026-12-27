// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** Core's words for the entrance sound (`entrance_sound_words`), as the app hands them over. */
data class EntranceWords(
    val title: String,
    val none: String,
    val preview: String,
    val stop: String,
    val yourSound: String,
    val empty: String,
    val deleted: String,
    val noRight: String,
    val loadFailed: String,
    val tryAgain: String,
    val saveFailed: String,
    val oldServer: String,
    val switch: String,
    val switchHelp: String,
)

/** Core's `EntranceState`. */
enum class EntranceSoundState { Loading, Failed, OldServer, NoRight, NoSounds, Deleted, Ready }

/** The entrance sound sheet (the web's `EntranceSoundDialog`): pick the sound played when you join. */
data class EntranceSoundModel(
    val words: EntranceWords,
    val state: EntranceSoundState = EntranceSoundState.Loading,
    /** Core's note, with the community's name. */
    val note: String = "",
    val sounds: List<CallSound> = emptyList(),
    /** The chosen sound, or null for none. */
    val selected: String? = null,
    val saveFailed: Boolean = false,
    /** The preview is playing (or fetching its clip). */
    val playing: Boolean = false,
    /** Why the last preview didn't play. */
    val previewError: String? = null,
)

object EntranceSoundTags {
    const val FOOT = "call-soundboard-entrance"
    const val MENU = "community-menu-entrance"
}

object EntranceSoundText {
    /** What TalkBack says for the skeleton. */
    const val LOADING = "Loading your entrance sound"
}

/** The select's value for "None"; no sound has it. */
private const val NONE = ""

/** The select's choices: None, then the sounds; a choice that isn't listed still has a row. */
fun entranceOptions(model: EntranceSoundModel): List<SelectOption> {
    // Without the right to use the soundboard, the only change left is to None.
    val sounds = if (model.state == EntranceSoundState.NoRight) model.sounds.filter { it.id == model.selected } else model.sounds
    val listed = sounds.map { sound ->
        val emoji = sound.emoji?.trim().orEmpty()
        SelectOption(sound.id, if (emoji.isEmpty()) sound.name else "$emoji ${sound.name}")
    }
    val unlisted = model.selected?.takeIf { id -> listed.none { it.value == id } }
    return listOf(SelectOption(NONE, model.words.none)) + listed +
        listOfNotNull(unlisted?.let { SelectOption(it, model.words.yourSound) })
}

@Composable
fun EntranceSoundSheet(
    model: EntranceSoundModel,
    onPick: (String?) -> Unit,
    onPreview: () -> Unit,
    onRetry: () -> Unit,
    onClose: () -> Unit,
) {
    val words = model.words
    val announced = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    Sheet(open = true, onClose = onClose, title = words.title) {
        when (model.state) {
            EntranceSoundState.Loading ->
                Box(Modifier.semantics { contentDescription = EntranceSoundText.LOADING }) { Skeleton(SkeletonShape.Rect(Kit.density.controlLg)) }
            EntranceSoundState.Failed -> Alert(
                AlertSeverity.Danger,
                message = words.loadFailed,
                action = AlertAction(words.tryAgain, onRetry),
            )
            EntranceSoundState.OldServer -> Text(words.oldServer, tone = TextTone.Secondary)
            EntranceSoundState.NoSounds -> {
                Text(model.note, tone = TextTone.Secondary)
                Text(words.empty)
            }
            EntranceSoundState.NoRight, EntranceSoundState.Deleted, EntranceSoundState.Ready -> {
                val noRight = model.state == EntranceSoundState.NoRight
                Text(if (noRight) words.noRight else model.note, tone = TextTone.Secondary)
                if (model.state == EntranceSoundState.Deleted) Text(words.deleted)
                SelectField(
                    value = model.selected ?: NONE,
                    onValueChange = { onPick(it.takeIf { id -> id != NONE }) },
                    options = entranceOptions(model),
                    label = words.title,
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !noRight || model.selected != null,
                )
                if (model.saveFailed) Text(words.saveFailed, variant = TextVariant.Meta, tone = TextTone.Danger, modifier = announced)
                if (!noRight) {
                    Button(
                        if (model.playing) words.stop else words.preview,
                        onClick = onPreview,
                        variant = ButtonVariant.Soft,
                        size = ButtonSize.Sm,
                        enabled = model.playing || model.sounds.any { it.id == model.selected },
                    )
                    model.previewError?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger, modifier = announced) }
                }
            }
        }
    }
}

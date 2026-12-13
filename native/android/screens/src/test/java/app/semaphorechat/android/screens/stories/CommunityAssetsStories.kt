// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.kit.stories.storyImage
import app.semaphorechat.android.screens.CustomEmojiActions
import app.semaphorechat.android.screens.CustomEmojiModel
import app.semaphorechat.android.screens.CustomEmojiScreen
import app.semaphorechat.android.screens.EmojiDraft
import app.semaphorechat.android.screens.EmojiItem
import app.semaphorechat.android.screens.EmojiRules
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.SoundDraftModel
import app.semaphorechat.android.screens.SoundItem
import app.semaphorechat.android.screens.SoundRules
import app.semaphorechat.android.screens.SoundText
import app.semaphorechat.android.screens.SoundboardActions
import app.semaphorechat.android.screens.SoundboardModel
import app.semaphorechat.android.screens.SoundboardScreen

private const val OFFLINE = "The server didn't answer. Check your connection."

private val EMOJIS = listOf(
    EmojiItem("e1", "party_blob", "emoji-party", "Ada Lovelace"),
    EmojiItem("e2", "thumbsup2", "emoji-thumbs", "grace"),
    EmojiItem("e3", "wave", "emoji-wave"),
    EmojiItem("e4", "not_loaded_yet", "slow-1", "Ada Lovelace"),
    // A picture that failed: the placeholder glyph stands in.
    EmojiItem("e5", "broken", "gone-1", "linus"),
)

private val MANY_EMOJIS = (1..60).map { EmojiItem("m$it", "emoji_number_$it", "emoji-$it", if (it % 3 == 0) null else "Member $it") }

private val LONG_EMOJI = EmojiItem(
    "long",
    "a_shortcode_of_32_characters_xyz",
    "emoji-long",
    "Someone with a display name far too long for one line of any phone",
)

private val EMOJI_PAGE = CustomEmojiModel(Load.Ready(EMOJIS), canManage = true)

@Composable
private fun Emoji(model: CustomEmojiModel) = WithImages { CustomEmojiScreen(model, CustomEmojiActions(), onBack = {}) }

/** The sheet with the picked picture drawn, as the store decodes it. */
@Composable
private fun EmojiPicked(model: CustomEmojiModel) {
    val palette = Kit.palette
    val picture = remember(palette) { storyImage(64, 64, palette.accent, palette.positive) }
    Emoji(model.copy(draft = model.draft?.copy(picture = picture)))
}

private val PICKED = EmojiDraft("Party Blob.png", 48_211, "party_blob")

private val SOUNDS = listOf(
    SoundItem("s1", "Air horn", "📯", "f1"),
    SoundItem("s2", "Rim shot", "🥁", "f2"),
    SoundItem("s3", "Sad trombone", null, "f3"),
    SoundItem("s4", "applause", "👏", "f4"),
)

private val MANY_SOUNDS = (1..40).map { SoundItem("m$it", "Sound effect number $it", if (it % 4 == 0) null else "🔔", "f$it") }

private val LONG_SOUND = SoundItem("long", "A sound name that runs to the fifty character limit", "👨‍👩‍👧", "fl")

private val SOUND_PAGE = SoundboardModel(Load.Ready(SOUNDS), canAdd = true, canDelete = true)

private val CLIP = SoundDraftModel("air-horn (1).mp3", 412_330, "air-horn 1", "📯")

@Composable
private fun Sounds(model: SoundboardModel) = SoundboardScreen(model, SoundboardActions(), onBack = {})

/** #1189, part 2: Settings > Custom emoji and Settings > Soundboard. */
val COMMUNITY_ASSETS_STORIES: List<Story> = listOf(
    Story("custom-emoji") { Emoji(EMOJI_PAGE) },
    Story("custom-emoji-loading") { Emoji(CustomEmojiModel(canManage = true)) },
    Story("custom-emoji-failed") { Emoji(CustomEmojiModel(Load.Failed(OFFLINE), canManage = true)) },
    Story("custom-emoji-empty") { Emoji(CustomEmojiModel(Load.Ready(emptyList()), canManage = true)) },
    Story("custom-emoji-many") { Emoji(CustomEmojiModel(Load.Ready(MANY_EMOJIS), canManage = true)) },
    Story("custom-emoji-long") { Emoji(CustomEmojiModel(Load.Ready(listOf(LONG_EMOJI) + EMOJIS), canManage = true)) },
    // The page as the right goes: read only, no Upload and no Delete (it closes next).
    Story("custom-emoji-read-only") { Emoji(CustomEmojiModel(Load.Ready(EMOJIS))) },
    Story("custom-emoji-picking") { Emoji(EMOJI_PAGE.copy(picking = true)) },
    Story("custom-emoji-pick-refused") { Emoji(EMOJI_PAGE.copy(pickError = EmojiRules.FILE_PROBLEM)) },
    Story("custom-emoji-sheet") { EmojiPicked(EMOJI_PAGE.copy(draft = PICKED)) },
    Story("custom-emoji-sheet-no-picture") { Emoji(EMOJI_PAGE.copy(draft = PICKED)) },
    Story("custom-emoji-sheet-name-error") { EmojiPicked(EMOJI_PAGE.copy(draft = PICKED.copy(name = "Party Blob", tried = true))) },
    Story("custom-emoji-sheet-uploading") {
        EmojiPicked(EMOJI_PAGE.copy(draft = PICKED.copy(tried = true), adding = true, uploading = OverviewText.uploading(PICKED.fileName, 19_000, PICKED.sizeBytes)))
    },
    Story("custom-emoji-sheet-refused") {
        EmojiPicked(EMOJI_PAGE.copy(draft = PICKED.copy(tried = true), addError = "An emoji named \":party_blob:\" already exists in this community"))
    },
    Story("custom-emoji-sheet-long-file") {
        EmojiPicked(EMOJI_PAGE.copy(draft = EmojiDraft("a picture with a file name that goes on and on past the phone.webp", 255_999, "")))
    },
    Story("custom-emoji-delete") { Emoji(EMOJI_PAGE.copy(confirmDelete = EMOJIS[0])) },
    // Core drops the row at once; the dialog holds it until the server answers.
    Story("custom-emoji-deleting") { Emoji(EMOJI_PAGE.copy(emojis = Load.Ready(EMOJIS.drop(1)), confirmDelete = EMOJIS[0], deleting = true)) },
    Story("custom-emoji-delete-failed") { Emoji(EMOJI_PAGE.copy(confirmDelete = EMOJIS[0], deleteError = "Custom emoji not found")) },

    Story("soundboard") { Sounds(SOUND_PAGE) },
    Story("soundboard-loading") { Sounds(SoundboardModel(canAdd = true, canDelete = true)) },
    Story("soundboard-failed") { Sounds(SoundboardModel(Load.Failed(OFFLINE), canAdd = true, canDelete = true)) },
    Story("soundboard-empty") { Sounds(SoundboardModel(Load.Ready(emptyList()), canAdd = true, canDelete = true)) },
    Story("soundboard-many") { Sounds(SoundboardModel(Load.Ready(MANY_SOUNDS), canAdd = true, canDelete = true)) },
    Story("soundboard-long") { Sounds(SOUND_PAGE.copy(sounds = Load.Ready(listOf(LONG_SOUND) + SOUNDS))) },
    Story("soundboard-playing") { Sounds(SOUND_PAGE.copy(playing = "s2")) },
    Story("soundboard-in-call") { Sounds(SOUND_PAGE.copy(previewError = SoundText.IN_CALL)) },
    // CREATE_SOUNDBOARD_SOUND only: no Delete. DELETE_SOUNDBOARD_SOUND only: no Add sound.
    Story("soundboard-add-only") { Sounds(SOUND_PAGE.copy(canDelete = false)) },
    Story("soundboard-delete-only") { Sounds(SOUND_PAGE.copy(canAdd = false)) },
    Story("soundboard-picking") { Sounds(SOUND_PAGE.copy(picking = true)) },
    Story("soundboard-pick-too-long") { Sounds(SOUND_PAGE.copy(pickError = SoundRules.TOO_LONG)) },
    Story("soundboard-pick-wrong-type") { Sounds(SOUND_PAGE.copy(pickError = SoundRules.WRONG_TYPE)) },
    Story("soundboard-sheet") { Sounds(SOUND_PAGE.copy(draft = CLIP)) },
    Story("soundboard-sheet-playing") { Sounds(SOUND_PAGE.copy(draft = CLIP, playing = SoundText.PICKED)) },
    Story("soundboard-sheet-errors") {
        Sounds(SOUND_PAGE.copy(draft = CLIP.copy(name = "Air horn!", emoji = "📯".repeat(17), tried = true)))
    },
    Story("soundboard-sheet-uploading") {
        Sounds(SOUND_PAGE.copy(draft = CLIP.copy(tried = true), adding = true, uploading = OverviewText.uploading(CLIP.fileName, 160_000, CLIP.sizeBytes)))
    },
    Story("soundboard-sheet-refused") {
        Sounds(SOUND_PAGE.copy(draft = CLIP.copy(tried = true), addError = "A soundboard sound named \"air-horn 1\" already exists in this community"))
    },
    Story("soundboard-delete") { Sounds(SOUND_PAGE.copy(confirmDelete = SOUNDS[0])) },
    Story("soundboard-deleting") { Sounds(SOUND_PAGE.copy(sounds = Load.Ready(SOUNDS.drop(1)), confirmDelete = SOUNDS[0], deleting = true)) },
    Story("soundboard-delete-failed") { Sounds(SOUND_PAGE.copy(confirmDelete = SOUNDS[0], deleteError = "Soundboard sound not found")) },
)

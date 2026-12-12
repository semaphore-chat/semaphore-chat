// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.chat.ComposerField
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.EmojiPicker
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.chat.ReactionChip
import app.semaphorechat.android.kit.chat.ReactionRow
import androidx.compose.ui.text.input.TextFieldValue

/** The picker in its phone sheet ("Add reaction"), with the story's pictures behind the community's emoji. */
@Composable
private fun PickerSheet(data: EmojiData, query: String = "") {
    WithImages {
        Sheet(open = true, onClose = {}, title = EmojiPickerText.ADD_REACTION) {
            EmojiPicker(data, onPick = {}, modifier = Modifier.weight(1f), initialQuery = query)
        }
    }
}

private val STORY_RECENT = listOf("🔥", "custom:e1", "👍", "custom:elsewhere", "😂", "🎉", "custom:e2", "✅", "🍕")

val EMOJI_KIT_STORIES: List<Story> = listOf(
    // The community's emoji first, then the categories as tabs; Smileys is a long category.
    Story("kit-emoji-picker") { PickerSheet(storyEmojiData()) },
    // A search: matching emoji by their names, headed by category and count, community's first.
    Story("kit-emoji-picker-search") { PickerSheet(storyEmojiData(), query = "face") },
    Story("kit-emoji-picker-search-custom") { PickerSheet(storyEmojiData(), query = "party") },
    // "Recently used" on top: newest first, a community emoji among them; one from another
    // community ("custom:elsewhere") is left out. A search hides the section.
    Story("kit-emoji-picker-recent") { PickerSheet(storyEmojiData(recent = STORY_RECENT)) },
    Story("kit-emoji-picker-recent-search") { PickerSheet(storyEmojiData(recent = STORY_RECENT), query = "face") },
    Story("kit-emoji-picker-no-results") { PickerSheet(storyEmojiData(), query = "qqqq") },
    // A community with no emoji of its own, and a DM (built-ins only), start at the categories.
    Story("kit-emoji-picker-built-in-only") { PickerSheet(storyEmojiData(custom = emptyList())) },
    // A community emoji's reaction chips: the image, still loading, and one that won't load (the placeholder).
    Story("kit-reaction-chip-custom") {
        WithImages {
            Island(modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md), padding = SurfacePadding.None) {
                Column(Modifier.padding(Tokens.Space.Md)) {
                    ReactionRow {
                        ReactionChip("❓", "party_parrot", 14, onToggle = {}, mine = true, customFileId = "emoji-1")
                        ReactionChip("❓", "ship_it", 3, onToggle = {}, customFileId = "emoji-2")
                        ReactionChip("❓", "slow_loading", 1, onToggle = {}, customFileId = "slow-5")
                        ReactionChip("❓", "broken_image", 2, onToggle = {}, customFileId = "broken-6")
                        ReactionChip("👍", "thumbs up", 5, onToggle = {})
                    }
                }
            }
        }
    },
    // The composer's emoji button: off and on (the panel is open).
    Story("kit-composer-emoji") {
        Island(modifier = Modifier.fillMaxWidth().padding(Tokens.Space.Md), padding = SurfacePadding.None) {
            Column(Modifier.padding(Tokens.Space.Md), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                ComposerField(TextFieldValue(), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = false, onSend = {}, onAttach = {}, onEmoji = {})
                ComposerField(TextFieldValue("On it "), {}, ComposerText.placeholder("design"), maxLines = 4, canSend = true, onSend = {}, onAttach = {}, onEmoji = {}, emojiOpen = true)
            }
        }
    },
)

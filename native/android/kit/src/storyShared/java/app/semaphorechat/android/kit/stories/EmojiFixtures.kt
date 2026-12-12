// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import kotlinx.coroutines.flow.MutableStateFlow
import app.semaphorechat.android.kit.chat.EmojiCategory
import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.EmojiData
import app.semaphorechat.android.kit.chat.emojiSections

/** The community's emoji in the stories and tests: their ids start `emoji` so `WithImages` draws them. */
val STORY_CUSTOM_EMOJI: List<EmojiCell.Custom> = listOf(
    EmojiCell.Custom("e1", "party_parrot", "emoji-1"),
    EmojiCell.Custom("e2", "ship_it", "emoji-2"),
    EmojiCell.Custom("e3", "lgtm", "emoji-3"),
    EmojiCell.Custom("e4", "this_is_fine", "emoji-4"),
    EmojiCell.Custom("e5", "slow_loading", "slow-5"),
    EmojiCell.Custom("e6", "broken_image", "broken-6"),
)

private fun codePoints(from: Int, count: Int): List<String> = (from until from + count).map { String(Character.toChars(it)) }

private val NAMES = mapOf(
    "👍" to "thumbs up", "❤️" to "red heart", "😂" to "face with tears of joy", "😮" to "face with open mouth",
    "😢" to "crying face", "🎉" to "party popper", "😀" to "grinning face", "😍" to "smiling face with heart-eyes",
    "🐶" to "dog face", "🐱" to "cat face", "🍕" to "pizza", "🍔" to "hamburger", "⚽" to "soccer ball", "🚗" to "automobile",
    "💡" to "light bulb", "🔥" to "fire", "✅" to "check mark button", "🏳️" to "white flag",
)

/**
 * A picker's data for the stories and tests: nine categories (Smileys is the long one, eighty emoji), the community's [custom] emoji first, and a search that matches names as core's
 * does (case-insensitive, a custom emoji's name or a built-in's name or character).
 */
fun storyEmojiData(custom: List<EmojiCell.Custom> = STORY_CUSTOM_EMOJI, recent: List<String> = emptyList()): EmojiData {
    val smileys = (listOf("😀", "😍", "😂", "😮", "😢") + codePoints(0x1F601, 78)).distinct()
    val categories = listOf(
        EmojiCategory("Smileys & Emotion", smileys),
        EmojiCategory("People & Body", listOf("👍", "👎", "👏", "🙏", "💪", "👋", "✌️", "🤝")),
        EmojiCategory("Animals & Nature", listOf("🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼")),
        EmojiCategory("Food & Drink", listOf("🍕", "🍔", "🍟", "🌮", "🍣", "🍩", "☕", "🍺")),
        EmojiCategory("Activities", listOf("⚽", "🏀", "🎮", "🎸", "🎉", "🏆")),
        EmojiCategory("Travel & Places", listOf("🚗", "✈️", "🚀", "🏠", "🌅")),
        EmojiCategory("Objects", listOf("💡", "📱", "💻", "🔑", "📌")),
        EmojiCategory("Symbols", listOf("❤️", "🔥", "✅", "❌", "⭐")),
        EmojiCategory("Flags", listOf("🏳️", "🏴", "🏁")),
    )
    fun label(emoji: String) = NAMES[emoji] ?: "emoji ${emoji.codePointAt(0).toString(16)}"
    val all = categories.flatMap { it.emoji }.distinct().map { EmojiCell.Unicode(it, label(it)) }
    lateinit var data: EmojiData
    data = EmojiData(
        categories,
        search = { query ->
            val needle = query.trim().lowercase()
            val customHits = custom.filter { needle.isEmpty() || it.name.lowercase().contains(needle) }
            val builtIn = all.filter { needle.isEmpty() || it.emoji.contains(needle) || it.label.lowercase().contains(needle) }
            customHits + builtIn
        },
        // Computed here, on the composition's thread: a story's first frame has its grid, so the UI
        // review's shot cannot catch the picker before its off-main-thread search has landed.
        sections = { query -> emojiSections(data, query) },
        recent = MutableStateFlow(recent),
    )
    return data
}

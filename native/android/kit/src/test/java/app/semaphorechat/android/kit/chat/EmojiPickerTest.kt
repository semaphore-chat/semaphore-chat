// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import app.semaphorechat.android.kit.stories.storyEmojiData
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class EmojiPickerTest {
    private val data = storyEmojiData()

    @Test
    fun aBlankQueryShowsTheCommunitysEmojiFirstThenEveryCategoryInOrder() {
        val sections = emojiSections(data, "")
        assertEquals("custom", sections.first().id)
        assertEquals("Custom", sections.first().title)
        assertEquals(
            listOf("custom") + data.categories.map { it.name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-') },
            sections.map { it.id },
        )
        // Whole categories carry no count in their titles.
        assertEquals(data.categories.map { it.name }, sections.drop(1).map { it.title })
        assertTrue(sections.first().cells.all { it is EmojiCell.Custom })
        assertTrue(sections.drop(1).all { section -> section.cells.all { it is EmojiCell.Unicode } })
    }

    @Test
    fun whitespaceAloneIsABlankQuery() {
        assertEquals(emojiSections(data, "").map { it.id }, emojiSections(data, "   ").map { it.id })
    }

    @Test
    fun aSearchKeepsWhatMatchedAndDropsEmptySectionsWithCountsInTheTitles() {
        val sections = emojiSections(data, "thumbs")
        assertEquals(listOf("people-body"), sections.map { it.id })
        assertEquals("People & Body (1)", sections.single().title)
        assertEquals("thumbs up", sections.single().cells.single().label)
    }

    @Test
    fun aCustomEmojiMatchesByNameAndStaysFirst() {
        val sections = emojiSections(data, "PARTY")
        assertEquals(listOf("custom", "activities"), sections.map { it.id })
        val custom = sections.first().cells.single() as EmojiCell.Custom
        assertEquals("party_parrot", custom.name)
        assertEquals("emoji-1", custom.fileId)
        // The built-in "party popper" is after it.
        assertEquals("party popper", sections.last().cells.single().label)
    }

    @Test
    fun nothingMatchingGivesNoSections() {
        assertTrue(emojiSections(data, "zzzz-no-such-emoji").isEmpty())
    }

    @Test
    fun noCustomEmojiMeansNoCustomSection() {
        val builtIn = storyEmojiData(custom = emptyList())
        assertEquals("smileys-emotion", emojiSections(builtIn, "").first().id)
    }

    @Test
    fun aHitNoCategoryListsIsStillShown() {
        val odd = EmojiData(listOf(EmojiCategory("Only", listOf("a"))), search = { listOf(EmojiCell.Unicode("a", "letter a"), EmojiCell.Unicode("b", "letter b")) })
        val sections = emojiSections(odd, "")
        assertEquals(listOf("only", "other"), sections.map { it.id })
        assertEquals("letter b", sections.last().cells.single().label)
    }

    @Test
    fun aPickReactsWithTheCharacterOrTheCustomKeyAndInsertsTheCharacterOrItsName() {
        val thumbs = EmojiCell.Unicode("👍", "thumbs up")
        val parrot = EmojiCell.Custom("e1", "party_parrot", "emoji-1")
        assertEquals("👍", thumbs.reactionKey())
        assertEquals("custom:e1", parrot.reactionKey())
        assertEquals("👍", thumbs.insertText())
        assertEquals(":party_parrot:", parrot.insertText())
        assertEquals("party_parrot", parrot.label)
    }
}

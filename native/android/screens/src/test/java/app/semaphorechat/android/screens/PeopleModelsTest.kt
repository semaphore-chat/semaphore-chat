// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The picker's and the details' words, from the web's `inboxModel.ts` and `NewDmSheet`. */
class PeopleModelsTest {
    @Test
    fun theButtonSaysWhatItMakes() {
        assertEquals("Message", PeopleText.action(PickerMode.NewMessage, 0))
        assertEquals("Message", PeopleText.action(PickerMode.NewMessage, 1))
        assertEquals("Create group", PeopleText.action(PickerMode.NewMessage, 2))
        assertEquals("Create group", PeopleText.action(PickerMode.NewMessage, 9))
        // Adding to a group says so, whatever the count.
        assertEquals("Add people", PeopleText.action(PickerMode.AddPeople, 1))
        assertEquals("Add people", PeopleText.action(PickerMode.AddPeople, 4))
    }

    @Test
    fun theTitlesAndHints() {
        assertEquals("New message", PeopleText.title(PickerMode.NewMessage))
        assertEquals("Add people", PeopleText.title(PickerMode.AddPeople))
        assertEquals("Search for a person by name. Pick several to start a group.", PeopleText.idle(PickerMode.NewMessage))
        assertEquals("Search for a person by name.", PeopleText.idle(PickerMode.AddPeople))
        assertEquals("No one called “ava”", PeopleText.noOneCalled("  ava "))
    }

    @Test
    fun aPersonIsPickedOnlyOnce() {
        val ava = PickPerson("u-ava", "Ava", "ava")
        val model = PeoplePickerModel(selected = listOf(ava))
        assertTrue(model.isSelected("u-ava"))
        assertFalse(model.isSelected("u-sam"))
        assertEquals("selected", PeopleText.selectedLabel(true))
        assertNull(PeopleText.selectedLabel(false))
        assertEquals("Remove Ava", PeopleText.removeChip("Ava"))
        assertEquals("1 person selected", PeopleText.selectedCount(1))
        assertEquals("3 people selected", PeopleText.selectedCount(3))
    }

    @Test
    fun theMembersLineAndTheReadersRow() {
        assertEquals("1 member", memberCountText(1))
        assertEquals("4 members", memberCountText(4))
        assertEquals("Sam", memberRowName(DmMember("u-sam", "Sam", "sam")))
        assertEquals("Alex (you)", memberRowName(DmMember("u-me", "Alex", "alex", you = true)))
    }

    @Test
    fun theLeaveDialogIsOpenInEveryPhaseButIdle() {
        assertFalse(LeavePhase.Idle.open)
        assertTrue(LeavePhase.Confirming.open)
        assertTrue(LeavePhase.Working.open)
        assertTrue(LeavePhase.Failed("no").open)
        assertEquals("Leave Launch crew?", PeopleText.leaveTitle("Launch crew"))
    }
}

// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * What the New message picker and the conversation's details draw, as plain Kotlin (the web's
 * `NewDmSheet`, `inboxModel.ts` and `DmMembersIsland`): the app's stores build it from core, the
 * stories by hand.
 */

/** What the picker is for: a new conversation, or more people in a group. */
enum class PickerMode { NewMessage, AddPeople }

/** The picker's texts, shared with the tests. */
object PeopleText {
    const val NEW_MESSAGE = "New message"
    const val ADD_PEOPLE = "Add people"
    const val FIND = "Find people"
    const val SELECTED = "Selected people"
    const val GROUP_NAME = "Group name (optional)"
    const val SEARCHING = "Searching"
    const val NO_ONE_FOUND = "No one found"
    const val SEARCH_FAILED = "Couldn't search for people"
    const val SEARCH_FAILED_BODY = "Check your connection and try again."
    const val TRY_AGAIN = "Try again"
    const val CREATE_FAILED = "Couldn't start the conversation. Try again."
    const val ADD_FAILED = "Couldn't add people. Try again."
    const val MEMBERS = "Members"
    const val LEAVE_GROUP = "Leave group"
    const val DETAILS = "Conversation details"
    const val LEAVE_FAILED = "Couldn't leave the group. Try again."
    const val YOU = "you"
    const val ONLINE = "Online"
    const val IDLE = "Idle"
    const val OFFLINE = "Offline"
    const val RESULTS_TAG = "people-results"
    const val MEMBERS_TAG = "dm-members"

    fun idle(mode: PickerMode) = when (mode) {
        PickerMode.NewMessage -> "Search for a person by name. Pick several to start a group."
        PickerMode.AddPeople -> "Search for a person by name."
    }

    fun noOneCalled(query: String) = "No one called “${query.trim()}”"

    /** The picker's title. */
    fun title(mode: PickerMode) = if (mode == PickerMode.NewMessage) NEW_MESSAGE else ADD_PEOPLE

    /** The primary button: one person is a message, two or more a group (the web's `newDmActionLabel`). */
    fun action(mode: PickerMode, count: Int) = when {
        mode == PickerMode.AddPeople -> ADD_PEOPLE
        count > 1 -> "Create group"
        else -> "Message"
    }

    fun leaveTitle(name: String) = "Leave $name?"

    const val LEAVE_BODY = "You'll stop getting its messages, and you can't rejoin until someone adds you back."

    /** The row's spoken state: "selected" (the web's `trailingLabel`). */
    fun selectedLabel(selected: Boolean) = if (selected) "selected" else null

    /** A chip's accessible name: it removes the person. */
    fun removeChip(name: String) = "Remove $name"

    fun selectedCount(count: Int) = if (count == 1) "1 person selected" else "$count people selected"
}

/** Someone the search found, or one picked. */
data class PickPerson(val id: String, val name: String, val username: String, val avatarFileId: String? = null)

/** How the search is going (the web's `NewDmSearchStatus`). */
enum class SearchStatus { Idle, Loading, Ready, Error }

/** Everything the picker shows. */
data class PeoplePickerModel(
    val query: String = "",
    val status: SearchStatus = SearchStatus.Idle,
    /** The search's people, you and the ones already in the group left out. */
    val people: List<PickPerson> = emptyList(),
    /** The picked people, in the order picked. */
    val selected: List<PickPerson> = emptyList(),
    /** The create (or add) call is on its way: the button spins and the picking waits. */
    val submitting: Boolean = false,
    /** The new group's name, sent with two or more picked; empty: none. */
    val groupName: String = "",
    /** Why the last create failed; the picks stay, for the same button to try again. */
    val error: String? = null,
) {
    fun isSelected(id: String) = selected.any { it.id == id }
}

/** Someone in a conversation, as the details list them. */
data class DmMember(
    val id: String,
    val name: String,
    val username: String,
    val you: Boolean = false,
    val avatarFileId: String? = null,
    /** This person's own state; null while unknown. */
    val online: Boolean? = null,
    val idle: Boolean = false,
)

/** The conversation's details (the web's `DmMembersIsland`). */
data class DmDetailsModel(
    val name: String,
    val isGroup: Boolean,
    /** Everyone, the reader last. */
    val members: List<DmMember>,
    /** A 1:1's other person is online; null for a group. */
    val online: Boolean? = null,
    /** A 1:1's other person is online but idle. */
    val idle: Boolean = false,
)

/**
 * A group's members as the desktop splits them: online, then offline, each headed with its count;
 * one group with no heading while anyone's state is unknown.
 */
fun dmMemberGroups(members: List<DmMember>): List<Pair<String?, List<DmMember>>> {
    if (members.any { it.online == null }) return listOf(null to members)
    val (online, offline) = members.partition { it.online == true }
    return listOf(PeopleText.ONLINE to online, PeopleText.OFFLINE to offline)
        .filter { it.second.isNotEmpty() }
        .map { (title, people) -> "$title — ${people.size}" to people }
}

/** The members line: "3 members". */
fun memberCountText(count: Int): String = if (count == 1) "1 member" else "$count members"

/** A member row's name: the reader's says so. */
fun memberRowName(member: DmMember): String = if (member.you) "${member.name} (${PeopleText.YOU})" else member.name

/** Where leaving a group stands. */
sealed interface LeavePhase {
    data object Idle : LeavePhase
    /** The dialog asks. */
    data object Confirming : LeavePhase
    /** The server has the request. */
    data object Working : LeavePhase
    /** The dialog stays with the reason, for the same button to try again. */
    data class Failed(val message: String) : LeavePhase
}

/** The dialog is on screen in this phase. */
val LeavePhase.open: Boolean get() = this !is LeavePhase.Idle

// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** "Add a community"'s texts, shared with the tests. */
object CommunityAddText {
    const val TITLE = "Add a community"
    const val ADD = "Add a community"
    const val CREATE = "Create a community"
    const val CREATE_HINT = "A new place to talk, with you as its owner."
    const val JOIN = "Join with an invite"
    const val JOIN_HINT = "Use an invite link or code from a member."
    const val NAME = "Name"
    const val DESCRIPTION = "Description"
    const val DESCRIPTION_HELPER = "Optional. What the community is about."
    const val CREATE_SUBMIT = "Create"
    const val CREATE_FAILED = "Couldn't create the community"
    const val INVITE = "Invite link or code"
    const val INVITE_PLACEHOLDER = "https://chat.example.com/#/join/abc123"
    const val INVITE_HELPER = "Paste the link a member sent you, or type its code."
    const val CONTINUE = "Continue"
    const val NOT_A_LINK = "Enter an invite link or code."
    const val BACK = "Back"
    const val INVITED = "You've been invited"
    const val CHECK_FAILED = "Couldn't check this invite"
    const val INVALID_TITLE = "Invite invalid"
    const val INVALID = "This invite is invalid or has expired"
    const val TRY_AGAIN = "Try again"
    const val JOIN_SUBMIT = "Join"
    const val JOIN_FAILED = "Couldn't join with this invite"
    const val NOTHING_TO_JOIN = "This invite doesn't add you to any community."

    /** The code on the check: a link swapped for another shows a different one before Join. */
    fun code(code: String) = "Invite code $code"

    fun alreadyIn(name: String) = "You're already in $name."
    fun open(name: String) = "Open $name"
    fun banned(name: String) = "You can't join $name: you're banned from it."
    fun refused(name: String) = "Couldn't join $name."
}

/** A new community's fields, for the error under each. */
enum class CommunityAddField { Name, Description }

/** Where an invite's check stands, once it is a code. */
sealed interface InviteCheck {
    data object Loading : InviteCheck

    /** The server couldn't be asked: try again. */
    data class Failed(val message: String) : InviteCheck

    /** The server won't honour it: its reason, or [CommunityAddText.INVALID]. */
    data class Invalid(val reason: String) : InviteCheck

    /** An invite the server will take: who made it, then its uses and expiry, as one line each. */
    data class Ready(val invitedBy: String?, val details: String?) : InviteCheck
}

/** An accepted invite that joined nothing: why, for the alert. */
sealed interface JoinOutcome {
    /** Already a member: the alert offers to open it. */
    data class AlreadyMember(val communityId: String, val name: String) : JoinOutcome

    /** Refused (banned, or another reason), or nothing to join. */
    data class Refused(val message: String) : JoinOutcome
}

/** "Add a community", the dock's "+": what the sheet shows. Null in the store is the sheet closed. */
sealed interface CommunityAddState {
    /** Back inside the sheet goes to the choice (opened from "+"); false when opened on a form. */
    val canGoBack: Boolean

    /** Create or Join. Create only for someone the instance lets create communities. */
    data class Choose(val canCreate: Boolean) : CommunityAddState {
        override val canGoBack: Boolean get() = false
    }

    data class Create(
        val name: String = "",
        val description: String = "",
        val errors: Map<CommunityAddField, String> = emptyMap(),
        val busy: Boolean = false,
        val error: String? = null,
        override val canGoBack: Boolean = false,
        /** The Create request this form sent last: its answer lands here only while this is shown. */
        val request: Long = 0,
    ) : CommunityAddState

    /** The invite link or code field. */
    data class Join(
        val input: String = "",
        val error: String? = null,
        override val canGoBack: Boolean = false,
    ) : CommunityAddState

    /**
     * A code's check, then Join. [input] is what Back puts in the field again; a link opened the
     * sheet here with none, and Back then shows an empty field.
     */
    data class Preview(
        val code: String,
        val check: InviteCheck = InviteCheck.Loading,
        val busy: Boolean = false,
        val outcome: JoinOutcome? = null,
        val error: String? = null,
        val input: String = "",
        val joinCanGoBack: Boolean = false,
        /** The Join request this check sent: its answer lands here only while this is shown. */
        val request: Long = 0,
    ) : CommunityAddState {
        override val canGoBack: Boolean get() = true
    }
}

/** "3 of 10 uses · Expires 12 Dec 2026": an invite's details line, or null when there's nothing to say. */
fun inviteDetails(uses: Int, maxUses: Int?, expires: String?): String? = listOfNotNull(
    when {
        maxUses != null -> "$uses of $maxUses uses"
        uses == 1 -> "Used once"
        uses > 1 -> "Used $uses times"
        else -> null
    },
    expires?.let { "Expires $it" },
).joinToString(" · ").ifEmpty { null }

/** Where "Add a community" opens: the choice (the dock's "+"), or straight on a form (the empty state). */
enum class CommunityAddStart { Choose, Create, Join }

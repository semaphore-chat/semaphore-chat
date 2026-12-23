// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * A person's profile as the phone's profile sheet shows it (the web's `UserProfileModal`, the
 * native `ProfileModal`, with Discord's member parts: presence, "Member since" and the roles).
 */

/** The profile sheet's texts, shared with the tests. */
object ProfileText {
    const val TITLE = "Profile"
    const val ABOUT = "About me"
    const val MEMBER_SINCE = "Member since"
    const val ROLES = "Roles"
    const val MESSAGE = "Message"
    const val EDIT = "Edit profile"
    const val ONLINE = "Online"
    const val IDLE = "Idle"
    const val OFFLINE = "Offline"
    const val NOT_FOUND = "This user no longer exists"
    const val NOT_FOUND_BODY = "Their account was deleted, or it never existed."
    const val FAILED = "Couldn't load this profile"
    const val TRY_AGAIN = "Try again"
    const val MESSAGE_FAILED = "Couldn't open the conversation"
    const val SHEET_TAG = "profile-sheet"

    fun username(username: String) = "@$username"
}

/** The person: what core's `Profile` holds. */
data class ProfileCard(
    val id: String,
    /** The display name, or the username when it has none. */
    val name: String,
    val username: String,
    val avatarFileId: String? = null,
    val bannerFileId: String? = null,
    /** Their status text. */
    val status: String? = null,
    /** "About me". */
    val bio: String? = null,
    /** This user's own profile: Edit profile in place of Message. */
    val isMe: Boolean = false,
)

/** Where the profile is: core's load state, with "no such user" apart from other failures. */
sealed interface ProfileState {
    data object Loading : ProfileState
    data object NotFound : ProfileState
    data class Failed(val message: String) : ProfileState
    data class Ready(val card: ProfileCard) : ProfileState
}

/** Message on its way: opening or creating the conversation. */
sealed interface MessagePhase {
    data object Idle : MessagePhase
    data object Working : MessagePhase
    data class Failed(val message: String) : MessagePhase
}

/**
 * The sheet's model. [online] is known in a community (the members list) and a 1:1 conversation,
 * else null (no dot). [roles] and [memberSince] only in a community: every role they hold but the
 * default Member one, highest first (as Discord's profile lists them), and the day they joined it.
 */
data class ProfileModel(
    val state: ProfileState = ProfileState.Loading,
    val online: Boolean? = null,
    val roles: List<String> = emptyList(),
    val memberSince: String? = null,
    val message: MessagePhase = MessagePhase.Idle,
    /** Online but idle: the away dot and "Idle". */
    val idle: Boolean = false,
    /** The stored colour of each of [roles], in their order, for the pills' dots. */
    val roleColours: List<String?> = emptyList(),
)

/** The sheet's actions. */
class ProfileSheetActions(
    val onMessage: () -> Unit = {},
    val onEdit: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onClose: () -> Unit = {},
)

/** The line under the name: their status, else Online or Offline when known. */
fun profileLine(model: ProfileModel, card: ProfileCard): String? =
    card.status?.takeIf { it.isNotBlank() } ?: when {
        model.online == true && model.idle -> ProfileText.IDLE
        model.online == true -> ProfileText.ONLINE
        model.online == false -> ProfileText.OFFLINE
        else -> null
    }

/**
 * The sheet's model from its parts: the profile, the person's row in the community's members when
 * it was opened in one (presence, roles, joined), else a 1:1's [dmOnline], and Message's phase.
 */
fun profileModel(
    state: ProfileState,
    member: MemberItem?,
    dmOnline: Boolean?,
    message: MessagePhase,
    format: ChatFormat,
    dmIdle: Boolean = false,
): ProfileModel {
    val online = member?.online ?: dmOnline
    // The roles core lists, else the members row's one role (a row built without them).
    val held = member?.roles?.takeIf { it.isNotEmpty() } ?: listOfNotNull(member?.role)
    val pills = held.mapIndexed { index, name -> name to member?.roleColours?.getOrNull(index) }.filter { it.first.isNotBlank() }
    return ProfileModel(
        state = state,
        online = online,
        roles = pills.map { it.first },
        roleColours = pills.map { it.second },
        memberSince = member?.joinedAtMs?.let(format::date),
        message = message,
        idle = online == true && (member?.idle ?: dmIdle),
    )
}

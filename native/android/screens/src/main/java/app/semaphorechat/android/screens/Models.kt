// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.Presence

/**
 * What the screens draw, as plain Kotlin: the app's CoreStore builds these from core's views,
 * and the stories build them by hand.
 */

/** A person's presence dot: online is [Presence.Online], online but idle is [Presence.Away]. */
fun presenceOf(online: Boolean?, idle: Boolean = false): Presence? = when {
    online == null -> null
    !online -> Presence.Offline
    idle -> Presence.Away
    else -> Presence.Online
}

/** A list that may not have arrived yet (core's `LoadState` with the value). */
sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    data class Failed(val message: String) : Load<Nothing>
    data class Ready<T>(val value: T) : Load<T>
}

/** A server that answered a probe: what sign-in shows about it. */
data class ServerSummary(
    /** The URL as core normalised it. */
    val url: String,
    /** The instance's name, if it has one. */
    val name: String?,
    /** Registration isn't closed: sign-in offers "Create an account". */
    val canRegister: Boolean,
    /** The server sends reset mails: sign-in offers "Forgot your password?". */
    val passwordReset: Boolean,
    /** The server's sign-in page hands a code back to this app: sign-in offers "Sign in with browser". */
    val browserSignIn: Boolean = false,
    /** Password sign-in is on: the username and password fields show. */
    val passwordSignIn: Boolean = true,
    /** The browser button's words: the server's own for its sign-in provider (core's). */
    val browserLabel: String = BrowserSignInText.BUTTON,
    /** Core's words when passwords are off and the server offers this app no other way in. */
    val noWayText: String? = null,
    /** "Type the code" (core's words) where the server offers signing in with a code, else null. */
    val codeLabel: String? = null,
) {
    /** Plain `http://`: passwords and messages cross the network readable. */
    val insecure: Boolean get() = url.startsWith("http://", ignoreCase = true)
}

/** The scheme chosen in the connect screen's selector. */
enum class ServerScheme { Https, Http }

/** Why the connect screen can't go on to sign-in. */
sealed interface ConnectFailure {
    /** Nothing answered at that address. */
    data object Unreachable : ConnectFailure
    /** The TLS handshake failed: an untrusted certificate, or not TLS at all. Both lines are core's. */
    data class TlsRefused(val title: String, val message: String) : ConnectFailure
    /** Something answered, but not a Semaphore server. Both lines are core's. */
    data class NotSemaphore(val title: String, val message: String) : ConnectFailure
    /** The server is older than this app works with; both lines are core's. */
    data class ServerTooOld(val title: String, val message: String) : ConnectFailure
    /** The server has no users yet: it is set up in a browser first. */
    data class NeedsSetup(val url: String) : ConnectFailure
    /** The server answered with an error. */
    data class Failed(val message: String) : ConnectFailure
}

/** The connect screen: the address typed, and how the last try went. */
data class ConnectState(
    val scheme: ServerScheme = ServerScheme.Https,
    val url: String = "",
    /** What is wrong with the address, in the field's error slot after a blur or Connect. */
    val urlError: String? = null,
    val probing: Boolean = false,
    val failure: ConnectFailure? = null,
    /**
     * A plain-`http://` server answered: the warning shows and the button continues to sign-in,
     * since a `https://` one goes on by itself.
     */
    val insecure: ServerSummary? = null,
    /** Said above the form: why the session ended (core's `sign_out_notice`). */
    val notice: String? = null,
    /** "Type the code" came before a server was chosen: said, and read out, until one is entered. */
    val typeFirst: String? = null,
)

/** The sign-in screen. */
data class SignInState(
    val server: ServerSummary,
    val username: String = "",
    val password: String = "",
    val busy: Boolean = false,
    val error: String? = null,
    /** Why the session ended (core's `sign_out_notice`); the account-created note also uses it. */
    val notice: String? = null,
)

/** Starting and restoring the session. */
sealed interface StartState {
    data object Starting : StartState
    /** The core itself didn't start. */
    data class StartFailed(val message: String) : StartState
    data class Restoring(val server: String) : StartState
    /**
     * The server didn't answer, or failed; the stored session is kept, to try again. [code] is the
     * error's code: `CLIENT_UNREACHABLE` (nothing answered), `CLIENT_TLS` (the certificate was
     * refused), [STORE_UNREADABLE] (this phone's own storage didn't answer), or anything else for a
     * server error, whose [message] is safe to show.
     */
    data class Unreachable(
        val server: String,
        val code: String,
        val message: String,
        /** Core's title for a refused certificate (`CLIENT_TLS`), else null. */
        val title: String? = null,
    ) : StartState

    /**
     * The server is older than this app works with; [title] and [message] are core's. The stored
     * session is kept, to try again once the server is updated.
     */
    data class TooOld(val server: String, val title: String, val message: String) : StartState

    companion object {
        const val STORE_UNREADABLE = "STORE_UNREADABLE"
    }
}

/** A community in the dock and the "All communities" sheet. */
data class CommunitySummary(
    val id: String,
    val name: String,
    val mentions: Int = 0,
    val unread: Boolean = false,
    /** The community's icon file id, drawn in place of its initials once loaded. */
    val iconFileId: String? = null,
)

/** The leading icon of a text channel row. */
enum class ChannelIcon { Hash, Lock, Megaphone }

data class TextChannelItem(
    val id: String,
    val name: String,
    val icon: ChannelIcon = ChannelIcon.Hash,
    val unread: Boolean = false,
    val mentions: Int = 0,
    /** Its level is Nothing: dimmed, with no unread mark (a mention keeps its badge). */
    val muted: Boolean = false,
)

/** The three marks are for a voice room's people; [muted] is known only in the room you are in. */
data class PersonItem(
    val id: String,
    val name: String,
    val speaking: Boolean = false,
    val avatarFileId: String? = null,
    val muted: Boolean = false,
    val deafened: Boolean = false,
    val serverMuted: Boolean = false,
    /** The signed-in user's own row in a voice room. */
    val you: Boolean = false,
    /** While their app keeps the room's voices for a replay: core's sentence saying so. */
    val replay: String? = null,
)

/** [live]: who is sharing their screen, known only for the room you are in. */
data class VoiceRoomItem(val id: String, val name: String, val people: List<PersonItem> = emptyList(), val live: List<PersonItem> = emptyList())

/** A community's channels, in the two sections the web's community home shows. */
data class CommunityChannels(val text: List<TextChannelItem>, val voice: List<VoiceRoomItem>)

/**
 * The community home: the community, its channels as far as they've loaded, and its members
 * online ([onlineCount]: null while unknown).
 */
data class CommunityHomeModel(
    val community: CommunitySummary,
    val channels: Load<CommunityChannels>,
    val online: Int? = null,
)

/** The second line of a community in the "All communities" sheet (the web's `communitiesModel`). */
fun communityStateLine(community: CommunitySummary): String = when {
    community.mentions == 1 -> "1 mention"
    community.mentions > 1 -> "${community.mentions} mentions"
    community.unread -> "New messages"
    else -> "Quiet"
}

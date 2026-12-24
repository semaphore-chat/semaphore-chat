// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.voice.AudioOutput
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow

/**
 * The phone's call system, behind an interface so the controller and its tests need no Android
 * Telecom: the real one is over `androidx.core:core-telecom`'s `CallsManager`; the tests' is a
 * fake ([FakeTelecomPlatform]).
 */
interface TelecomPlatform {
    /** Registers once; false when the device or OS refuses (no Telecom feature, OEM error). */
    fun register(): Boolean

    /** Adds a call; returns a handle, or null when Telecom refused it (the caller falls back). */
    suspend fun add(call: TelecomCallSpec, callbacks: TelecomCallbacks): TelecomCallHandle?
}

/** One DM call as Telecom sees it. */
data class TelecomCallSpec(
    val dmGroupId: String,
    val displayName: String,
    val direction: Direction,
    val video: Boolean,
)

/** Which side started the call. */
enum class Direction { INCOMING, OUTGOING }

/**
 * What the system (headset, car, watch, dialer) asks the app to do. Telecom waits for each to
 * return, at most 5 seconds and holding its own lock: none may wait for a system service or the
 * network ([Answering.answer]).
 */
interface TelecomCallbacks {
    /** The call was answered outside our UI. False when the app could not start the answer. */
    suspend fun onAnswer(video: Boolean): Boolean

    /** Telecom ended the call itself (headset hang-up, car, dialer). */
    suspend fun onDisconnect(cause: EndCause)

    /**
     * The call is gone from Telecom after it was accepted, without Telecom calling [onDisconnect]
     * (its addCall returned or threw): our handle no longer exists, the app's call goes on.
     */
    suspend fun onGone()

    /** Resume from hold. */
    suspend fun onSetActive(): Boolean

    /** Hold: a cellular call took over. */
    suspend fun onSetInactive(): Boolean
}

/** What the app tells Telecom about a call. */
interface TelecomCallHandle {
    suspend fun answer(video: Boolean): Boolean

    suspend fun setActive(): Boolean

    suspend fun setInactive(): Boolean

    /**
     * For a call that should be active: false when Telecom has dropped it. Android 14 drops one
     * whose answer took more than 5 seconds to come back, and tells the app nothing (#1634).
     */
    suspend fun stillHeld(): Boolean

    suspend fun disconnect(cause: EndCause)

    /** Whether the call has been answered, by either side. Until then Telecom refuses an output change. */
    val pickedUp: StateFlow<Boolean>

    /** The outputs Telecom offers for this call. */
    val endpoints: StateFlow<List<AudioOutput>>

    /** The output Telecom is using now, if any. */
    val endpoint: StateFlow<AudioOutput?>

    suspend fun selectEndpoint(output: AudioOutput): Boolean

    /** Whether Telecom says the call is muted (a car or watch mute). A flow, not a state: changes only. */
    val systemMuted: Flow<Boolean>
}

/** Why a call ended, as Telecom reports it and as we ask it to end. */
enum class EndCause { LOCAL, REMOTE, REJECTED, MISSED, ANSWERED_ELSEWHERE, ERROR, BUSY }
